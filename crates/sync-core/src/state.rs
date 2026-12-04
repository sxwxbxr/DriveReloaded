//! Lokale Zustandsdatenbank (SQLite).
//!
//! Sie hält zwei Dinge fest:
//! - `synced`: den letzten gemeinsamen Stand jeder Datei, also was lokal und
//!   auf dem Server zuletzt übereinstimmte.
//! - `remote_pending`: Server-Änderungen, die schon aus dem Journal geholt,
//!   aber noch nicht verarbeitet sind. Sie werden zusammen mit dem Cursor
//!   gespeichert, damit nach einem Abbruch keine Änderung verloren geht.
//! - `synced_dirs` und `remote_dirs`: Ordner im letzten gemeinsamen Stand und
//!   auf dem Server laut Journal, damit auch leere Ordner abgeglichen werden.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::error::SyncResult;
use crate::hash::ContentHash;
use crate::path::SyncPath;
use crate::remote::{RemoteChange, RemoteChanges, RemoteFile, Revision};

const SCHEMA_VERSION: i32 = 2;

const SCHEMA: &str = "
    CREATE TABLE synced (
        path     TEXT PRIMARY KEY,
        rev      TEXT NOT NULL,
        hash     TEXT NOT NULL,
        size     INTEGER NOT NULL,
        mtime_ns INTEGER NOT NULL
    );
    CREATE TABLE remote_pending (
        path TEXT PRIMARY KEY,
        rev  TEXT,
        hash TEXT,
        size INTEGER
    );
    CREATE TABLE meta (
        key   TEXT PRIMARY KEY,
        value TEXT NOT NULL
    );
";

/// Version 2: Ordner. Der Cursor wird verworfen, damit der nächste Abgleich
/// den Vollstand samt aller Server-Ordner holt.
const MIGRATE_TO_2: &str = "
    CREATE TABLE synced_dirs (path TEXT PRIMARY KEY);
    CREATE TABLE remote_dirs (path TEXT PRIMARY KEY);
    DELETE FROM meta WHERE key = 'cursor';
";

const CURSOR_KEY: &str = "cursor";

/// Letzter gemeinsamer Stand einer Datei.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncedFile {
    pub path: SyncPath,
    pub rev: Revision,
    pub hash: ContentHash,
    /// Lokale Größe und Änderungszeit beim Abgleich. Stimmen beide noch,
    /// muss der Scanner die Datei nicht neu einlesen.
    pub size: u64,
    pub mtime_ns: i64,
}

impl SyncedFile {
    pub fn as_remote(&self) -> RemoteFile {
        RemoteFile {
            path: self.path.clone(),
            rev: self.rev.clone(),
            size: self.size,
            hash: Some(self.hash),
        }
    }
}

/// Server-Stand eines Pfads laut Journal; `None` heißt gelöscht.
pub type PendingRemote = BTreeMap<SyncPath, Option<RemoteFile>>;

pub struct StateDb {
    conn: Connection,
}

impl StateDb {
    pub fn open(file: &Path) -> SyncResult<Self> {
        let conn = Connection::open(file)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        Self::init(conn)
    }

    pub fn open_in_memory() -> SyncResult<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> SyncResult<Self> {
        let version: i32 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
        if version == 0 {
            conn.execute_batch(SCHEMA)?;
        }
        if version < 2 {
            conn.execute_batch(MIGRATE_TO_2)?;
            conn.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        }
        Ok(Self { conn })
    }

    pub fn cursor(&self) -> SyncResult<Option<u64>> {
        let value: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM meta WHERE key = ?1",
                [CURSOR_KEY],
                |row| row.get(0),
            )
            .optional()?;
        Ok(value.and_then(|v| v.parse().ok()))
    }

    pub fn synced_files(&self) -> SyncResult<BTreeMap<SyncPath, SyncedFile>> {
        let mut statement = self
            .conn
            .prepare("SELECT path, rev, hash, size, mtime_ns FROM synced")?;
        let rows = statement.query_map([], synced_from_row)?;
        let mut files = BTreeMap::new();
        for file in rows {
            let file = file?;
            files.insert(file.path.clone(), file);
        }
        Ok(files)
    }

    pub fn synced_dirs(&self) -> SyncResult<BTreeSet<SyncPath>> {
        self.dirs("SELECT path FROM synced_dirs")
    }

    pub fn remote_dirs(&self) -> SyncResult<BTreeSet<SyncPath>> {
        self.dirs("SELECT path FROM remote_dirs")
    }

    fn dirs(&self, query: &str) -> SyncResult<BTreeSet<SyncPath>> {
        let mut statement = self.conn.prepare(query)?;
        let rows = statement.query_map([], |row| parse_path(row.get(0)?))?;
        rows.collect::<Result<_, _>>().map_err(Into::into)
    }

    /// Der Ordner gibt es auf beiden Seiten.
    pub fn record_dir(&mut self, path: &SyncPath) -> SyncResult<()> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT OR IGNORE INTO synced_dirs (path) VALUES (?1)",
            [path.as_str()],
        )?;
        tx.execute(
            "INSERT OR IGNORE INTO remote_dirs (path) VALUES (?1)",
            [path.as_str()],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Den Ordner gibt es auf keiner Seite mehr.
    pub fn forget_dir(&mut self, path: &SyncPath) -> SyncResult<()> {
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM synced_dirs WHERE path = ?1", [path.as_str()])?;
        tx.execute("DELETE FROM remote_dirs WHERE path = ?1", [path.as_str()])?;
        tx.commit()?;
        Ok(())
    }

    pub fn pending_remote(&self) -> SyncResult<PendingRemote> {
        let mut statement = self
            .conn
            .prepare("SELECT path, rev, hash, size FROM remote_pending")?;
        let rows = statement.query_map([], pending_from_row)?;
        rows.collect::<Result<_, _>>().map_err(Into::into)
    }

    /// Merkt Server-Änderungen vor und setzt den Cursor, beides atomar.
    pub fn store_remote_changes(&mut self, remote: &RemoteChanges) -> SyncResult<()> {
        let tx = self.conn.transaction()?;
        if remote.is_full_listing {
            // Alles Bekannte gilt als gelöscht, bis die Liste es bestätigt.
            tx.execute("DELETE FROM remote_pending", [])?;
            tx.execute(
                "INSERT INTO remote_pending (path) SELECT path FROM synced",
                [],
            )?;
            tx.execute("DELETE FROM remote_dirs", [])?;
        }
        for change in &remote.changes {
            match change {
                RemoteChange::Upsert(file) => tx.execute(
                    "INSERT OR REPLACE INTO remote_pending (path, rev, hash, size) VALUES (?1, ?2, ?3, ?4)",
                    params![file.path.as_str(), file.rev.0, file.hash.map(ContentHash::to_hex), to_sql_size(file.size)],
                )?,
                // Ein gelöschter Ordner nimmt alle Dateien darunter mit.
                RemoteChange::Folder(path) => tx.execute(
                    "INSERT OR IGNORE INTO remote_dirs (path) VALUES (?1)",
                    [path.as_str()],
                )?,
                RemoteChange::Delete(path) => tx.execute(
                    "DELETE FROM remote_dirs WHERE path = ?1 OR substr(path, 1, length(?1) + 1) = ?1 || '/'",
                    [path.as_str()],
                )? + tx.execute(
                    "INSERT OR REPLACE INTO remote_pending (path, rev, hash, size)
                     SELECT ?1, NULL, NULL, NULL
                     UNION SELECT path, NULL, NULL, NULL FROM synced
                           WHERE substr(path, 1, length(?1) + 1) = ?1 || '/'
                     UNION SELECT path, NULL, NULL, NULL FROM remote_pending
                           WHERE substr(path, 1, length(?1) + 1) = ?1 || '/'",
                    [path.as_str()],
                )?,
            };
        }
        tx.execute(
            "INSERT OR REPLACE INTO meta (key, value) VALUES (?1, ?2)",
            params![CURSOR_KEY, remote.cursor.to_string()],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Hält einen abgeglichenen Stand fest und erledigt die vorgemerkte Server-Änderung.
    pub fn record_synced(&mut self, file: &SyncedFile) -> SyncResult<()> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT OR REPLACE INTO synced (path, rev, hash, size, mtime_ns) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![file.path.as_str(), file.rev.0, file.hash.to_hex(), to_sql_size(file.size), file.mtime_ns],
        )?;
        tx.execute(
            "DELETE FROM remote_pending WHERE path = ?1",
            [file.path.as_str()],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Vergisst einen Pfad, der lokal und auf dem Server nicht mehr existiert.
    pub fn forget(&mut self, path: &SyncPath) -> SyncResult<()> {
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM synced WHERE path = ?1", [path.as_str()])?;
        tx.execute(
            "DELETE FROM remote_pending WHERE path = ?1",
            [path.as_str()],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Die Datei liegt nur noch auf dem Server (Ordner abgewählt). Ihr
    /// Server-Stand bleibt vorgemerkt, eine neuere Änderung hat Vorrang. So
    /// kommt sie bei erneuter Auswahl wieder herunter.
    pub fn unsync(&mut self, path: &SyncPath) -> SyncResult<()> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT OR IGNORE INTO remote_pending (path, rev, hash, size)
             SELECT path, rev, hash, size FROM synced WHERE path = ?1",
            [path.as_str()],
        )?;
        tx.execute("DELETE FROM synced WHERE path = ?1", [path.as_str()])?;
        tx.commit()?;
        Ok(())
    }

    /// Der Ordner ist lokal nicht mehr da, auf dem Server schon.
    pub fn unsync_dir(&mut self, path: &SyncPath) -> SyncResult<()> {
        self.conn
            .execute("DELETE FROM synced_dirs WHERE path = ?1", [path.as_str()])?;
        Ok(())
    }

    /// Verwirft eine vorgemerkte Server-Änderung, die nichts mehr zu tun gibt.
    pub fn clear_pending(&mut self, path: &SyncPath) -> SyncResult<()> {
        self.conn.execute(
            "DELETE FROM remote_pending WHERE path = ?1",
            [path.as_str()],
        )?;
        Ok(())
    }
}

fn to_sql_size(size: u64) -> i64 {
    i64::try_from(size).unwrap_or(i64::MAX)
}

fn parse_path(raw: String) -> rusqlite::Result<SyncPath> {
    SyncPath::new(raw).map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
}

fn parse_hash(hex: &str) -> rusqlite::Result<ContentHash> {
    ContentHash::from_hex(hex).ok_or_else(|| {
        rusqlite::Error::InvalidColumnType(0, "hash".into(), rusqlite::types::Type::Text)
    })
}

fn synced_from_row(row: &Row) -> rusqlite::Result<SyncedFile> {
    let hash: String = row.get(2)?;
    let size: i64 = row.get(3)?;
    Ok(SyncedFile {
        path: parse_path(row.get(0)?)?,
        rev: Revision(row.get(1)?),
        hash: parse_hash(&hash)?,
        size: size.max(0) as u64,
        mtime_ns: row.get(4)?,
    })
}

fn pending_from_row(row: &Row) -> rusqlite::Result<(SyncPath, Option<RemoteFile>)> {
    let path = parse_path(row.get(0)?)?;
    let rev: Option<String> = row.get(1)?;
    let file = match rev {
        None => None,
        Some(rev) => {
            let hash: Option<String> = row.get(2)?;
            let size: i64 = row.get(3)?;
            Some(RemoteFile {
                path: path.clone(),
                rev: Revision(rev),
                size: size.max(0) as u64,
                hash: hash.as_deref().map(parse_hash).transpose()?,
            })
        }
    };
    Ok((path, file))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(raw: &str) -> SyncPath {
        SyncPath::new(raw).unwrap()
    }

    fn synced(raw: &str, rev: &str) -> SyncedFile {
        SyncedFile {
            path: path(raw),
            rev: Revision(rev.into()),
            hash: ContentHash::of_bytes(raw.as_bytes()),
            size: 3,
            mtime_ns: 42,
        }
    }

    fn upsert(raw: &str, rev: &str) -> RemoteChange {
        RemoteChange::Upsert(synced(raw, rev).as_remote())
    }

    #[test]
    fn remote_folders_follow_the_journal() {
        let mut db = StateDb::open_in_memory().unwrap();
        db.store_remote_changes(&RemoteChanges {
            cursor: 1,
            changes: vec![
                RemoteChange::Folder(path("A")),
                RemoteChange::Folder(path("A/B")),
                RemoteChange::Folder(path("AB")),
            ],
            is_full_listing: false,
        })
        .unwrap();
        db.store_remote_changes(&RemoteChanges {
            cursor: 2,
            changes: vec![RemoteChange::Delete(path("A"))],
            is_full_listing: false,
        })
        .unwrap();

        assert_eq!(db.remote_dirs().unwrap(), BTreeSet::from([path("AB")]));
    }

    #[test]
    fn upgrade_from_version_1_fetches_the_full_listing_again() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("state.db");
        let conn = Connection::open(&file).unwrap();
        conn.execute_batch(SCHEMA).unwrap();
        conn.execute("INSERT INTO meta (key, value) VALUES ('cursor', '7')", [])
            .unwrap();
        conn.pragma_update(None, "user_version", 1).unwrap();
        drop(conn);

        let mut db = StateDb::open(&file).unwrap();

        assert_eq!(db.cursor().unwrap(), None);
        db.record_dir(&path("A")).unwrap();
        assert_eq!(db.synced_dirs().unwrap(), BTreeSet::from([path("A")]));
    }

    #[test]
    fn survives_reopening() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("state.db");
        {
            let mut db = StateDb::open(&file).unwrap();
            db.record_synced(&synced("a.txt", "1")).unwrap();
            db.store_remote_changes(&RemoteChanges {
                cursor: 7,
                changes: vec![],
                is_full_listing: false,
            })
            .unwrap();
        }
        let db = StateDb::open(&file).unwrap();
        assert_eq!(db.cursor().unwrap(), Some(7));
        assert_eq!(
            db.synced_files().unwrap()[&path("a.txt")],
            synced("a.txt", "1")
        );
    }

    #[test]
    fn pending_changes_are_stored_with_cursor_and_cleared_when_synced() {
        let mut db = StateDb::open_in_memory().unwrap();
        let changes = RemoteChanges {
            cursor: 3,
            changes: vec![upsert("a.txt", "2"), RemoteChange::Delete(path("b.txt"))],
            is_full_listing: false,
        };
        db.store_remote_changes(&changes).unwrap();

        let pending = db.pending_remote().unwrap();
        assert_eq!(
            pending[&path("a.txt")].as_ref().unwrap().rev,
            Revision("2".into())
        );
        assert_eq!(pending[&path("b.txt")], None);
        assert_eq!(db.cursor().unwrap(), Some(3));

        db.record_synced(&synced("a.txt", "2")).unwrap();
        db.forget(&path("b.txt")).unwrap();
        assert!(db.pending_remote().unwrap().is_empty());
    }

    #[test]
    fn unsync_keeps_the_server_state_but_never_hides_a_newer_change() {
        let mut db = StateDb::open_in_memory().unwrap();
        db.record_synced(&synced("a.txt", "1")).unwrap();
        db.record_synced(&synced("b.txt", "1")).unwrap();
        db.store_remote_changes(&RemoteChanges {
            cursor: 2,
            changes: vec![upsert("b.txt", "2")],
            is_full_listing: false,
        })
        .unwrap();

        db.unsync(&path("a.txt")).unwrap();
        db.unsync(&path("b.txt")).unwrap();

        assert!(db.synced_files().unwrap().is_empty());
        let pending = db.pending_remote().unwrap();
        assert_eq!(
            pending[&path("a.txt")],
            Some(synced("a.txt", "1").as_remote())
        );
        assert_eq!(
            pending[&path("b.txt")].as_ref().unwrap().rev,
            Revision("2".into())
        );
    }

    #[test]
    fn deleting_a_folder_deletes_the_files_below_it() {
        let mut db = StateDb::open_in_memory().unwrap();
        for raw in ["Ordner/a.txt", "Ordner/Unter/b.txt", "Ordnerchen/c.txt"] {
            db.record_synced(&synced(raw, "1")).unwrap();
        }
        let changes = RemoteChanges {
            cursor: 2,
            changes: vec![RemoteChange::Delete(path("Ordner"))],
            is_full_listing: false,
        };
        db.store_remote_changes(&changes).unwrap();

        let deleted: Vec<_> = db.pending_remote().unwrap().into_keys().collect();
        assert_eq!(
            deleted,
            vec![
                path("Ordner"),
                path("Ordner/Unter/b.txt"),
                path("Ordner/a.txt")
            ]
        );
    }

    #[test]
    fn deleting_a_folder_overrides_pending_files_below_it() {
        let mut db = StateDb::open_in_memory().unwrap();
        let changes = RemoteChanges {
            cursor: 2,
            changes: vec![
                upsert("Ordner/neu.txt", "1"),
                RemoteChange::Delete(path("Ordner")),
            ],
            is_full_listing: false,
        };
        db.store_remote_changes(&changes).unwrap();

        assert_eq!(db.pending_remote().unwrap()[&path("Ordner/neu.txt")], None);
    }

    #[test]
    fn full_listing_marks_unlisted_files_as_deleted() {
        let mut db = StateDb::open_in_memory().unwrap();
        db.record_synced(&synced("bleibt.txt", "1")).unwrap();
        db.record_synced(&synced("weg.txt", "1")).unwrap();
        let listing = RemoteChanges {
            cursor: 9,
            changes: vec![upsert("bleibt.txt", "1")],
            is_full_listing: true,
        };
        db.store_remote_changes(&listing).unwrap();

        let pending = db.pending_remote().unwrap();
        assert!(pending[&path("bleibt.txt")].is_some());
        assert_eq!(pending[&path("weg.txt")], None);
    }
}
