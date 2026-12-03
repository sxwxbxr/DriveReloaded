mod admin;
mod auth;
mod passkey;

use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use axum::body::Bytes;
use axum::extract::rejection::{BytesRejection, JsonRejection};
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::StatusCode;
use axum::middleware;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};

use drivereloaded_core::accounts::{self, Accounts};
use drivereloaded_core::fs;
use drivereloaded_core::store::{self, Store};
use drivereloaded_protocol::ErrorBody;

struct AppState {
    store: Store,
    accounts: Accounts,
    webauthn: webauthn_rs::Webauthn,
    ceremonies: passkey::Ceremonies,
    /// Öffentliche Adresse ohne `/` am Ende, z. B. `https://drive.sweber.dev`; daraus RP-ID und Einladungslinks.
    origin: String,
    started: Instant,
}

type Shared = State<Arc<AppState>>;
type ApiResult<T> = Result<T, ApiError>;

#[tokio::main]
async fn main() -> io::Result<()> {
    tracing_subscriber::fmt::init();

    let data_dir = PathBuf::from(std::env::var("DR_DATA_DIR").unwrap_or_else(|_| "data".into()));
    let bind = std::env::var("DR_BIND").unwrap_or_else(|_| "127.0.0.1:8080".into());
    let origin = std::env::var("DR_ORIGIN").unwrap_or_else(|_| {
        tracing::warn!(
            "DR_ORIGIN fehlt: Passkeys gehen nur über http://localhost:8080, von anderen Geräten scheitert jede Anmeldung"
        );
        "http://localhost:8080".into()
    });

    let state = Arc::new(AppState {
        store: Store::open(&data_dir)?,
        accounts: Accounts::open(&data_dir)?,
        webauthn: passkey::webauthn(&origin)?,
        ceremonies: passkey::Ceremonies::default(),
        origin,
        started: Instant::now(),
    });
    if let Some(url) = passkey::bootstrap_admin(&state)? {
        tracing::warn!("Noch kein Konto. Admin-Einladung, 24 h gültig: {url}");
    }
    let app = router(state, 100 * 1024 * 1024);

    let listener = tokio::net::TcpListener::bind(&bind).await?;
    tracing::info!(
        "DriveReloaded hört auf {bind}, Daten in {}",
        data_dir.display()
    );
    axum::serve(listener, app).await
}

fn router(state: Arc<AppState>, body_limit: usize) -> Router {
    Router::new()
        .route(
            "/api/files",
            get(list_files).put(put_file).delete(delete_file),
        )
        .route("/api/files/meta", get(file_meta))
        .route("/api/trash", get(list_trash))
        .route("/api/trash/{id}/restore", post(restore))
        .route("/api/versions", get(versions))
        .merge(auth::routes())
        .merge(admin::routes())
        // Alles oberhalb braucht eine Anmeldung, alles darunter nicht.
        .route_layer(middleware::from_fn_with_state(state.clone(), auth::require))
        .route("/api/health", get(health))
        .merge(passkey::routes())
        // shortcut: ganze Datei im Speicher, bis 100 MB (Cloudflare-Grenze); große Dateien kommen mit tus in Stücken
        .layer(DefaultBodyLimit::max(body_limit))
        .with_state(state)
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
    /// Erwartete rev; bei Abweichung 412.
    if_match: Option<String>,
}

// shortcut: blockierendes std::fs/SQLite in den Handlern, reicht für wenige Nutzer; bei Last auf spawn_blocking umstellen

async fn list_files(
    State(s): Shared,
    Query(q): Query<PathQuery>,
) -> ApiResult<Json<Vec<fs::Entry>>> {
    Ok(Json(s.store.list(&q.path)?))
}

async fn put_file(
    State(s): Shared,
    Query(q): Query<PathQuery>,
    body: Result<Bytes, BytesRejection>,
) -> ApiResult<Json<fs::Entry>> {
    // Ablehnungen von axum (z. B. zu gross) bekämen sonst nicht unser Fehlerformat
    let body = body?;
    Ok(Json(s.store.write(
        &q.path,
        &body,
        q.if_match.as_deref(),
    )?))
}

async fn file_meta(State(s): Shared, Query(q): Query<PathQuery>) -> ApiResult<Json<fs::Entry>> {
    Ok(Json(s.store.entry(&q.path)?))
}

async fn delete_file(
    State(s): Shared,
    Query(q): Query<PathQuery>,
) -> ApiResult<Json<store::TrashEntry>> {
    Ok(Json(s.store.trash(&q.path, q.if_match.as_deref())?))
}

async fn list_trash(State(s): Shared) -> ApiResult<Json<Vec<store::TrashEntry>>> {
    Ok(Json(s.store.list_trash()?))
}

async fn restore(State(s): Shared, Path(id): Path<i64>) -> ApiResult<Json<Value>> {
    let path = s.store.restore(id)?;
    Ok(Json(json!({ "path": path })))
}

async fn versions(
    State(s): Shared,
    Query(q): Query<PathQuery>,
) -> ApiResult<Json<Vec<store::Version>>> {
    Ok(Json(s.store.versions(&q.path)?))
}

/// Einziger Weg, wie ein Fehler die API verlässt: immer `{"error":{"code","message"}}`.
#[derive(Debug)]
struct ApiError {
    status: StatusCode,
    code: &'static str,
    message: String,
}

impl From<io::Error> for ApiError {
    fn from(e: io::Error) -> Self {
        if accounts::is_gone(&e) {
            return Self {
                status: StatusCode::GONE,
                code: "gone",
                message: e.to_string(),
            };
        }
        if store::is_precondition_failed(&e) {
            let message = e.to_string();
            return Self {
                status: StatusCode::PRECONDITION_FAILED,
                code: "precondition_failed",
                message,
            };
        }
        let (status, code) = match e.kind() {
            io::ErrorKind::NotFound => (StatusCode::NOT_FOUND, "not_found"),
            io::ErrorKind::PermissionDenied => (StatusCode::FORBIDDEN, "forbidden"),
            io::ErrorKind::InvalidInput
            | io::ErrorKind::NotADirectory
            | io::ErrorKind::IsADirectory => (StatusCode::BAD_REQUEST, "invalid_input"),
            io::ErrorKind::AlreadyExists => (StatusCode::CONFLICT, "conflict"),
            _ => (StatusCode::INTERNAL_SERVER_ERROR, "internal"),
        };
        if status == StatusCode::INTERNAL_SERVER_ERROR {
            tracing::error!("interner Fehler: {e}");
            // Interna (Pfade auf dem Pi) nicht nach aussen geben.
            return Self {
                status,
                code,
                message: "Interner Fehler".into(),
            };
        }
        Self {
            status,
            code,
            message: e.to_string(),
        }
    }
}

impl From<BytesRejection> for ApiError {
    fn from(r: BytesRejection) -> Self {
        let status = r.status();
        let code = if status == StatusCode::PAYLOAD_TOO_LARGE {
            "payload_too_large"
        } else {
            "invalid_input"
        };
        Self {
            status,
            code,
            message: r.body_text(),
        }
    }
}

/// Kaputtes oder unpassendes JSON bekommt ebenfalls unser Fehlerformat statt axums Klartext.
impl From<JsonRejection> for ApiError {
    fn from(r: JsonRejection) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            code: "invalid_input",
            message: r.body_text(),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.status, Json(ErrorBody::new(self.code, self.message))).into_response()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn state(name: &str) -> Arc<AppState> {
        let dir = std::env::temp_dir().join(format!("dr-server-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Arc::new(AppState {
            store: Store::open(&dir).unwrap(),
            accounts: Accounts::open(&dir).unwrap(),
            webauthn: passkey::webauthn("http://localhost:8080").unwrap(),
            ceremonies: passkey::Ceremonies::default(),
            origin: "http://localhost:8080".into(),
            started: Instant::now(),
        })
    }

    /// Anfrage durch den ganzen Router; Antwort als JSON (leer → Null).
    pub(crate) async fn call(
        s: &Arc<AppState>,
        req: axum::http::Request<axum::body::Body>,
    ) -> (StatusCode, Value) {
        use tower::ServiceExt;
        let res = router(s.clone(), 1024 * 1024).oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = axum::body::to_bytes(res.into_body(), 1 << 20)
            .await
            .unwrap();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    #[tokio::test]
    async fn too_large_upload_answers_in_api_error_format() {
        use axum::body::Body;
        use axum::http::{Request, header};
        use tower::ServiceExt;

        let state = state("limit");
        let cookie = auth::test_login(&state, "seya", false);
        let req = Request::put("/api/files?path=gross.bin")
            .header(header::COOKIE, cookie)
            .body(Body::from(vec![0u8; 32]))
            .unwrap();
        let res = router(state, 16).oneshot(req).await.unwrap();

        assert_eq!(res.status(), StatusCode::PAYLOAD_TOO_LARGE);
        let bytes = axum::body::to_bytes(res.into_body(), 1024).await.unwrap();
        let body: ErrorBody = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body.error.code, "payload_too_large");
    }

    #[test]
    fn io_errors_map_to_stable_codes() {
        let e = ApiError::from(io::Error::new(io::ErrorKind::NotFound, "x"));
        assert_eq!((e.status, e.code), (StatusCode::NOT_FOUND, "not_found"));
        let e = ApiError::from(io::Error::other("/mnt/media/geheim"));
        assert_eq!(e.code, "internal");
        assert!(
            !e.message.contains("/mnt"),
            "interne Pfade dürfen nicht nach aussen"
        );
    }
}
