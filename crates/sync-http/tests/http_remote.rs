//! HttpRemote gegen einen kleinen Attrappen-Server in der Form des API-Vertrags.

use std::collections::HashMap;

use axum::Router;
use axum::extract::Query;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use drivereloaded_sync_core::{ContentHash, Remote, RemoteChange, RemoteError, Revision, SyncPath};
use drivereloaded_sync_http::{ClientRelease, HttpRemote};
use serde_json::json;

type Params = Query<HashMap<String, String>>;

fn error(status: StatusCode, code: &str) -> Response {
    (
        status,
        axum::Json(json!({"error": {"code": code, "message": "x"}})),
    )
        .into_response()
}

async fn changes(Query(q): Params, headers: HeaderMap) -> Response {
    if headers.get("authorization").and_then(|v| v.to_str().ok()) != Some("Bearer geheim") {
        return error(StatusCode::UNAUTHORIZED, "unauthorized");
    }
    let hash = ContentHash::of_bytes(b"hallo").to_hex();
    match q["since"].as_str() {
        "0" => axum::Json(json!({"cursor": 1, "more": true, "changes": [
            {"seq": 1, "id": "i1", "path": "a.txt", "is_dir": false, "kind": "upsert", "rev": "r1", "size": 5, "blake3": hash, "modified": 0}
        ]})).into_response(),
        "1" => axum::Json(json!({"cursor": 2, "more": false, "changes": [
            {"seq": 2, "id": "i2", "path": "Ordner", "is_dir": true, "kind": "upsert", "rev": "r2", "size": 0, "blake3": null, "modified": 0}
        ]})).into_response(),
        _ => error(StatusCode::GONE, "cursor_expired"),
    }
}

async fn content(Query(q): Params) -> Response {
    let hash = ContentHash::of_bytes(b"hallo").to_hex();
    match q["path"].as_str() {
        "a.txt" => (
            [("etag", "\"r1\"".to_owned()), ("x-content-blake3", hash)],
            "hallo",
        )
            .into_response(),
        _ => error(StatusCode::NOT_FOUND, "not_found"),
    }
}

/// Ordner, die der Attrappen-Server kennt; wie der echte legt PUT keine an.
static FOLDERS: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

fn folder_exists(path: &str) -> bool {
    FOLDERS.lock().unwrap().iter().any(|f| f == path)
}

fn parent(path: &str) -> Option<&str> {
    path.rsplit_once('/').map(|(parent, _)| parent)
}

async fn folders_post(axum::Json(body): axum::Json<serde_json::Value>) -> Response {
    let path = body["path"].as_str().unwrap().to_owned();
    if folder_exists(&path) {
        return error(StatusCode::CONFLICT, "conflict");
    }
    if parent(&path).is_some_and(|p| !folder_exists(p)) {
        return error(StatusCode::NOT_FOUND, "not_found");
    }
    FOLDERS.lock().unwrap().push(path);
    StatusCode::CREATED.into_response()
}

async fn files_put(Query(q): Params) -> Response {
    if parent(&q["path"]).is_some_and(|p| !folder_exists(p)) {
        return error(StatusCode::NOT_FOUND, "not_found");
    }
    match q.get("if_match").map(String::as_str) {
        None | Some("r1") => axum::Json(
            json!({"name": "a.txt", "is_dir": false, "size": 3, "modified": 0, "rev": "r9"}),
        )
        .into_response(),
        Some(_) => error(StatusCode::PRECONDITION_FAILED, "precondition_failed"),
    }
}

async fn files_delete(Query(q): Params) -> Response {
    match q.get("if_match").map(String::as_str) {
        Some("r1") => axum::Json(json!({"id": 1})).into_response(),
        _ => error(StatusCode::PRECONDITION_FAILED, "precondition_failed"),
    }
}

async fn client_latest(Query(q): Params) -> Response {
    match q["platform"].as_str() {
        "windows-x86_64" => axum::Json(json!({
            "version": "0.2.0", "size": 3, "sha256": "x", "signature": "c2ln",
            "url": "/api/client/download/DriveReloaded-Setup-0.2.0.exe"
        }))
        .into_response(),
        _ => error(StatusCode::NOT_FOUND, "not_found"),
    }
}

async fn client_download() -> &'static str {
    "exe"
}

async fn files_move(axum::Json(body): axum::Json<serde_json::Value>) -> Response {
    if body["if_match"] != "r1" {
        return error(StatusCode::PRECONDITION_FAILED, "precondition_failed");
    }
    let to = body["to"].as_str().unwrap();
    if parent(to).is_some_and(|p| !folder_exists(p)) {
        return error(StatusCode::NOT_FOUND, "not_found");
    }
    let hash = ContentHash::of_bytes(b"hallo").to_hex();
    axum::Json(json!({"id": "i1", "path": to, "is_dir": false, "size": 5, "modified": 0, "rev": "r1", "blake3": hash}))
        .into_response()
}

async fn files_list(Query(q): Params) -> Response {
    assert_eq!(q["path"], "");
    let entry = |name: &str, is_dir: bool| json!({"id": name, "path": name, "name": name, "is_dir": is_dir, "size": 0, "modified": 0, "rev": "r", "mime": null, "blake3": null});
    axum::Json(json!([
        entry("@", true),
        entry("~anna", true),
        entry("Arbeit", true),
        entry("Fotos", true),
        entry("notiz.txt", false),
    ]))
    .into_response()
}

/// Uploads in Stücken (tus) nach Kennung: Ziel, Länge, Daten, schon einmal abgebrochen.
struct TusUpload {
    path: String,
    length: u64,
    data: Vec<u8>,
    broke_once: bool,
}

static UPLOADS: std::sync::Mutex<Vec<(String, TusUpload)>> = std::sync::Mutex::new(Vec::new());
static DISCARDED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

fn with_upload<T>(id: &str, f: impl FnOnce(&mut TusUpload) -> T) -> Option<T> {
    let mut uploads = UPLOADS.lock().unwrap();
    uploads.iter_mut().find(|(i, _)| i == id).map(|(_, u)| f(u))
}

async fn uploads_post(headers: HeaderMap) -> Response {
    use base64::Engine;
    let text = |name: &str| {
        headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
    };
    assert_eq!(text("tus-resumable"), "1.0.0");
    let length: u64 = text("upload-length").parse().unwrap();
    let encoded = text("upload-metadata").strip_prefix("path ").unwrap();
    let path = String::from_utf8(
        base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .unwrap(),
    )
    .unwrap();
    if parent(&path).is_some_and(|p| !folder_exists(p)) {
        return error(StatusCode::NOT_FOUND, "not_found");
    }
    let id = path.replace(['/', '.'], "_");
    UPLOADS.lock().unwrap().push((
        id.clone(),
        TusUpload {
            path,
            length,
            data: Vec::new(),
            broke_once: false,
        },
    ));
    (
        StatusCode::CREATED,
        [
            ("location", format!("/api/uploads/{id}")),
            ("tus-resumable", "1.0.0".into()),
        ],
    )
        .into_response()
}

async fn uploads_head(axum::extract::Path(id): axum::extract::Path<String>) -> Response {
    match with_upload(&id, |u| u.data.len()) {
        Some(offset) => (StatusCode::OK, [("upload-offset", offset.to_string())]).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn uploads_patch(
    axum::extract::Path(id): axum::extract::Path<String>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    let at: usize = headers["upload-offset"].to_str().unwrap().parse().unwrap();
    assert_eq!(headers["content-type"], "application/offset+octet-stream");
    with_upload(&id, |u| {
        if at != u.data.len() {
            return error(StatusCode::CONFLICT, "conflict");
        }
        // Bricht beim ersten Stück einmal mittendrin ab.
        if u.path.contains("abbruch") && !u.broke_once {
            u.broke_once = true;
            u.data.extend_from_slice(&body[..body.len() / 2]);
            return error(StatusCode::BAD_GATEWAY, "internal");
        }
        u.data.extend_from_slice(&body);
        if (u.data.len() as u64) < u.length {
            return (StatusCode::NO_CONTENT, [("upload-offset", u.data.len().to_string())]).into_response();
        }
        let hash = ContentHash::of_bytes(&u.data).to_hex();
        axum::Json(json!({"id": "t", "path": u.path, "name": "x", "is_dir": false, "size": u.length, "modified": 0, "rev": "t1", "mime": null, "blake3": hash})).into_response()
    })
    .unwrap_or_else(|| error(StatusCode::NOT_FOUND, "not_found"))
}

async fn uploads_delete(axum::extract::Path(id): axum::extract::Path<String>) -> StatusCode {
    DISCARDED.lock().unwrap().push(id.clone());
    UPLOADS.lock().unwrap().retain(|(i, _)| *i != id);
    StatusCode::NO_CONTENT
}

fn uploaded(id: &str) -> Option<Vec<u8>> {
    with_upload(id, |u| u.data.clone())
}

fn start_server() -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    listener.set_nonblocking(true).unwrap();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async move {
            let app = Router::new()
                .route("/api/sync/changes", get(changes))
                .route("/api/files/content", get(content))
                .route("/api/folders", axum::routing::post(folders_post))
                .route("/api/client/latest", get(client_latest))
                .route("/api/client/download/{file}", get(client_download))
                .route("/api/files/move", axum::routing::post(files_move))
                .route("/api/uploads", axum::routing::post(uploads_post))
                .route(
                    "/api/uploads/{id}",
                    axum::routing::head(uploads_head)
                        .patch(uploads_patch)
                        .delete(uploads_delete),
                )
                .route(
                    "/api/files",
                    get(files_list).put(files_put).delete(files_delete),
                );
            let listener = tokio::net::TcpListener::from_std(listener).unwrap();
            axum::serve(listener, app).await.unwrap();
        });
    });
    format!("http://{addr}")
}

fn path(raw: &str) -> SyncPath {
    SyncPath::new(raw).unwrap()
}

#[test]
fn reads_all_journal_pages_with_folders() {
    let remote = HttpRemote::new(&start_server(), "geheim").unwrap();

    let changes = remote.changes_since(None).unwrap();

    assert!(changes.is_full_listing);
    assert_eq!(changes.cursor, 2);
    assert_eq!(changes.changes.len(), 2);
    assert_eq!(changes.changes[0].path(), &path("a.txt"));
    assert!(matches!(&changes.changes[1], RemoteChange::Folder(p) if p == &path("Ordner")));
}

#[test]
fn reports_expired_cursor_and_missing_token() {
    let base = start_server();
    let remote = HttpRemote::new(&base, "geheim").unwrap();
    assert!(matches!(
        remote.changes_since(Some(7)),
        Err(RemoteError::CursorExpired)
    ));

    let stranger = HttpRemote::new(&base, "falsch").unwrap();
    assert!(matches!(
        stranger.changes_since(None),
        Err(RemoteError::Unauthorized)
    ));
}

#[test]
fn downloads_content_with_revision_and_server_hash() {
    let remote = HttpRemote::new(&start_server(), "geheim").unwrap();
    let mut out = Vec::new();

    let file = remote.download(&path("a.txt"), &mut out).unwrap();

    assert_eq!(out, b"hallo");
    assert_eq!(file.rev, Revision("r1".into()));
    assert_eq!(file.hash, Some(ContentHash::of_bytes(b"hallo")));
    assert!(matches!(
        remote.download(&path("fehlt.txt"), &mut Vec::new()),
        Err(RemoteError::NotFound)
    ));
}

#[test]
fn uploads_and_deletes_only_with_matching_revision() {
    let remote = HttpRemote::new(&start_server(), "geheim").unwrap();

    let written = remote
        .upload(
            &path("a.txt"),
            &mut &b"neu"[..],
            3,
            Some(&Revision("r1".into())),
        )
        .unwrap();
    assert_eq!(written.rev, Revision("r9".into()));
    assert_eq!(written.hash, Some(ContentHash::of_bytes(b"neu")));
    assert!(matches!(
        remote.upload(
            &path("a.txt"),
            &mut &b"neu"[..],
            3,
            Some(&Revision("alt".into()))
        ),
        Err(RemoteError::Conflict)
    ));

    assert!(
        remote
            .delete(&path("a.txt"), &Revision("r1".into()))
            .is_ok()
    );
    assert!(matches!(
        remote.delete(&path("a.txt"), &Revision("alt".into())),
        Err(RemoteError::Conflict)
    ));
}

#[test]
fn unreachable_server_is_unavailable() {
    let remote = HttpRemote::new("http://127.0.0.1:9", "geheim").unwrap();
    assert!(matches!(
        remote.changes_since(None),
        Err(RemoteError::Unavailable(_))
    ));
}

#[test]
fn upload_creates_missing_parent_folders() {
    let remote = HttpRemote::new(&start_server(), "geheim").unwrap();
    FOLDERS.lock().unwrap().push("vorhanden".into());

    let written = remote
        .upload(&path("vorhanden/neu/tief/b.txt"), &mut &b"abc"[..], 3, None)
        .unwrap();

    assert_eq!(written.rev, Revision("r9".into()));
    let folders = FOLDERS.lock().unwrap().clone();
    assert!(folders.ends_with(&["vorhanden/neu".into(), "vorhanden/neu/tief".into()]));
}

#[test]
fn finds_and_downloads_the_latest_client_only_from_its_own_server() {
    let remote = HttpRemote::new(&start_server(), "geheim").unwrap();

    assert_eq!(remote.latest_client("macos-aarch64").unwrap(), None);
    let release = remote.latest_client("windows-x86_64").unwrap().unwrap();
    assert_eq!(release.version, "0.2.0");
    let mut bytes = Vec::new();
    remote.download_client(&release, &mut bytes).unwrap();
    assert_eq!(bytes, b"exe");

    for url in [
        "https://fremd.example/x.exe",
        "/api/files/content?path=a",
        "/api/client/download/../../me",
        "/api/client/download/%2e%2e/me",
        "/api/client/download/",
    ] {
        let foreign = ClientRelease {
            url: url.into(),
            ..release.clone()
        };
        assert!(matches!(
            remote.download_client(&foreign, &mut Vec::new()),
            Err(RemoteError::Rejected(_))
        ));
    }
}

#[test]
fn move_keeps_revision_and_hash_and_creates_the_target_folder() {
    let remote = HttpRemote::new(&start_server(), "geheim").unwrap();
    let rev = Revision("r1".into());

    let moved = remote
        .move_file(&path("a.txt"), &path("Ziel/a.txt"), &rev)
        .unwrap();

    assert_eq!(moved.path, path("Ziel/a.txt"));
    assert_eq!(moved.rev, rev);
    assert_eq!(moved.hash, Some(ContentHash::of_bytes(b"hallo")));
    assert!(folder_exists("Ziel"));
    assert!(matches!(
        remote.move_file(&path("a.txt"), &path("b.txt"), &Revision("alt".into())),
        Err(RemoteError::Conflict)
    ));
}

#[test]
fn lists_only_own_top_level_folders_for_selection() {
    let remote = HttpRemote::new(&start_server(), "geheim").unwrap();
    assert_eq!(remote.top_level_folders().unwrap(), ["Arbeit", "Fotos"]);
}

#[test]
fn big_files_go_up_in_pieces_into_new_folders() {
    let remote = HttpRemote::new(&start_server(), "geheim")
        .unwrap()
        .with_chunk_size(4);
    let data = b"0123456789";

    let written = remote
        .upload(&path("Stuecke/gross.bin"), &mut &data[..], 10, None)
        .unwrap();

    assert_eq!(written.rev, Revision("t1".into()));
    assert_eq!(written.hash, Some(ContentHash::of_bytes(data)));
    assert_eq!(uploaded("Stuecke_gross_bin").unwrap(), data);
    assert!(folder_exists("Stuecke"));
}

#[test]
fn an_interrupted_piece_resumes_where_the_server_stands() {
    let remote = HttpRemote::new(&start_server(), "geheim")
        .unwrap()
        .with_chunk_size(4);
    let data = b"0123456789";

    remote
        .upload(&path("abbruch.bin"), &mut &data[..], 10, None)
        .unwrap();

    assert_eq!(uploaded("abbruch_bin").unwrap(), data);
}

#[test]
fn a_file_that_shrinks_while_uploading_is_discarded_on_the_server() {
    let remote = HttpRemote::new(&start_server(), "geheim")
        .unwrap()
        .with_chunk_size(4);

    let result = remote.upload(&path("schrumpft.bin"), &mut &b"0123456789"[..], 12, None);

    assert!(
        matches!(result, Err(RemoteError::Rejected(_))),
        "{result:?}"
    );
    assert!(
        DISCARDED
            .lock()
            .unwrap()
            .contains(&"schrumpft_bin".to_owned())
    );
    assert!(uploaded("schrumpft_bin").is_none());
}
