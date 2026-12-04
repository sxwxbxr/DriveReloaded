//! Anmeldung an der API: Sitzungs-Cookie (Web) oder Bearer-Token (MCP, Sync).
//! `require` steht vor jeder Route ausser /health, /auth/* und /invites/*; Handler bekommen `Auth` als Extension.

use std::io;
use std::sync::Arc;

use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Extension, Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};

use drivereloaded_core::accounts::{Auth, Session, Token, User, Via};

use crate::{ApiError, ApiResult, AppState, Shared};

pub const COOKIE: &str = "dr_session";

pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/me", get(me).patch(update_me))
        .route("/api/auth/logout", post(logout))
        .route("/api/sessions", get(sessions))
        .route("/api/sessions/{id}", delete(delete_session))
        .route("/api/tokens", get(tokens).post(create_token))
        .route("/api/tokens/{id}", delete(delete_token))
}

/// Bearer hat Vorrang vor dem Cookie, damit ein Client mit Token nie aus Versehen eine Browser-Sitzung nutzt.
fn secret_from(headers: &HeaderMap) -> Option<&str> {
    if let Some(v) = headers.get(header::AUTHORIZATION) {
        return v.to_str().ok()?.strip_prefix("Bearer ");
    }
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .find_map(|c| c.trim().strip_prefix("dr_session="))
}

/// 503 `maintenance`, solange die Wartung läuft.
pub fn not_in_maintenance(s: &AppState) -> ApiResult<()> {
    if s.maintenance.load(std::sync::atomic::Ordering::Relaxed) {
        return Err(error(
            StatusCode::SERVICE_UNAVAILABLE,
            "maintenance",
            "Wartung: nur lesen, Änderungen bitte später",
        ));
    }
    Ok(())
}

pub(crate) fn error(status: StatusCode, code: &'static str, message: &str) -> ApiError {
    ApiError {
        status,
        code,
        message: message.into(),
    }
}

pub fn unauthorized() -> ApiError {
    error(StatusCode::UNAUTHORIZED, "unauthorized", "Anmeldung nötig")
}

pub async fn require(State(s): Shared, mut req: Request, next: Next) -> ApiResult<Response> {
    let auth = match secret_from(req.headers()) {
        Some(secret) => s.accounts.authenticate(secret)?,
        None => None,
    };
    let auth = auth.ok_or_else(unauthorized)?;
    let writes = !matches!(*req.method(), Method::GET | Method::HEAD);
    // Wartung heisst nur lesen: Nutzer sehen und laden weiter, ändern kann nur ein Admin; abmelden geht immer.
    if writes && !auth.user.is_admin && req.uri().path() != "/api/auth/logout" {
        not_in_maintenance(&s)?;
    }
    // SameSite=Strict schützt nicht vor Nachbarn unter sweber.dev; Schreiben mit Cookie nur von der eigenen Seite.
    let same_origin =
        req.headers().get(header::ORIGIN).map(|o| o.as_bytes()) == Some(s.origin.as_bytes());
    if writes && matches!(auth.via, Via::Session { .. }) && !same_origin {
        return Err(error(
            StatusCode::FORBIDDEN,
            "forbidden",
            "Anfrage von fremder Seite",
        ));
    }
    let read_only = matches!(&auth.via, Via::Token { scope, .. } if scope == "read");
    if read_only && !matches!(*req.method(), Method::GET | Method::HEAD) {
        return Err(error(
            StatusCode::FORBIDDEN,
            "forbidden",
            "Token darf nur lesen",
        ));
    }
    let path = req.uri().path();
    let is_session = matches!(auth.via, Via::Session { .. });
    // Ein entwendetes Token soll sich weder neue Tokens ausstellen noch Sitzungen verwalten können.
    let session_only = [
        "/api/tokens",
        "/api/sessions",
        "/api/me/passkeys",
        "/api/auth/",
        "/api/oauth/",
        // Ein Token (etwa per Prompt-Injection im MCP) darf keine Daten an andere Konten freigeben.
        "/api/shares",
    ]
    .iter()
    .any(|p| path.starts_with(p));
    if session_only && !is_session {
        return Err(error(
            StatusCode::FORBIDDEN,
            "forbidden",
            "nur mit Web-Sitzung",
        ));
    }
    // Admin-Bereich nur mit eigener Web-Sitzung, nie mit Token (Vertrag); gilt für jede künftige /admin-Route.
    if path.starts_with("/api/admin/") && !(auth.user.is_admin && is_session) {
        return Err(error(StatusCode::FORBIDDEN, "forbidden", "nur für Admins"));
    }
    req.extensions_mut().insert(auth);
    Ok(next.run(req).await)
}

/// Antwort von GET /me, auch nach Login und Registrierung.
pub fn me_body(user: &User, max_upload: u64) -> Value {
    json!({
        "id": user.id,
        "name": user.name,
        "display_name": user.display_name,
        "is_admin": user.is_admin,
        // Die echte Belegung rechnet nur GET /me aus (läuft die Ablage ab); nach dem Anmelden holt das Web ohnehin /me
        "used_bytes": 0,
        "quota_bytes": user.quota_bytes,
        "max_upload_bytes": max_upload,
    })
}

/// Cookie nur über HTTPS, nie für Skripte, nie bei fremden Seiten mitgeschickt.
pub fn session_cookie(secret: &str, max_age: i64) -> HeaderValue {
    let v =
        format!("{COOKIE}={secret}; HttpOnly; Secure; SameSite=Strict; Path=/; Max-Age={max_age}");
    HeaderValue::from_str(&v).expect("Geheimnis ist base64url, also gültiger Header-Wert")
}

async fn me(
    State(s): State<Arc<AppState>>,
    Extension(auth): Extension<Auth>,
) -> ApiResult<Json<Value>> {
    let mut body = me_body(&auth.user, s.max_upload);
    let files = s.store_for(&auth.user.id)?.files.clone();
    let (st, id) = (s.clone(), auth.user.id.clone());
    body["used_bytes"] =
        tokio::task::spawn_blocking(move || Ok::<_, io::Error>(st.sizes.size(&files) + st.vaults.used_bytes(&id)?))
            .await
            .map_err(io::Error::other)??
            .into();
    body["auth"] = match &auth.via {
        Via::Session { .. } => "session",
        Via::Token { kind, .. } => kind.as_str(),
    }
    .into();
    Ok(Json(body))
}

#[derive(Deserialize)]
struct MePatch {
    display_name: String,
}

async fn update_me(
    State(s): State<Arc<AppState>>,
    Extension(mut auth): Extension<Auth>,
    Json(b): Json<MePatch>,
) -> ApiResult<Json<Value>> {
    auth.user.display_name = s
        .accounts
        .set_display_name(&auth.user.id, &b.display_name)?;
    me(State(s), Extension(auth)).await
}

async fn logout(State(s): Shared, Extension(auth): Extension<Auth>) -> ApiResult<Response> {
    if let Via::Session { id } = &auth.via {
        s.accounts.delete_session(&auth, id)?;
    }
    Ok((
        StatusCode::NO_CONTENT,
        [(header::SET_COOKIE, session_cookie("", 0))],
    )
        .into_response())
}

async fn sessions(State(s): Shared, Extension(auth): Extension<Auth>) -> ApiResult<Json<Value>> {
    let current = match &auth.via {
        Via::Session { id } => Some(id.as_str()),
        Via::Token { .. } => None,
    };
    let list = s
        .accounts
        .sessions(&auth)?
        .into_iter()
        .map(|session: Session| {
            let mut v = json!(session);
            v["current"] = (Some(session.id.as_str()) == current).into();
            v
        });
    Ok(Json(list.collect()))
}

async fn delete_session(
    State(s): Shared,
    Extension(auth): Extension<Auth>,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    s.accounts.delete_session(&auth, &id)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn tokens(State(s): Shared, Extension(auth): Extension<Auth>) -> ApiResult<Json<Vec<Token>>> {
    Ok(Json(s.accounts.tokens(&auth.user.id)?))
}

#[derive(Deserialize)]
struct NewToken {
    name: String,
    scope: String,
    kind: String,
}

async fn create_token(
    State(s): Shared,
    Extension(auth): Extension<Auth>,
    body: Result<Json<NewToken>, JsonRejection>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let Json(t) = body?;
    let (token, secret) = s
        .accounts
        .create_token(&auth.user.id, &t.name, &t.scope, &t.kind)?;
    let mut body = serde_json::to_value(token).map_err(std::io::Error::other)?;
    body["secret"] = secret.into();
    Ok((StatusCode::CREATED, Json(body)))
}

async fn delete_token(
    State(s): Shared,
    Extension(auth): Extension<Auth>,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    s.accounts.delete_token(&auth.user.id, &id)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Für Tests: Nutzer mit Sitzung anlegen, gibt den Cookie-Wert zurück.
#[cfg(test)]
pub fn test_login(s: &AppState, name: &str, is_admin: bool) -> String {
    let user = s.accounts.create_user(name, is_admin, None).unwrap();
    let secret = s.accounts.create_session(&user.id, "web", None).unwrap();
    format!("{COOKIE}={secret}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{call, state};
    use axum::body::Body;
    use axum::http::Request;

    #[tokio::test]
    async fn sessions_mark_the_current_one_and_me_counts_used_bytes() {
        let s = state("profil-sitzungen");
        let cookie = test_login(&s, "anna", false);
        let (id, _) = s.accounts.users().unwrap().remove(0);
        s.accounts.create_session(&id, "web", None).unwrap();
        let get = |uri: &str| {
            Request::get(uri)
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap()
        };
        let (_, body) = call(&s, get("/api/sessions")).await;
        let current: Vec<bool> = body
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v["current"].as_bool().unwrap())
            .collect();
        assert_eq!(current.iter().filter(|c| **c).count(), 1, "{body}");
        assert_eq!(current.len(), 2);

        s.store_for(&id)
            .unwrap()
            .write("a.txt", b"12345", None)
            .unwrap();
        assert_eq!(call(&s, get("/api/me")).await.1["used_bytes"], 5);
    }

    #[tokio::test]
    async fn without_login_everything_but_health_is_401() {
        let s = state("ohne-login");
        for (method, uri) in [
            ("GET", "/api/me"),
            ("GET", "/api/files"),
            ("PUT", "/api/files?path=a"),
        ] {
            let req = Request::builder()
                .method(method)
                .uri(uri)
                .body(Body::empty())
                .unwrap();
            let (status, body) = call(&s, req).await;
            assert_eq!(status, StatusCode::UNAUTHORIZED, "{uri}");
            assert_eq!(body["error"]["code"], "unauthorized");
        }
        let req = Request::get("/api/health").body(Body::empty()).unwrap();
        assert_eq!(call(&s, req).await.0, StatusCode::OK);
        let req = Request::get("/api/me")
            .header(header::COOKIE, "dr_session=geraten")
            .body(Body::empty())
            .unwrap();
        assert_eq!(call(&s, req).await.0, StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn token_from_session_works_as_bearer_and_read_scope_cannot_write() {
        let s = state("token");
        let cookie = test_login(&s, "seya", true);
        let req = Request::post("/api/tokens")
            .header(header::COOKIE, &cookie)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                r#"{"name":"Gemini","scope":"read","kind":"mcp"}"#,
            ))
            .unwrap();
        let (status, token) = call(&s, req).await;
        assert_eq!(status, StatusCode::CREATED);
        let bearer = format!("Bearer {}", token["secret"].as_str().unwrap());
        let write = s
            .accounts
            .create_token(&me_id(&s, &cookie).await, "Sync", "write", "device")
            .unwrap()
            .1;
        let write_bearer = format!("Bearer {write}");

        // Tippfehler im scope wird abgelehnt, nicht zum Schreib-Token
        let req = Request::post("/api/tokens")
            .header(header::COOKIE, &cookie)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(r#"{"name":"x","scope":"Read","kind":"mcp"}"#))
            .unwrap();
        let (status, body) = call(&s, req).await;
        assert_eq!(
            (status, body["error"]["code"].as_str()),
            (StatusCode::BAD_REQUEST, Some("invalid_input"))
        );

        let req = Request::get("/api/me")
            .header(header::AUTHORIZATION, &bearer)
            .body(Body::empty())
            .unwrap();
        let (status, me) = call(&s, req).await;
        assert_eq!(me["auth"], "mcp");
        assert_eq!(
            (status, me["name"].as_str()),
            (StatusCode::OK, Some("seya"))
        );

        let req = Request::put("/api/files?path=a.txt")
            .header(header::AUTHORIZATION, &bearer)
            .body(Body::from("x"))
            .unwrap();
        let (status, body) = call(&s, req).await;
        assert_eq!(
            (status, body["error"]["code"].as_str()),
            (StatusCode::FORBIDDEN, Some("forbidden"))
        );

        // Token verwaltet weder Tokens noch Sitzungen
        for (method, uri) in [
            ("GET", "/api/tokens"),
            ("POST", "/api/tokens"),
            ("DELETE", "/api/tokens/x"),
            ("GET", "/api/sessions"),
            ("DELETE", "/api/sessions/x"),
            ("POST", "/api/auth/logout"),
        ] {
            let req = Request::builder()
                .method(method)
                .uri(uri)
                .header(header::AUTHORIZATION, &write_bearer)
                .body(Body::empty())
                .unwrap();
            assert_eq!(
                call(&s, req).await.0,
                StatusCode::FORBIDDEN,
                "{method} {uri}"
            );
        }

        // Liste zeigt das Geheimnis nie wieder
        let req = Request::get("/api/tokens")
            .header(header::COOKIE, &cookie)
            .body(Body::empty())
            .unwrap();
        let (_, list) = call(&s, req).await;
        let list = list.as_array().unwrap();
        assert!(list.iter().any(|t| t["name"] == "Gemini"));
        assert!(list.iter().all(|t| t.get("secret").is_none()));
    }

    #[tokio::test]
    async fn cookie_writes_need_own_origin_bearer_does_not() {
        let s = state("origin");
        let cookie = test_login(&s, "seya", false);
        for origin in [None, Some("https://blog.sweber.dev")] {
            let mut req = Request::put("/api/files?path=a.txt").header(header::COOKIE, &cookie);
            if let Some(o) = origin {
                req = req.header(header::ORIGIN, o);
            }
            let res = crate::router(s.clone())
                .oneshot(req.body(Body::from("x")).unwrap())
                .await
                .unwrap();
            assert_eq!(res.status(), StatusCode::FORBIDDEN, "{origin:?}");
        }
        // Lesen ohne Origin geht weiter (Links, Navigation)
        let req = Request::get("/api/me")
            .header(header::COOKIE, &cookie)
            .body(Body::empty())
            .unwrap();
        let res = crate::router(s.clone()).oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);

        let me = s
            .accounts
            .authenticate(cookie.trim_start_matches("dr_session="))
            .unwrap()
            .unwrap();
        let (_, token) = s
            .accounts
            .create_token(&me.user.id, "Sync", "write", "device")
            .unwrap();
        let req = Request::put("/api/files?path=a.txt")
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::from("x"))
            .unwrap();
        let res = crate::router(s.clone()).oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
    }

    async fn me_id(s: &Arc<AppState>, cookie: &str) -> String {
        let req = Request::get("/api/me")
            .header(header::COOKIE, cookie)
            .body(Body::empty())
            .unwrap();
        call(s, req).await.1["id"].as_str().unwrap().to_owned()
    }

    #[tokio::test]
    async fn logout_ends_session_and_clears_cookie() {
        let s = state("logout");
        let cookie = test_login(&s, "seya", false);
        let req = Request::post("/api/auth/logout")
            .header(header::COOKIE, &cookie)
            .header(header::ORIGIN, "http://localhost:8080")
            .body(Body::empty())
            .unwrap();
        let res = crate::router(s.clone()).oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::NO_CONTENT);
        let set = res.headers()[header::SET_COOKIE].to_str().unwrap();
        assert!(
            set.starts_with("dr_session=;") && set.contains("Max-Age=0"),
            "{set}"
        );
        let req = Request::get("/api/me")
            .header(header::COOKIE, &cookie)
            .body(Body::empty())
            .unwrap();
        assert_eq!(call(&s, req).await.0, StatusCode::UNAUTHORIZED);
    }

    use tower::ServiceExt;
}
