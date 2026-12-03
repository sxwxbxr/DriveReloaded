//! Prüft `HttpDriveApi` gegen einen kleinen Nachbau der Endpunkte aus `docs/api/openapi.yaml`.

use std::collections::HashMap;

use axum::extract::Query;
use axum::http::{HeaderMap, StatusCode};
use axum::routing::get;
use axum::{Json, Router};
use drivereloaded_mcp::api::{DriveApi, ErrorKind, HttpDriveApi};
use drivereloaded_protocol::ErrorBody;
use serde_json::{Value, json};

type Params = Query<HashMap<String, String>>;
type Reply = Result<Json<Value>, (StatusCode, Json<ErrorBody>)>;

fn error(status: StatusCode, code: &str) -> (StatusCode, Json<ErrorBody>) {
    (status, Json(ErrorBody::new(code, "aus dem Test")))
}

fn authorized(headers: &HeaderMap) -> bool {
    headers.get("authorization").and_then(|v| v.to_str().ok()) == Some("Bearer geheim")
}

async fn files(headers: HeaderMap, Query(q): Params) -> Reply {
    if !authorized(&headers) {
        return Err(error(StatusCode::UNAUTHORIZED, "unauthorized"));
    }
    match q["path"].as_str() {
        "Fotos" => Ok(Json(
            json!([{ "name": "a.jpg", "is_dir": false, "size": 3, "modified": 7 }]),
        )),
        "Tresor" => Err(error(StatusCode::FORBIDDEN, "vault_locked")),
        _ => Err(error(StatusCode::NOT_FOUND, "not_found")),
    }
}

async fn search(Query(q): Params) -> Json<Value> {
    let entry = json!({ "name": q["q"], "path": format!("x/{}", q["q"]), "is_dir": false, "size": 1, "modified": 0, "vault": false });
    let limit = q["limit"].parse().unwrap();
    Json(Value::Array(vec![entry; limit]))
}

async fn start() -> String {
    let app = Router::new()
        .route("/api/files", get(files))
        .route("/api/files/content", get(|| async { "Inhalt" }))
        .route("/api/files/meta", get(|| async { "kein JSON" }))
        .route("/api/search", get(search))
        .route(
            "/api/recent",
            get(|| async {
                (
                    StatusCode::SERVICE_UNAVAILABLE,
                    Json(ErrorBody::new("maintenance", "")),
                )
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    url
}

#[tokio::test]
async fn sends_token_and_parses_entries() {
    let api = HttpDriveApi::new(start().await, Some("geheim".into())).unwrap();
    let entries = api.list("Fotos").await.unwrap();
    assert_eq!(
        (
            entries[0].name.as_str(),
            entries[0].size,
            entries[0].path.as_deref()
        ),
        ("a.jpg", 3, None)
    );
    assert_eq!(api.read("egal").await.unwrap(), b"Inhalt");
    let hits = api.search("bericht", 2).await.unwrap();
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[0].path.as_deref(), Some("x/bericht"));
}

#[tokio::test]
async fn maps_error_codes() {
    let url = start().await;
    let api = HttpDriveApi::new(&url, Some("geheim".into())).unwrap();
    assert_eq!(
        api.list("fehlt").await.unwrap_err().kind,
        ErrorKind::NotFound
    );
    assert_eq!(
        api.list("Tresor").await.unwrap_err().kind,
        ErrorKind::VaultLocked
    );
    assert_eq!(
        api.recent(5).await.unwrap_err().kind,
        ErrorKind::Maintenance
    );
    assert_eq!(
        HttpDriveApi::new(&url, None)
            .unwrap()
            .list("Fotos")
            .await
            .unwrap_err()
            .kind,
        ErrorKind::Unauthorized
    );
    assert_eq!(api.meta("a").await.unwrap_err().kind, ErrorKind::Internal);
    // Endpunkt fehlt (noch): kein Fehlerkörper nach Vertrag
    assert_eq!(
        api.versions("a").await.unwrap_err().kind,
        ErrorKind::Internal
    );
}

#[tokio::test]
async fn unreachable_server() {
    let api = HttpDriveApi::new("http://127.0.0.1:1", None).unwrap();
    assert_eq!(api.list("").await.unwrap_err().kind, ErrorKind::Unreachable);
}
