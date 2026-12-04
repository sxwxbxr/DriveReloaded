mod admin;
mod archive;
mod auth;
mod client_updates;
mod drive;
mod favorites;
mod fulltext;
mod history;
mod oauth;
mod passkey;
mod sharing;
mod stats;
mod sync_events;
mod sysinfo;
mod thumbnails;
mod uploads;
mod vaults;

use std::collections::HashMap;
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use axum::extract::Request;
use axum::extract::rejection::JsonRejection;
use axum::extract::{DefaultBodyLimit, FromRequestParts, Path, Query, State};
use axum::http::request::Parts;
use axum::http::{HeaderValue, StatusCode, header};
use axum::middleware;
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get, patch, post};
use axum::{Extension, Json, Router};
use futures_util::TryStreamExt;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio_util::io::{StreamReader, SyncIoBridge};
use tower_http::services::{ServeDir, ServeFile};
use tower_http::set_header::SetResponseHeaderLayer;

use drive::Drive;
use drivereloaded_core::accounts::{self, Accounts, Auth, Via};
use drivereloaded_core::activity;
use drivereloaded_core::fs;
use drivereloaded_core::store::{self, Store};
use drivereloaded_protocol::ErrorBody;

struct AppState {
    data_dir: PathBuf,
    /// Geöffnete Ablagen je Nutzer-id; jede genau einmal, sonst räumten sich zwei Instanzen die Uploads weg.
    stores: Mutex<HashMap<String, Arc<Store>>>,
    accounts: Accounts,
    webauthn: webauthn_rs::Webauthn,
    ceremonies: passkey::Ceremonies,
    /// Öffentliche Adresse ohne `/` am Ende, z. B. `https://drive.sweber.dev`; daraus RP-ID und Einladungslinks.
    origin: String,
    /// Wartungsmodus: nur Admins kommen rein, alle anderen 503.
    maintenance: std::sync::atomic::AtomicBool,
    stats: stats::Stats,
    sizes: admin::SizeCache,
    started: Instant,
    /// Grösste Datei für PUT /files in Bytes (`DR_MAX_UPLOAD`); steht in GET /me, damit Clients vorab warnen.
    max_upload: u64,
    favorites: drivereloaded_core::favorites::Favorites,
    /// Laufende Prüfsummen der Uploads in Stücken
    uploads: uploads::Hashers,
    activity: activity::Log,
    /// Weckt den Volltext-Indexer nach einer Änderung über die API
    index_wake: tokio::sync::Notify,
    /// Offene Push-Verbindungen (/sync/events), für die Obergrenze
    push_conns: std::sync::atomic::AtomicUsize,
    /// Weckt die Push-Verbindungen nach einer Änderung über die API
    push_wake: tokio::sync::watch::Sender<()>,
    /// S11: Chiffrat und Hüllen der Tresore
    vaults: drivereloaded_core::vault::Vaults,
}

/// 50 GB: deckt Videos ab, der Upload geht gestreamt auf die Platte, nie in den Speicher.
// shortcut: gilt so nur im Tailnet; öffentlich über Cloudflare sind höchstens 100 MB je Anfrage möglich, dafür kommt tus (Upload in Stücken)
const DEFAULT_MAX_UPLOAD: u64 = 50 * 1024 * 1024 * 1024;
/// So viel bleibt auf der Platte immer frei: Samba und das System teilen sie mit uns.
const DISK_RESERVE: u64 = 1024 * 1024 * 1024;
/// Für JSON-Körper; Dateien laufen gestreamt an dieser Grenze vorbei.
const JSON_LIMIT: usize = 1024 * 1024;

impl AppState {
    /// `origin` schon normalisiert (`passkey::normalize_origin`).
    fn new(data_dir: PathBuf, origin: String) -> io::Result<Self> {
        // Ablage aus der Zeit vor den Nutzerkonten: nie still übergehen, sonst wirken die Dateien verloren
        if data_dir.join("files").exists() {
            return Err(io::Error::other(format!(
                "alte Ablage unter {} gefunden: in users/<id>/ des Besitzers verschieben, dann neu starten",
                data_dir.join("files").display()
            )));
        }
        Ok(Self {
            accounts: Accounts::open(&data_dir)?,
            favorites: drivereloaded_core::favorites::Favorites::open(&data_dir)?,
            index_wake: tokio::sync::Notify::new(),
            push_conns: Default::default(),
            push_wake: tokio::sync::watch::Sender::new(()),
            activity: activity::Log::open(&data_dir)?,
            vaults: drivereloaded_core::vault::Vaults::open(&data_dir)?,
            data_dir,
            stores: Mutex::default(),
            webauthn: passkey::webauthn(&origin)?,
            ceremonies: passkey::Ceremonies::default(),
            origin,
            maintenance: Default::default(),
            stats: Default::default(),
            sizes: Default::default(),
            started: Instant::now(),
            max_upload: DEFAULT_MAX_UPLOAD,
            uploads: Default::default(),
        })
    }

    /// Ablage eines Nutzers unter `data_dir/users/<id>/`, beim ersten Zugriff geöffnet.
    fn store_for(&self, user_id: &str) -> io::Result<Arc<Store>> {
        self.store_at("users", user_id)
    }

    /// Ablage unter `data_dir/<area>/<id>/` (`users` oder `libraries`), jede genau einmal geöffnet.
    fn store_at(&self, area: &'static str, id: &str) -> io::Result<Arc<Store>> {
        // ids sind base64url; alles andere würde aus `<area>/` hinausführen
        let safe = !id.is_empty()
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        if !safe {
            return Err(io::Error::other("ungültige Ablage-id"));
        }
        let key = format!("{area}/{id}");
        let mut stores = self
            .stores
            .lock()
            .map_err(|_| io::Error::other("Ablagen-Sperre vergiftet"))?;
        if let Some(store) = stores.get(&key) {
            return Ok(store.clone());
        }
        let store = Arc::new(Store::open(&self.data_dir.join(&key))?);
        stores.insert(key, store.clone());
        Ok(store)
    }
}

/// Die Ablage des angemeldeten Nutzers; Datei-Routen sehen nur sie.
struct UserStore(Arc<Store>);

impl FromRequestParts<Arc<AppState>> for UserStore {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, s: &Arc<AppState>) -> ApiResult<Self> {
        let auth = parts
            .extensions
            .get::<Auth>()
            .ok_or_else(auth::unauthorized)?;
        Ok(Self(s.store_for(&auth.user.id)?))
    }
}

type Shared = State<Arc<AppState>>;
type ApiResult<T> = Result<T, ApiError>;

#[tokio::main]
async fn main() -> io::Result<()> {
    // Ohne RUST_LOG gilt info: sonst fehlt die Admin-Einladung im Journal (env-filter allein startet bei error).
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let data_dir = PathBuf::from(std::env::var("DR_DATA_DIR").unwrap_or_else(|_| "data".into()));
    let bind = std::env::var("DR_BIND").unwrap_or_else(|_| "127.0.0.1:8080".into());
    let origin = std::env::var("DR_ORIGIN").unwrap_or_else(|_| {
        tracing::warn!(
            "DR_ORIGIN fehlt: Passkeys gehen nur über http://localhost:8080, von anderen Geräten scheitert jede Anmeldung"
        );
        "http://localhost:8080".into()
    });
    let origin = passkey::normalize_origin(&origin)?;

    // Wer auf dem Pi angemeldet ist, holt sich so jederzeit einen Admin-Link (erster Passkey, verlorenes Gerät).
    if std::env::args().nth(1).as_deref() == Some("admin-einladung") {
        let url = passkey::admin_invite(&Accounts::open(&data_dir)?, &origin)?;
        println!("Admin-Einladung, 24 h gültig, nur einmal verwendbar:\n{url}");
        return Ok(());
    }
    // Passkey für ein bestehendes Konto, etwa nach dem Wechsel von DR_ORIGIN (Passkeys hängen an der Adresse).
    if std::env::args().nth(1).as_deref() == Some("passkey-einladung") {
        let name = std::env::args().nth(2).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "Aufruf: passkey-einladung <nutzername>",
            )
        })?;
        let url = passkey::passkey_invite(&Accounts::open(&data_dir)?, &origin, &name)?;
        println!("Passkey-Einladung für {name}, 24 h gültig, nur einmal verwendbar:\n{url}");
        return Ok(());
    }

    let mut state = AppState::new(data_dir.clone(), origin)?;
    if let Ok(v) = std::env::var("DR_MAX_UPLOAD") {
        state.max_upload = v.parse().map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "DR_MAX_UPLOAD: Bytes als ganze Zahl",
            )
        })?;
    }
    let state = Arc::new(state);
    if let Some(url) = passkey::bootstrap_admin(&state)? {
        tracing::warn!("Noch kein Konto. Admin-Einladung, 24 h gültig: {url}");
    }
    tokio::spawn(fulltext::run(state.clone()));
    let web_dir = PathBuf::from(std::env::var("DR_WEB_DIR").unwrap_or_else(|_| "web/dist".into()));
    let app = with_web(router(state), &web_dir);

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

fn router(state: Arc<AppState>) -> Router {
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
        .route("/api/versions/{id}", patch(update_version))
        .route("/api/versions/{id}/restore", post(restore_version))
        .route("/api/search", get(search))
        .route("/api/sync/changes", get(sync_changes))
        .route("/api/recent", get(recent))
        .route("/api/photos", get(photos))
        .merge(auth::routes())
        .merge(passkey::me_routes())
        .merge(admin::routes())
        .merge(oauth::protected_routes())
        .merge(sharing::routes())
        .merge(client_updates::routes())
        .merge(favorites::routes())
        .merge(archive::routes())
        .merge(fulltext::routes())
        .merge(sync_events::routes())
        .merge(uploads::routes())
        .merge(vaults::routes())
        .merge(history::routes())
        .merge(thumbnails::routes())
        // Alles oberhalb braucht eine Anmeldung, alles darunter nicht.
        // Innen zählt `stats` (sieht schon die Anmeldung), aussen prüft `auth::require`.
        .route_layer(middleware::from_fn_with_state(state.clone(), stats::record))
        .route_layer(middleware::from_fn_with_state(state.clone(), auth::require))
        .route("/api/health", get(health))
        .route("/api/uploads", axum::routing::options(uploads::options))
        .merge(passkey::routes())
        .merge(oauth::routes())
        // Gilt nur für JSON; PUT /files liest den Körper selbst als Strom und prüft `max_upload`.
        .layer(DefaultBodyLimit::max(JSON_LIMIT))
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

async fn list_files(drive: Drive, Query(q): Query<PathQuery>) -> ApiResult<Json<Vec<fs::Entry>>> {
    let t = drive.at(&q.path)?;
    let list = t.store.list(&t.rel)?;
    Ok(Json(list.into_iter().map(|e| t.entry(e)).collect()))
}

/// Streamt den Körper über eine Zwischendatei auf die Platte, der Speicher bleibt klein, egal wie gross die Datei ist.
async fn put_file(
    State(s): State<Arc<AppState>>,
    Extension(auth): Extension<Auth>,
    drive: Drive,
    Query(q): Query<PathQuery>,
    req: Request,
) -> ApiResult<Json<fs::Entry>> {
    let max = s.max_upload;
    let announced = req
        .headers()
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok()?.parse::<u64>().ok());
    if announced.is_some_and(|n| n > max) {
        return Err(too_large(max).into());
    }
    let t = drive.at(&q.path)?.writable()?;
    // Abbruch durch den Client (Tab zu, Netz weg, Abbrechen-Knopf): kein Serverfehler
    let stream = req
        .into_body()
        .into_data_stream()
        .map_err(|e| io::Error::new(io::ErrorKind::ConnectionAborted, e));
    let body = SyncIoBridge::new(StreamReader::new(stream));
    let st = s.clone();
    let e = tokio::task::spawn_blocking(move || {
        // Platz vor dem ersten Byte prüfen: eine volle Platte gibt 507 statt eines halben Uploads
        let room = room(&st, &auth, &t);
        if let (Some(n), Some(room)) = (announced, room)
            && n > room
        {
            return Err(no_room(room));
        }
        let reader = match room {
            Some(room) if room < max => Capped {
                inner: body,
                left: room,
                max: room,
                over: no_room,
            },
            _ => Capped {
                inner: body,
                left: max,
                max,
                over: too_large,
            },
        };
        let e = t.store.write_from(&t.rel, reader, q.if_match.as_deref())?;
        Ok::<_, io::Error>(t.entry(e))
    })
    .await
    .map_err(io::Error::other)??;
    drive.record("upload", &e.path, None);
    Ok(Json(e))
}

/// Ins Aktivitätsprotokoll; ein Fehler dort lässt die Änderung selbst nie scheitern.
fn record(s: &AppState, auth: &Auth, action: &str, path: &str, to: Option<&str>) {
    let (via, client_id) = match &auth.via {
        Via::Session { id } => ("session", id.as_str()),
        Via::Token { id, kind, .. } => (kind.as_str(), id.as_str()),
    };
    let entry = activity::New {
        user_id: &auth.user.id,
        via,
        client_id,
        action,
        path,
        to,
    };
    if let Err(e) = s.activity.record(&entry) {
        tracing::warn!("Aktivität nicht protokolliert: {e}");
    }
    s.index_wake.notify_one();
    s.push_wake.send_replace(());
}

/// Freier Platz für ein Schreiben nach `t`: Platte abzüglich Reserve, in der eigenen Ablage auch das Kontingent.
/// Blockiert (df, Ordner zählen), also nur in `spawn_blocking`.
fn room(s: &AppState, auth: &Auth, t: &drive::Target) -> Option<u64> {
    let disk = sysinfo::disk_avail(&t.store.files).map(|a| a.saturating_sub(DISK_RESERVE));
    disk.into_iter().chain(quota_left(s, auth, t)).min()
}

/// Rest des Kontingents, `None` ohne Kontingent.
fn quota_left(s: &AppState, auth: &Auth, t: &drive::Target) -> Option<u64> {
    // shortcut: Kontingent nur in der eigenen Ablage und ohne Versionen/Papierkorb; Geteiltes zählt beim Besitzer nicht
    match auth.user.quota_bytes {
        // Tresore zählen mit; ein Lesefehler dort lässt das Kontingent nicht einfach fallen
        Some(q) if t.is_own() => Some(u64::try_from(q).unwrap_or(0).saturating_sub(
            admin::dir_size(&t.store.files)
                + s.vaults.quota_bytes(&auth.user.id).unwrap_or(u64::MAX),
        )),
        _ => None,
    }
}

fn no_room(room: u64) -> io::Error {
    io::Error::new(
        io::ErrorKind::StorageFull,
        format!("nicht genug Platz: noch {room} Bytes frei (Platte oder Kontingent)"),
    )
}

fn too_large(max: u64) -> io::Error {
    io::Error::new(
        io::ErrorKind::FileTooLarge,
        format!("Datei grösser als {max} Bytes (DR_MAX_UPLOAD)"),
    )
}

/// Bricht ab, sobald mehr als `left` Bytes kommen; auch ohne oder mit falschem Content-Length.
struct Capped<R> {
    inner: R,
    left: u64,
    max: u64,
    /// Fehler beim Überschreiten: zu gross (413) oder kein Platz (507)
    over: fn(u64) -> io::Error,
}

impl<R: io::Read> io::Read for Capped<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        // ein Byte über die Grenze lesen, sonst wäre eine Datei von genau `left` Bytes nicht von einer grösseren zu unterscheiden
        let want = buf
            .len()
            .min(usize::try_from(self.left.saturating_add(1)).unwrap_or(usize::MAX));
        let n = self.inner.read(&mut buf[..want])?;
        if n as u64 > self.left {
            return Err((self.over)(self.max));
        }
        self.left -= n as u64;
        Ok(n)
    }
}

/// Inhalt mit Range-Unterstützung (tower-http), dazu ETag = rev und, wenn bekannt, die BLAKE3-Summe.
async fn download(drive: Drive, Query(q): Query<PathQuery>, req: Request) -> ApiResult<Response> {
    let t = drive.at(&q.path)?;
    let store = &t.store;
    let entry = store.entry(&t.rel)?;
    if entry.is_dir {
        return Err(io::Error::new(
            io::ErrorKind::IsADirectory,
            "Ordner lassen sich nicht herunterladen",
        )
        .into());
    }
    let abs = fs::resolve(&store.files, &t.rel)?;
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
    drive: Drive,
    body: Result<Json<MoveBody>, JsonRejection>,
) -> ApiResult<Json<fs::Entry>> {
    let Json(b) = body?;
    let from = drive.at(&b.from)?.writable()?;
    let to = drive.at(&b.to)?.writable()?;
    if from.is_mount_root() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "nur der Besitzer kann das verschieben",
        )
        .into());
    }
    // shortcut: nur innerhalb einer Ablage; zwischen Ablagen bräuchte es Kopieren plus Papierkorb
    if !Arc::ptr_eq(&from.store, &to.store) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Verschieben zwischen eigener Ablage, Bibliotheken und Geteiltem geht noch nicht",
        )
        .into());
    }
    let e = from
        .store
        .rename(&from.rel, &to.rel, b.if_match.as_deref())?;
    let e = to.entry(e);
    // shortcut: nur die Favoriten dessen, der verschiebt; andere (Geteiltes, Samba) finden den alten Pfad nicht mehr
    drive.favorite_moved(&b.from, &e.path)?;
    drive.record("move", &b.from, Some(&e.path));
    Ok(Json(e))
}

#[derive(Deserialize)]
struct FolderBody {
    path: String,
}

async fn create_folder(
    drive: Drive,
    body: Result<Json<FolderBody>, JsonRejection>,
) -> ApiResult<(StatusCode, Json<fs::Entry>)> {
    let Json(b) = body?;
    let t = drive.at(&b.path)?.writable()?;
    let e = t.entry(t.store.create_folder(&t.rel)?);
    drive.record("create_folder", &e.path, None);
    Ok((StatusCode::CREATED, Json(e)))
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

async fn search(
    UserStore(store): UserStore,
    Query(q): Query<ListQuery>,
) -> ApiResult<Json<Vec<fs::Entry>>> {
    if q.q.trim().is_empty() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "Suchbegriff fehlt").into());
    }
    let term = q.q.trim().to_owned();
    let limit = q.limit();
    Ok(Json(blocking(move || store.search(&term, limit)).await?))
}

/// Durchläuft die ganze Ablage: auf einem Blocking-Thread, damit andere Anfragen weiterlaufen.
async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> io::Result<T> + Send + 'static,
) -> io::Result<T> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(io::Error::other)?
}

#[derive(Deserialize)]
struct PhotoQuery {
    offset: Option<usize>,
    limit: Option<usize>,
}

#[derive(serde::Serialize)]
struct Photo {
    entry: fs::Entry,
    taken_on: String,
}

async fn photos(
    UserStore(store): UserStore,
    Query(q): Query<PhotoQuery>,
) -> ApiResult<Json<Vec<Photo>>> {
    // Vertrag: Standard 200, höchstens 1000
    let (offset, limit) = (q.offset.unwrap_or(0), q.limit.unwrap_or(200).clamp(1, 1000));
    let list = blocking(move || store.photos(offset, limit)).await?;
    Ok(Json(
        list.into_iter()
            .map(|(entry, taken_on)| Photo { entry, taken_on })
            .collect(),
    ))
}

async fn recent(
    UserStore(store): UserStore,
    Query(q): Query<ListQuery>,
) -> ApiResult<Json<Vec<fs::Entry>>> {
    let limit = q.limit();
    Ok(Json(blocking(move || store.recent(limit)).await?))
}

#[derive(Deserialize)]
struct ChangesQuery {
    since: i64,
    limit: Option<usize>,
}

async fn sync_changes(
    UserStore(store): UserStore,
    Query(q): Query<ChangesQuery>,
) -> ApiResult<Json<drivereloaded_protocol::ChangesPage>> {
    if q.since < 0 {
        return Err(
            io::Error::new(io::ErrorKind::InvalidInput, "since darf nicht negativ sein").into(),
        );
    }
    // Vertrag: Standard 1000, höchstens 5000
    let limit = q.limit.unwrap_or(1000).clamp(1, 5000);
    Ok(Json(blocking(move || store.changes(q.since, limit)).await?))
}

async fn restore_version(
    drive: Drive,
    UserStore(store): UserStore,
    Path(id): Path<i64>,
) -> ApiResult<Json<fs::Entry>> {
    let e = store.restore_version(id)?;
    drive.record("restore_version", &e.path, None);
    Ok(Json(e))
}

#[derive(Deserialize)]
struct VersionPatch {
    label: Option<String>,
    keep: Option<bool>,
}

async fn update_version(
    UserStore(store): UserStore,
    Path(id): Path<i64>,
    Json(b): Json<VersionPatch>,
) -> ApiResult<Json<store::Version>> {
    Ok(Json(store.update_version(
        id,
        b.label.as_deref(),
        b.keep,
    )?))
}

async fn file_meta(drive: Drive, Query(q): Query<PathQuery>) -> ApiResult<Json<fs::Entry>> {
    let t = drive.at(&q.path)?;
    let e = t.store.entry(&t.rel)?;
    Ok(Json(t.entry(e)))
}

async fn delete_file(drive: Drive, Query(q): Query<PathQuery>) -> ApiResult<Response> {
    let t = drive.at(&q.path)?.writable()?;
    // Den geteilten Eintrag selbst löscht nur der Besitzer; Gelöschtes darin landet in seinem Papierkorb
    if t.is_mount_root() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "nur der Besitzer kann das löschen",
        )
        .into());
    }
    let e = t.store.trash(&t.rel, q.if_match.as_deref())?;
    drive.record("delete", &q.path, None);
    // Die Papierkorb-id gilt nur in der fremden Ablage; /trash/{id}/restore arbeitet in der eigenen
    if !t.is_own() {
        return Ok(StatusCode::NO_CONTENT.into_response());
    }
    Ok(Json(e).into_response())
}

async fn list_trash(UserStore(store): UserStore) -> ApiResult<Json<Vec<store::TrashEntry>>> {
    Ok(Json(store.list_trash()?))
}

async fn restore(
    drive: Drive,
    UserStore(store): UserStore,
    Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    let path = store.restore(id)?;
    drive.record("restore", &path, None);
    Ok(Json(json!({ "path": path })))
}

async fn versions(
    UserStore(store): UserStore,
    Query(q): Query<PathQuery>,
) -> ApiResult<Json<Vec<store::Version>>> {
    Ok(Json(store.versions(&q.path)?))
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
            io::ErrorKind::ConnectionAborted => (StatusCode::BAD_REQUEST, "invalid_input"),
            io::ErrorKind::FileTooLarge => (StatusCode::PAYLOAD_TOO_LARGE, "payload_too_large"),
            io::ErrorKind::StorageFull => {
                (StatusCode::INSUFFICIENT_STORAGE, "insufficient_storage")
            }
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
        Arc::new(AppState::new(dir, "http://localhost:8080".into()).unwrap())
    }

    /// Meldet `name` an; gibt Cookie und die Ablage dieses Nutzers zurück.
    pub(crate) fn login(s: &AppState, name: &str) -> (String, Arc<Store>) {
        let cookie = auth::test_login(s, name, false);
        let secret = cookie.split_once('=').unwrap().1;
        let user = s.accounts.authenticate(secret).unwrap().unwrap().user;
        (cookie, s.store_for(&user.id).unwrap())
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
        let res = router(s.clone()).oneshot(req).await.unwrap();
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

        let dir = std::env::temp_dir().join(format!("dr-server-limit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut s = AppState::new(dir, "http://localhost:8080".into()).unwrap();
        s.max_upload = 16;
        let state = Arc::new(s);
        let (cookie, store) = login(&state, "seya");
        let put = |body: Body, len: Option<usize>| {
            let mut req = Request::put("/api/files?path=gross.bin")
                .header(header::COOKIE, cookie.clone())
                .header(header::ORIGIN, "http://localhost:8080");
            if let Some(n) = len {
                req = req.header(header::CONTENT_LENGTH, n);
            }
            router(state.clone()).oneshot(req.body(body).unwrap())
        };

        // genau an der Grenze geht
        let res = put(Body::from(vec![1u8; 16]), Some(16)).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        // angekündigt zu gross: sofort 413
        let res = put(Body::from(vec![0u8; 32]), Some(32)).await.unwrap();
        assert_eq!(res.status(), StatusCode::PAYLOAD_TOO_LARGE);
        let bytes = axum::body::to_bytes(res.into_body(), 1024).await.unwrap();
        let body: ErrorBody = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body.error.code, "payload_too_large");
        // ohne Content-Length (Strom) erst beim Lesen erkannt; die bestehende Datei bleibt
        let chunks =
            futures_util::stream::iter([Ok::<_, io::Error>(vec![0u8; 10]), Ok(vec![0u8; 10])]);
        let res = put(Body::from_stream(chunks), None).await.unwrap();
        assert_eq!(res.status(), StatusCode::PAYLOAD_TOO_LARGE);
        assert_eq!(store.entry("gross.bin").unwrap().size, 16);
    }

    #[tokio::test]
    async fn display_name_is_set_trimmed_and_cleared() {
        use axum::body::Body;
        use axum::http::Request;

        let s = state("anzeigename");
        let (cookie, _) = login(&s, "seya");
        let patch = |name: &str| {
            Request::patch("/api/me")
                .header("cookie", &cookie)
                .header("content-type", "application/json")
                .body(Body::from(json!({ "display_name": name }).to_string()))
                .unwrap()
        };
        let (st, me) = call(&s, patch("  Seya Weber ")).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(me["display_name"], "Seya Weber");
        assert_eq!(me["name"], "seya");
        let get = Request::get("/api/me")
            .header("cookie", &cookie)
            .body(Body::empty())
            .unwrap();
        assert_eq!(call(&s, get).await.1["display_name"], "Seya Weber");
        assert_eq!(
            call(&s, patch(&"x".repeat(61))).await.0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(call(&s, patch("")).await.1["display_name"], Value::Null);
    }

    #[tokio::test]
    async fn version_gets_a_name_and_is_kept_only_in_own_store() {
        use axum::body::Body;
        use axum::http::Request;

        let s = state("version-name");
        let (cookie, store) = login(&s, "seya");
        let (other, _) = login(&s, "gast");
        let alt = store.write("a.txt", b"1", None).unwrap();
        store.write("a.txt", b"2", Some(&alt.rev)).unwrap();
        let id = store.versions("a.txt").unwrap()[0].id;
        let patch = |cookie: &str| {
            Request::patch(format!("/api/versions/{id}"))
                .header("cookie", cookie)
                .header("content-type", "application/json")
                .body(Body::from(r#"{"label":"Abgabe","keep":true}"#))
                .unwrap()
        };
        let (st, v) = call(&s, patch(&cookie)).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!((&v["label"], &v["keep"]), (&json!("Abgabe"), &json!(true)));
        // fremde Version: gibt es für den anderen nicht
        let (st, _) = call(&s, patch(&other)).await;
        assert_eq!(st, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn upload_beyond_quota_is_507_before_and_while_streaming() {
        use axum::body::Body;
        use axum::http::{Request, header};
        use tower::ServiceExt;

        let s = state("quota");
        let user = s.accounts.create_user("klein", false, Some(20)).unwrap();
        let secret = s.accounts.create_session(&user.id, "web", None).unwrap();
        let cookie = format!("{}={secret}", auth::COOKIE);
        let put = |path: &str, body: Body, len: Option<usize>| {
            let mut req = Request::put(format!("/api/files?path={path}"))
                .header(header::COOKIE, cookie.clone())
                .header(header::ORIGIN, "http://localhost:8080");
            if let Some(n) = len {
                req = req.header(header::CONTENT_LENGTH, n);
            }
            router(s.clone()).oneshot(req.body(body).unwrap())
        };

        let res = put("a.bin", Body::from(vec![0u8; 16]), Some(16))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let res = put("b.bin", Body::from(vec![0u8; 16]), Some(16))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::INSUFFICIENT_STORAGE);
        let bytes = axum::body::to_bytes(res.into_body(), 1024).await.unwrap();
        let body: ErrorBody = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body.error.code, "insufficient_storage");
        // ohne Content-Length: beim Lesen erkannt, nichts bleibt liegen
        let chunks =
            futures_util::stream::iter([Ok::<_, io::Error>(vec![0u8; 8]), Ok(vec![0u8; 8])]);
        let res = put("c.bin", Body::from_stream(chunks), None).await.unwrap();
        assert_eq!(res.status(), StatusCode::INSUFFICIENT_STORAGE);
        let store = s.store_for(&user.id).unwrap();
        assert!(store.entry("c.bin").is_err());
    }

    #[tokio::test]
    async fn aborted_upload_is_400_and_leaves_nothing() {
        use axum::body::Body;
        use axum::http::{Request, header};
        use tower::ServiceExt;

        let s = state("abbruch");
        let (cookie, store) = login(&s, "seya");
        // Client reisst mitten im Körper ab
        let chunks = futures_util::stream::iter([
            Ok(vec![0u8; 8]),
            Err(io::Error::new(io::ErrorKind::BrokenPipe, "weg")),
        ]);
        let req = Request::put("/api/files?path=halb.bin")
            .header(header::COOKIE, cookie)
            .header(header::ORIGIN, "http://localhost:8080")
            .body(Body::from_stream(chunks))
            .unwrap();
        let res = router(s.clone()).oneshot(req).await.unwrap();

        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
        assert!(store.entry("halb.bin").is_err());
        assert_eq!(
            std::fs::read_dir(store.files.parent().unwrap().join("meta").join("tmp"))
                .unwrap()
                .count(),
            0
        );
    }

    #[tokio::test]
    async fn download_supports_range_etag_and_blake3() {
        use axum::body::Body;
        use tower::ServiceExt;

        let s = state("dl");
        let (cookie, store) = login(&s, "seya");
        let e = store.write("t.txt", b"0123456789", None).unwrap();
        for name in ["seite.html", "Bild ä.svg", "foto.png"] {
            store
                .write(name, b"<script>alert(1)</script>", None)
                .unwrap();
        }
        let app = router(s.clone());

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
        let app = with_web(router(state("web-ui")), &web);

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

    #[tokio::test]
    async fn photos_lists_own_pictures_with_day_and_caps_limit() {
        let s = state("fotos");
        let (cookie, store) = login(&s, "seya");
        store.write("a.png", b"x", None).unwrap();
        store.write("b.pdf", b"x", None).unwrap();
        store.reindex_text().unwrap();
        let req = Request::get("/api/photos?limit=5000")
            .header(header::COOKIE, &cookie)
            .body(axum::body::Body::empty())
            .unwrap();
        let (st, list) = call(&s, req).await;
        assert_eq!(st, StatusCode::OK);
        let list = list.as_array().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0]["entry"]["path"], "a.png");
        assert_eq!(list[0]["taken_on"].as_str().unwrap().len(), 10);
    }

    #[tokio::test]
    async fn every_user_sees_only_their_own_files() {
        use axum::body::Body;

        let s = state("je-nutzer");
        let (seya, seya_store) = login(&s, "seya");
        let (gast, _) = login(&s, "gast");
        seya_store.write("geheim.txt", b"nur seya", None).unwrap();

        let get = |cookie: &str, uri: &str| {
            Request::get(uri)
                .header(header::COOKIE, cookie)
                .body(Body::empty())
                .unwrap()
        };
        let (status, list) = call(&s, get(&gast, "/api/files")).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(list, json!([]));
        let (status, _) = call(&s, get(&gast, "/api/files/meta?path=geheim.txt")).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let (status, _) = call(&s, get(&seya, "/api/files/meta?path=geheim.txt")).await;
        assert_eq!(status, StatusCode::OK);
        assert!(s.store_for("../seya").is_err());
    }

    #[test]
    fn refuses_to_start_over_a_pre_account_store() {
        let dir = std::env::temp_dir().join(format!("dr-server-alt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("files")).unwrap();
        assert!(AppState::new(dir, "http://localhost:8080".into()).is_err());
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
