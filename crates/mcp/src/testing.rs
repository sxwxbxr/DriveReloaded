//! Ein DriveReloaded-Server im Speicher, für Tests der Werkzeuge ohne Netzwerk.
//! Bildet nur das Verhalten nach, das die Werkzeuge brauchen; der Tresor wird
//! hier bewusst NICHT vom Server gefiltert, damit die Tests die eigene Sperre prüfen.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, MutexGuard};

use crate::api::{
    ApiError, ApiResult, ContentHit, DriveApi, Entry, ErrorKind, ExtractedText, TrashEntry, Version,
};

#[derive(Default)]
struct State {
    /// Pfad → (Inhalt, rev)
    files: BTreeMap<String, (Vec<u8>, u32)>,
    folders: BTreeSet<String>,
    trash: Vec<(TrashEntry, Vec<u8>)>,
    /// Pfad → Text, den der Server aus PDF/Office herauszöge.
    extracted: BTreeMap<String, String>,
}

#[derive(Default)]
pub struct MemoryDrive {
    state: Mutex<State>,
}

impl MemoryDrive {
    pub fn with_files<'a>(files: impl IntoIterator<Item = (&'a str, &'a str)>) -> Self {
        let drive = Self::default();
        {
            let mut state = drive.lock();
            for (path, content) in files {
                state.put(path, content.as_bytes().to_vec());
            }
        }
        drive
    }

    /// Legt einen Papierkorb-Eintrag an, ohne dass es die Datei vorher gab.
    pub fn add_trash(&self, id: i64, path: &str) {
        self.lock().trash.push((
            TrashEntry {
                id,
                path: path.into(),
                is_dir: false,
                deleted_at: 0,
            },
            Vec::new(),
        ));
    }

    /// Text, den `/files/text` für diese (binäre) Datei liefert.
    pub fn set_extracted(&self, path: &str, text: &str) {
        self.lock().extracted.insert(path.into(), text.into());
    }

    pub fn content(&self, path: &str) -> Option<String> {
        self.lock()
            .files
            .get(path)
            .map(|(c, _)| String::from_utf8_lossy(c).into_owned())
    }

    pub fn is_folder(&self, path: &str) -> bool {
        self.lock().folders.contains(path)
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().expect("Testzustand vergiftet")
    }
}

impl State {
    fn put(&mut self, path: &str, content: Vec<u8>) {
        self.add_parents(path);
        let rev = self.files.get(path).map_or(1, |(_, rev)| rev + 1);
        self.files.insert(path.to_owned(), (content, rev));
    }

    fn add_parents(&mut self, path: &str) {
        let mut end = 0;
        while let Some(slash) = path[end..].find('/') {
            end += slash;
            self.folders.insert(path[..end].to_owned());
            end += 1;
        }
    }

    fn entry(&self, path: &str) -> Option<Entry> {
        let name = path.rsplit('/').next().unwrap_or(path).to_owned();
        let vault = path.split('/').next() == Some("Tresor");
        let entry = |is_dir, size, rev: Option<u32>| Entry {
            id: None,
            name,
            is_dir,
            size,
            modified: 0,
            path: Some(path.to_owned()),
            rev: rev.map(|r| r.to_string()),
            mime: None,
            vault,
        };
        if self.folders.contains(path) {
            return Some(entry(true, 0, None));
        }
        self.files
            .get(path)
            .map(|(content, rev)| entry(false, content.len() as u64, Some(*rev)))
    }

    fn all_paths(&self) -> impl Iterator<Item = &String> {
        self.folders.iter().chain(self.files.keys())
    }
}

fn not_found(path: &str) -> ApiError {
    ApiError::new(ErrorKind::NotFound, path)
}

fn is_child(parent: &str, path: &str) -> bool {
    let rest = if parent.is_empty() {
        Some(path)
    } else {
        path.strip_prefix(parent).and_then(|r| r.strip_prefix('/'))
    };
    rest.is_some_and(|r| !r.is_empty() && !r.contains('/'))
}

impl DriveApi for MemoryDrive {
    async fn list(&self, path: &str) -> ApiResult<Vec<Entry>> {
        let state = self.lock();
        if !path.is_empty() && !state.folders.contains(path) {
            return Err(not_found(path));
        }
        Ok(state
            .all_paths()
            .filter(|p| is_child(path, p))
            .filter_map(|p| state.entry(p))
            .collect())
    }

    async fn meta(&self, path: &str) -> ApiResult<Entry> {
        self.lock().entry(path).ok_or_else(|| not_found(path))
    }

    async fn read(&self, path: &str) -> ApiResult<Vec<u8>> {
        self.lock()
            .files
            .get(path)
            .map(|(c, _)| c.clone())
            .ok_or_else(|| not_found(path))
    }

    async fn search(&self, query: &str, limit: usize) -> ApiResult<Vec<Entry>> {
        let state = self.lock();
        let query = query.to_lowercase();
        let hits = state
            .all_paths()
            .filter_map(|p| state.entry(p))
            .filter(|e| e.name.to_lowercase().contains(&query));
        Ok(hits.take(limit).collect())
    }

    async fn text(&self, path: &str) -> ApiResult<ExtractedText> {
        let state = self.lock();
        let (bytes, _) = state.files.get(path).ok_or_else(|| not_found(path))?;
        let text = match state.extracted.get(path) {
            Some(text) => text.clone(),
            None => String::from_utf8(bytes.clone()).map_err(|_| {
                ApiError::new(ErrorKind::InvalidInput, "Dateityp nicht unterstützt")
            })?,
        };
        Ok(ExtractedText {
            text,
            truncated: false,
        })
    }

    async fn search_content(&self, query: &str, limit: usize) -> ApiResult<Vec<ContentHit>> {
        let state = self.lock();
        let query = query.to_lowercase();
        let hits = state
            .extracted
            .iter()
            .filter(|(_, text)| text.to_lowercase().contains(&query))
            .filter_map(|(path, _)| {
                Some(ContentHit {
                    entry: state.entry(path)?,
                    snippet: format!("…«{query}»…"),
                })
            });
        Ok(hits.take(limit).collect())
    }

    async fn recent(&self, limit: usize) -> ApiResult<Vec<Entry>> {
        let state = self.lock();
        Ok(state
            .files
            .keys()
            .filter_map(|p| state.entry(p))
            .take(limit)
            .collect())
    }

    async fn list_trash(&self) -> ApiResult<Vec<TrashEntry>> {
        Ok(self.lock().trash.iter().map(|(e, _)| e.clone()).collect())
    }

    async fn versions(&self, path: &str) -> ApiResult<Vec<Version>> {
        self.lock()
            .files
            .get(path)
            .map(|_| Vec::new())
            .ok_or_else(|| not_found(path))
    }

    async fn write(&self, path: &str, content: Vec<u8>, if_match: Option<&str>) -> ApiResult<()> {
        let mut state = self.lock();
        let current = state.files.get(path).map(|(_, rev)| rev.to_string());
        match (current.as_deref(), if_match) {
            (Some(_), None) => return Err(ApiError::new(ErrorKind::Conflict, path)),
            (Some(rev), Some(expected)) if rev != expected => {
                return Err(ApiError::new(ErrorKind::PreconditionFailed, path));
            }
            (None, Some(_)) => return Err(not_found(path)),
            _ => {}
        }
        state.put(path, content);
        Ok(())
    }

    async fn create_folder(&self, path: &str) -> ApiResult<Entry> {
        let mut state = self.lock();
        state.add_parents(path);
        state.folders.insert(path.to_owned());
        Ok(state.entry(path).expect("gerade angelegt"))
    }

    async fn move_entry(&self, from: &str, to: &str) -> ApiResult<Entry> {
        let mut state = self.lock();
        if state.entry(to).is_some() {
            return Err(ApiError::new(ErrorKind::Conflict, to));
        }
        let (content, _) = state.files.remove(from).ok_or_else(|| not_found(from))?;
        state.put(to, content);
        Ok(state.entry(to).expect("gerade verschoben"))
    }

    async fn trash(&self, path: &str) -> ApiResult<TrashEntry> {
        let mut state = self.lock();
        let (content, _) = state.files.remove(path).ok_or_else(|| not_found(path))?;
        let entry = TrashEntry {
            id: state.trash.len() as i64 + 1,
            path: path.to_owned(),
            is_dir: false,
            deleted_at: 0,
        };
        state.trash.push((entry.clone(), content));
        Ok(entry)
    }

    async fn restore(&self, trash_id: i64) -> ApiResult<String> {
        let mut state = self.lock();
        let index = state
            .trash
            .iter()
            .position(|(e, _)| e.id == trash_id)
            .ok_or_else(|| not_found(&trash_id.to_string()))?;
        let (entry, content) = state.trash.remove(index);
        state.put(&entry.path, content);
        Ok(entry.path)
    }
}
