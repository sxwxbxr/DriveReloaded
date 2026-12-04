//! Bibliotheken und Freigaben aus Sicht des Nutzers. Rechte stehen in `accounts`, die Dateien in den Ablagen.

use std::sync::Arc;

use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{delete, get};
use axum::{Extension, Json, Router};
use serde::Deserialize;
use serde_json::Value;

use drivereloaded_core::accounts::Auth;
use drivereloaded_core::accounts::sharing::Library;

use crate::{ApiResult, AppState, Shared, UserStore};

pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/libraries", get(libraries))
        .route("/api/shares", get(shares).post(create_share))
        .route("/api/shares/{id}", delete(delete_share))
        .route("/api/shared", get(shared))
}

async fn libraries(
    State(s): Shared,
    Extension(auth): Extension<Auth>,
) -> ApiResult<Json<Vec<Library>>> {
    Ok(Json(s.accounts.libraries(&auth.user.id)?))
}

/// Eigene Freigaben mit dem aktuellen Pfad des Eintrags; liegt er im Papierkorb, ist der Pfad leer.
async fn shares(
    State(s): Shared,
    Extension(auth): Extension<Auth>,
    UserStore(store): UserStore,
) -> ApiResult<Json<Vec<Value>>> {
    let mut out = Vec::new();
    for share in s.accounts.shares(&auth.user.id, true)? {
        let path = store.path_of(&share.entry_id)?.unwrap_or_default();
        let mut v = serde_json::to_value(share).map_err(std::io::Error::other)?;
        v["path"] = path.into();
        out.push(v);
    }
    Ok(Json(out))
}

#[derive(Deserialize)]
struct NewShare {
    path: String,
    user: String,
    permission: String,
}

async fn create_share(
    State(s): Shared,
    Extension(auth): Extension<Auth>,
    UserStore(store): UserStore,
    body: Result<Json<NewShare>, JsonRejection>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let Json(b) = body?;
    // Die eigene Wurzel ist kein Eintrag; Bibliotheken und Geteiltes kann nur der Besitzer teilen.
    if b.path.trim_matches('/').is_empty() || b.path.starts_with(['@', '~']) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "nur eigene Dateien und Ordner",
        )
        .into());
    }
    let entry = store.entry(&b.path)?;
    let share = s.accounts.create_share(
        &auth.user.id,
        &entry.id,
        &entry.name,
        &b.user,
        &b.permission,
    )?;
    crate::record(&s, &auth, "share", &entry.path, Some(&share.user));
    let mut v = serde_json::to_value(share).map_err(std::io::Error::other)?;
    v["path"] = entry.path.into();
    Ok((StatusCode::CREATED, Json(v)))
}

async fn delete_share(
    State(s): Shared,
    Extension(auth): Extension<Auth>,
    UserStore(store): UserStore,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    // Für das Protokoll vorher nachsehen, was aufgehoben wird
    let gone = s
        .accounts
        .shares(&auth.user.id, true)?
        .into_iter()
        .find(|sh| sh.id == id);
    s.accounts.delete_share(&auth.user.id, &id)?;
    if let Some(share) = gone {
        let path = store.path_of(&share.entry_id)?.unwrap_or_default();
        crate::record(&s, &auth, "unshare", &path, Some(&share.user));
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Mit mir geteilte Einträge unter `~<Besitzer>/<Name>`; was der Besitzer gelöscht hat, fehlt.
async fn shared(State(s): Shared, Extension(auth): Extension<Auth>) -> ApiResult<Json<Vec<Value>>> {
    let mut out = Vec::new();
    for share in s.accounts.shares(&auth.user.id, false)? {
        let owner_store = s.store_for(&share.owner_id)?;
        let Some(path) = owner_store.path_of(&share.entry_id)? else {
            continue;
        };
        // Zwischen path_of und entry kann der Besitzer die Datei löschen; dann fehlt sie hier einfach.
        let mut entry = match owner_store.entry(&path) {
            Ok(e) => e,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e.into()),
        };
        entry.path = format!("~{}/{}", share.owner, share.name);
        entry.name = share.name;
        let mut v = serde_json::to_value(entry).map_err(std::io::Error::other)?;
        v["owner"] = share.owner.into();
        v["permission"] = share.permission.into();
        out.push(v);
    }
    Ok(Json(out))
}

#[cfg(test)]
mod tests {
    use crate::auth::test_login;
    use crate::tests::{call, state};
    use axum::body::Body;
    use axum::http::{Request, StatusCode, header};
    use serde_json::json;

    fn req(method: &str, uri: &str, cookie: &str, body: Value) -> Request<Body> {
        Request::builder()
            .method(method)
            .uri(uri)
            .header(header::COOKIE, cookie)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(if body.is_null() {
                String::new()
            } else {
                body.to_string()
            }))
            .unwrap()
    }
    use serde_json::Value;

    #[tokio::test]
    async fn share_follows_rename_and_ends_for_both_sides() {
        let s = state("freigaben");
        let seya = test_login(&s, "seya", false);
        let gast = test_login(&s, "gast", false);
        let dritt = test_login(&s, "dritt", false);
        let put = Request::put("/api/files?path=Bericht.txt")
            .header(header::COOKIE, &seya)
            .body(Body::from("hallo"))
            .unwrap();
        assert_eq!(call(&s, put).await.0, StatusCode::OK);

        let new = json!({"path": "Bericht.txt", "user": "gast", "permission": "read"});
        let (st, share) = call(&s, req("POST", "/api/shares", &seya, new.clone())).await;
        assert_eq!(st, StatusCode::CREATED, "{share}");
        let id = share["id"].as_str().unwrap().to_owned();
        assert_eq!(
            call(&s, req("POST", "/api/shares", &seya, new)).await.0,
            StatusCode::CONFLICT
        );
        let root = json!({"path": "", "user": "gast", "permission": "read"});
        assert_eq!(
            call(&s, req("POST", "/api/shares", &seya, root)).await.0,
            StatusCode::BAD_REQUEST
        );

        let rename = json!({"from": "Bericht.txt", "to": "Neu.txt"});
        let (st, r) = call(&s, req("POST", "/api/files/move", &seya, rename)).await;
        assert_eq!(st, StatusCode::OK, "{r}");

        let (_, mine) = call(&s, req("GET", "/api/shares", &seya, Value::Null)).await;
        assert_eq!(mine[0]["path"], "Neu.txt", "Pfad über die Entry-id");
        let (_, shared) = call(&s, req("GET", "/api/shared", &gast, Value::Null)).await;
        assert_eq!(
            (
                shared[0]["path"].as_str(),
                shared[0]["owner"].as_str(),
                shared[0]["size"].as_u64()
            ),
            (Some("~seya/Bericht.txt"), Some("seya"), Some(5))
        );
        let (_, none) = call(&s, req("GET", "/api/shared", &dritt, Value::Null)).await;
        assert_eq!(none, json!([]));

        let (_, token) = s
            .accounts
            .create_token(
                &s.accounts
                    .users()
                    .unwrap()
                    .into_iter()
                    .find(|u| u.1 == "seya")
                    .unwrap()
                    .0,
                "MCP",
                "write",
                "mcp",
            )
            .unwrap();
        let by_token = Request::post("/api/shares")
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({"path": "Neu.txt", "user": "gast", "permission": "write"}).to_string(),
            ))
            .unwrap();
        assert_eq!(
            call(&s, by_token).await.0,
            StatusCode::FORBIDDEN,
            "Freigaben nur mit Web-Sitzung"
        );

        let del = format!("/api/shares/{id}");
        assert_eq!(
            call(&s, req("DELETE", &del, &dritt, Value::Null)).await.0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            call(&s, req("DELETE", &del, &gast, Value::Null)).await.0,
            StatusCode::NO_CONTENT
        );
        let (_, shared) = call(&s, req("GET", "/api/shared", &gast, Value::Null)).await;
        assert_eq!(shared, json!([]));
    }
}
