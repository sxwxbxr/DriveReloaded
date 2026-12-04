//! Tresor als Remote gegen eine Attrappe von /vaults (Vertrag S11).

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch, post, put};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use drivereloaded_sync_core::{Remote, RemoteChange, RemoteError, Revision, SyncPath};
use drivereloaded_sync_http::{HttpRemote, VaultRemote};
use drivereloaded_vault_crypto::{CHUNK_LEN, Key};
use serde_json::json;

const VAULT: &str = "v1";

#[derive(Default)]
struct Fake {
    directory: Option<(Vec<u8>, u64)>,
    blobs: BTreeMap<String, Vec<u8>>,
    uploads: BTreeMap<String, (String, u64, Vec<u8>)>,
    directory_puts: u32,
    /// Speichert das nächste Verzeichnis, antwortet aber mit 502 (Antwort verloren).
    lose_next_put_response: bool,
}

type Shared = Arc<Mutex<Fake>>;

fn error(status: StatusCode, code: &str) -> Response {
    (
        status,
        axum::Json(json!({"error": {"code": code, "message": code}})),
    )
        .into_response()
}

fn vault_json(fake: &Fake) -> serde_json::Value {
    let rev = fake.directory.as_ref().map(|(_, rev)| rev.to_string());
    json!({"id": VAULT, "name": "Privat", "created_at": 0, "directory_rev": rev,
           "used_bytes": 0, "blobs": fake.blobs.len(), "trash_bytes": 0})
}

async fn vaults(State(fake): State<Shared>) -> Response {
    axum::Json(json!([vault_json(&fake.lock().unwrap())])).into_response()
}

async fn directory_get(State(fake): State<Shared>, Path(id): Path<String>) -> Response {
    let fake = fake.lock().unwrap();
    match (&fake.directory, id == VAULT) {
        (Some((bytes, rev)), true) => {
            ([("etag", format!("\"{rev}\""))], bytes.clone()).into_response()
        }
        _ => error(StatusCode::NOT_FOUND, "not_found"),
    }
}

async fn directory_put(
    State(fake): State<Shared>,
    Query(query): Query<BTreeMap<String, String>>,
    body: Bytes,
) -> Response {
    let mut fake = fake.lock().unwrap();
    let current = fake.directory.as_ref().map(|(_, rev)| rev.to_string());
    match (query.get("if_match"), &current) {
        (None, Some(_)) => return error(StatusCode::CONFLICT, "conflict"),
        (Some(wanted), Some(rev)) if wanted != rev => {
            return error(StatusCode::PRECONDITION_FAILED, "precondition_failed");
        }
        (Some(_), None) => return error(StatusCode::PRECONDITION_FAILED, "precondition_failed"),
        _ => {}
    }
    let rev = fake.directory.as_ref().map_or(1, |(_, rev)| rev + 1);
    fake.directory = Some((body.to_vec(), rev));
    fake.directory_puts += 1;
    if std::mem::take(&mut fake.lose_next_put_response) {
        return error(StatusCode::BAD_GATEWAY, "http_502");
    }
    axum::Json(vault_json(&fake)).into_response()
}

async fn blob_put(
    State(fake): State<Shared>,
    Path((_, blob)): Path<(String, String)>,
    body: Bytes,
) -> Response {
    let mut fake = fake.lock().unwrap();
    if fake.blobs.contains_key(&blob) {
        return error(StatusCode::CONFLICT, "conflict");
    }
    fake.blobs.insert(blob.clone(), body.to_vec());
    (
        StatusCode::CREATED,
        axum::Json(json!({"id": blob, "size": body.len(), "created_at": 0})),
    )
        .into_response()
}

async fn blob_get(State(fake): State<Shared>, Path((_, blob)): Path<(String, String)>) -> Response {
    match fake.lock().unwrap().blobs.get(&blob) {
        Some(bytes) => bytes.clone().into_response(),
        None => error(StatusCode::NOT_FOUND, "not_found"),
    }
}

async fn blob_delete(
    State(fake): State<Shared>,
    Path((_, blob)): Path<(String, String)>,
) -> StatusCode {
    fake.lock().unwrap().blobs.remove(&blob);
    StatusCode::NO_CONTENT
}

async fn uploads_post(State(fake): State<Shared>, headers: HeaderMap) -> Response {
    let text = |name: &str| headers[name].to_str().unwrap().to_owned();
    let length: u64 = text("upload-length").parse().unwrap();
    let metadata: BTreeMap<String, String> = text("upload-metadata")
        .split(',')
        .map(|pair| {
            let (key, value) = pair.split_once(' ').unwrap();
            (
                key.to_owned(),
                String::from_utf8(STANDARD.decode(value).unwrap()).unwrap(),
            )
        })
        .collect();
    assert_eq!(metadata["vault"], VAULT);
    assert!(!metadata.contains_key("path"));
    let id = format!("u{}", fake.lock().unwrap().uploads.len());
    fake.lock()
        .unwrap()
        .uploads
        .insert(id.clone(), (metadata["blob"].clone(), length, Vec::new()));
    (
        StatusCode::CREATED,
        [("location", format!("/api/uploads/{id}"))],
    )
        .into_response()
}

async fn uploads_patch(
    State(fake): State<Shared>,
    Path(id): Path<String>,
    body: Bytes,
) -> Response {
    let mut fake = fake.lock().unwrap();
    let (blob, length, data) = fake.uploads.get_mut(&id).unwrap();
    data.extend_from_slice(&body);
    if (data.len() as u64) < *length {
        return (
            StatusCode::NO_CONTENT,
            [("upload-offset", data.len().to_string())],
        )
            .into_response();
    }
    let (blob, data) = (blob.clone(), data.clone());
    fake.blobs.insert(blob.clone(), data.clone());
    axum::Json(json!({"id": blob, "size": data.len(), "created_at": 0})).into_response()
}

fn start(fake: Shared) -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    listener.set_nonblocking(true).unwrap();
    let app = Router::new()
        .route("/api/vaults", get(vaults))
        .route(
            "/api/vaults/{id}/directory",
            get(directory_get).put(directory_put),
        )
        .route(
            "/api/vaults/{id}/blobs/{blob}",
            put(blob_put).get(blob_get).delete(blob_delete),
        )
        .route(
            "/api/vaults/{id}/wrappings",
            get(|| async {
                axum::Json(
                    json!([{"id": "w1", "kind": "passphrase", "data": STANDARD.encode(b"huelle")}]),
                )
            }),
        )
        .route("/api/uploads", post(uploads_post))
        .route("/api/uploads/{id}", patch(uploads_patch))
        .with_state(fake);
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async move {
            let listener = tokio::net::TcpListener::from_std(listener).unwrap();
            axum::serve(listener, app).await.unwrap();
        });
    });
    format!("http://{addr}")
}

struct Setup {
    fake: Shared,
    url: String,
    key: Key,
}

fn setup() -> Setup {
    let fake = Shared::default();
    Setup {
        url: start(Arc::clone(&fake)),
        fake,
        key: Key::random().unwrap(),
    }
}

impl Setup {
    /// Ein Gerät; mehrere teilen sich Server und Schlüssel.
    fn device(&self) -> VaultRemote {
        self.device_with_chunks(50 * 1024 * 1024)
    }

    fn device_with_chunks(&self, chunk_size: u64) -> VaultRemote {
        let http = HttpRemote::new(&self.url, "geheim")
            .unwrap()
            .with_chunk_size(chunk_size);
        VaultRemote::new(http, VAULT, self.key.clone()).unwrap()
    }
}

fn path(raw: &str) -> SyncPath {
    SyncPath::new(raw).unwrap()
}

fn upload(remote: &VaultRemote, at: &str, bytes: &[u8], expected: Option<&Revision>) -> Revision {
    remote
        .upload(&path(at), &mut &bytes[..], bytes.len() as u64, expected)
        .unwrap()
        .rev
}

fn download(remote: &VaultRemote, at: &str) -> Result<Vec<u8>, RemoteError> {
    let mut out = Vec::new();
    remote.download(&path(at), &mut out).map(|_| out)
}

fn listed(remote: &VaultRemote) -> Vec<String> {
    let changes = remote.changes_since(None).unwrap();
    assert!(changes.is_full_listing);
    changes
        .changes
        .iter()
        .map(|change| match change {
            RemoteChange::Folder(path) => format!("{}/", path.as_str()),
            other => other.path().as_str().to_owned(),
        })
        .collect()
}

#[test]
fn files_round_trip_encrypted_between_devices() {
    let setup = setup();
    let laptop = setup.device();
    assert!(listed(&laptop).is_empty());

    laptop.create_folder(&path("Steuern")).unwrap();
    upload(&laptop, "Steuern/geheim.txt", b"Kontonummer 1234", None);

    let pc = setup.device();
    assert_eq!(listed(&pc), ["Steuern/", "Steuern/geheim.txt"]);
    assert_eq!(
        download(&pc, "Steuern/geheim.txt").unwrap(),
        b"Kontonummer 1234"
    );

    // Der Server sieht weder Namen noch Inhalt.
    let fake = setup.fake.lock().unwrap();
    let stored: Vec<&Vec<u8>> = fake
        .blobs
        .values()
        .chain([&fake.directory.as_ref().unwrap().0])
        .collect();
    for bytes in stored {
        let text = String::from_utf8_lossy(bytes);
        assert!(
            !text.contains("geheim") && !text.contains("Kontonummer") && !text.contains("Steuern")
        );
    }
}

#[test]
fn large_files_go_through_tus_in_several_chunks() {
    let setup = setup();
    let laptop = setup.device_with_chunks(1024 * 1024);
    let big: Vec<u8> = (0..CHUNK_LEN * 2 + 12345)
        .map(|i| (i % 251) as u8)
        .collect();

    upload(&laptop, "film.mp4", &big, None);

    assert!(setup.fake.lock().unwrap().uploads.len() == 1);
    assert_eq!(download(&setup.device(), "film.mp4").unwrap(), big);
}

#[test]
fn replacing_a_file_needs_the_current_blob_and_drops_the_old_one() {
    let setup = setup();
    let laptop = setup.device();
    let first = upload(&laptop, "a.txt", b"eins", None);

    let stale = laptop.upload(
        &path("a.txt"),
        &mut &b"zwei"[..],
        4,
        Some(&Revision("alt".into())),
    );
    assert!(matches!(stale, Err(RemoteError::Conflict)));
    assert_eq!(
        setup.fake.lock().unwrap().blobs.len(),
        1,
        "neuer Blob wieder gelöscht"
    );

    let second = upload(&laptop, "a.txt", b"zwei", Some(&first));
    assert_ne!(first, second);
    assert_eq!(download(&laptop, "a.txt").unwrap(), b"zwei");
    let fake = setup.fake.lock().unwrap();
    assert_eq!(fake.blobs.keys().collect::<Vec<_>>(), [&second.0]);
}

#[test]
fn lost_directory_response_keeps_the_new_blob() {
    let setup = setup();
    let laptop = setup.device();
    let first = upload(&laptop, "a.txt", b"eins", None);
    setup.fake.lock().unwrap().lose_next_put_response = true;

    let result = laptop.upload(&path("a.txt"), &mut &b"zwei"[..], 4, Some(&first));
    assert!(matches!(result, Err(RemoteError::Unavailable(_))));

    // Der Server hat das Verzeichnis gespeichert; es muss auf einen vorhandenen Blob zeigen.
    assert_eq!(download(&setup.device(), "a.txt").unwrap(), b"zwei");
}

#[test]
fn concurrent_devices_both_keep_their_changes() {
    let setup = setup();
    let laptop = setup.device();
    let pc = setup.device();
    assert!(listed(&laptop).is_empty());
    assert!(listed(&pc).is_empty());

    upload(&laptop, "vom-laptop.txt", b"l", None);
    // Der PC kennt noch das leere Verzeichnis: 409/412, neu laden, erneut anwenden.
    upload(&pc, "vom-pc.txt", b"p", None);

    assert_eq!(listed(&setup.device()), ["vom-laptop.txt", "vom-pc.txt"]);
}

#[test]
fn swapped_blob_is_refused() {
    let setup = setup();
    let laptop = setup.device();
    let a = upload(&laptop, "a.txt", b"meins", None);
    let b = upload(&laptop, "b.txt", b"fremd", None);
    {
        let mut fake = setup.fake.lock().unwrap();
        let other = fake.blobs[&b.0].clone();
        fake.blobs.insert(a.0.clone(), other);
    }

    assert!(matches!(
        download(&laptop, "a.txt"),
        Err(RemoteError::Rejected(_))
    ));
}

#[test]
fn move_and_folder_delete_update_the_directory() {
    let setup = setup();
    let laptop = setup.device();
    laptop.create_folder(&path("Alt")).unwrap();
    let rev = upload(&laptop, "Alt/a.txt", b"a", None);
    upload(&laptop, "Alt/b.txt", b"b", None);
    upload(&laptop, "Altlasten.txt", b"c", None);

    laptop
        .move_file(&path("Alt/a.txt"), &path("a.txt"), &rev)
        .unwrap();
    laptop.delete_folder(&path("Alt")).unwrap();

    assert_eq!(listed(&laptop), ["a.txt", "Altlasten.txt"]);
    assert_eq!(setup.fake.lock().unwrap().blobs.len(), 2);
    assert!(matches!(
        laptop.create_folder(&path("a.txt")),
        Err(RemoteError::Conflict)
    ));
}

#[test]
fn unknown_vault_is_an_error_not_an_empty_listing() {
    let setup = setup();
    let http = HttpRemote::new(&setup.url, "geheim").unwrap();
    let gone = VaultRemote::new(http, "weg", setup.key.clone()).unwrap();

    assert!(matches!(
        gone.changes_since(None),
        Err(RemoteError::Rejected(_))
    ));
    assert!(
        VaultRemote::new(
            HttpRemote::new(&setup.url, "x").unwrap(),
            "../x",
            setup.key.clone()
        )
        .is_err()
    );
}

#[test]
fn wrappings_arrive_decoded_and_ids_are_checked() {
    let setup = setup();
    let http = HttpRemote::new(&setup.url, "geheim").unwrap();
    assert_eq!(
        http.vault_wrappings(VAULT).unwrap(),
        vec![b"huelle".to_vec()]
    );
    assert!(http.vault_wrappings("../x").is_err());
}
