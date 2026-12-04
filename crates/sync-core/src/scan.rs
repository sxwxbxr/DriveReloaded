//! Liest den lokalen Sync-Ordner ein.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::Metadata;
use std::io;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::error::SyncResult;
use crate::hash::ContentHash;
use crate::ignore::is_ignored;
use crate::path::SyncPath;
use crate::state::SyncedFile;

/// Dateien, die jünger sind, werden immer neu eingelesen. Sonst könnte eine
/// Änderung in derselben Zeitstempel-Auflösung unbemerkt bleiben.
const RACY_WINDOW: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalFile {
    pub size: u64,
    pub mtime_ns: i64,
    pub hash: ContentHash,
}

/// Größe und Änderungszeit einer Datei.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileStat {
    pub size: u64,
    pub mtime_ns: i64,
}

impl FileStat {
    pub fn of(metadata: &Metadata) -> io::Result<Self> {
        Ok(Self {
            size: metadata.len(),
            mtime_ns: to_nanos(metadata.modified()?),
        })
    }

    pub fn read(path: &Path) -> io::Result<Self> {
        Self::of(&std::fs::metadata(path)?)
    }
}

/// Inhalt des Sync-Ordners.
#[derive(Debug, Default)]
pub struct LocalTree {
    pub files: BTreeMap<SyncPath, LocalFile>,
    pub dirs: BTreeSet<SyncPath>,
}

/// Alle abzugleichenden Dateien und Ordner unter `root`.
///
/// Die Prüfsumme wird aus `known` übernommen, wenn Größe und Änderungszeit
/// unverändert sind. Symlinks und ignorierte Dateien werden übersprungen,
/// ebenso Namen, die kein gültiges Unicode sind.
pub fn scan(root: &Path, known: &BTreeMap<SyncPath, SyncedFile>) -> SyncResult<LocalTree> {
    let racy_after = to_nanos(SystemTime::now() - RACY_WINDOW);
    let mut tree = LocalTree::default();
    let mut pending_dirs = vec![root.to_path_buf()];
    while let Some(dir) = pending_dirs.pop() {
        for entry in std::fs::read_dir(&dir)? {
            let entry = entry?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                tracing::warn!(path = %entry.path().display(), "Name ist kein gültiges Unicode, wird übersprungen");
                continue;
            };
            if is_ignored(name) {
                continue;
            }
            let file_type = entry.file_type()?;
            if file_type.is_dir() {
                tree.dirs.insert(SyncPath::from_local(root, &entry.path())?);
                pending_dirs.push(entry.path());
            } else if file_type.is_file() {
                let path = SyncPath::from_local(root, &entry.path())?;
                let metadata = entry.metadata()?;
                let stat = FileStat::of(&metadata)?;
                let hash = match hash_source(
                    is_online_only(&metadata),
                    known.get(&path),
                    stat,
                    racy_after,
                ) {
                    HashSource::Known(hash) => hash,
                    HashSource::Read => ContentHash::of_file(&entry.path())?,
                    HashSource::Hydrate => match ContentHash::of_file(&entry.path()) {
                        Ok(hash) => hash,
                        Err(error) => {
                            tracing::warn!(%path, %error, "nur online und nicht abrufbar, übersprungen");
                            continue;
                        }
                    },
                };
                tree.files.insert(
                    path,
                    LocalFile {
                        size: stat.size,
                        mtime_ns: stat.mtime_ns,
                        hash,
                    },
                );
            }
        }
    }
    Ok(tree)
}

enum HashSource {
    Known(ContentHash),
    Read,
    /// Lesen lädt den Inhalt herunter; scheitert das, wird die Datei übergangen.
    Hydrate,
}

/// Woher die Prüfsumme kommt. Eine Datei, deren Inhalt nur online liegt
/// (Platzhalter von „Dateien bei Bedarf“), wird nie gelesen, weil Lesen sie
/// herunterladen würde: Ist sie bekannt, gilt sie als unverändert. Eine
/// unbekannte (etwa lokal umbenannte) wird abgerufen und gelesen, sonst
/// fehlte sie beim Hochladen, während der alte Pfad als gelöscht gilt.
fn hash_source(
    online_only: bool,
    known: Option<&SyncedFile>,
    stat: FileStat,
    racy_after: i64,
) -> HashSource {
    match known {
        Some(known) if online_only => HashSource::Known(known.hash),
        None if online_only => HashSource::Hydrate,
        Some(known)
            if known.size == stat.size
                && known.mtime_ns == stat.mtime_ns
                && stat.mtime_ns < racy_after =>
        {
            HashSource::Known(known.hash)
        }
        _ => HashSource::Read,
    }
}

#[cfg(windows)]
pub(crate) fn is_online_only(metadata: &Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_OFFLINE: u32 = 0x1000;
    const FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS: u32 = 0x0040_0000;
    metadata.file_attributes() & (FILE_ATTRIBUTE_OFFLINE | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS)
        != 0
}

#[cfg(target_os = "macos")]
pub(crate) fn is_online_only(metadata: &Metadata) -> bool {
    use std::os::macos::fs::MetadataExt;
    const SF_DATALESS: u32 = 0x4000_0000;
    metadata.st_flags() & SF_DATALESS != 0
}

#[cfg(not(any(windows, target_os = "macos")))]
pub(crate) fn is_online_only(_metadata: &Metadata) -> bool {
    false
}

fn to_nanos(time: SystemTime) -> i64 {
    match time.duration_since(UNIX_EPOCH) {
        Ok(after) => i64::try_from(after.as_nanos()).unwrap_or(i64::MAX),
        Err(before) => -i64::try_from(before.duration().as_nanos()).unwrap_or(i64::MAX),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::remote::Revision;

    fn path(raw: &str) -> SyncPath {
        SyncPath::new(raw).unwrap()
    }

    #[test]
    fn finds_nested_files_and_skips_ignored_ones() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("Ordner/Unter")).unwrap();
        std::fs::write(dir.path().join("a.txt"), "a").unwrap();
        std::fs::write(dir.path().join("Ordner/Unter/b.txt"), "bb").unwrap();
        std::fs::write(dir.path().join("Ordner/~$b.docx"), "lock").unwrap();

        let tree = scan(dir.path(), &BTreeMap::new()).unwrap();
        let files = tree.files;

        assert_eq!(
            tree.dirs,
            BTreeSet::from([path("Ordner"), path("Ordner/Unter")])
        );
        assert_eq!(
            files.keys().cloned().collect::<Vec<_>>(),
            vec![path("Ordner/Unter/b.txt"), path("a.txt")]
        );
        assert_eq!(
            files[&path("Ordner/Unter/b.txt")].hash,
            ContentHash::of_bytes(b"bb")
        );
        assert_eq!(files[&path("Ordner/Unter/b.txt")].size, 2);
    }

    #[test]
    fn reuses_known_hash_for_unchanged_old_files() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.txt");
        std::fs::write(&file, "neu").unwrap();
        let old = SystemTime::now() - Duration::from_secs(60);
        std::fs::File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(old)
            .unwrap();
        let stat = FileStat::read(&file).unwrap();
        let stale_hash = ContentHash::of_bytes(b"alt");
        let known = BTreeMap::from([(
            path("a.txt"),
            SyncedFile {
                path: path("a.txt"),
                rev: Revision("1".into()),
                hash: stale_hash,
                size: stat.size,
                mtime_ns: stat.mtime_ns,
            },
        )]);

        let files = scan(dir.path(), &known).unwrap().files;

        assert_eq!(
            files[&path("a.txt")].hash,
            stale_hash,
            "unveränderte Datei darf nicht neu eingelesen werden"
        );
    }

    #[test]
    fn rehashes_recently_modified_files() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.txt");
        std::fs::write(&file, "neu").unwrap();
        let stat = FileStat::read(&file).unwrap();
        let known = BTreeMap::from([(
            path("a.txt"),
            SyncedFile {
                path: path("a.txt"),
                rev: Revision("1".into()),
                hash: ContentHash::of_bytes(b"alt"),
                size: stat.size,
                mtime_ns: stat.mtime_ns,
            },
        )]);

        let files = scan(dir.path(), &known).unwrap().files;

        assert_eq!(files[&path("a.txt")].hash, ContentHash::of_bytes(b"neu"));
    }

    #[test]
    fn online_only_files_are_never_read() {
        let known = SyncedFile {
            path: path("a.txt"),
            rev: Revision("r1".into()),
            hash: ContentHash::of_bytes(b"x"),
            size: 1,
            mtime_ns: 5,
        };
        let changed = FileStat {
            size: 99,
            mtime_ns: 7,
        };
        assert!(matches!(
            hash_source(true, Some(&known), changed, i64::MAX),
            HashSource::Known(h) if h == known.hash
        ));
        assert!(matches!(
            hash_source(true, None, changed, i64::MAX),
            HashSource::Hydrate
        ));
        assert!(matches!(
            hash_source(false, Some(&known), changed, i64::MAX),
            HashSource::Read
        ));
    }
}
