mod fs;
mod store;

use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};

use store::Store;

struct AppState {
    store: Store,
    started: Instant,
}

type Shared = State<Arc<AppState>>;
type ApiResult<T> = Result<T, (StatusCode, String)>;

#[tokio::main]
async fn main() -> io::Result<()> {
    tracing_subscriber::fmt::init();

    let data_dir = PathBuf::from(std::env::var("DR_DATA_DIR").unwrap_or_else(|_| "data".into()));
    let bind = std::env::var("DR_BIND").unwrap_or_else(|_| "127.0.0.1:8080".into());

    let state = Arc::new(AppState { store: Store::open(&data_dir)?, started: Instant::now() });
    let app = Router::new()
        .route("/api/health", get(health))
        .route("/api/files", get(list_files).put(put_file).delete(delete_file))
        .route("/api/trash", get(list_trash))
        .route("/api/trash/{id}/restore", post(restore))
        .route("/api/versions", get(versions))
        // shortcut: ganze Datei im Speicher, bis 100 MB (Cloudflare-Grenze); große Dateien kommen mit tus in Stücken
        .layer(DefaultBodyLimit::max(100 * 1024 * 1024))
        .with_state(state);

    let listener = tokio::net::TcpListener::bind(&bind).await?;
    tracing::info!("DriveReloaded hört auf {bind}, Daten in {}", data_dir.display());
    axum::serve(listener, app).await
}

async fn health(State(s): Shared) -> Json<Value> {
    Json(json!({
        "status": "ok",
        "version": env!("CARGO_PKG_VERSION"),
        "uptime_secs": s.started.elapsed().as_secs(),
    }))
}

#[derive(Deserialize)]
struct PathQuery {
    #[serde(default)]
    path: String,
}

// shortcut: blockierendes std::fs/SQLite in den Handlern, reicht für wenige Nutzer; bei Last auf spawn_blocking umstellen

async fn list_files(State(s): Shared, Query(q): Query<PathQuery>) -> ApiResult<Json<Vec<fs::Entry>>> {
    let dir = fs::resolve(&s.store.files, &q.path).map_err(to_http)?;
    fs::list(&dir).map(Json).map_err(to_http)
}

async fn put_file(State(s): Shared, Query(q): Query<PathQuery>, body: Bytes) -> ApiResult<StatusCode> {
    s.store.write(&q.path, &body).map_err(to_http)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn delete_file(State(s): Shared, Query(q): Query<PathQuery>) -> ApiResult<Json<store::TrashEntry>> {
    s.store.trash(&q.path).map(Json).map_err(to_http)
}

async fn list_trash(State(s): Shared) -> ApiResult<Json<Vec<store::TrashEntry>>> {
    s.store.list_trash().map(Json).map_err(to_http)
}

async fn restore(State(s): Shared, Path(id): Path<i64>) -> ApiResult<Json<Value>> {
    s.store.restore(id).map(|path| Json(json!({ "path": path }))).map_err(to_http)
}

async fn versions(State(s): Shared, Query(q): Query<PathQuery>) -> ApiResult<Json<Vec<store::Version>>> {
    s.store.versions(&q.path).map(Json).map_err(to_http)
}

fn to_http(e: io::Error) -> (StatusCode, String) {
    let code = match e.kind() {
        io::ErrorKind::NotFound => StatusCode::NOT_FOUND,
        io::ErrorKind::PermissionDenied => StatusCode::FORBIDDEN,
        io::ErrorKind::InvalidInput | io::ErrorKind::NotADirectory | io::ErrorKind::IsADirectory => StatusCode::BAD_REQUEST,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    };
    (code, e.to_string())
}
