//! Echter Durchlauf gegen die Cloud Files API von Windows.
#![cfg(windows)]

use std::fs;
use std::os::windows::fs::MetadataExt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use cloud_filter::root::SyncRootId;
use drivereloaded_sync_cfapi::{CloudPlaceholders, connect, register};
use drivereloaded_sync_core::placeholder::Placeholders;
use drivereloaded_sync_core::testing::FakeRemote;
use drivereloaded_sync_core::{Remote, RemoteChange, RemoteFile, StateDb, SyncEngine, SyncOptions};

const RECALL_ON_DATA_ACCESS: u32 = 0x0040_0000;
/// Zwei gleichzeitige erste Anmeldungen scheiterten einmal mit „Element not
/// found“; der Client selbst meldet nur einmal an.
static ONE_ROOT_AT_A_TIME: Mutex<()> = Mutex::new(());

/// Meldet den Testordner auch dann wieder ab, wenn der Test scheitert.
struct Unregister(SyncRootId);

impl Drop for Unregister {
    fn drop(&mut self) {
        let _ = self.0.unregister();
    }
}

fn server_file(remote: &FakeRemote, path: &str) -> RemoteFile {
    remote
        .changes_since(None)
        .unwrap()
        .changes
        .into_iter()
        .find_map(|change| match change {
            RemoteChange::Upsert(file) if file.path.as_str() == path => Some(file),
            _ => None,
        })
        .unwrap()
}

#[test]
fn placeholder_is_filled_on_first_read_and_only_with_the_expected_version() {
    let _one = ONE_ROOT_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    // Auf einem echten Rechner lässt sich der Ort vorgeben, z. B. ein Testordner.
    let base = std::env::var_os("DR_TEST_DIR").map_or_else(std::env::temp_dir, PathBuf::from);
    let temp = tempfile::tempdir_in(base).unwrap();
    let root = temp.path().join("Drive");
    fs::create_dir_all(root.join("Ordner")).unwrap();
    let remote = Arc::new(FakeRemote::new());
    remote.put("Ordner/a.txt", b"Inhalt vom Server");
    remote.put("b.txt", b"alt");

    let _unregister = Unregister(register(&root, "Test").unwrap());
    let _connection = connect(&root, remote.clone(), temp.path().join("abruf")).unwrap();

    let a = root.join("Ordner").join("a.txt");
    CloudPlaceholders
        .create(&a, &server_file(&remote, "Ordner/a.txt"))
        .unwrap();
    let meta = fs::metadata(&a).unwrap();
    assert_eq!(meta.len(), 17);
    assert_ne!(
        meta.file_attributes() & RECALL_ON_DATA_ACCESS,
        0,
        "nur online"
    );
    assert_eq!(fs::read(&a).unwrap(), b"Inhalt vom Server");

    // Ändert sich die Datei auf dem Server, liefert der Abruf nichts Falsches.
    let b = root.join("b.txt");
    CloudPlaceholders
        .create(&b, &server_file(&remote, "b.txt"))
        .unwrap();
    remote.put("b.txt", b"neu");
    assert!(fs::read(&b).is_err());
    // Ein leerer Platzhalter lässt sich nach dem Abmelden nicht mehr löschen.
    fs::remove_file(&b).unwrap();
}

#[test]
fn unknown_placeholder_at_target_is_never_overwritten() {
    let _one = ONE_ROOT_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let base = std::env::var_os("DR_TEST_DIR").map_or_else(std::env::temp_dir, PathBuf::from);
    let temp = tempfile::tempdir_in(base).unwrap();
    let root = temp.path().join("Drive");
    fs::create_dir(&root).unwrap();
    let remote = Arc::new(FakeRemote::new());
    remote.put("c.txt", b"fremd");
    let foreign = server_file(&remote, "c.txt");
    remote.put("c.txt", b"Server");

    let _unregister = Unregister(register(&root, "Test2").unwrap());
    let _connection = connect(&root, remote.clone(), temp.path().join("abruf")).unwrap();
    // Ein Platzhalter, den der Client nicht kennt und dessen Inhalt nicht abrufbar ist.
    let c = root.join("c.txt");
    CloudPlaceholders.create(&c, &foreign).unwrap();

    let mut engine = SyncEngine::new(
        root.clone(),
        temp.path().join("Papierkorb"),
        StateDb::open_in_memory().unwrap(),
        remote.clone(),
        SyncOptions::new("PC"),
    );
    engine.use_placeholders(Box::new(CloudPlaceholders));
    let report = engine.sync().unwrap();

    assert_eq!(report.failed.len(), 1, "{report:?}");
    let meta = fs::symlink_metadata(&c).unwrap();
    assert_eq!(meta.len(), 5, "fremder Platzhalter unverändert");
    assert_ne!(meta.file_attributes() & RECALL_ON_DATA_ACCESS, 0);
}

#[test]
fn placeholder_renamed_on_the_server_stays_readable() {
    let _one = ONE_ROOT_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let base = std::env::var_os("DR_TEST_DIR").map_or_else(std::env::temp_dir, PathBuf::from);
    let temp = tempfile::tempdir_in(base).unwrap();
    let root = temp.path().join("Drive");
    fs::create_dir(&root).unwrap();
    let remote = Arc::new(FakeRemote::new());
    remote.put("alt.txt", b"Inhalt vom Server");

    let _unregister = Unregister(register(&root, "Test3").unwrap());
    let _connection = connect(&root, remote.clone(), temp.path().join("abruf")).unwrap();
    let mut engine = SyncEngine::new(
        root.clone(),
        temp.path().join("Papierkorb"),
        StateDb::open_in_memory().unwrap(),
        remote.clone(),
        SyncOptions::new("PC"),
    );
    engine.use_placeholders(Box::new(CloudPlaceholders));
    engine.sync().unwrap();

    remote.rename("alt.txt", "Neu/Neu.txt");
    let report = engine.sync().unwrap();

    assert_eq!(report.moved.len(), 1, "{report:?}");
    assert!(!root.join("alt.txt").exists());
    let moved = root.join("Neu").join("Neu.txt");
    assert_ne!(
        fs::metadata(&moved).unwrap().file_attributes() & RECALL_ON_DATA_ACCESS,
        0,
        "weiter nur online"
    );
    assert_eq!(fs::read(&moved).unwrap(), b"Inhalt vom Server");
}
