//! Dateiablage mit Papierkorb und Versionen.
//! Grundsatz aus dem Plan: der Server löscht nie endgültig. Löschen verschiebt in den
//! Papierkorb, Überschreiben legt die alte Fassung als Version ab.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

use crate::fs;

pub struct Store {
    pub files: PathBuf,
    meta: PathBuf,
    db: Mutex<Connection>,
    /// Zähler für eindeutige Zwischendateien in `meta/tmp`.
    tmp_seq: AtomicU64,
}

#[derive(Debug, Serialize)]
pub struct TrashEntry {
    pub id: i64,
    pub path: String,
    pub is_dir: bool,
    pub deleted_at: i64,
}

#[derive(Debug, Serialize)]
pub struct Version {
    pub id: i64,
    pub size: i64,
    pub created_at: i64,
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

fn db_err(e: rusqlite::Error) -> io::Error {
    io::Error::other(e)
}

impl Store {
    /// `data_dir/files` hält die Nutzerdateien als normale Dateien, `data_dir/meta` Papierkorb, Versionen und Datenbank.
    pub fn open(data_dir: &Path) -> io::Result<Self> {
        let files = data_dir.join("files");
        let meta = data_dir.join("meta");
        // Reste abgebrochener Uploads: gehörten nie zu einer gültigen Fassung, nur der Server schreibt dorthin
        let _ = std::fs::remove_dir_all(meta.join("tmp"));
        for d in [
            &files,
            &meta.join("trash"),
            &meta.join("versions"),
            &meta.join("tmp"),
        ] {
            std::fs::create_dir_all(d)?;
        }
        let conn = Connection::open(meta.join("drive.db")).map_err(db_err)?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             CREATE TABLE IF NOT EXISTS trash (id INTEGER PRIMARY KEY, path TEXT NOT NULL, is_dir INTEGER NOT NULL, deleted_at INTEGER NOT NULL);
             CREATE TABLE IF NOT EXISTS versions (id INTEGER PRIMARY KEY, path TEXT NOT NULL, size INTEGER NOT NULL, created_at INTEGER NOT NULL);
             CREATE INDEX IF NOT EXISTS versions_path ON versions(path);",
        )
        .map_err(db_err)?;
        Ok(Self {
            files,
            meta,
            db: Mutex::new(conn),
            tmp_seq: AtomicU64::new(0),
        })
    }

    /// Eine vergiftete Sperre (ein anderer Aufruf ist mittendrin abgestürzt) wird zum Fehler statt zum Absturz.
    fn lock(&self) -> io::Result<std::sync::MutexGuard<'_, Connection>> {
        self.db
            .lock()
            .map_err(|_| io::Error::other("Datenbanksperre nach Absturz unbrauchbar"))
    }

    fn rel_of(&self, abs: &Path) -> String {
        let root = self
            .files
            .canonicalize()
            .unwrap_or_else(|_| self.files.clone());
        abs.strip_prefix(root)
            .unwrap_or(abs)
            .to_string_lossy()
            .replace('\\', "/")
    }

    /// Verschiebt eine Datei oder einen Ordner in den Papierkorb.
    pub fn trash(&self, rel: &str) -> io::Result<TrashEntry> {
        let abs = fs::resolve(&self.files, rel)?;
        let path = self.rel_of(&abs);
        if path.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Wurzelordner kann nicht gelöscht werden",
            ));
        }
        let is_dir = abs.is_dir();
        let deleted_at = now();
        let db = self.lock()?;
        db.execute(
            "INSERT INTO trash (path, is_dir, deleted_at) VALUES (?1, ?2, ?3)",
            params![path, is_dir, deleted_at],
        )
        .map_err(db_err)?;
        let id = db.last_insert_rowid();
        if let Err(e) = std::fs::rename(&abs, self.meta.join("trash").join(id.to_string())) {
            // Datei ist nicht verschoben worden: Eintrag zurücknehmen, sonst zeigt der Papierkorb etwas, das es nicht gibt
            let _ = db.execute("DELETE FROM trash WHERE id = ?1", [id]);
            return Err(e);
        }
        Ok(TrashEntry {
            id,
            path,
            is_dir,
            deleted_at,
        })
    }

    pub fn list_trash(&self) -> io::Result<Vec<TrashEntry>> {
        let db = self.lock()?;
        let mut stmt = db
            .prepare(
                "SELECT id, path, is_dir, deleted_at FROM trash ORDER BY deleted_at DESC, id DESC",
            )
            .map_err(db_err)?;
        let rows = stmt
            .query_map([], |r| {
                Ok(TrashEntry {
                    id: r.get(0)?,
                    path: r.get(1)?,
                    is_dir: r.get(2)?,
                    deleted_at: r.get(3)?,
                })
            })
            .map_err(db_err)?;
        rows.collect::<Result<_, _>>().map_err(db_err)
    }

    /// Stellt am alten Ort wieder her. Ist der Ort belegt, bekommt die Datei einen freien Namen statt zu überschreiben.
    pub fn restore(&self, id: i64) -> io::Result<String> {
        let db = self.lock()?;
        let path: String = db
            .query_row("SELECT path FROM trash WHERE id = ?1", [id], |r| r.get(0))
            .optional()
            .map_err(db_err)?
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "nicht im Papierkorb"))?;
        let target = free_name(&self.files.join(&path));
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::rename(self.meta.join("trash").join(id.to_string()), &target)?;
        db.execute("DELETE FROM trash WHERE id = ?1", [id])
            .map_err(db_err)?;
        Ok(self.rel_of(&target.canonicalize()?))
    }

    /// Schreibt eine Datei. Eine bestehende Fassung wandert vorher in die Versionen.
    pub fn write(&self, rel: &str, data: &[u8]) -> io::Result<()> {
        let (parent_rel, name) = rel
            .trim_end_matches('/')
            .rsplit_once('/')
            .unwrap_or(("", rel));
        // Vertrauensgrenze: der Name ist ein einzelnes Segment, kein versteckter Pfad (Windows trennt auch mit \)
        if name.is_empty() || name == "." || name == ".." || name.contains(['\\', ':']) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "ungültiger Dateiname",
            ));
        }
        let parent = fs::resolve(&self.files, parent_rel)?;
        let target = parent.join(name);
        if target.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::IsADirectory,
                "Ziel ist ein Ordner",
            ));
        }
        // Erst vollständig in eine eigene Zwischendatei unter meta/ schreiben (gleiche Platte, also atomares rename).
        // Eindeutig je Aufruf, damit gleichzeitige Uploads sich nicht gegenseitig die Datei überschreiben,
        // und ausserhalb von files/, damit keine Nutzerdatei gleichen Namens getroffen wird.
        let seq = self.tmp_seq.fetch_add(1, Ordering::Relaxed);
        let tmp = self.meta.join("tmp").join(seq.to_string());
        if let Err(e) = std::fs::write(&tmp, data) {
            let _ = std::fs::remove_file(&tmp);
            return Err(e);
        }
        // Sperre über die ganze Übernahme: Version ablegen und neue Fassung einsetzen geschieht für
        // gleichzeitige Schreiber nacheinander, jede überschriebene Fassung landet in den Versionen.
        // Das Schreiben der Daten oben läuft bewusst ohne Sperre, sonst blockiert ein grosser Upload alle.
        let db = self.lock()?;
        let result = self.commit_write(&db, &tmp, &target);
        if result.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        result
    }

    /// Setzt `tmp` als `target` ein; eine bestehende Fassung wird vorher Version. Aufrufer hält die DB-Sperre.
    fn commit_write(&self, db: &Connection, tmp: &Path, target: &Path) -> io::Result<()> {
        if target.exists() {
            let path = self.rel_of(target);
            let size = target.metadata()?.len() as i64;
            db.execute(
                "INSERT INTO versions (path, size, created_at) VALUES (?1, ?2, ?3)",
                params![path, size, now()],
            )
            .map_err(db_err)?;
            let id = db.last_insert_rowid();
            if let Err(e) = std::fs::rename(target, self.meta.join("versions").join(id.to_string()))
            {
                let _ = db.execute("DELETE FROM versions WHERE id = ?1", [id]);
                return Err(e);
            }
        }
        std::fs::rename(tmp, target)
    }

    pub fn versions(&self, rel: &str) -> io::Result<Vec<Version>> {
        let path = self.rel_of(&fs::resolve(&self.files, rel)?);
        let db = self.lock()?;
        let mut stmt = db
            .prepare("SELECT id, size, created_at FROM versions WHERE path = ?1 ORDER BY created_at DESC, id DESC")
            .map_err(db_err)?;
        let rows = stmt
            .query_map([path], |r| {
                Ok(Version {
                    id: r.get(0)?,
                    size: r.get(1)?,
                    created_at: r.get(2)?,
                })
            })
            .map_err(db_err)?;
        rows.collect::<Result<_, _>>().map_err(db_err)
    }
}

/// `Bericht.pdf` → `Bericht (2).pdf`, falls belegt.
fn free_name(p: &Path) -> PathBuf {
    if !p.exists() {
        return p.to_path_buf();
    }
    let stem = p.file_stem().unwrap_or_default().to_string_lossy();
    let ext = p
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    (2..)
        .map(|n| p.with_file_name(format!("{stem} ({n}){ext}")))
        .find(|c| !c.exists())
        .expect("unendlicher Zähler findet immer einen freien Namen")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(name: &str) -> Store {
        let dir = std::env::temp_dir().join(format!("dr-store-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Store::open(&dir).unwrap()
    }

    #[test]
    fn trash_and_restore_roundtrip() {
        let s = store("trash");
        s.write("a.txt", b"eins").unwrap();
        std::fs::create_dir(s.files.join("Ordner")).unwrap();
        s.write("Ordner/b.txt", b"zwei").unwrap();

        let e = s.trash("Ordner").unwrap();
        assert!(!s.files.join("Ordner").exists());
        assert_eq!(s.list_trash().unwrap()[0].path, "Ordner");

        // Ort inzwischen neu belegt: Wiederherstellen darf nicht überschreiben
        std::fs::create_dir(s.files.join("Ordner")).unwrap();
        assert_eq!(s.restore(e.id).unwrap(), "Ordner (2)");
        assert_eq!(
            std::fs::read(s.files.join("Ordner (2)/b.txt")).unwrap(),
            b"zwei"
        );
        assert!(s.list_trash().unwrap().is_empty());

        assert_eq!(
            s.trash("").unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
        assert_eq!(
            s.trash("../x").unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
    }

    #[test]
    fn overwrite_keeps_old_version() {
        let s = store("versions");
        s.write("notiz.txt", b"alt").unwrap();
        s.write("notiz.txt", b"neu").unwrap();
        assert_eq!(std::fs::read(s.files.join("notiz.txt")).unwrap(), b"neu");
        let v = s.versions("notiz.txt").unwrap();
        assert_eq!(v.len(), 1);
        assert_eq!(
            std::fs::read(s.meta.join("versions").join(v[0].id.to_string())).unwrap(),
            b"alt"
        );
        assert_eq!(
            s.write("../ausbruch.txt", b"x").unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
        assert_eq!(
            s.write("..\\ausbruch.txt", b"x").unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
    }

    #[test]
    fn user_file_named_like_old_temp_file_survives() {
        let s = store("tmpname");
        s.write(".bericht.txt.upload", b"meins").unwrap();
        s.write("bericht.txt", b"neu").unwrap();
        assert_eq!(
            std::fs::read(s.files.join(".bericht.txt.upload")).unwrap(),
            b"meins"
        );
        assert!(
            std::fs::read_dir(s.meta.join("tmp"))
                .unwrap()
                .next()
                .is_none()
        );
    }

    #[test]
    fn concurrent_writes_never_lose_a_version() {
        let s = std::sync::Arc::new(store("parallel"));
        let writers: Vec<_> = (0..8u8)
            .map(|i| {
                let s = s.clone();
                std::thread::spawn(move || s.write("x.bin", &vec![i; 64 * 1024]).unwrap())
            })
            .collect();
        for w in writers {
            w.join().unwrap();
        }
        // Aktuelle Fassung ist genau eine der geschriebenen, vollständig, nie gemischt
        let current = std::fs::read(s.files.join("x.bin")).unwrap();
        assert_eq!(current.len(), 64 * 1024);
        assert!(current.iter().all(|b| *b == current[0]));
        // Jede überschriebene Fassung liegt als Version vor
        assert_eq!(s.versions("x.bin").unwrap().len(), 7);
    }
}
