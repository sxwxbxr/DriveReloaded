//! Server-Attrappe für Tests: hält Dateien im Speicher, führt ein Journal
//! und kann Netzfehler vortäuschen.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::sync::Mutex;

use crate::hash::ContentHash;
use crate::path::SyncPath;
use crate::remote::{Remote, RemoteChange, RemoteChanges, RemoteError, RemoteFile, Revision};

#[derive(Default)]
pub struct FakeRemote {
    inner: Mutex<Inner>,
}

#[derive(Default)]
struct Inner {
    files: BTreeMap<SyncPath, (RemoteFile, Vec<u8>)>,
    folders: BTreeSet<SyncPath>,
    journal: Vec<RemoteChange>,
    next_rev: u64,
    failures: Option<FailureInjection>,
    corrupt_downloads: bool,
    hide_hashes: bool,
    token_revoked: bool,
    cursor_expired: bool,
    max_upload: Option<u64>,
    storage_full: bool,
}

/// Lässt Aufrufe zufällig, aber reproduzierbar scheitern.
struct FailureInjection {
    per_mille: u64,
    rng: u64,
}

/// Wann ein vorgetäuschter Fehler auftritt.
enum FailurePoint {
    /// Die Anfrage erreicht den Server nicht.
    Before,
    /// Der Server führt sie aus, aber die Antwort geht verloren.
    After,
}

impl FakeRemote {
    pub fn new() -> Self {
        Self::default()
    }

    /// Ab jetzt scheitern etwa `per_mille` von 1000 Aufrufen.
    pub fn inject_failures(&self, per_mille: u64, seed: u64) {
        self.lock().failures = Some(FailureInjection {
            per_mille,
            rng: seed.max(1),
        });
    }

    /// Liefert ab jetzt abgeschnittene Downloads, meldet aber den richtigen Stand.
    pub fn corrupt_downloads(&self, corrupt: bool) {
        self.lock().corrupt_downloads = corrupt;
    }

    /// Meldet ab jetzt keine Prüfsummen mehr, wie bei per Samba gekommenen Dateien.
    pub fn hide_hashes(&self, hide: bool) {
        self.lock().hide_hashes = hide;
    }

    /// Die nächste Journal-Abfrage mit Cursor antwortet mit `CursorExpired`.
    /// Jede Journal-Abfrage scheitert wie bei einem widerrufenen Token.
    pub fn revoke_token(&self, revoked: bool) {
        self.lock().token_revoked = revoked;
    }

    pub fn expire_cursor(&self) {
        self.lock().cursor_expired = true;
    }

    /// Lehnt ab jetzt Uploads über `bytes` ab, wie der Server mit HTTP 413.
    pub fn max_upload(&self, bytes: Option<u64>) {
        self.lock().max_upload = bytes;
    }

    /// Lehnt ab jetzt jeden Upload ab, wie der Server bei voller Platte (HTTP 507).
    pub fn storage_full(&self, full: bool) {
        self.lock().storage_full = full;
    }

    pub fn stop_failures(&self) {
        self.lock().failures = None;
    }

    /// Inhalt aller Dateien, wie ein anderer Client sie sehen würde.
    pub fn contents(&self) -> BTreeMap<SyncPath, Vec<u8>> {
        self.lock()
            .files
            .iter()
            .map(|(path, (_, bytes))| (path.clone(), bytes.clone()))
            .collect()
    }

    /// Ändert eine Datei direkt auf dem Server, etwa über das Webinterface.
    pub fn put(&self, path: &str, bytes: &[u8]) {
        self.lock().store(
            SyncPath::new(path).expect("gültiger Testpfad"),
            bytes.to_vec(),
        );
    }

    /// Alle Ordner auf dem Server.
    pub fn folders(&self) -> BTreeSet<SyncPath> {
        self.lock().folders.clone()
    }

    /// Legt einen Ordner direkt auf dem Server an, etwa über das Webinterface.
    pub fn mkdir(&self, path: &str) {
        self.lock()
            .add_folders(&SyncPath::new(path).expect("gültiger Testpfad"), true);
    }

    /// Benennt einen Ordner direkt auf dem Server um. Das Journal meldet es
    /// wie der Server: Löschen des alten Pfads, dann alles unter dem neuen.
    pub fn rename_folder(&self, from: &str, to: &str) {
        let mut inner = self.lock();
        let below = |path: &SyncPath| path.as_str().starts_with(&format!("{from}/"));
        let moved = |path: &SyncPath| {
            SyncPath::new(format!("{to}{}", &path.as_str()[from.len()..]))
                .expect("gültiger Testpfad")
        };
        let folders: Vec<_> = inner.folders.iter().filter(|p| below(p)).cloned().collect();
        let files: Vec<_> = inner
            .files
            .iter()
            .filter(|(p, _)| below(p))
            .map(|(_, entry)| entry.clone())
            .collect();
        let from = SyncPath::new(from).expect("gültiger Testpfad");
        inner.remove_below(&from);
        inner.journal.push(RemoteChange::Delete(from));
        inner.add_folders(&SyncPath::new(to).expect("gültiger Testpfad"), true);
        for folder in folders {
            inner.add_folders(&moved(&folder), true);
        }
        for (mut file, bytes) in files {
            file.path = moved(&file.path);
            inner.files.insert(file.path.clone(), (file.clone(), bytes));
            inner.journal.push(RemoteChange::Upsert(file));
        }
    }

    /// Löscht eine Datei an der API vorbei (Samba): Das Journal erfährt nichts davon.
    pub fn remove_unjournaled(&self, path: &str) {
        let path = SyncPath::new(path).expect("gültiger Testpfad");
        self.lock().files.remove(&path);
    }

    /// Benennt eine Datei direkt auf dem Server um, etwa über das Webinterface.
    pub fn rename(&self, from: &str, to: &str) {
        let from = SyncPath::new(from).expect("gültiger Testpfad");
        let to = SyncPath::new(to).expect("gültiger Testpfad");
        self.lock()
            .rename(&from, &to)
            .expect("Datei liegt auf dem Server");
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().expect("FakeRemote-Mutex vergiftet")
    }
}

impl Inner {
    fn roll_failure(&mut self) -> Option<FailurePoint> {
        let failures = self.failures.as_mut()?;
        // xorshift64: reicht für Tests und braucht keine Abhängigkeit.
        failures.rng ^= failures.rng << 13;
        failures.rng ^= failures.rng >> 7;
        failures.rng ^= failures.rng << 17;
        let roll = failures.rng % 1000;
        if roll >= failures.per_mille {
            None
        } else if roll % 2 == 0 {
            Some(FailurePoint::Before)
        } else {
            Some(FailurePoint::After)
        }
    }

    /// Legt `path` (mit `include_self`) und fehlende Elternordner an, wie
    /// der Client es vor dem Hochladen tut.
    fn add_folders(&mut self, path: &SyncPath, include_self: bool) {
        let raw = path.as_str();
        let mut ends: Vec<usize> = raw.match_indices('/').map(|(end, _)| end).collect();
        if include_self {
            ends.push(raw.len());
        }
        for end in ends {
            let folder = SyncPath::new(&raw[..end]).expect("Teil eines gültigen Pfads");
            if self.folders.insert(folder.clone()) {
                self.journal.push(RemoteChange::Folder(folder));
            }
        }
    }

    fn remove_below(&mut self, folder: &SyncPath) {
        let prefix = format!("{folder}/");
        self.folders
            .retain(|p| p != folder && !p.as_str().starts_with(&prefix));
        self.files.retain(|p, _| !p.as_str().starts_with(&prefix));
    }

    fn store(&mut self, path: SyncPath, bytes: Vec<u8>) -> RemoteFile {
        self.add_folders(&path, false);
        self.next_rev += 1;
        let file = RemoteFile {
            path: path.clone(),
            rev: Revision(self.next_rev.to_string()),
            size: bytes.len() as u64,
            hash: Some(ContentHash::of_bytes(&bytes)),
        };
        self.files.insert(path, (file.clone(), bytes));
        self.journal.push(RemoteChange::Upsert(file.clone()));
        file
    }

    /// Wie der Server: Löschen am alten, Anlegen am neuen Pfad, Revision bleibt.
    fn rename(&mut self, from: &SyncPath, to: &SyncPath) -> Result<RemoteFile, RemoteError> {
        let (mut file, bytes) = self.files.remove(from).ok_or(RemoteError::NotFound)?;
        self.add_folders(to, false);
        file.path = to.clone();
        self.files.insert(to.clone(), (file.clone(), bytes));
        self.journal.push(RemoteChange::Delete(from.clone()));
        self.journal.push(RemoteChange::Upsert(file.clone()));
        Ok(file)
    }
}

fn unavailable() -> RemoteError {
    RemoteError::Unavailable("vorgetäuschter Netzfehler".into())
}

impl Remote for FakeRemote {
    fn changes_since(&self, cursor: Option<u64>) -> Result<RemoteChanges, RemoteError> {
        let mut inner = self.lock();
        if inner.token_revoked {
            return Err(RemoteError::Unauthorized);
        }
        if inner.roll_failure().is_some() {
            return Err(unavailable());
        }
        if cursor.is_some() && std::mem::take(&mut inner.cursor_expired) {
            return Err(RemoteError::CursorExpired);
        }
        let end = inner.journal.len() as u64;
        let mut changes = match cursor {
            Some(cursor) => RemoteChanges {
                cursor: end,
                changes: inner.journal[cursor as usize..].to_vec(),
                is_full_listing: false,
            },
            None => RemoteChanges {
                cursor: end,
                changes: inner
                    .folders
                    .iter()
                    .map(|folder| RemoteChange::Folder(folder.clone()))
                    .chain(
                        inner
                            .files
                            .values()
                            .map(|(file, _)| RemoteChange::Upsert(file.clone())),
                    )
                    .collect(),
                is_full_listing: true,
            },
        };
        if inner.hide_hashes {
            for change in &mut changes.changes {
                if let RemoteChange::Upsert(file) = change {
                    file.hash = None;
                }
            }
        }
        Ok(changes)
    }

    fn download(&self, path: &SyncPath, out: &mut dyn Write) -> Result<RemoteFile, RemoteError> {
        let mut inner = self.lock();
        if inner.roll_failure().is_some() {
            return Err(unavailable());
        }
        let (file, bytes) = inner.files.get(path).ok_or(RemoteError::NotFound)?;
        let bytes = if inner.corrupt_downloads {
            &bytes[..bytes.len() / 2]
        } else {
            &bytes[..]
        };
        out.write_all(bytes)
            .and_then(|()| out.flush())
            .map_err(|e| RemoteError::Unavailable(e.to_string()))?;
        let hash = if inner.hide_hashes { None } else { file.hash };
        Ok(RemoteFile {
            hash,
            ..file.clone()
        })
    }

    fn upload(
        &self,
        path: &SyncPath,
        content: &mut dyn Read,
        _size: u64,
        expected: Option<&Revision>,
    ) -> Result<RemoteFile, RemoteError> {
        let mut bytes = Vec::new();
        content
            .read_to_end(&mut bytes)
            .map_err(|e| RemoteError::Unavailable(e.to_string()))?;
        let mut inner = self.lock();
        let failure = inner.roll_failure();
        if matches!(failure, Some(FailurePoint::Before)) {
            return Err(unavailable());
        }
        if inner.max_upload.is_some_and(|max| bytes.len() as u64 > max) {
            return Err(RemoteError::TooLarge);
        }
        if inner.storage_full {
            return Err(RemoteError::StorageFull);
        }
        let current = inner.files.get(path).map(|(file, _)| &file.rev);
        if current != expected {
            return Err(RemoteError::Conflict);
        }
        let file = inner.store(path.clone(), bytes);
        if failure.is_some() {
            Err(unavailable())
        } else {
            Ok(file)
        }
    }

    fn delete(&self, path: &SyncPath, expected: &Revision) -> Result<(), RemoteError> {
        let mut inner = self.lock();
        let failure = inner.roll_failure();
        if matches!(failure, Some(FailurePoint::Before)) {
            return Err(unavailable());
        }
        let (file, _) = inner.files.get(path).ok_or(RemoteError::NotFound)?;
        if &file.rev != expected {
            return Err(RemoteError::Conflict);
        }
        inner.files.remove(path);
        inner.journal.push(RemoteChange::Delete(path.clone()));
        if failure.is_some() {
            Err(unavailable())
        } else {
            Ok(())
        }
    }

    fn move_file(
        &self,
        from: &SyncPath,
        to: &SyncPath,
        expected: &Revision,
    ) -> Result<RemoteFile, RemoteError> {
        let mut inner = self.lock();
        let failure = inner.roll_failure();
        if matches!(failure, Some(FailurePoint::Before)) {
            return Err(unavailable());
        }
        let (file, _) = inner.files.get(from).ok_or(RemoteError::NotFound)?;
        if &file.rev != expected || inner.files.contains_key(to) {
            return Err(RemoteError::Conflict);
        }
        let moved = inner.rename(from, to)?;
        if failure.is_some() {
            Err(unavailable())
        } else {
            Ok(moved)
        }
    }

    fn create_folder(&self, path: &SyncPath) -> Result<(), RemoteError> {
        let mut inner = self.lock();
        if inner.roll_failure().is_some() {
            return Err(unavailable());
        }
        let parent = path.as_str().rsplit_once('/').map(|(parent, _)| parent);
        if parent.is_some_and(|p| !inner.folders.iter().any(|f| f.as_str() == p)) {
            return Err(RemoteError::NotFound);
        }
        if inner.folders.contains(path) || inner.files.contains_key(path) {
            return Err(RemoteError::Conflict);
        }
        inner.add_folders(path, true);
        Ok(())
    }

    fn delete_folder(&self, path: &SyncPath) -> Result<(), RemoteError> {
        let mut inner = self.lock();
        if inner.roll_failure().is_some() {
            return Err(unavailable());
        }
        if !inner.folders.contains(path) {
            return Err(RemoteError::NotFound);
        }
        inner.remove_below(path);
        inner.journal.push(RemoteChange::Delete(path.clone()));
        Ok(())
    }
}
