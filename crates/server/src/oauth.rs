//! OAuth 2.1 für entfernte MCP-Clients (Vertrag: /.well-known/oauth-authorization-server, /oauth/*, /api/oauth/consent).
//! Die Protokoll-Endpunkte antworten mit Fehlern nach RFC 6749; die Logik (Code, PKCE, Rotation) steckt in `core`.

use std::sync::Arc;

use axum::extract::rejection::{FormRejection, JsonRejection};
use axum::extract::{Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use axum::{Extension, Form, Json, Router};
use serde::Deserialize;
use serde_json::json;
use webauthn_rs::prelude::Url;

use drivereloaded_core::accounts::Auth;
use drivereloaded_core::accounts::oauth::{self, Grant};

use crate::{ApiError, ApiResult, AppState, Shared};

/// Ohne Anmeldung erreichbar: Metadaten, Registrierung, Autorisierung, Token-Tausch.
pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/.well-known/oauth-authorization-server", get(metadata))
        // Gehört eigentlich zum MCP-Dienst; tailscale serve gibt aber nur /mcp dorthin, also liefert sie der Server.
        .route(
            "/.well-known/oauth-protected-resource",
            get(resource_metadata),
        )
        .route(
            "/.well-known/oauth-protected-resource/mcp",
            get(resource_metadata),
        )
        .route("/oauth/register", post(register))
        .route("/oauth/authorize", get(authorize))
        .route("/oauth/token", post(token))
}

/// Hinter `auth::require`, nur mit Web-Sitzung.
pub fn protected_routes() -> Router<Arc<AppState>> {
    Router::new().route("/api/oauth/consent", post(consent))
}

/// Die einzige Ressource, für die dieser Server Tokens ausstellt (RFC 8707).
fn resource(s: &AppState) -> String {
    format!("{}/mcp", s.origin)
}

struct OAuthError(StatusCode, &'static str, String);

fn bad(error: &'static str, description: &str) -> OAuthError {
    OAuthError(StatusCode::BAD_REQUEST, error, description.into())
}

impl IntoResponse for OAuthError {
    fn into_response(self) -> Response {
        let body = json!({ "error": self.1, "error_description": self.2 });
        (self.0, [(header::CACHE_CONTROL, "no-store")], Json(body)).into_response()
    }
}

async fn metadata(State(s): Shared) -> Json<serde_json::Value> {
    let o = &s.origin;
    Json(json!({
        "issuer": o,
        "authorization_endpoint": format!("{o}/oauth/authorize"),
        "token_endpoint": format!("{o}/oauth/token"),
        "registration_endpoint": format!("{o}/oauth/register"),
        "response_types_supported": ["code"],
        "grant_types_supported": ["authorization_code", "refresh_token"],
        "code_challenge_methods_supported": ["S256"],
        "token_endpoint_auth_methods_supported": ["none"],
        "scopes_supported": ["read", "write"],
        "authorization_response_iss_parameter_supported": true,
    }))
}

/// Metadaten der geschützten Ressource (RFC 9728): wo der MCP-Client Tokens bekommt.
async fn resource_metadata(State(s): Shared) -> Json<serde_json::Value> {
    Json(json!({
        "resource": resource(&s),
        "authorization_servers": [s.origin],
        "scopes_supported": ["read", "write"],
        "bearer_methods_supported": ["header"],
    }))
}

#[derive(Deserialize)]
struct RegisterReq {
    redirect_uris: Vec<String>,
    client_name: Option<String>,
}

async fn register(
    body: Result<Json<RegisterReq>, JsonRejection>,
) -> Result<(StatusCode, Json<serde_json::Value>), OAuthError> {
    let Json(req) = body.map_err(|r| bad("invalid_client_metadata", &r.body_text()))?;
    if !req.redirect_uris.iter().all(|u| oauth::allowed_redirect(u)) {
        return Err(bad(
            "invalid_redirect_uri",
            "nur https://claude.ai/api/mcp/auth_callback oder http://localhost/callback",
        ));
    }
    let name = req.client_name.unwrap_or_else(|| "MCP-Client".into());
    let client_id = oauth::register(&name, &req.redirect_uris)
        .map_err(|e| bad("invalid_client_metadata", &e.to_string()))?;
    Ok((
        StatusCode::CREATED,
        Json(json!({
            "client_id": client_id,
            "client_name": name.trim(),
            "redirect_uris": req.redirect_uris,
            "token_endpoint_auth_method": "none",
        })),
    ))
}

/// `read`, `write` oder beides (dann `write`); leer heisst `read`.
fn scope(raw: Option<&str>) -> Option<&'static str> {
    let mut parts = raw.unwrap_or_default().split_whitespace().peekable();
    if parts.peek().is_none() {
        return Some("read");
    }
    let mut write = false;
    for p in parts {
        match p {
            "read" => {}
            "write" => write = true,
            _ => return None,
        }
    }
    Some(if write { "write" } else { "read" })
}

/// Rückruf an den Client mit `iss` (RFC 9207), damit er die Antwort dem richtigen Server zuordnet.
fn back(s: &AppState, redirect_uri: &str, params: &[(&str, &str)], state: Option<&str>) -> String {
    let Ok(mut url) = Url::parse(redirect_uri) else {
        return redirect_uri.to_owned();
    };
    {
        let mut q = url.query_pairs_mut();
        q.extend_pairs(params);
        if let Some(st) = state {
            q.append_pair("state", st);
        }
        q.append_pair("iss", &s.origin);
    }
    url.into()
}

#[derive(Deserialize)]
struct AuthorizeQuery {
    response_type: Option<String>,
    client_id: Option<String>,
    redirect_uri: Option<String>,
    code_challenge: Option<String>,
    code_challenge_method: Option<String>,
    scope: Option<String>,
    state: Option<String>,
    resource: Option<String>,
}

/// Prüft Client und Rückruf (sonst 400 ohne Weiterleitung) und schickt den Browser zur Zustimmungsseite.
async fn authorize(
    State(s): Shared,
    Query(q): Query<AuthorizeQuery>,
) -> Result<Redirect, OAuthError> {
    let client = q
        .client_id
        .as_deref()
        .and_then(oauth::client)
        .ok_or_else(|| bad("invalid_client", "client_id unbekannt"))?;
    let redirect_uri = q
        .redirect_uri
        .as_deref()
        .filter(|r| client.redirect_uris.iter().any(|u| u == r))
        .ok_or_else(|| bad("invalid_request", "redirect_uri nicht registriert"))?;
    let fail = |error: &str| {
        Ok(Redirect::to(&back(
            &s,
            redirect_uri,
            &[("error", error)],
            q.state.as_deref(),
        )))
    };
    if q.response_type.as_deref() != Some("code") {
        return fail("unsupported_response_type");
    }
    if q.code_challenge.is_none() || q.code_challenge_method.as_deref() != Some("S256") {
        return fail("invalid_request");
    }
    if q.resource.as_deref().is_some_and(|r| r != resource(&s)) {
        return fail("invalid_target");
    }
    let Some(scope) = scope(q.scope.as_deref()) else {
        return fail("invalid_scope");
    };
    let mut url = Url::parse(&format!("{}/oauth/zustimmung", s.origin)).map_err(|_| {
        OAuthError(
            StatusCode::INTERNAL_SERVER_ERROR,
            "server_error",
            String::new(),
        )
    })?;
    {
        let mut p = url.query_pairs_mut();
        p.append_pair("client_id", q.client_id.as_deref().unwrap_or_default());
        p.append_pair("client_name", &client.name);
        p.append_pair("redirect_uri", redirect_uri);
        p.append_pair(
            "code_challenge",
            q.code_challenge.as_deref().unwrap_or_default(),
        );
        p.append_pair("code_challenge_method", "S256");
        p.append_pair("scope", scope);
        for (k, v) in [("state", &q.state), ("resource", &q.resource)] {
            if let Some(v) = v {
                p.append_pair(k, v);
            }
        }
    }
    Ok(Redirect::to(url.as_str()))
}

#[derive(Deserialize)]
struct ConsentReq {
    client_id: String,
    redirect_uri: String,
    code_challenge: String,
    code_challenge_method: String,
    scope: Option<String>,
    state: Option<String>,
    resource: Option<String>,
    /// Der Name, den die Seite angezeigt hat; stammt aus der Adresse und muss zur client_id passen.
    client_name: Option<String>,
    approve: bool,
}

/// Zustimmung der angemeldeten Person; prüft alles erneut, der Adresse der Seite traut der Server nicht.
async fn consent(
    State(s): Shared,
    Extension(auth): Extension<Auth>,
    body: Result<Json<ConsentReq>, JsonRejection>,
) -> ApiResult<Json<serde_json::Value>> {
    let Json(req) = body?;
    let invalid = |m: &str| {
        ApiError::from(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            m.to_owned(),
        ))
    };
    let client = oauth::client(&req.client_id).ok_or_else(|| invalid("client_id unbekannt"))?;
    if !client.redirect_uris.contains(&req.redirect_uri) {
        return Err(invalid("redirect_uri nicht registriert"));
    }
    if req.client_name.as_ref().is_some_and(|n| *n != client.name) {
        return Err(invalid("client_name passt nicht zur client_id"));
    }
    if req.code_challenge_method != "S256" {
        return Err(invalid("code_challenge_method: nur S256"));
    }
    if req.resource.as_deref().is_some_and(|r| r != resource(&s)) {
        return Err(invalid("resource ist nicht dieser Server"));
    }
    let scope = req
        .scope
        .as_deref()
        .map_or(Some("read"), |sc| {
            matches!(sc, "read" | "write").then_some(sc)
        })
        .ok_or_else(|| invalid("scope read|write"))?;
    let redirect = if req.approve {
        let code = s.accounts.create_code(
            &auth.user.id,
            &req.client_id,
            &req.redirect_uri,
            &req.code_challenge,
            scope,
        )?;
        back(
            &s,
            &req.redirect_uri,
            &[("code", &code)],
            req.state.as_deref(),
        )
    } else {
        back(
            &s,
            &req.redirect_uri,
            &[("error", "access_denied")],
            req.state.as_deref(),
        )
    };
    Ok(Json(json!({ "redirect": redirect })))
}

#[derive(Deserialize)]
struct TokenReq {
    grant_type: Option<String>,
    client_id: Option<String>,
    code: Option<String>,
    code_verifier: Option<String>,
    redirect_uri: Option<String>,
    resource: Option<String>,
    refresh_token: Option<String>,
}

async fn token(State(s): Shared, form: Result<Form<TokenReq>, FormRejection>) -> Response {
    match exchange(&s, form) {
        Ok(g) => (
            [(header::CACHE_CONTROL, "no-store")],
            Json(json!({
                "access_token": g.access_token,
                "token_type": "Bearer",
                "expires_in": g.expires_in,
                "refresh_token": g.refresh_token,
                "scope": g.scope,
            })),
        )
            .into_response(),
        Err(e) => e.into_response(),
    }
}

fn exchange(
    s: &AppState,
    form: Result<Form<TokenReq>, FormRejection>,
) -> Result<Grant, OAuthError> {
    let Form(req) = form.map_err(|r| bad("invalid_request", &r.body_text()))?;
    let client_id = req
        .client_id
        .as_deref()
        .filter(|c| oauth::client(c).is_some())
        .ok_or_else(|| {
            OAuthError(
                StatusCode::UNAUTHORIZED,
                "invalid_client",
                "client_id unbekannt".into(),
            )
        })?;
    if req.resource.as_deref().is_some_and(|r| r != resource(s)) {
        return Err(bad("invalid_target", "resource ist nicht dieser Server"));
    }
    let missing = || bad("invalid_request", "Parameter fehlt");
    let res = match req.grant_type.as_deref() {
        Some("authorization_code") => s.accounts.redeem_code(
            req.code.as_deref().ok_or_else(missing)?,
            client_id,
            req.redirect_uri.as_deref().ok_or_else(missing)?,
            req.code_verifier.as_deref().ok_or_else(missing)?,
        ),
        Some("refresh_token") => s
            .accounts
            .refresh(req.refresh_token.as_deref().ok_or_else(missing)?, client_id),
        _ => {
            return Err(bad(
                "unsupported_grant_type",
                "authorization_code oder refresh_token",
            ));
        }
    };
    res.map_err(|e| {
        if oauth::is_invalid_grant(&e) {
            bad("invalid_grant", &e.to_string())
        } else {
            tracing::error!("OAuth-Token: {e}");
            OAuthError(
                StatusCode::INTERNAL_SERVER_ERROR,
                "server_error",
                "Interner Fehler".into(),
            )
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{call, state};
    use axum::body::Body;
    use axum::http::Request;
    use base64::Engine;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use tower::ServiceExt;

    const CB: &str = "http://localhost:4711/callback";

    fn form(body: String) -> Request<Body> {
        Request::post("/oauth/token")
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(Body::from(body))
            .unwrap()
    }

    fn query_of(url: &str) -> std::collections::HashMap<String, String> {
        Url::parse(url)
            .unwrap()
            .query_pairs()
            .into_owned()
            .collect()
    }

    #[tokio::test]
    async fn claude_connector_flow_from_registration_to_refresh() {
        let s = state("oauth-flow");
        let cookie = crate::auth::test_login(&s, "seya", false);

        let (st, meta) = call(
            &s,
            Request::get("/.well-known/oauth-authorization-server")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(meta["token_endpoint"], "http://localhost:8080/oauth/token");
        for path in [
            "/.well-known/oauth-protected-resource/mcp",
            "/.well-known/oauth-protected-resource",
        ] {
            let (st, prm) = call(&s, Request::get(path).body(Body::empty()).unwrap()).await;
            assert_eq!(st, StatusCode::OK);
            assert_eq!(prm["resource"], "http://localhost:8080/mcp");
            assert_eq!(prm["authorization_servers"][0], "http://localhost:8080");
        }

        let reg = Request::post("/oauth/register")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({"client_name": "Claude", "redirect_uris": [CB]}).to_string(),
            ))
            .unwrap();
        let (st, reg) = call(&s, reg).await;
        assert_eq!(st, StatusCode::CREATED);
        let cid = reg["client_id"].as_str().unwrap().to_owned();

        let verifier = "x".repeat(50);
        let challenge = URL_SAFE_NO_PAD.encode(sha2_digest(&verifier));
        let mut auth_url = Url::parse("http://h/oauth/authorize").unwrap();
        auth_url.query_pairs_mut().extend_pairs([
            ("response_type", "code"),
            ("client_id", &cid),
            ("redirect_uri", CB),
            ("code_challenge", &challenge),
            ("code_challenge_method", "S256"),
            ("state", "a b&c"),
            ("resource", "http://localhost:8080/mcp"),
        ]);
        let res = crate::router(s.clone(), 1 << 20)
            .oneshot(
                Request::get(format!("{}?{}", auth_url.path(), auth_url.query().unwrap()))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::SEE_OTHER);
        let to = res.headers()[header::LOCATION].to_str().unwrap();
        assert!(to.starts_with("http://localhost:8080/oauth/zustimmung?"));
        let q = query_of(to);
        assert_eq!(
            (q["client_name"].as_str(), q["scope"].as_str()),
            ("Claude", "read")
        );

        let consent = |approve: bool, cred: (header::HeaderName, &str)| {
            Request::post("/api/oauth/consent")
                .header(cred.0, cred.1)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({"client_id": cid, "redirect_uri": CB, "code_challenge": challenge,
                           "code_challenge_method": "S256", "scope": "write", "state": "a b&c", "approve": approve})
                    .to_string(),
                ))
                .unwrap()
        };
        let mut forged = consent(true, (header::COOKIE, &cookie));
        *forged.body_mut() = Body::from(
            json!({"client_id": cid, "redirect_uri": CB, "code_challenge": challenge,
                   "code_challenge_method": "S256", "client_name": "Bank", "approve": true})
            .to_string(),
        );
        let (st, _) = call(&s, forged).await;
        assert_eq!(
            st,
            StatusCode::BAD_REQUEST,
            "angezeigter Name muss zur client_id passen"
        );
        let (_, denied) = call(&s, consent(false, (header::COOKIE, &cookie))).await;
        let q = query_of(denied["redirect"].as_str().unwrap());
        assert_eq!(
            (q["error"].as_str(), q["state"].as_str()),
            ("access_denied", "a b&c")
        );

        let (st, ok) = call(&s, consent(true, (header::COOKIE, &cookie))).await;
        assert_eq!(st, StatusCode::OK);
        let q = query_of(ok["redirect"].as_str().unwrap());
        assert_eq!(q["iss"], "http://localhost:8080");
        let code = q["code"].clone();

        let mut body = Url::parse("http://h/").unwrap();
        body.query_pairs_mut().extend_pairs([
            ("grant_type", "authorization_code"),
            ("client_id", &cid),
            ("code", &code),
            ("redirect_uri", CB),
            ("code_verifier", &verifier),
            ("resource", "http://localhost:8080/mcp"),
        ]);
        let (st, tok) = call(&s, form(body.query().unwrap().to_owned())).await;
        assert_eq!(st, StatusCode::OK, "{tok}");
        assert_eq!(tok["scope"], "write");

        let bearer = format!("Bearer {}", tok["access_token"].as_str().unwrap());
        let (st, me) = call(
            &s,
            Request::get("/api/me")
                .header(header::AUTHORIZATION, &bearer)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!((st, me["auth"].as_str()), (StatusCode::OK, Some("mcp")));
        let (st, _) = call(&s, consent(true, (header::AUTHORIZATION, &bearer))).await;
        assert_eq!(st, StatusCode::FORBIDDEN, "Zustimmung nur mit Web-Sitzung");

        let (st, err) = call(&s, form(body.query().unwrap().to_owned())).await;
        assert_eq!(
            (st, err["error"].as_str()),
            (StatusCode::BAD_REQUEST, Some("invalid_grant"))
        );

        let refresh = |rt: &str| {
            form(format!(
                "grant_type=refresh_token&client_id={cid}&refresh_token={rt}"
            ))
        };
        let (st, tok2) = call(&s, refresh(tok["refresh_token"].as_str().unwrap())).await;
        assert_eq!(st, StatusCode::OK);
        let (_, err) = call(&s, refresh(tok["refresh_token"].as_str().unwrap())).await;
        assert_eq!(err["error"], "invalid_grant");
        let (_, err) = call(&s, refresh(tok2["refresh_token"].as_str().unwrap())).await;
        assert_eq!(
            err["error"], "invalid_grant",
            "Wiedervorlage beendet die Freigabe"
        );
    }

    fn sha2_digest(v: &str) -> Vec<u8> {
        use sha2::Digest;
        sha2::Sha256::digest(v.as_bytes()).to_vec()
    }

    #[tokio::test]
    async fn bad_client_redirect_or_resource_is_refused() {
        let s = state("oauth-bad");
        let reg = Request::post("/oauth/register")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({"redirect_uris": ["https://evil.example/cb"]}).to_string(),
            ))
            .unwrap();
        let (st, err) = call(&s, reg).await;
        assert_eq!(
            (st, err["error"].as_str()),
            (StatusCode::BAD_REQUEST, Some("invalid_redirect_uri"))
        );

        let cid = oauth::register("Claude", &[CB.into()]).unwrap();
        let get = |q: String| {
            Request::get(format!("/oauth/authorize?{q}"))
                .body(Body::empty())
                .unwrap()
        };
        let (st, _) = call(
            &s,
            get(format!(
                "client_id={cid}&redirect_uri=https%3A%2F%2Fevil.example%2Fcb&response_type=code"
            )),
        )
        .await;
        assert_eq!(
            st,
            StatusCode::BAD_REQUEST,
            "fremder Rückruf ohne Weiterleitung"
        );

        let res = crate::router(s.clone(), 1 << 20)
            .oneshot(get(format!(
                "client_id={cid}&redirect_uri=http%3A%2F%2Flocalhost%3A4711%2Fcallback&response_type=code\
                 &code_challenge=x&code_challenge_method=S256&resource=https%3A%2F%2Fanders.example%2Fmcp"
            )))
            .await
            .unwrap();
        let to = res.headers()[header::LOCATION].to_str().unwrap();
        assert_eq!(query_of(to)["error"], "invalid_target");

        let (st, err) = call(&s, form(format!("grant_type=refresh_token&client_id={cid}&refresh_token=x&resource=https%3A%2F%2Fanders.example%2Fmcp"))).await;
        assert_eq!(
            (st, err["error"].as_str()),
            (StatusCode::BAD_REQUEST, Some("invalid_target"))
        );
        let (st, err) = call(
            &s,
            form("grant_type=refresh_token&client_id=kaputt&refresh_token=x".into()),
        )
        .await;
        assert_eq!(
            (st, err["error"].as_str()),
            (StatusCode::UNAUTHORIZED, Some("invalid_client"))
        );
        let (_, err) = call(&s, form(format!("grant_type=password&client_id={cid}"))).await;
        assert_eq!(err["error"], "unsupported_grant_type");
    }
}
