mod fs;

use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};

struct AppState {
    data_dir: PathBuf,
    started: Instant,
}

#[tokio::main]
async fn main() -> io::Result<()> {
    tracing_subscriber::fmt::init();

    let data_dir = PathBuf::from(std::env::var("DR_DATA_DIR").unwrap_or_else(|_| "data".into()));
    let bind = std::env::var("DR_BIND").unwrap_or_else(|_| "127.0.0.1:8080".into());
    std::fs::create_dir_all(&data_dir)?;

    let state = Arc::new(AppState { data_dir, started: Instant::now() });
    let app = Router::new()
        .route("/api/health", get(health))
        .route("/api/files", get(files))
        .with_state(state.clone());

    let listener = tokio::net::TcpListener::bind(&bind).await?;
    tracing::info!("DriveReloaded hört auf {bind}, Daten in {}", state.data_dir.display());
    axum::serve(listener, app).await
}

async fn health(State(s): State<Arc<AppState>>) -> Json<Value> {
    Json(json!({
        "status": "ok",
        "version": env!("CARGO_PKG_VERSION"),
        "uptime_secs": s.started.elapsed().as_secs(),
    }))
}

#[derive(Deserialize)]
struct FilesQuery {
    #[serde(default)]
    path: String,
}

async fn files(
    State(s): State<Arc<AppState>>,
    Query(q): Query<FilesQuery>,
) -> Result<Json<Vec<fs::Entry>>, (StatusCode, String)> {
    let dir = fs::resolve(&s.data_dir, &q.path).map_err(to_http)?;
    // shortcut: blockierendes std::fs im Async-Handler, reicht für einen Nutzer; bei Last auf spawn_blocking umstellen
    fs::list(&dir).map(Json).map_err(to_http)
}

fn to_http(e: io::Error) -> (StatusCode, String) {
    let code = match e.kind() {
        io::ErrorKind::NotFound => StatusCode::NOT_FOUND,
        io::ErrorKind::PermissionDenied => StatusCode::FORBIDDEN,
        io::ErrorKind::NotADirectory => StatusCode::BAD_REQUEST,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    };
    (code, e.to_string())
}
