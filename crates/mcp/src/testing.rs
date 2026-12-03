//! Ein DriveReloaded-Server im Speicher, für Tests der Werkzeuge ohne Netzwerk.
//! Bildet nur das Verhalten nach, das die Werkzeuge brauchen; der Tresor wird
//! hier bewusst NICHT vom Server gefiltert, damit die Tests die eigene Sperre prüfen.

use std::collections::{BTreeMap, BTreeSet};

use crate::api::{ApiError, ApiResult, DriveApi, Entry, ErrorKind, TrashEntry, Version};

#[derive(Default)]
pub struct MemoryDrive {
    files: BTreeMap<String, Vec<u8>>,
    folders: BTreeSet<String>,
    pub trash: Vec<TrashEntry>,
}

impl MemoryDrive {
    pub fn with_files<'a>(files: impl IntoIterator<Item = (&'a str, &'a str)>) -> Self {
        let mut drive = Self::default();
        for (path, content) in files {
            drive.add_parents(path);
            drive
                .files
                .insert(path.to_owned(), content.as_bytes().to_vec());
        }
        drive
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
        let entry = |is_dir, size| Entry {
            name,
            is_dir,
            size,
            modified: 0,
            path: Some(path.to_owned()),
            mime: None,
            vault,
        };
        if self.folders.contains(path) {
            return Some(entry(true, 0));
        }
        self.files
            .get(path)
            .map(|content| entry(false, content.len() as u64))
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
        if !path.is_empty() && !self.folders.contains(path) {
            return Err(not_found(path));
        }
        Ok(self
            .all_paths()
            .filter(|p| is_child(path, p))
            .filter_map(|p| self.entry(p))
            .collect())
    }

    async fn meta(&self, path: &str) -> ApiResult<Entry> {
        self.entry(path).ok_or_else(|| not_found(path))
    }

    async fn read(&self, path: &str) -> ApiResult<Vec<u8>> {
        self.files.get(path).cloned().ok_or_else(|| not_found(path))
    }

    async fn search(&self, query: &str, limit: usize) -> ApiResult<Vec<Entry>> {
        let query = query.to_lowercase();
        let hits = self
            .all_paths()
            .filter_map(|p| self.entry(p))
            .filter(|e| e.name.to_lowercase().contains(&query));
        Ok(hits.take(limit).collect())
    }

    async fn recent(&self, limit: usize) -> ApiResult<Vec<Entry>> {
        Ok(self
            .files
            .keys()
            .filter_map(|p| self.entry(p))
            .take(limit)
            .collect())
    }

    async fn list_trash(&self) -> ApiResult<Vec<TrashEntry>> {
        Ok(self.trash.clone())
    }

    async fn versions(&self, path: &str) -> ApiResult<Vec<Version>> {
        self.files
            .get(path)
            .map(|_| Vec::new())
            .ok_or_else(|| not_found(path))
    }
}
