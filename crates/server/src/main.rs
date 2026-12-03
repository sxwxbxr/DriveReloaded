mod admin;
mod auth;
mod oauth;
mod passkey;
mod sharing;
mod stats;
mod sysinfo;

use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use axum::body::Bytes;
use axum::extract::Request;
use axum::extract::rejection::{BytesRejection, JsonRejection};
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::middleware;
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};
use tower_http::services::{ServeDir, ServeFile};
use tower_http::set_header::SetResponseHeaderLayer;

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
    /// Wartungsmodus: nur Admins kommen rein, alle anderen 503.
    maintenance: std::sync::atomic::AtomicBool,
    stats: stats::Stats,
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
    let origin = passkey::normalize_origin(&origin)?;

    let state = Arc::new(AppState {
        store: Store::open(&data_dir)?,
        accounts: Accounts::open(&data_dir)?,
        webauthn: passkey::webauthn(&origin)?,
        ceremonies: passkey::Ceremonies::default(),
        origin,
        maintenance: Default::default(),
        stats: Default::default(),
        started: Instant::now(),
    });
    if let Some(url) = passkey::bootstrap_admin(&state)? {
        tracing::warn!("Noch kein Konto. Admin-Einladung, 24 h gültig: {url}");
    }
    let web_dir = PathBuf::from(std::env::var("DR_WEB_DIR").unwrap_or_else(|_| "web/dist".into()));
    let app = with_web(router(state, 100 * 1024 * 1024), &web_dir);

    let listener = tokio::net::TcpListener::bind(&bind).await?;
    tracing::info!(
        "DriveReloaded hört auf {bind}, Daten in {}",
        data_dir.display()
    );
    axum::serve(listener, app).await
}

/// Liefert die gebaute Weboberfläche unter `/` aus; unbekannte Pfade bekommen `index.html`
/// (die Oberfläche löst ihre Seiten selbst auf). Unbekannte `/api/…` bleiben 404 im Fehlerformat.
fn with_web(app: Router, web_dir: &std::path::Path) -> Router {
    let app = if web_dir.join("index.html").is_file() {
        let spa = ServeDir::new(web_dir).fallback(ServeFile::new(web_dir.join("index.html")));
        app.route("/api/{*rest}", any(api_not_found))
            .fallback_service(spa)
    } else {
        tracing::warn!("keine Weboberfläche unter {}, nur API", web_dir.display());
        app
    };
    // Nie in fremden Seiten einbetten: sonst Klick-Kaperung, z. B. auf „Erlauben“ der OAuth-Zustimmung
    app.layer(SetResponseHeaderLayer::overriding(
        header::X_FRAME_OPTIONS,
        HeaderValue::from_static("DENY"),
    ))
    .layer(SetResponseHeaderLayer::if_not_present(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("frame-ancestors 'none'"),
    ))
}

async fn api_not_found() -> ApiError {
    ApiError::from(io::Error::new(
        io::ErrorKind::NotFound,
        "unbekannter API-Pfad",
    ))
}

fn router(state: Arc<AppState>, body_limit: usize) -> Router {
    Router::new()
        .route(
            "/api/files",
            get(list_files).put(put_file).delete(delete_file),
        )
        .route("/api/files/meta", get(file_meta))
        .route("/api/files/content", get(download))
        .route("/api/files/move", post(move_entry))
        .route("/api/folders", post(create_folder))
        .route("/api/trash", get(list_trash))
        .route("/api/trash/{id}/restore", post(restore))
        .route("/api/versions", get(versions))
        .route("/api/versions/{id}/restore", post(restore_version))
        .route("/api/search", get(search))
        .route("/api/sync/changes", get(sync_changes))
        .route("/api/recent", get(recent))
        .merge(auth::routes())
        .merge(admin::routes())
        .merge(oauth::protected_routes())
        .merge(sharing::routes())
        // Alles oberhalb braucht eine Anmeldung, alles darunter nicht.
        // Innen zählt `stats` (sieht schon die Anmeldung), aussen prüft `auth::require`.
        .route_layer(middleware::from_fn_with_state(state.clone(), stats::record))
        .route_layer(middleware::from_fn_with_state(state.clone(), auth::require))
        .route("/api/health", get(health))
        .merge(passkey::routes())
        .merge(oauth::routes())
        // shortcut: ganze Datei im Speicher, bis 100 MB (Cloudflare-Grenze); große Dateien kommen mit tus in Stücken
        .layer(DefaultBodyLimit::max(body_limit))
        .with_state(state)
}

async fn health(State(s): Shared) -> Json<Value> {
    let maintenance = s.maintenance.load(std::sync::atomic::Ordering::Relaxed);
    Json(json!({
        "status": if maintenance { "maintenance" } else { "ok" },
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

/// Inhalt mit Range-Unterstützung (tower-http), dazu ETag = rev und, wenn bekannt, die BLAKE3-Summe.
async fn download(
    State(s): Shared,
    Query(q): Query<PathQuery>,
    req: Request,
) -> ApiResult<Response> {
    let entry = s.store.entry(&q.path)?;
    if entry.is_dir {
        return Err(io::Error::new(
            io::ErrorKind::IsADirectory,
            "Ordner lassen sich nicht herunterladen",
        )
        .into());
    }
    let abs = fs::resolve(&s.store.files, &q.path)?;
    let mut res = ServeFile::new(abs)
        .try_call(req)
        .await?
        .map(axum::body::Body::new);
    let headers = res.headers_mut();
    if let Ok(etag) = HeaderValue::from_str(&format!("\"{}\"", entry.rev)) {
        headers.insert(header::ETAG, etag);
    }
    if let Some(hash) = entry.blake3.and_then(|h| HeaderValue::from_str(&h).ok()) {
        headers.insert("x-content-blake3", hash);
    }
    // Sicherheit: hochgeladenes HTML/SVG darf im Ursprung der App kein Skript ausführen (Cookie!)
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    if !shows_inline(entry.mime.as_deref().unwrap_or_default()) {
        let disposition = format!(
            "attachment; filename*=UTF-8''{}",
            percent_encode(&entry.name)
        );
        if let Ok(v) = HeaderValue::from_str(&disposition) {
            headers.insert(header::CONTENT_DISPOSITION, v);
        }
        headers.insert(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static("sandbox; default-src 'none'"),
        );
    }
    Ok(res)
}

/// Nur Typen, die der Browser nie als Dokument mit Skript ausführt, dürfen inline angezeigt werden.
fn shows_inline(mime: &str) -> bool {
    let image = mime.starts_with("image/") && mime != "image/svg+xml";
    image
        || mime.starts_with("audio/")
        || mime.starts_with("video/")
        || mime == "application/pdf"
        || mime == "text/plain"
}

/// RFC 5987: alles ausser unreservierten ASCII-Zeichen als %XX.
fn percent_encode(name: &str) -> String {
    name.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

#[derive(Deserialize)]
struct MoveBody {
    from: String,
    to: String,
    if_match: Option<String>,
}

async fn move_entry(
    State(s): Shared,
    body: Result<Json<MoveBody>, JsonRejection>,
) -> ApiResult<Json<fs::Entry>> {
    let Json(b) = body?;
    Ok(Json(s.store.rename(
        &b.from,
        &b.to,
        b.if_match.as_deref(),
    )?))
}

#[derive(Deserialize)]
struct FolderBody {
    path: String,
}

async fn create_folder(
    State(s): Shared,
    body: Result<Json<FolderBody>, JsonRejection>,
) -> ApiResult<(StatusCode, Json<fs::Entry>)> {
    let Json(b) = body?;
    Ok((StatusCode::CREATED, Json(s.store.create_folder(&b.path)?)))
}

#[derive(Deserialize)]
struct ListQuery {
    #[serde(default)]
    q: String,
    limit: Option<usize>,
}

impl ListQuery {
    /// Standard 50, höchstens 200 (Vertrag).
    fn limit(&self) -> usize {
        self.limit.unwrap_or(50).min(200)
    }
}

async fn search(State(s): Shared, Query(q): Query<ListQuery>) -> ApiResult<Json<Vec<fs::Entry>>> {
    if q.q.trim().is_empty() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "Suchbegriff fehlt").into());
    }
    let term = q.q.trim().to_owned();
    let limit = q.limit();
    Ok(Json(blocking(move || s.store.search(&term, limit)).await?))
}

/// Durchläuft die ganze Ablage: auf einem Blocking-Thread, damit andere Anfragen weiterlaufen.
async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> io::Result<T> + Send + 'static,
) -> io::Result<T> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(io::Error::other)?
}

async fn recent(State(s): Shared, Query(q): Query<ListQuery>) -> ApiResult<Json<Vec<fs::Entry>>> {
    let limit = q.limit();
    Ok(Json(blocking(move || s.store.recent(limit)).await?))
}

#[derive(Deserialize)]
struct ChangesQuery {
    since: i64,
    limit: Option<usize>,
}

async fn sync_changes(
    State(s): Shared,
    Query(q): Query<ChangesQuery>,
) -> ApiResult<Json<drivereloaded_protocol::ChangesPage>> {
    if q.since < 0 {
        return Err(
            io::Error::new(io::ErrorKind::InvalidInput, "since darf nicht negativ sein").into(),
        );
    }
    // Vertrag: Standard 1000, höchstens 5000
    let limit = q.limit.unwrap_or(1000).clamp(1, 5000);
    Ok(Json(
        blocking(move || s.store.changes(q.since, limit)).await?,
    ))
}

async fn restore_version(State(s): Shared, Path(id): Path<i64>) -> ApiResult<Json<fs::Entry>> {
    Ok(Json(s.store.restore_version(id)?))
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
        if store::is_cursor_expired(&e) {
            let message = e.to_string();
            return Self {
                status: StatusCode::GONE,
                code: "cursor_expired",
                message,
            };
        }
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
            maintenance: Default::default(),
            stats: Default::default(),
            started: Instant::now(),
        })
    }

    /// Anfrage durch den ganzen Router; Antwort als JSON (leer → Null).
    pub(crate) async fn call(
        s: &Arc<AppState>,
        req: axum::http::Request<axum::body::Body>,
    ) -> (StatusCode, Value) {
        use tower::ServiceExt;
        let mut req = req;
        // Wie ein Browser auf der eigenen Seite; fremde Herkunft prüft auth::tests eigens.
        req.headers_mut()
            .entry(axum::http::header::ORIGIN)
            .or_insert(axum::http::HeaderValue::from_static(
                "http://localhost:8080",
            ));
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
            .header(header::ORIGIN, "http://localhost:8080")
            .body(Body::from(vec![0u8; 32]))
            .unwrap();
        let res = router(state, 16).oneshot(req).await.unwrap();

        assert_eq!(res.status(), StatusCode::PAYLOAD_TOO_LARGE);
        let bytes = axum::body::to_bytes(res.into_body(), 1024).await.unwrap();
        let body: ErrorBody = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body.error.code, "payload_too_large");
    }

    #[tokio::test]
    async fn download_supports_range_etag_and_blake3() {
        use axum::body::Body;
        use tower::ServiceExt;

        let s = state("dl");
        let cookie = auth::test_login(&s, "seya", false);
        let store = &s.store;
        let e = store.write("t.txt", b"0123456789", None).unwrap();
        for name in ["seite.html", "Bild ä.svg", "foto.png"] {
            store
                .write(name, b"<script>alert(1)</script>", None)
                .unwrap();
        }
        let app = router(s.clone(), 1024);

        let req = Request::get("/api/files/content?path=t.txt")
            .header(header::COOKIE, &cookie)
            .header(header::RANGE, "bytes=2-4")
            .body(Body::empty())
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(
            res.headers()[header::ETAG],
            format!("\"{}\"", e.rev).as_str()
        );
        assert_eq!(
            res.headers()["x-content-blake3"],
            e.blake3.unwrap().as_str()
        );
        assert_eq!(res.headers()[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
        assert!(
            res.headers().get(header::CONTENT_DISPOSITION).is_none(),
            "Text inline"
        );
        let bytes = axum::body::to_bytes(res.into_body(), 1024).await.unwrap();
        assert_eq!(&bytes[..], b"234");

        // HTML und SVG nie inline: sonst liefe hochgeladenes Skript mit der Sitzung des Nutzers
        for (path, inline) in [
            ("seite.html", false),
            ("Bild%20%C3%A4.svg", false),
            ("foto.png", true),
        ] {
            let req = Request::get(format!("/api/files/content?path={path}"))
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap();
            let res = app.clone().oneshot(req).await.unwrap();
            assert_eq!(res.status(), StatusCode::OK, "{path}");
            assert_eq!(res.headers()[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
            let disposition = res.headers().get(header::CONTENT_DISPOSITION);
            assert_eq!(disposition.is_none(), inline, "{path}");
            if !inline {
                assert_eq!(
                    res.headers()[header::CONTENT_SECURITY_POLICY],
                    "sandbox; default-src 'none'"
                );
            }
        }
        let req = Request::get("/api/files/content?path=Bild%20%C3%A4.svg")
            .header(header::COOKIE, &cookie)
            .body(Body::empty())
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(
            res.headers()[header::CONTENT_DISPOSITION],
            "attachment; filename*=UTF-8''Bild%20%C3%A4.svg"
        );

        let req = Request::post("/api/folders")
            .header(header::COOKIE, &cookie)
            .header(header::ORIGIN, s.origin.as_str())
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from("{kaputt"))
            .unwrap();
        let res = app.oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
        let bytes = axum::body::to_bytes(res.into_body(), 1024).await.unwrap();
        assert_eq!(
            serde_json::from_slice::<ErrorBody>(&bytes)
                .unwrap()
                .error
                .code,
            "invalid_input"
        );
    }

    #[tokio::test]
    async fn web_ui_is_served_with_spa_fallback_but_api_stays_json() {
        use axum::body::Body;
        use axum::http::Request;
        use tower::ServiceExt;

        let dir = std::env::temp_dir().join(format!("dr-server-web-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let web = dir.join("dist");
        std::fs::create_dir_all(&web).unwrap();
        std::fs::write(web.join("index.html"), "<!doctype html>app").unwrap();
        let app = with_web(router(state("web-ui"), 1024), &web);

        let get = |uri: &str| Request::get(uri).body(Body::empty()).unwrap();
        let res = app.clone().oneshot(get("/verwaltung")).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(res.headers()[header::X_FRAME_OPTIONS], "DENY");
        assert_eq!(
            res.headers()[header::CONTENT_SECURITY_POLICY],
            "frame-ancestors 'none'"
        );
        let html = axum::body::to_bytes(res.into_body(), 1024).await.unwrap();
        assert!(html.ends_with(b"app"));

        let res = app.clone().oneshot(get("/api/gibtsnicht")).await.unwrap();
        assert_eq!(res.status(), StatusCode::NOT_FOUND);
        let bytes = axum::body::to_bytes(res.into_body(), 1024).await.unwrap();
        assert_eq!(
            serde_json::from_slice::<ErrorBody>(&bytes)
                .unwrap()
                .error
                .code,
            "not_found"
        );

        assert_eq!(
            app.oneshot(get("/api/health")).await.unwrap().status(),
            StatusCode::OK
        );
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
