//! [`Remote`] über die REST-API aus `docs/api/openapi.yaml`.
//!
//! Blockierend: Der Sync-Kern läuft in einem eigenen Thread des Clients.

mod push;
mod vault;

pub use push::Push;
pub use vault::{VaultInfo, VaultRemote};

use std::io::{Read, Write};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use std::time::Duration;

use drivereloaded_protocol::{Change, ChangeKind, ChangesPage, ErrorBody};
use drivereloaded_sync_core::{
    ContentHash, Remote, RemoteChange, RemoteChanges, RemoteError, RemoteFile, Revision, SyncPath,
};
use reqwest::Method;
use reqwest::blocking::{Client, RequestBuilder, Response};
use serde::Deserialize;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// 100 MB über eine langsame Leitung; grössere Dateien gehen in Stücken.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30 * 60);
/// Stückgrösse für /uploads (Vertrag: 50 MB empfohlen, Cloudflare erlaubt 100 MB).
/// Kleinere Dateien gehen in einer Anfrage per PUT.
const CHUNK_SIZE: u64 = 50 * 1024 * 1024;
/// So oft wird ein abgebrochenes Stück ab dem Stand des Servers fortgesetzt.
const PIECE_ATTEMPTS: u32 = 3;
const RETRY_PAUSE: Duration = Duration::from_secs(1);
const TUS: (&str, &str) = ("tus-resumable", "1.0.0");
const PAGE_SIZE: &str = "1000";
const HASH_HEADER: &str = "x-content-blake3";

pub struct HttpRemote {
    client: Client,
    base_url: String,
    token: String,
    chunk_size: u64,
}

impl HttpRemote {
    /// `base_url` ohne `/api`, z. B. `https://drive.sweber.dev`. `token` ist ein Geräte-Token.
    pub fn new(base_url: &str, token: impl Into<String>) -> Result<Self, RemoteError> {
        let client = Client::builder()
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(REQUEST_TIMEOUT)
            .build()
            .map_err(unavailable)?;
        Ok(Self {
            client,
            base_url: base_url.trim_end_matches('/').to_owned(),
            token: token.into(),
            chunk_size: CHUNK_SIZE,
        })
    }

    /// Nur für Tests: kleinere Stücke, damit sie keine 50 MB brauchen.
    #[doc(hidden)]
    pub fn with_chunk_size(mut self, chunk_size: u64) -> Self {
        self.chunk_size = chunk_size.max(1);
        self
    }

    /// Wie `send`; fehlt der Elternordner (404), wird er angelegt und die
    /// Anfrage wiederholt. So kostet nicht jede Datei Ordner-Anfragen.
    fn send_creating_parents(
        &self,
        path: &SyncPath,
        builder: RequestBuilder,
    ) -> Result<Response, RemoteError> {
        let retry = builder.try_clone();
        match (self.send(builder), retry) {
            (Err(RemoteError::NotFound), Some(retry)) if path.as_str().contains('/') => {
                self.create_parents(path)?;
                self.send(retry)
            }
            (result, _) => result,
        }
    }

    /// Grosse Dateien über /uploads (tus 1.0.0), Stück für Stück.
    fn upload_in_pieces(
        &self,
        path: &SyncPath,
        content: &mut dyn Read,
        size: u64,
        expected: Option<&Revision>,
    ) -> Result<RemoteFile, RemoteError> {
        let mut metadata = format!("path {}", STANDARD.encode(path.as_str()));
        if let Some(rev) = expected {
            metadata.push_str(&format!(",if_match {}", STANDARD.encode(&rev.0)));
        }
        let finished = self.tus(&metadata, content, size, |builder| {
            self.send_creating_parents(path, builder)
        })?;
        let written: Written = finished.json().map_err(unavailable)?;
        Ok(RemoteFile {
            path: path.clone(),
            rev: Revision(written.rev),
            size,
            // Fehlt er noch, nimmt der Kern den aus dem Scan.
            hash: written.blake3.as_deref().and_then(ContentHash::from_hex),
        })
    }

    /// Legt einen tus-Upload mit `metadata` an (über `create`), sendet `content`
    /// und gibt die Antwort auf das letzte Stück zurück. Scheitert es, wird der
    /// Upload verworfen.
    fn tus(
        &self,
        metadata: &str,
        content: &mut dyn Read,
        size: u64,
        create: impl FnOnce(RequestBuilder) -> Result<Response, RemoteError>,
    ) -> Result<Response, RemoteError> {
        let builder = self
            .request(Method::POST, "/uploads")
            .header(TUS.0, TUS.1)
            .header("upload-length", size)
            .header("upload-metadata", metadata);
        let created = create(builder)?;
        let endpoint = header(&created, "location")
            .and_then(|location| self.upload_endpoint(&location))
            .ok_or_else(|| RemoteError::Rejected("Upload-Adresse ungültig".into()))?;
        let finished = self.send_pieces(&endpoint, content, size);
        if finished.is_err() {
            // Angefangene Daten belegen sonst bis zum Verfall Platz auf dem Server.
            let _ = self.send(self.request(Method::DELETE, &endpoint).header(TUS.0, TUS.1));
        }
        finished
    }

    /// `/uploads/<id>` aus dem Location-Header; nur zum eigenen Server, denn
    /// das Geräte-Token geht mit jedem Stück mit.
    fn upload_endpoint(&self, location: &str) -> Option<String> {
        let relative = location.strip_prefix(&self.base_url).unwrap_or(location);
        let id = relative.strip_prefix("/api/uploads/")?;
        let plain = !id.is_empty()
            && id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        plain.then(|| format!("/uploads/{id}"))
    }

    fn send_pieces(
        &self,
        endpoint: &str,
        content: &mut dyn Read,
        size: u64,
    ) -> Result<Response, RemoteError> {
        let mut offset = 0;
        loop {
            let mut piece = Vec::new();
            content
                .take(self.chunk_size)
                .read_to_end(&mut piece)
                .map_err(|e| RemoteError::Rejected(format!("Datei nicht lesbar: {e}")))?;
            let end = offset + piece.len() as u64;
            if piece.is_empty() || end > size {
                return Err(RemoteError::Rejected(
                    "Datei hat sich beim Hochladen geändert".into(),
                ));
            }
            if let Some(finished) = self.send_piece(endpoint, offset, &piece)? {
                return Ok(finished);
            }
            if end == size {
                return Err(RemoteError::Rejected(
                    "Server hat den Upload nicht abgeschlossen".into(),
                ));
            }
            offset = end;
        }
    }

    /// Hängt `piece` ab `offset` an. Bricht die Verbindung ab, zählt nur, was
    /// der Server per HEAD meldet; der Rest des Stücks geht erneut. Gibt den
    /// Antwort zurück, wenn das Stück die Datei abschloss.
    fn send_piece(
        &self,
        endpoint: &str,
        offset: u64,
        piece: &[u8],
    ) -> Result<Option<Response>, RemoteError> {
        let mut sent = 0;
        let mut attempt = 1;
        loop {
            let builder = self
                .request(Method::PATCH, endpoint)
                .header(TUS.0, TUS.1)
                .header("upload-offset", offset + sent as u64)
                .header(
                    reqwest::header::CONTENT_TYPE,
                    "application/offset+octet-stream",
                )
                .body(piece[sent..].to_vec());
            match self.send(builder) {
                Ok(response) if response.status() == reqwest::StatusCode::OK => {
                    return Ok(Some(response));
                }
                Ok(_) => return Ok(None),
                Err(RemoteError::Unavailable(error)) if attempt < PIECE_ATTEMPTS => {
                    tracing::debug!(%error, attempt, "Stück abgebrochen, setze fort");
                    std::thread::sleep(RETRY_PAUSE);
                    let head =
                        self.send(self.request(Method::HEAD, endpoint).header(TUS.0, TUS.1))?;
                    let on_server = header(&head, "upload-offset")
                        .and_then(|raw| raw.parse::<u64>().ok())
                        .filter(|at| (offset..=offset + piece.len() as u64).contains(at))
                        .ok_or_else(|| RemoteError::Rejected("Upload-Stand passt nicht".into()))?;
                    sent = (on_server - offset) as usize;
                    attempt += 1;
                }
                Err(error) => return Err(error),
            }
        }
    }

    fn request(&self, method: Method, endpoint: &str) -> RequestBuilder {
        self.client
            .request(method, format!("{}/api{endpoint}", self.base_url))
            .bearer_auth(&self.token)
    }

    /// Legt alle Elternordner von `path` an, vorhandene bleiben unberührt.
    fn create_parents(&self, path: &SyncPath) -> Result<(), RemoteError> {
        let raw = path.as_str();
        let parents = raw.match_indices('/').map(|(end, _)| &raw[..end]);
        for folder in parents {
            match self.post_folder(folder) {
                Ok(()) | Err(RemoteError::Conflict) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    fn post_folder(&self, path: &str) -> Result<(), RemoteError> {
        let builder = self
            .request(Method::POST, "/folders")
            .json(&serde_json::json!({ "path": path }));
        self.send(builder).map(drop)
    }

    fn send(&self, builder: RequestBuilder) -> Result<Response, RemoteError> {
        let response = builder.send().map_err(unavailable)?;
        if response.status().is_success() {
            return Ok(response);
        }
        let status = response.status();
        let code = response
            .json::<ErrorBody>()
            .map(|body| body.error.code)
            .unwrap_or_else(|_| format!("http_{}", status.as_u16()));
        Err(error_from_code(&code, status.is_server_error()))
    }

    /// Ordner direkt in der Ablage zur Auswahl, ohne Bibliotheken und
    /// Geteiltes (GET /files).
    pub fn top_level_folders(&self) -> Result<Vec<String>, RemoteError> {
        #[derive(Deserialize)]
        struct Listed {
            name: String,
            is_dir: bool,
        }
        let builder = self.request(Method::GET, "/files").query(&[("path", "")]);
        let entries: Vec<Listed> = self.send(builder)?.json().map_err(unavailable)?;
        Ok(entries
            .into_iter()
            .filter(|entry| {
                entry.is_dir
                    && SyncPath::new(entry.name.as_str())
                        .is_ok_and(|path| !path.is_reserved() && !path.is_ignored())
            })
            .map(|entry| entry.name)
            .collect())
    }

    /// Neueste Version des Sync-Clients für `platform`; `None`, wenn der Server keine anbietet.
    pub fn latest_client(&self, platform: &str) -> Result<Option<ClientRelease>, RemoteError> {
        let builder = self
            .request(Method::GET, "/client/latest")
            .query(&[("platform", platform)]);
        match self.send(builder) {
            Ok(response) => response.json().map(Some).map_err(unavailable),
            Err(RemoteError::NotFound) => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Lädt die Datei einer Version nach `out`. Nur vom eigenen Server: Das
    /// Geräte-Token geht nie an eine andere Adresse.
    pub fn download_client(
        &self,
        release: &ClientRelease,
        out: &mut dyn Write,
    ) -> Result<u64, RemoteError> {
        let endpoint = release
            .url
            .strip_prefix("/api")
            .and_then(|rest| rest.strip_prefix(DOWNLOAD_PREFIX))
            // Nur ein schlichter Dateiname, auch kein kodiertes `%2e%2e`.
            .filter(|file| {
                !file.is_empty()
                    && !file.contains("..")
                    && file
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
            })
            .map(|file| format!("{DOWNLOAD_PREFIX}{file}"))
            .ok_or_else(|| {
                RemoteError::Rejected("Update-Adresse nicht vom eigenen Server".into())
            })?;
        let mut response = self.send(self.request(Method::GET, &endpoint))?;
        response.copy_to(out).map_err(unavailable)
    }

    fn changes_page(&self, since: i64) -> Result<ChangesPage, RemoteError> {
        let since = since.to_string();
        let builder = self
            .request(Method::GET, "/sync/changes")
            .query(&[("since", since.as_str()), ("limit", PAGE_SIZE)]);
        self.send(builder)?.json().map_err(unavailable)
    }
}

impl Remote for HttpRemote {
    fn changes_since(&self, cursor: Option<u64>) -> Result<RemoteChanges, RemoteError> {
        let mut since = cursor.map_or(0, |c| i64::try_from(c).unwrap_or(i64::MAX));
        let mut result = RemoteChanges {
            is_full_listing: since == 0,
            ..RemoteChanges::default()
        };
        loop {
            let page = self.changes_page(since)?;
            result
                .changes
                .extend(page.changes.into_iter().filter_map(to_remote_change));
            if !page.more {
                since = page.cursor;
                break;
            }
            // Ein Server, der `more` meldet, ohne weiterzukommen, hielte die Schleife sonst ewig.
            if page.cursor <= since {
                return Err(RemoteError::Unavailable(
                    "Journal-Cursor steigt nicht".into(),
                ));
            }
            since = page.cursor;
        }
        result.cursor = u64::try_from(since).unwrap_or_default();
        Ok(result)
    }

    fn download(&self, path: &SyncPath, out: &mut dyn Write) -> Result<RemoteFile, RemoteError> {
        let builder = self
            .request(Method::GET, "/files/content")
            .query(&[("path", path.as_str())]);
        let mut response = self.send(builder)?;
        let rev = header(&response, "etag")
            .map(|etag| Revision(etag.trim_matches('"').to_owned()))
            .ok_or_else(|| RemoteError::Rejected("ETag fehlt".into()))?;
        // Fehlt nur bei noch ungehashten Dateien; dann prüft der Kern nach dem Download selbst.
        let hash = header(&response, HASH_HEADER).and_then(|hex| ContentHash::from_hex(&hex));
        let size = response.copy_to(out).map_err(unavailable)?;
        out.flush()
            .map_err(|e| RemoteError::Unavailable(e.to_string()))?;
        Ok(RemoteFile {
            path: path.clone(),
            rev,
            size,
            hash,
        })
    }

    fn upload(
        &self,
        path: &SyncPath,
        content: &mut dyn Read,
        size: u64,
        expected: Option<&Revision>,
    ) -> Result<RemoteFile, RemoteError> {
        if size > self.chunk_size {
            return self.upload_in_pieces(path, content, size, expected);
        }
        // Kleine Dateien in einer Anfrage; ist die Datei seit dem Scan
        // gewachsen, lieber scheitern als unbegrenzt in den Speicher lesen.
        let mut bytes = Vec::new();
        content
            .take(self.chunk_size + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| RemoteError::Rejected(format!("Datei nicht lesbar: {e}")))?;
        if bytes.len() as u64 > self.chunk_size {
            return Err(RemoteError::Rejected(
                "Datei hat sich beim Hochladen geändert".into(),
            ));
        }
        let hash = ContentHash::of_bytes(&bytes);
        let size = bytes.len() as u64;
        let builder = with_if_match(
            self.request(Method::PUT, "/files")
                .query(&[("path", path.as_str())]),
            expected,
        )
        .body(bytes);
        let response = self.send_creating_parents(path, builder)?;
        let written: Written = response.json().map_err(unavailable)?;
        Ok(RemoteFile {
            path: path.clone(),
            rev: Revision(written.rev),
            size,
            hash: Some(hash),
        })
    }

    fn delete(&self, path: &SyncPath, expected: &Revision) -> Result<(), RemoteError> {
        let builder = with_if_match(
            self.request(Method::DELETE, "/files")
                .query(&[("path", path.as_str())]),
            Some(expected),
        );
        self.send(builder).map(drop)
    }

    fn move_file(
        &self,
        from: &SyncPath,
        to: &SyncPath,
        expected: &Revision,
    ) -> Result<RemoteFile, RemoteError> {
        let request = || {
            self.request(Method::POST, "/files/move")
                .json(&serde_json::json!({
                    "from": from.as_str(),
                    "to": to.as_str(),
                    "if_match": expected.0,
                }))
        };
        // Wie beim Hochladen: Zielordner erst bei 404 anlegen.
        let response = match self.send(request()) {
            Err(RemoteError::NotFound) if to.as_str().contains('/') => {
                self.create_parents(to)?;
                self.send(request())?
            }
            result => result?,
        };
        let moved: Written = response.json().map_err(unavailable)?;
        Ok(RemoteFile {
            path: to.clone(),
            rev: Revision(moved.rev),
            size: moved.size,
            hash: moved.blake3.as_deref().and_then(ContentHash::from_hex),
        })
    }

    fn create_folder(&self, path: &SyncPath) -> Result<(), RemoteError> {
        self.post_folder(path.as_str())
    }

    fn delete_folder(&self, path: &SyncPath) -> Result<(), RemoteError> {
        let builder = self
            .request(Method::DELETE, "/files")
            .query(&[("path", path.as_str())]);
        self.send(builder).map(drop)
    }
}

const DOWNLOAD_PREFIX: &str = "/client/download/";

/// Antwort auf GET /client/latest.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct ClientRelease {
    pub version: String,
    pub size: u64,
    /// Ed25519 über `<version>\n` gefolgt von der Datei, Base64.
    pub signature: String,
    /// `/api/client/download/<Datei>`
    pub url: String,
}

/// Das Nötige aus `Entry` in der Antwort auf PUT /files und POST /files/move.
#[derive(Deserialize)]
struct Written {
    rev: String,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    blake3: Option<String>,
}

fn with_if_match(builder: RequestBuilder, expected: Option<&Revision>) -> RequestBuilder {
    match expected {
        Some(rev) => builder.query(&[("if_match", rev.0.as_str())]),
        None => builder,
    }
}

fn header(response: &Response, name: &str) -> Option<String> {
    response
        .headers()
        .get(name)?
        .to_str()
        .ok()
        .map(str::to_owned)
}

fn unavailable(error: impl ToString) -> RemoteError {
    RemoteError::Unavailable(error.to_string())
}

/// Übersetzt einen Fehlercode aus dem API-Vertrag.
fn error_from_code(code: &str, server_error: bool) -> RemoteError {
    match code {
        "precondition_failed" | "conflict" => RemoteError::Conflict,
        "not_found" => RemoteError::NotFound,
        "cursor_expired" => RemoteError::CursorExpired,
        "unauthorized" => RemoteError::Unauthorized,
        // Ein Proxy davor (Cloudflare: 100 MB) antwortet ohne JSON-Fehler.
        "payload_too_large" | "http_413" => RemoteError::TooLarge,
        "insufficient_storage" | "http_507" => RemoteError::StorageFull,
        "maintenance" | "internal" => RemoteError::Unavailable(code.to_owned()),
        _ if server_error => RemoteError::Unavailable(code.to_owned()),
        _ => RemoteError::Rejected(code.to_owned()),
    }
}

/// Journal-Eintrag in die geprüften Typen des Kerns. Ungültige Pfade vom
/// Server werden übersprungen statt den ganzen Abgleich zu stoppen.
fn to_remote_change(change: Change) -> Option<RemoteChange> {
    let path = match SyncPath::new(change.path) {
        Ok(path) => path,
        Err(error) => {
            tracing::warn!(%error, "Journal-Eintrag übersprungen");
            return None;
        }
    };
    match change.kind {
        ChangeKind::Delete => Some(RemoteChange::Delete(path)),
        ChangeKind::Upsert if change.is_dir => Some(RemoteChange::Folder(path)),
        ChangeKind::Upsert => Some(RemoteChange::Upsert(RemoteFile {
            path,
            rev: Revision(change.rev),
            size: u64::try_from(change.size).unwrap_or_default(),
            hash: change.blake3.as_deref().and_then(ContentHash::from_hex),
        })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(path: &str, kind: ChangeKind, blake3: Option<String>) -> Change {
        Change {
            is_dir: false,
            seq: 1,
            id: "id".into(),
            path: path.into(),
            kind,
            rev: "r1".into(),
            size: 5,
            blake3,
            modified: 0,
        }
    }

    #[test]
    fn upload_pieces_go_only_to_the_own_server() {
        let remote = HttpRemote::new("https://drive.example", "t").unwrap();
        for own in [
            "/api/uploads/ab-1_c",
            "https://drive.example/api/uploads/ab-1_c",
        ] {
            assert_eq!(
                remote.upload_endpoint(own).as_deref(),
                Some("/uploads/ab-1_c")
            );
        }
        for foreign in [
            "https://fremd.example/api/uploads/x",
            "//fremd.example/api/uploads/x",
            "/api/uploads/../files",
            "/api/uploads/%2e%2e",
            "/api/uploads/",
        ] {
            assert_eq!(remote.upload_endpoint(foreign), None, "{foreign}");
        }
    }

    #[test]
    fn maps_error_codes_from_the_contract() {
        assert!(matches!(
            error_from_code("precondition_failed", false),
            RemoteError::Conflict
        ));
        assert!(matches!(
            error_from_code("conflict", false),
            RemoteError::Conflict
        ));
        assert!(matches!(
            error_from_code("not_found", false),
            RemoteError::NotFound
        ));
        assert!(matches!(
            error_from_code("cursor_expired", false),
            RemoteError::CursorExpired
        ));
        assert!(matches!(
            error_from_code("maintenance", false),
            RemoteError::Unavailable(_)
        ));
        for code in ["insufficient_storage", "http_507"] {
            assert!(matches!(
                error_from_code(code, true),
                RemoteError::StorageFull
            ));
        }
        for code in ["payload_too_large", "http_413"] {
            assert!(matches!(
                error_from_code(code, false),
                RemoteError::TooLarge
            ));
        }
        assert!(matches!(
            error_from_code("http_502", true),
            RemoteError::Unavailable(_)
        ));
        assert!(matches!(
            error_from_code("unauthorized", false),
            RemoteError::Unauthorized
        ));
        assert!(matches!(
            error_from_code("forbidden", false),
            RemoteError::Rejected(_)
        ));
    }

    #[test]
    fn converts_journal_entries() {
        let hash = ContentHash::of_bytes(b"hallo");
        let upsert = to_remote_change(change("a.txt", ChangeKind::Upsert, Some(hash.to_hex())));
        assert!(
            matches!(upsert, Some(RemoteChange::Upsert(ref f)) if f.hash == Some(hash) && f.rev == Revision("r1".into()))
        );
        assert!(matches!(
            to_remote_change(change("Ordner", ChangeKind::Delete, None)),
            Some(RemoteChange::Delete(_))
        ));
    }

    #[test]
    fn keeps_unhashed_files_so_a_full_listing_never_drops_them() {
        let unhashed = to_remote_change(change("samba.txt", ChangeKind::Upsert, None));
        assert!(matches!(unhashed, Some(RemoteChange::Upsert(ref f)) if f.hash.is_none()));
    }

    #[test]
    fn maps_folders_and_skips_invalid_paths() {
        let folder = Change {
            is_dir: true,
            ..change("Ordner", ChangeKind::Upsert, None)
        };
        assert!(
            matches!(to_remote_change(folder), Some(RemoteChange::Folder(p)) if p.as_str() == "Ordner")
        );
        assert!(to_remote_change(change("../x", ChangeKind::Delete, None)).is_none());
    }
}
