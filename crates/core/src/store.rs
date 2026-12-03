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

pub(crate) fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

fn db_err(e: rusqlite::Error) -> io::Error {
    io::Error::other(e)
}

/// `if_match` passt nicht zum aktuellen Stand. Steckt in einem `io::Error`, der Server erkennt es per
/// [`is_precondition_failed`] und antwortet mit 412.
#[derive(Debug)]
pub struct PreconditionFailed;

impl std::fmt::Display for PreconditionFailed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Eintrag wurde inzwischen geändert (rev passt nicht)")
    }
}

impl std::error::Error for PreconditionFailed {}

pub fn is_precondition_failed(e: &io::Error) -> bool {
    e.get_ref()
        .is_some_and(|inner| inner.is::<PreconditionFailed>())
}

/// Prüft `if_match` gegen den aktuellen Stand von `abs`; fehlt die Datei, passt keine rev.
/// Vertrauensgrenze: der Name ist ein einzelnes Segment, kein versteckter Pfad (Windows trennt auch mit \).
pub fn check_entry_name(name: &str) -> io::Result<()> {
    if name.is_empty() || name == "." || name == ".." || name.contains(['/', '\\', ':']) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "ungültiger Dateiname",
        ));
    }
    Ok(())
}

fn check_rev(abs: &Path, if_match: Option<&str>) -> io::Result<()> {
    let Some(expected) = if_match else {
        return Ok(());
    };
    let current = fs::entry(abs, String::new()).ok().map(|e| e.rev);
    if current.as_deref() == Some(expected) {
        Ok(())
    } else {
        Err(io::Error::other(PreconditionFailed))
    }
}

/// Ohne `if_match` nur Neuanlage: blindes Überschreiben einer Fassung, die der Client nie gesehen hat, ist ein Konflikt.
fn check_write(target: &Path, if_match: Option<&str>) -> io::Result<()> {
    if if_match.is_none() && target.exists() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "existiert schon; zum Ersetzen if_match mit der aktuellen rev senden",
        ));
    }
    check_rev(target, if_match)
}

/// Stabile id zu einem Pfad, beim ersten Sehen vergeben (auch für Dateien, die über Samba kamen).
/// Liest zuerst, damit wiederholte Listen nichts in die DB schreiben.
// shortcut: id hängt am Pfad; wird eine Datei über Samba gelöscht und neu angelegt, erbt sie die alte id. Mit dem Änderungsjournal ids über Inode/Hash vergeben.
fn id_for(db: &Connection, path: &str) -> io::Result<String> {
    let select = |db: &Connection| {
        db.query_row("SELECT id FROM ids WHERE path = ?1", [path], |r| {
            r.get::<_, i64>(0)
        })
        .optional()
        .map_err(db_err)
    };
    let id = match select(db)? {
        Some(id) => id,
        None => {
            db.execute("INSERT INTO ids (path) VALUES (?1)", [path])
                .map_err(db_err)?;
            db.last_insert_rowid()
        }
    };
    Ok(id.to_string())
}

fn join_rel(parent: &str, name: &str) -> String {
    if parent.is_empty() {
        name.to_owned()
    } else {
        format!("{parent}/{name}")
    }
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
             CREATE INDEX IF NOT EXISTS versions_path ON versions(path);
             CREATE TABLE IF NOT EXISTS ids (id INTEGER PRIMARY KEY AUTOINCREMENT, path TEXT NOT NULL UNIQUE);",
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

    /// Ordnerinhalt mit id und path je Eintrag.
    pub fn list(&self, rel: &str) -> io::Result<Vec<fs::Entry>> {
        let dir = fs::resolve(&self.files, rel)?;
        let base = self.rel_of(&dir);
        let mut entries = fs::list(&dir)?;
        let mut db = self.lock()?;
        // eine Transaktion für alle ids: sonst ein fsync je Eintrag beim ersten Öffnen grosser Ordner
        let tx = db.transaction().map_err(db_err)?;
        for e in &mut entries {
            e.path = join_rel(&base, &e.name);
            e.id = id_for(&tx, &e.path)?;
        }
        tx.commit().map_err(db_err)?;
        Ok(entries)
    }

    /// Ein einzelner Eintrag mit id und path.
    pub fn entry(&self, rel: &str) -> io::Result<fs::Entry> {
        let abs = fs::resolve(&self.files, rel)?;
        let path = self.rel_of(&abs);
        let name = path.rsplit('/').next().unwrap_or_default().to_owned();
        let mut e = fs::entry(&abs, name)?;
        e.id = id_for(&*self.lock()?, &path)?;
        e.path = path;
        Ok(e)
    }

    /// Verschiebt eine Datei oder einen Ordner in den Papierkorb.
    pub fn trash(&self, rel: &str, if_match: Option<&str>) -> io::Result<TrashEntry> {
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
        check_rev(&abs, if_match)?;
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
        // shortcut: ids des Gelöschten verfallen, Wiederherstellen vergibt neue; mit move die ids mitwandern lassen
        db.execute(
            // substr statt LIKE: `_` und `%` in Namen wären sonst Platzhalter
            "DELETE FROM ids WHERE path = ?1 OR substr(path, 1, length(?1) + 1) = ?1 || '/'",
            [&path],
        )
        .map_err(db_err)?;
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
    /// Mit `if_match` nur, wenn die aktuelle Fassung diese rev hat. Gibt den neuen Stand zurück.
    pub fn write(&self, rel: &str, data: &[u8], if_match: Option<&str>) -> io::Result<fs::Entry> {
        let (parent_rel, name) = rel
            .trim_end_matches('/')
            .rsplit_once('/')
            .unwrap_or(("", rel));
        check_entry_name(name)?;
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
        let result =
            check_write(&target, if_match).and_then(|()| self.commit_write(&db, &tmp, &target));
        if let Err(e) = result {
            let _ = std::fs::remove_file(&tmp);
            return Err(e);
        }
        let path = self.rel_of(&target);
        let mut e = fs::entry(&target, name.to_owned())?;
        e.id = id_for(&db, &path)?;
        e.path = path;
        Ok(e)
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
        s.write("a.txt", b"eins", None).unwrap();
        std::fs::create_dir(s.files.join("Ordner")).unwrap();
        s.write("Ordner/b.txt", b"zwei", None).unwrap();

        let e = s.trash("Ordner", None).unwrap();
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
            s.trash("", None).unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
        assert_eq!(
            s.trash("../x", None).unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
    }

    #[test]
    fn overwrite_keeps_old_version() {
        let s = store("versions");
        let alt = s.write("notiz.txt", b"alt", None).unwrap();
        assert_eq!(
            s.write("notiz.txt", b"blind", None).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        s.write("notiz.txt", b"neu", Some(&alt.rev)).unwrap();
        assert_eq!(std::fs::read(s.files.join("notiz.txt")).unwrap(), b"neu");
        let v = s.versions("notiz.txt").unwrap();
        assert_eq!(v.len(), 1);
        assert_eq!(
            std::fs::read(s.meta.join("versions").join(v[0].id.to_string())).unwrap(),
            b"alt"
        );
        assert_eq!(
            s.write("../ausbruch.txt", b"x", None).unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
        assert_eq!(
            s.write("..\\ausbruch.txt", b"x", None).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
    }

    #[test]
    fn user_file_named_like_old_temp_file_survives() {
        let s = store("tmpname");
        s.write(".bericht.txt.upload", b"meins", None).unwrap();
        s.write("bericht.txt", b"neu", None).unwrap();
        let rev = s.entry("bericht.txt").unwrap().rev;
        s.write("bericht.txt", b"neuer", Some(&rev)).unwrap();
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
    fn concurrent_writes_with_same_rev_let_exactly_one_win() {
        let s = std::sync::Arc::new(store("parallel"));
        let rev = s.write("x.bin", &[9; 16], None).unwrap().rev;
        let writers: Vec<_> = (0..8u8)
            .map(|i| {
                let (s, rev) = (s.clone(), rev.clone());
                std::thread::spawn(move || s.write("x.bin", &vec![i; 64 * 1024], Some(&rev)))
            })
            .collect();
        let results: Vec<_> = writers.into_iter().map(|w| w.join().unwrap()).collect();
        // Optimistische Sperre: alle kannten dieselbe Fassung, nur einer darf sie ersetzen
        assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
        assert!(
            results
                .iter()
                .filter_map(|r| r.as_ref().err())
                .all(is_precondition_failed)
        );
        let current = std::fs::read(s.files.join("x.bin")).unwrap();
        assert_eq!(current.len(), 64 * 1024);
        assert!(current.iter().all(|b| *b == current[0]));
        assert_eq!(s.versions("x.bin").unwrap().len(), 1);
        assert!(
            std::fs::read_dir(s.meta.join("tmp"))
                .unwrap()
                .next()
                .is_none()
        );
    }

    #[test]
    fn if_match_guards_overwrite_and_delete() {
        let s = store("ifmatch");
        let first = s.write("plan.txt", b"v1", None).unwrap();
        let err = s.write("plan.txt", b"v2", Some("falsch")).unwrap_err();
        assert!(is_precondition_failed(&err));
        assert_eq!(std::fs::read(s.files.join("plan.txt")).unwrap(), b"v1");
        assert!(
            std::fs::read_dir(s.meta.join("tmp"))
                .unwrap()
                .next()
                .is_none()
        );

        let second = s.write("plan.txt", b"v2", Some(&first.rev)).unwrap();
        assert_ne!(second.rev, first.rev);
        assert_eq!(second.id, first.id, "id bleibt beim Überschreiben");
        assert!(is_precondition_failed(
            &s.trash("plan.txt", Some(&first.rev)).unwrap_err()
        ));
        s.trash("plan.txt", Some(&second.rev)).unwrap();
    }

    #[test]
    fn list_gives_stable_ids_and_paths() {
        let s = store("ids");
        std::fs::create_dir(s.files.join("a_b")).unwrap();
        std::fs::create_dir(s.files.join("axb")).unwrap();
        s.write("axb/c.txt", b"x", None).unwrap();
        let before = s.list("axb").unwrap();
        assert_eq!(before[0].path, "axb/c.txt");
        assert_eq!(before[0].mime.as_deref(), Some("text/plain"));
        // Löschen von a_b darf die ids unter axb nicht treffen (_ ist kein Platzhalter)
        s.trash("a_b", None).unwrap();
        assert_eq!(s.list("axb").unwrap()[0].id, before[0].id);
        assert_eq!(s.entry("axb/c.txt").unwrap().id, before[0].id);
    }

    #[test]
    fn ids_are_never_reused_after_delete() {
        let s = store("noreuse");
        let old = s.write("a.txt", b"x", None).unwrap();
        s.trash("a.txt", None).unwrap();
        // ohne AUTOINCREMENT vergäbe SQLite die eben frei gewordene höchste id erneut
        let new = s.write("b.txt", b"y", None).unwrap();
        assert_ne!(new.id, old.id);
    }
}
