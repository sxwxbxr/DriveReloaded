//! Echter Durchlauf gegen die Cloud Files API von Windows.
#![cfg(windows)]

use std::fs;
use std::os::windows::fs::MetadataExt;
use std::path::PathBuf;
use std::sync::Arc;

use cloud_filter::root::SyncRootId;
use drivereloaded_sync_cfapi::{CloudPlaceholders, connect, register};
use drivereloaded_sync_core::placeholder::Placeholders;
use drivereloaded_sync_core::testing::FakeRemote;
use drivereloaded_sync_core::{Remote, RemoteChange, RemoteFile};

const RECALL_ON_DATA_ACCESS: u32 = 0x0040_0000;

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
}
