//! Gemeinsame Hilfen für die Integrationstests.

#![allow(dead_code)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use drivereloaded_sync_core::testing::FakeRemote;
use drivereloaded_sync_core::{StateDb, SyncEngine, SyncOptions, SyncPath, SyncReport, SyncResult};
use tempfile::TempDir;

/// Ein Rechner mit Sync-Ordner, Zustandsdatenbank und Papierkorb.
pub struct Client {
    pub root: PathBuf,
    pub trash: PathBuf,
    pub engine: SyncEngine<Arc<FakeRemote>>,
    /// Zuletzt freigeben: Unter Windows lässt sich der Ordner mit der noch
    /// offenen state.db nicht löschen, und er bliebe in %TEMP% liegen.
    _dir: TempDir,
}

impl Client {
    pub fn new(name: &str, remote: &Arc<FakeRemote>) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Drive");
        let trash = dir.path().join("trash");
        std::fs::create_dir_all(&root).unwrap();
        let state = StateDb::open(&dir.path().join("state.db")).unwrap();
        let engine = SyncEngine::new(
            root.clone(),
            trash.clone(),
            state,
            Arc::clone(remote),
            SyncOptions::new(name),
        );
        Self {
            _dir: dir,
            root,
            trash,
            engine,
        }
    }

    pub fn sync(&mut self) -> SyncResult<SyncReport> {
        self.engine.sync()
    }

    pub fn write(&self, path: &str, content: &[u8]) {
        let file = self.root.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, content).unwrap();
    }

    pub fn remove(&self, path: &str) {
        std::fs::remove_file(self.root.join(path)).unwrap();
    }

    pub fn read(&self, path: &str) -> Option<Vec<u8>> {
        std::fs::read(self.root.join(path)).ok()
    }

    pub fn contents(&self) -> BTreeMap<SyncPath, Vec<u8>> {
        contents_of(&self.root)
    }
}

/// Alle Dateien unter `root` mit Inhalt, Zwischendateien ausgenommen.
pub fn contents_of(root: &Path) -> BTreeMap<SyncPath, Vec<u8>> {
    let mut files = BTreeMap::new();
    let mut dirs = vec![root.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            if entry.file_type().unwrap().is_dir() {
                dirs.push(entry.path());
            } else if !drivereloaded_sync_core::ignore::is_ignored(
                entry.file_name().to_str().unwrap(),
            ) {
                files.insert(
                    SyncPath::from_local(root, &entry.path()).unwrap(),
                    std::fs::read(entry.path()).unwrap(),
                );
            }
        }
    }
    files
}

pub fn path(raw: &str) -> SyncPath {
    SyncPath::new(raw).unwrap()
}
