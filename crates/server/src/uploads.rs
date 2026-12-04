//! Upload in Stücken nach tus 1.0.0 (creation, termination, expiration), für Dateien über der
//! Grenze einer Anfrage (Cloudflare: 100 MB) und zum Fortsetzen nach einem Abbruch.
//! Die Daten liegen bis zum Abschluss unter `data_dir/uploads/` (gleiche Platte wie die Ablagen,
//! also am Ende ein rename statt einer Kopie).

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::extract::{Path as UrlPath, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Extension, Json, Router};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use futures_util::TryStreamExt;
use serde::{Deserialize, Serialize};
use tokio_util::io::{StreamReader, SyncIoBridge};

use drivereloaded_core::accounts::{self, Auth};

use crate::auth::error;
use crate::drive::Drive;
use crate::{
    ApiResult, AppState, Capped, DISK_RESERVE, Shared, no_room, quota_left, room, sysinfo,
    too_large,
};

const TUS_VERSION: &str = "1.0.0";
/// Ein Upload verfällt so lange nach dem letzten Stück.
const KEEP: Duration = Duration::from_secs(24 * 3600);

pub fn routes() -> Router<Arc<AppState>> {
    Router::new().route("/api/uploads", post(create)).route(
        "/api/uploads/{id}",
        axum::routing::head(offset).patch(append).delete(cancel),
    )
}

/// Ohne Anmeldung, wie tus es vorsieht: nur die Fähigkeiten.
pub async fn options(State(s): Shared) -> Response {
    let mut h = HeaderMap::new();
    h.insert("tus-version", HeaderValue::from_static(TUS_VERSION));
    h.insert(
        "tus-extension",
        HeaderValue::from_static("creation,termination,expiration"),
    );
    h.insert("tus-max-size", s.max_upload.into());
    tus(StatusCode::NO_CONTENT, h)
}

/// Stand eines Uploads, neben den Daten als `<id>.json`.
#[derive(Serialize, Deserialize)]
struct Record {
    user: String,
    /// Pfad wie der Client ihn sendet; beim Abschluss neu aufgelöst, Rechte können sich ändern.
    path: String,
    if_match: Option<String>,
    /// S11: (Tresor, Blob) statt `path`; dann gilt PUT /vaults/{id}/blobs/{blob}
    #[serde(default)]
    vault: Option<(String, String)>,
    length: u64,
    /// Unix-Sekunden
    expires: u64,
}

/// BLAKE3 läuft beim Anhängen mit; nach einem Neustart fehlt er und wird am Ende aus der Datei gerechnet.
#[derive(Default)]
pub struct Hashers(Mutex<HashMap<String, Running>>);

/// (gerechnete Bytes, Hasher); `None` nach Neustart oder Fehler
type Running = Arc<tokio::sync::Mutex<Option<(u64, blake3::Hasher)>>>;

impl Hashers {
    fn get(&self, id: &str) -> Running {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry(id.to_owned())
            .or_default()
            .clone()
    }

    fn forget(&self, id: &str) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).remove(id);
    }
}

fn dir(s: &AppState) -> PathBuf {
    s.data_dir.join("uploads")
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn http_date(unix: u64) -> HeaderValue {
    let t = UNIX_EPOCH + Duration::from_secs(unix);
    HeaderValue::from_str(&httpdate::fmt_http_date(t)).expect("HTTP-Datum ist ASCII")
}

/// Jede tus-Antwort trägt `Tus-Resumable`.
fn tus(status: StatusCode, mut h: HeaderMap) -> Response {
    h.insert("tus-resumable", HeaderValue::from_static(TUS_VERSION));
    (status, h).into_response()
}

fn check_version(h: &HeaderMap) -> ApiResult<()> {
    if h.get("tus-resumable").and_then(|v| v.to_str().ok()) == Some(TUS_VERSION) {
        Ok(())
    } else {
        Err(error(
            StatusCode::PRECONDITION_FAILED,
            "precondition_failed",
            "Tus-Resumable: 1.0.0 fehlt",
        ))
    }
}

fn number(h: &HeaderMap, name: &str) -> ApiResult<u64> {
    h.get(name)
        .and_then(|v| v.to_str().ok()?.parse().ok())
        .ok_or_else(|| {
            error(
                StatusCode::BAD_REQUEST,
                "invalid_input",
                &format!("{name} fehlt oder ist keine Zahl"),
            )
        })
}

/// tus-Metadaten: `schlüssel base64,schlüssel base64,…`; Schlüssel ohne Wert sind leer.
fn metadata(h: &HeaderMap) -> ApiResult<HashMap<String, String>> {
    let bad = || {
        error(
            StatusCode::BAD_REQUEST,
            "invalid_input",
            "Upload-Metadata ungültig",
        )
    };
    let raw = h
        .get("upload-metadata")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let mut out = HashMap::new();
    for pair in raw.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let (key, value) = pair.split_once(' ').unwrap_or((pair, ""));
        let value = STANDARD.decode(value.trim()).map_err(|_| bad())?;
        out.insert(key.to_owned(), String::from_utf8(value).map_err(|_| bad())?);
    }
    Ok(out)
}

/// Upload-ids sind base64url wie Konto-ids; alles andere führte aus `uploads/` hinaus.
fn load(s: &AppState, id: &str, user: &str) -> ApiResult<Record> {
    let gone = || {
        error(
            StatusCode::NOT_FOUND,
            "not_found",
            "Upload unbekannt oder verfallen",
        )
    };
    if id.is_empty()
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(gone());
    }
    let rec: Record = std::fs::read(dir(s).join(format!("{id}.json")))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .ok_or_else(gone)?;
    if rec.user != user {
        return Err(gone());
    }
    if rec.expires < now() {
        remove(s, id);
        return Err(gone());
    }
    Ok(rec)
}

fn save(s: &AppState, id: &str, rec: &Record) -> io::Result<()> {
    let tmp = dir(s).join(format!("{id}.json.tmp"));
    std::fs::write(&tmp, serde_json::to_vec(rec)?)?;
    std::fs::rename(tmp, dir(s).join(format!("{id}.json")))
}

fn remove(s: &AppState, id: &str) {
    let _ = std::fs::remove_file(dir(s).join(format!("{id}.json")));
    let _ = std::fs::remove_file(dir(s).join(id));
    s.uploads.forget(id);
}

/// Verfallene Uploads wegräumen; läuft bei jedem Anlegen, reicht für die Menge hier.
fn sweep(s: &AppState) {
    let Ok(entries) = std::fs::read_dir(dir(s)) else {
        return;
    };
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Some(id) = name.strip_suffix(".json") else {
            continue;
        };
        let expired = std::fs::read(e.path())
            .ok()
            .and_then(|b| serde_json::from_slice::<Record>(&b).ok())
            .is_none_or(|r| r.expires < now());
        if expired {
            remove(s, id);
        }
    }
}

async fn create(
    State(s): Shared,
    Extension(auth): Extension<Auth>,
    drive: Drive,
    headers: HeaderMap,
) -> ApiResult<Response> {
    check_version(&headers)?;
    let length = number(&headers, "upload-length")?;
    let meta = metadata(&headers)?;
    if let (Some(vault), Some(blob)) = (meta.get("vault"), meta.get("blob")) {
        return create_vault_blob(s, auth, length, vault.clone(), blob.clone()).await;
    }
    let path = meta
        .get("path")
        .ok_or_else(|| {
            error(
                StatusCode::BAD_REQUEST,
                "invalid_input",
                "Upload-Metadata ohne path",
            )
        })?
        .clone();
    let if_match = meta.get("if_match").filter(|v| !v.is_empty()).cloned();
    if length > s.max_upload {
        return Err(too_large(s.max_upload).into());
    }
    let t = drive.at(&path)?.writable()?;
    let s2 = s.clone();
    let (id, expires) = tokio::task::spawn_blocking(move || {
        t.store.check_write_at(&t.rel, if_match.as_deref())?;
        if let Some(room) = room(&s2, &auth, &t)
            && length > room
        {
            return Err(no_room(room));
        }
        let rec = Record {
            user: auth.user.id.clone(),
            path,
            if_match,
            vault: None,
            length,
            expires: now() + KEEP.as_secs(),
        };
        start(&s2, &rec)
    })
    .await
    .map_err(io::Error::other)??;
    Ok(created(&id, expires))
}

/// Leere Datei und Stand anlegen; gibt (id, Verfall) zurück.
fn start(s: &AppState, rec: &Record) -> io::Result<(String, u64)> {
    sweep(s);
    std::fs::create_dir_all(dir(s))?;
    let id = accounts::random_id()?;
    std::fs::File::create(dir(s).join(&id))?;
    save(s, &id, rec)?;
    Ok((id, rec.expires))
}

/// S11: Tresor-Blob über tus. Prüft wie PUT …/blobs/{blob}: Zugang, ID frei, Grösse, Platz.
async fn create_vault_blob(
    s: Arc<AppState>,
    auth: Auth,
    length: u64,
    vault: String,
    blob: String,
) -> ApiResult<Response> {
    crate::vaults::allowed(&auth)?;
    if length > s.max_upload {
        return Err(too_large(s.max_upload).into());
    }
    let (id, expires) = tokio::task::spawn_blocking(move || {
        let user = &auth.user.id;
        if s.vaults.blob_path(user, &vault, &blob)?.exists() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "Blob gibt es schon",
            ));
        }
        if let Some(room) = crate::vaults::room(&s, &auth)?
            && length > room
        {
            return Err(no_room(room));
        }
        let rec = Record {
            user: user.clone(),
            path: String::new(),
            if_match: None,
            vault: Some((vault, blob)),
            length,
            expires: now() + KEEP.as_secs(),
        };
        start(&s, &rec)
    })
    .await
    .map_err(io::Error::other)??;
    Ok(created(&id, expires))
}

fn created(id: &str, expires: u64) -> Response {
    let mut h = HeaderMap::new();
    if let Ok(v) = HeaderValue::from_str(&format!("/api/uploads/{id}")) {
        h.insert(header::LOCATION, v);
    }
    h.insert("upload-expires", http_date(expires));
    tus(StatusCode::CREATED, h)
}

async fn offset(
    State(s): Shared,
    Extension(auth): Extension<Auth>,
    UrlPath(id): UrlPath<String>,
) -> Response {
    // HEAD hat keinen Körper: Fehler nur als Status
    let Ok(rec) = load(&s, &id, &auth.user.id) else {
        return tus(StatusCode::NOT_FOUND, HeaderMap::new());
    };
    let Ok(done) = std::fs::metadata(dir(&s).join(&id)).map(|m| m.len()) else {
        return tus(StatusCode::NOT_FOUND, HeaderMap::new());
    };
    let mut h = HeaderMap::new();
    h.insert("upload-offset", done.into());
    h.insert("upload-length", rec.length.into());
    h.insert("upload-expires", http_date(rec.expires));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    tus(StatusCode::OK, h)
}

async fn append(
    State(s): Shared,
    Extension(auth): Extension<Auth>,
    drive: Drive,
    UrlPath(id): UrlPath<String>,
    req: Request,
) -> ApiResult<Response> {
    let headers = req.headers();
    check_version(headers)?;
    if headers.get(header::CONTENT_TYPE).map(|v| v.as_bytes())
        != Some(b"application/offset+octet-stream")
    {
        return Err(error(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "invalid_input",
            "Content-Type: application/offset+octet-stream",
        ));
    }
    let at = number(headers, "upload-offset")?;
    let mut rec = load(&s, &id, &auth.user.id)?;
    // Ein Stück nach dem anderen je Upload; ein zweiter PATCH wartet und bekommt dann 409
    let state = s.uploads.get(&id);
    let mut hasher = state.lock().await;
    let data = dir(&s).join(&id);
    let done = std::fs::metadata(&data)?.len();
    if at != done {
        return Err(error(
            StatusCode::CONFLICT,
            "conflict",
            &format!("Upload-Offset ist {done}, nicht {at}"),
        ));
    }
    // Platz und Kontingent je Stück; parallele Uploads fängt die Nachprüfung in append_to ab
    let (a, st) = (auth.clone(), s.clone());
    let (room, files) = match &rec.vault {
        Some(_) => tokio::task::spawn_blocking(move || {
            Ok::<_, io::Error>((crate::vaults::room(&st, &a)?, st.data_dir.clone()))
        })
        .await
        .map_err(io::Error::other)??,
        None => {
            let t = drive.at(&rec.path)?.writable()?;
            tokio::task::spawn_blocking(move || (room(&st, &a, &t), t.store.files.clone()))
                .await
                .map_err(io::Error::other)?
        }
    };
    let stream = req
        .into_body()
        .into_data_stream()
        .map_err(|e| io::Error::new(io::ErrorKind::ConnectionAborted, e));
    let mut body = Capped {
        inner: SyncIoBridge::new(StreamReader::new(stream)),
        left: rec.length.saturating_sub(done),
        max: rec.length,
        over: past_length,
    };
    if let Some(room) = room
        && room < body.left
    {
        body.left = room;
        body.max = room;
        body.over = no_room;
    }
    // Hasher nur weiterführen, wenn er genau bis hier gerechnet hat (sonst nach Neustart neu)
    let mut running = hasher.take().filter(|(n, _)| *n == done);
    if running.is_none() && done == 0 {
        running = Some((0, blake3::Hasher::new()));
    }
    let data2 = data.clone();
    let (written, running, result) = tokio::task::spawn_blocking(move || {
        let mut running = running;
        let (written, result) = append_to(&data2, body, running.as_mut().map(|(_, h)| h), &files);
        if let Some((n, _)) = running.as_mut() {
            *n += written;
        }
        (written, running, result)
    })
    .await
    .map_err(io::Error::other)?;
    *hasher = running;
    let offset = done + written;
    rec.expires = now() + KEEP.as_secs();
    save(&s, &id, &rec)?;
    result?;

    if offset < rec.length {
        let mut h = HeaderMap::new();
        h.insert("upload-offset", offset.into());
        h.insert("upload-expires", http_date(rec.expires));
        return Ok(tus(StatusCode::NO_CONTENT, h));
    }
    if let Some((vault, blob)) = rec.vault.clone() {
        return finish_vault_blob(s, auth, id, hasher, data, offset, vault, blob).await;
    }
    // Letztes Stück: wie PUT /files einsetzen; Rechte und if_match gelten zum Zeitpunkt des Abschlusses
    let hash = match hasher.take() {
        Some((n, h)) if n == offset => h.finalize().to_hex().to_string(),
        _ => {
            let data = data.clone();
            tokio::task::spawn_blocking(move || {
                let mut h = blake3::Hasher::new();
                h.update_reader(std::fs::File::open(data)?)?;
                Ok::<_, io::Error>(h.finalize().to_hex().to_string())
            })
            .await
            .map_err(io::Error::other)??
        }
    };
    let t = drive.at(&rec.path)?.writable()?;
    let a = auth.clone();
    let st = s.clone();
    let entry = tokio::task::spawn_blocking(move || {
        // Kontingent erneut: andere Uploads können inzwischen fertig geworden sein
        if let Some(left) = quota_left(&st, &a, &t)
            && offset > left
        {
            return Err(no_room(left));
        }
        let e = t
            .store
            .adopt(&t.rel, &data, &hash, rec.if_match.as_deref())?;
        Ok::<_, io::Error>(t.entry(e))
    })
    .await
    .map_err(io::Error::other)??;
    drop(hasher);
    remove(&s, &id);
    crate::record(&s, &auth, "upload", &entry.path, None);
    let mut res = Json(entry).into_response();
    let h = res.headers_mut();
    h.insert("tus-resumable", HeaderValue::from_static(TUS_VERSION));
    h.insert("upload-offset", offset.into());
    Ok(res)
}

/// Letztes Stück eines Tresor-Blobs: Kontingent erneut prüfen, ohne Überschreiben einsetzen.
/// Chiffrat bekommt keine Prüfsumme, die verrät ohnehin nichts.
#[allow(clippy::too_many_arguments)]
async fn finish_vault_blob(
    s: Arc<AppState>,
    auth: Auth,
    id: String,
    hasher: tokio::sync::MutexGuard<'_, Option<(u64, blake3::Hasher)>>,
    data: PathBuf,
    offset: u64,
    vault: String,
    blob: String,
) -> ApiResult<Response> {
    let st = s.clone();
    let b = tokio::task::spawn_blocking(move || {
        // die Daten liegen schon auf der Platte, es zählt nur noch das Kontingent
        if let Some(left) = crate::vaults::quota_left(&st, &auth)?
            && offset > left
        {
            return Err(no_room(left));
        }
        st.vaults.adopt_blob(&auth.user.id, &vault, &blob, &data)
    })
    .await
    .map_err(io::Error::other)??;
    drop(hasher);
    remove(&s, &id);
    let mut res = Json(b).into_response();
    let h = res.headers_mut();
    h.insert("tus-resumable", HeaderValue::from_static(TUS_VERSION));
    h.insert("upload-offset", offset.into());
    Ok(res)
}

fn past_length(length: u64) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        format!("mehr Daten als Upload-Length {length}"),
    )
}

/// Hängt an und meldet, wie viel davon sicher auf der Platte ist, auch wenn der Körper abbricht:
/// tus setzt danach genau dort fort. Alle 64 MB wird der freie Platz nachgeprüft, damit parallele
/// Uploads die Reserve (accounts.db, Metadaten) nicht aufbrauchen.
fn append_to(
    data: &Path,
    mut body: impl Read,
    mut hasher: Option<&mut blake3::Hasher>,
    disk: &Path,
) -> (u64, io::Result<()>) {
    const RECHECK: u64 = 64 << 20;
    let mut written = 0u64;
    let mut next_check = RECHECK;
    let result = (|| {
        let mut out = std::fs::OpenOptions::new().append(true).open(data)?;
        let mut buf = vec![0u8; 256 * 1024];
        let copied = loop {
            let n = match body.read(&mut buf) {
                Ok(0) => break Ok(()),
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => break Err(e),
            };
            out.write_all(&buf[..n])?;
            if let Some(h) = hasher.as_deref_mut() {
                h.update(&buf[..n]);
            }
            written += n as u64;
            if written >= next_check {
                next_check += RECHECK;
                if sysinfo::disk_avail(disk).is_some_and(|a| a < DISK_RESERVE) {
                    break Err(no_room(0));
                }
            }
        };
        out.sync_data()?;
        copied
    })();
    (written, result)
}

async fn cancel(
    State(s): Shared,
    Extension(auth): Extension<Auth>,
    UrlPath(id): UrlPath<String>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    check_version(&headers)?;
    load(&s, &id, &auth.user.id)?;
    let state = s.uploads.get(&id);
    let _busy = state.lock().await;
    remove(&s, &id);
    Ok(tus(StatusCode::NO_CONTENT, HeaderMap::new()))
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::{Request, StatusCode, header};
    use tower::ServiceExt;

    use crate::tests::{login, state};

    fn b64(s: &str) -> String {
        use base64::Engine;
        base64::engine::general_purpose::STANDARD.encode(s)
    }

    #[tokio::test]
    async fn upload_in_pieces_resumes_and_installs_like_put() {
        let s = state("tus");
        let (cookie, store) = login(&s, "seya");
        let (other, _) = login(&s, "gast");
        let send = |req: axum::http::request::Builder, cookie: &str, body: Vec<u8>| {
            let req = req
                .header(header::COOKIE, cookie)
                .header(header::ORIGIN, "http://localhost:8080")
                .header("tus-resumable", "1.0.0")
                .body(Body::from(body))
                .unwrap();
            crate::router(s.clone()).oneshot(req)
        };
        let patch = |url: &str, at: u64, body: &[u8]| {
            send(
                Request::patch(url)
                    .header(header::CONTENT_TYPE, "application/offset+octet-stream")
                    .header("upload-offset", at),
                &cookie,
                body.to_vec(),
            )
        };

        // Fähigkeiten ohne Anmeldung
        let req = Request::options("/api/uploads")
            .body(Body::empty())
            .unwrap();
        let res = crate::router(s.clone()).oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::NO_CONTENT);
        assert_eq!(res.headers()["tus-version"], "1.0.0");

        let create = |path: &str| {
            send(
                Request::post("/api/uploads")
                    .header("upload-length", 10)
                    .header(
                        "upload-metadata",
                        format!("path {},filename {}", b64(path), b64("x")),
                    ),
                &cookie,
                Vec::new(),
            )
        };
        let res = create("video.bin").await.unwrap();
        assert_eq!(res.status(), StatusCode::CREATED);
        let url = res.headers()[header::LOCATION].to_str().unwrap().to_owned();

        let res = patch(&url, 0, b"0123").await.unwrap();
        assert_eq!(res.status(), StatusCode::NO_CONTENT);
        assert_eq!(res.headers()["upload-offset"], "4");
        // falscher Stand: 409, nichts angehängt
        assert_eq!(
            patch(&url, 0, b"xx").await.unwrap().status(),
            StatusCode::CONFLICT
        );
        // fremd: 404
        let res = send(Request::head(&url), &other, Vec::new()).await.unwrap();
        assert_eq!(res.status(), StatusCode::NOT_FOUND);
        let res = send(Request::head(&url), &cookie, Vec::new())
            .await
            .unwrap();
        assert_eq!(res.headers()["upload-offset"], "4");
        assert_eq!(res.headers()["upload-length"], "10");

        // wie nach einem Neustart: laufende Prüfsumme weg, am Ende aus der Datei gerechnet
        s.uploads.0.lock().unwrap().clear();
        let res = patch(&url, 4, b"456789").await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(res.into_body(), 1 << 16)
            .await
            .unwrap();
        let entry: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(entry["path"], "video.bin");
        assert_eq!(
            entry["blake3"],
            blake3::hash(b"0123456789").to_hex().as_str()
        );
        assert_eq!(
            std::fs::read(store.files.join("video.bin")).unwrap(),
            b"0123456789"
        );
        // abgeschlossen: weg
        let res = send(Request::head(&url), &cookie, Vec::new())
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::NOT_FOUND);

        // Neuanlage über bestehende Datei ohne if_match: schon beim Anlegen 409
        assert_eq!(
            create("video.bin").await.unwrap().status(),
            StatusCode::CONFLICT
        );
        // zu viel Daten
        let res = create("b.bin").await.unwrap();
        let url = res.headers()[header::LOCATION].to_str().unwrap().to_owned();
        assert_eq!(
            patch(&url, 0, &[0u8; 11]).await.unwrap().status(),
            StatusCode::BAD_REQUEST
        );
        // verwerfen
        let res = send(Request::delete(&url), &cookie, Vec::new())
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::NO_CONTENT);
        assert_eq!(
            std::fs::read_dir(s.data_dir.join("uploads"))
                .unwrap()
                .count(),
            0
        );
    }

    #[tokio::test]
    async fn quota_counts_per_piece_and_again_at_the_end() {
        let s = state("tus-kontingent");
        let user = s.accounts.create_user("klein", false, Some(10)).unwrap();
        let secret = s.accounts.create_session(&user.id, "web", None).unwrap();
        let cookie = format!("{}={secret}", crate::auth::COOKIE);
        let send = |req: axum::http::request::Builder, body: Vec<u8>| {
            let req = req
                .header(header::COOKIE, &cookie)
                .header(header::ORIGIN, "http://localhost:8080")
                .header("tus-resumable", "1.0.0")
                .body(Body::from(body))
                .unwrap();
            crate::router(s.clone()).oneshot(req)
        };
        let create = |path: &str| {
            send(
                Request::post("/api/uploads")
                    .header("upload-length", 6)
                    .header("upload-metadata", format!("path {}", b64(path))),
                Vec::new(),
            )
        };
        let patch = |url: &str, at: u64, body: &[u8]| {
            send(
                Request::patch(url)
                    .header(header::CONTENT_TYPE, "application/offset+octet-stream")
                    .header("upload-offset", at),
                body.to_vec(),
            )
        };
        let url = |res: axum::response::Response| {
            res.headers()[header::LOCATION].to_str().unwrap().to_owned()
        };
        // beide passen beim Anlegen (je 6 von 10), zusammen nicht
        let a = url(create("a.bin").await.unwrap());
        let b = url(create("b.bin").await.unwrap());
        let c = url(create("c.bin").await.unwrap());
        assert_eq!(
            patch(&b, 0, b"12345").await.unwrap().status(),
            StatusCode::NO_CONTENT
        );
        assert_eq!(
            patch(&a, 0, b"abcdef").await.unwrap().status(),
            StatusCode::OK
        );
        // b: letztes Byte passt noch (4 frei), der fertige Upload aber nicht mehr: 507, bleibt liegen
        let res = patch(&b, 5, b"6").await.unwrap();
        assert_eq!(res.status(), StatusCode::INSUFFICIENT_STORAGE);
        let res = send(Request::head(&b), Vec::new()).await.unwrap();
        assert_eq!(res.headers()["upload-offset"], "6");
        // c: Stück grösser als der Rest des Kontingents: abgelehnt, nichts darüber hinaus landet
        let res = patch(&c, 0, b"uvwxyz").await.unwrap();
        assert_eq!(res.status(), StatusCode::INSUFFICIENT_STORAGE);
        let res = send(Request::head(&c), Vec::new()).await.unwrap();
        let at: u64 = res.headers()["upload-offset"]
            .to_str()
            .unwrap()
            .parse()
            .unwrap();
        assert!(at <= 4, "{at}");
    }

    #[tokio::test]
    async fn vault_blob_comes_in_pieces_and_never_overwrites() {
        let s = state("tus-tresor");
        let (cookie, _) = login(&s, "seya");
        let user = s.accounts.users().unwrap().remove(0).0;
        let w = drivereloaded_core::vault::NewWrapping {
            kind: "recovery",
            label: None,
            data: "eA==",
        };
        let vault = s.vaults.create(&user, "T", &[w]).unwrap().id;
        let send = |req: axum::http::request::Builder, body: Vec<u8>| {
            let req = req
                .header(header::COOKIE, &cookie)
                .header(header::ORIGIN, "http://localhost:8080")
                .header("tus-resumable", "1.0.0")
                .body(Body::from(body))
                .unwrap();
            crate::router(s.clone()).oneshot(req)
        };
        let blob = "abcdefghijklmnop";
        let create = || {
            send(
                Request::post("/api/uploads")
                    .header("upload-length", 6)
                    .header(
                        "upload-metadata",
                        format!("vault {},blob {}", b64(&vault), b64(blob)),
                    ),
                Vec::new(),
            )
        };
        let res = create().await.unwrap();
        assert_eq!(res.status(), StatusCode::CREATED);
        let url = res.headers()[header::LOCATION].to_str().unwrap().to_owned();
        for (at, piece) in [(0u64, b"abc"), (3, b"def")] {
            let res = send(
                Request::patch(&url)
                    .header(header::CONTENT_TYPE, "application/offset+octet-stream")
                    .header("upload-offset", at),
                piece.to_vec(),
            )
            .await
            .unwrap();
            assert!(res.status().is_success(), "{}", res.status());
        }
        assert_eq!(s.vaults.blobs(&user, &vault).unwrap()[0].size, 6);
        // gleiche ID noch einmal: schon beim Anlegen 409
        assert_eq!(create().await.unwrap().status(), StatusCode::CONFLICT);
    }
}
