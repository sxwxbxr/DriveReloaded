//! Dateiablage mit Papierkorb und Versionen.
//! Grundsatz aus dem Plan: der Server löscht nie endgültig. Löschen verschiebt in den
//! Papierkorb, Überschreiben legt die alte Fassung als Version ab.

use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

use drivereloaded_protocol::{Change, ChangeKind, ChangesPage};

use crate::fs;
use crate::photo;
use crate::text;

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
    /// Name, den der Nutzer der Version gibt
    pub label: Option<String>,
    /// Von einer künftigen automatischen Bereinigung ausgenommen
    pub keep: bool,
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

/// Setzt `id` und, falls zur aktuellen rev gespeichert, `blake3`.
fn fill(db: &Connection, e: &mut fs::Entry) -> io::Result<()> {
    e.id = id_for(db, &e.path)?;
    e.blake3 = db
        .query_row(
            "SELECT blake3 FROM hashes WHERE path = ?1 AND rev = ?2",
            [&e.path, &e.rev],
            |r| r.get(0),
        )
        .optional()
        .map_err(db_err)?;
    Ok(())
}

/// Schlüssel, unter dem ids und Hashes eines Papierkorb-Eintrags liegen. `:` kommt in gültigen Namen nicht vor.
fn trash_key(id: i64) -> String {
    format!(":trash/{id}")
}

/// Hängt ids und Hashes von `from` (und allem darunter) auf `to` um; Reste unter `to` machen Platz.
/// Hängt ids, Hashes und Versionen von `from` (samt allem darunter) nach `to` um; im Aufrufer in einer Transaktion.
fn move_meta(db: &Connection, from: &str, to: &str) -> io::Result<()> {
    // Reste unter dem Ziel (z. B. über Samba gelöscht) machen Platz, sonst bricht UNIQUE
    for table in ["ids", "hashes"] {
        db.execute(&format!("DELETE FROM {table} WHERE {UNDER}"), [to])
            .map_err(db_err)?;
    }
    // Versionen sind Nutzerdaten: nie löschen, nur aus dem Weg hängen, damit sie keiner neuen Datei zugeordnet werden
    db.execute(
        &format!("UPDATE versions SET path = '{ORPHAN}' || path WHERE {UNDER}"),
        [to],
    )
    .map_err(db_err)?;
    for table in ["ids", "hashes", "versions"] {
        db.execute(
            &format!("UPDATE {table} SET path = ?2 || substr(path, length(?1) + 1) WHERE {UNDER}"),
            [from, to],
        )
        .map_err(db_err)?;
    }
    Ok(())
}

fn files_only(all: Vec<(String, String, bool)>) -> impl Iterator<Item = (String, String)> {
    all.into_iter()
        .filter(|(_, _, dir)| !dir)
        .map(|(rel, name, _)| (rel, name))
}

/// `if_match` (`since`) liegt vor dem ältesten aufbewahrten Journal-Eintrag oder nach dem neuesten:
/// der Client muss den Vollstand holen. Der Server antwortet mit 410.
#[derive(Debug)]
pub struct CursorExpired;

impl std::fmt::Display for CursorExpired {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Cursor ist nicht mehr gültig, mit since=0 den Vollstand holen")
    }
}

impl std::error::Error for CursorExpired {}

pub fn is_cursor_expired(e: &io::Error) -> bool {
    e.get_ref().is_some_and(|inner| inner.is::<CursorExpired>())
}

fn change(seq: i64, kind: ChangeKind, e: &fs::Entry) -> Change {
    Change {
        seq,
        id: e.id.clone(),
        path: e.path.clone(),
        kind,
        is_dir: e.is_dir,
        rev: e.rev.clone(),
        size: e.size as i64,
        blake3: e.blake3.clone(),
        modified: e.modified as i64,
    }
}

/// Hält eine Änderung im Journal fest; Aufrufer hält die Sperre.
fn journal(db: &Connection, kind: ChangeKind, e: &fs::Entry) -> io::Result<()> {
    let kind = match kind {
        ChangeKind::Upsert => "upsert",
        ChangeKind::Delete => "delete",
    };
    db.execute(
        "INSERT INTO journal (id, path, kind, is_dir, rev, size, blake3, modified) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![e.id, e.path, kind, e.is_dir, e.rev, e.size as i64, e.blake3, e.modified as i64],
    )
    .map_err(db_err)?;
    // Katalog für /recent sofort nachziehen; Änderungen an der API vorbei holt `reindex_text`
    if let (Ok(id), false) = (e.id.parse::<i64>(), e.is_dir) {
        match kind {
            "upsert" => db.execute(
                "INSERT OR REPLACE INTO catalog (id, modified) VALUES (?1, ?2)",
                params![id, e.modified as i64],
            ),
            _ => db.execute("DELETE FROM catalog WHERE id = ?1", [id]),
        }
        .map_err(db_err)?;
    }
    Ok(())
}

/// Schlüsselpräfix für Versionen, deren Datei es nicht mehr gibt.
const ORPHAN: &str = ":orphan/";

/// Pfad und alles darunter (`?1` = Pfad), ohne LIKE-Platzhalter.
const UNDER: &str = "(path = ?1 OR substr(path, 1, length(?1) + 1) = ?1 || '/')";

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
             CREATE TABLE IF NOT EXISTS ids (id INTEGER PRIMARY KEY AUTOINCREMENT, path TEXT NOT NULL UNIQUE);
             CREATE TABLE IF NOT EXISTS hashes (path TEXT PRIMARY KEY, rev TEXT NOT NULL, blake3 TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS journal (seq INTEGER PRIMARY KEY AUTOINCREMENT, id TEXT NOT NULL, path TEXT NOT NULL, kind TEXT NOT NULL, is_dir INTEGER NOT NULL, rev TEXT NOT NULL, size INTEGER NOT NULL, blake3 TEXT, modified INTEGER NOT NULL);
             CREATE VIRTUAL TABLE IF NOT EXISTS text USING fts5(body, tokenize = 'unicode61 remove_diacritics 2');
             CREATE TABLE IF NOT EXISTS text_state (id INTEGER PRIMARY KEY, rev TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS photo_dates (id INTEGER PRIMARY KEY, rev TEXT NOT NULL, taken_on TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS catalog (id INTEGER PRIMARY KEY, modified INTEGER NOT NULL);
             CREATE INDEX IF NOT EXISTS catalog_modified ON catalog(modified);",
        )
        .map_err(db_err)?;
        // Versionen benennen und behalten; ältere Datenbanken bekommen die Spalten nachgereicht
        if conn.prepare("SELECT label FROM versions LIMIT 0").is_err() {
            conn.execute_batch(
                "BEGIN;
                 ALTER TABLE versions ADD COLUMN label TEXT;
                 ALTER TABLE versions ADD COLUMN keep INTEGER NOT NULL DEFAULT 0;
                 COMMIT;",
            )
            .map_err(db_err)?;
        }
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
            fill(&tx, e)?;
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
        e.path = path;
        fill(&*self.lock()?, &mut e)?;
        Ok(e)
    }

    /// Aktueller Pfad zur stabilen id; `None`, wenn der Eintrag fehlt oder im Papierkorb liegt.
    pub fn path_of(&self, id: &str) -> io::Result<Option<String>> {
        let Ok(id) = id.parse::<i64>() else {
            return Ok(None);
        };
        let path: Option<String> = self
            .lock()?
            .query_row("SELECT path FROM ids WHERE id = ?1", [id], |r| r.get(0))
            .optional()
            .map_err(db_err)?;
        // Papierkorb-Schlüssel beginnen mit `:`; eine id kann auch auf eine an der API vorbei gelöschte Datei zeigen.
        Ok(path.filter(|p| !p.starts_with(':') && fs::resolve(&self.files, p).is_ok()))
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
        let mut db = self.lock()?;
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
        // Ein delete für den ganzen Ordner, der Inhalt gilt als mitgelöscht (Vertrag)
        let gone = fs::Entry {
            id: id_for(&db, &path)?,
            path: path.clone(),
            name: String::new(),
            is_dir,
            size: 0,
            modified: deleted_at as u64,
            rev: String::new(),
            mime: None,
            blake3: None,
        };
        journal(&db, ChangeKind::Delete, &gone)?;
        // ids und Hashes wandern mit in den Papierkorb, damit Wiederherstellen dieselben ids zurückgibt
        let tx = db.transaction().map_err(db_err)?;
        move_meta(&tx, &path, &trash_key(id))?;
        tx.commit().map_err(db_err)?;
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

    /// Löscht Papierkorb-Einträge, die vor `before` (Unix-Sekunden) gelöscht wurden, endgültig; gibt ihre Zahl zurück.
    /// Versionen bleiben als Waisen erhalten, sie sind Nutzerdaten und kein Teil des Papierkorbs.
    pub fn purge_trash(&self, before: i64) -> io::Result<usize> {
        let mut db = self.lock()?;
        let ids: Vec<i64> = db
            .prepare("SELECT id FROM trash WHERE deleted_at < ?1")
            .and_then(|mut st| st.query_map([before], |r| r.get(0))?.collect())
            .map_err(db_err)?;
        for &id in &ids {
            let item = self.meta.join("trash").join(id.to_string());
            // Erst die Platte: scheitert sie, bleibt der Eintrag sichtbar und der nächste Lauf versucht es erneut
            let gone = match std::fs::symlink_metadata(&item) {
                Ok(m) if m.is_dir() => std::fs::remove_dir_all(&item),
                Ok(_) => std::fs::remove_file(&item),
                Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(e),
            };
            gone?;
            let key = trash_key(id);
            let tx = db.transaction().map_err(db_err)?;
            for table in ["ids", "hashes"] {
                tx.execute(&format!("DELETE FROM {table} WHERE {UNDER}"), [&key])
                    .map_err(db_err)?;
            }
            tx.execute(
                &format!("UPDATE versions SET path = '{ORPHAN}' || path WHERE {UNDER}"),
                [&key],
            )
            .map_err(db_err)?;
            tx.execute("DELETE FROM trash WHERE id = ?1", [id])
                .map_err(db_err)?;
            tx.commit().map_err(db_err)?;
        }
        Ok(ids.len())
    }

    /// Macht den Ordner `rel` zum Inhalt der frisch angelegten, leeren Ablage `to` (S10, Ordner → Bibliothek).
    /// Dateien und Versionen ziehen per rename um (gleiche Platte), hier bleibt ein `delete` im Journal.
    /// Ids vergibt `to` neu; der Papierkorb bleibt hier.
    pub fn move_into(&self, rel: &str, to: &Store) -> io::Result<()> {
        let abs = fs::resolve(&self.files, rel)?;
        let path = self.rel_of(&abs);
        if path.is_empty() || !abs.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "nur ein Ordner, nicht die Wurzel",
            ));
        }
        let mut db = self.lock()?;
        let target = to.lock()?;
        // remove_dir scheitert, wenn das Ziel nicht leer ist: so wird nie etwas überschrieben
        std::fs::remove_dir(&to.files)?;
        if let Err(e) = std::fs::rename(&abs, &to.files) {
            std::fs::create_dir_all(&to.files)?;
            return Err(e);
        }
        let prefix = format!("{path}/");
        let versions: Vec<(i64, String, i64, i64, Option<String>, bool)> = {
            let mut stmt = db
                .prepare(&format!(
                    "SELECT id, path, size, created_at, label, keep FROM versions WHERE {UNDER}"
                ))
                .map_err(db_err)?;
            stmt.query_map([&path], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                ))
            })
            .map_err(db_err)?
            .collect::<Result<_, _>>()
            .map_err(db_err)?
        };
        let mut moved = Vec::new();
        for (id, vpath, size, created_at, label, keep) in versions {
            let Some(new_path) = vpath.strip_prefix(&prefix) else {
                continue;
            };
            target
                .execute(
                    "INSERT INTO versions (path, size, created_at, label, keep) VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![new_path, size, created_at, label, keep],
                )
                .map_err(db_err)?;
            let new_id = target.last_insert_rowid();
            let from = self.meta.join("versions").join(id.to_string());
            if std::fs::rename(&from, to.meta.join("versions").join(new_id.to_string())).is_ok() {
                moved.push(id);
            } else {
                // Version bleibt hier (verwaist, nie gelöscht) statt in `to` auf eine fehlende Datei zu zeigen
                let _ = target.execute("DELETE FROM versions WHERE id = ?1", [new_id]);
            }
        }
        drop(target);
        let gone = fs::Entry {
            id: id_for(&db, &path)?,
            path: path.clone(),
            name: String::new(),
            is_dir: true,
            size: 0,
            modified: now() as u64,
            rev: String::new(),
            mime: None,
            blake3: None,
        };
        journal(&db, ChangeKind::Delete, &gone)?;
        let tx = db.transaction().map_err(db_err)?;
        for table in ["ids", "hashes"] {
            tx.execute(&format!("DELETE FROM {table} WHERE {UNDER}"), [&path])
                .map_err(db_err)?;
        }
        for id in moved {
            tx.execute("DELETE FROM versions WHERE id = ?1", [id])
                .map_err(db_err)?;
        }
        tx.execute(
            &format!("UPDATE versions SET path = '{ORPHAN}' || path WHERE {UNDER}"),
            [&path],
        )
        .map_err(db_err)?;
        tx.commit().map_err(db_err)
    }

    /// Stellt am alten Ort wieder her. Ist der Ort belegt, bekommt die Datei einen freien Namen statt zu überschreiben.
    pub fn restore(&self, id: i64) -> io::Result<String> {
        let mut db = self.lock()?;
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
        let target = target.canonicalize()?;
        let restored = self.rel_of(&target);
        let tx = db.transaction().map_err(db_err)?;
        move_meta(&tx, &trash_key(id), &restored)?;
        self.journal_tree(&tx, &target, None)?;
        tx.commit().map_err(db_err)?;
        Ok(restored)
    }

    /// Schreibt eine Datei. Eine bestehende Fassung wandert vorher in die Versionen.
    /// Mit `if_match` nur, wenn die aktuelle Fassung diese rev hat. Gibt den neuen Stand zurück.
    pub fn write(&self, rel: &str, data: &[u8], if_match: Option<&str>) -> io::Result<fs::Entry> {
        self.write_from(rel, data, if_match)
    }

    /// Wie `write`, liest den Inhalt aber als Strom: beliebig grosse Dateien bei kleinem Speicher.
    /// Ein Lesefehler (Abbruch, zu gross) lässt die bestehende Fassung unberührt.
    pub fn write_from(
        &self,
        rel: &str,
        mut src: impl Read,
        if_match: Option<&str>,
    ) -> io::Result<fs::Entry> {
        let target = self.new_target(rel)?;
        if target.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::IsADirectory,
                "Ziel ist ein Ordner",
            ));
        }
        // Erst vollständig in eine eigene Zwischendatei unter meta/ schreiben (gleiche Platte, also atomares rename).
        // Eindeutig je Aufruf, damit gleichzeitige Uploads sich nicht gegenseitig die Datei überschreiben,
        // und ausserhalb von files/, damit keine Nutzerdatei gleichen Namens getroffen wird.
        let tmp = self.tmp_path();
        let copied = (|| {
            let mut out = std::fs::File::create(&tmp)?;
            let mut hasher = blake3::Hasher::new();
            let mut buf = vec![0u8; 256 * 1024];
            loop {
                let n = match src.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => n,
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(e) => return Err(e),
                };
                hasher.update(&buf[..n]);
                out.write_all(&buf[..n])?;
            }
            // erst sicher auf der Platte, dann per rename sichtbar: ein Stromausfall hinterlässt keine leere Datei
            out.sync_all()?;
            Ok(hasher.finalize())
        })();
        let hash = match copied {
            Ok(h) => h.to_hex().to_string(),
            Err(e) => {
                let _ = std::fs::remove_file(&tmp);
                return Err(e);
            }
        };
        self.install(&target, &tmp, &hash, |t| check_write(t, if_match))
    }

    /// Prüft vorab, ob `write` an `rel` gelingen würde (Elternordner, Name, kein Ordner, `if_match`).
    /// Für Uploads in Stücken, damit ein Fehler vor dem ersten Byte kommt statt nach 50 GB.
    pub fn check_write_at(&self, rel: &str, if_match: Option<&str>) -> io::Result<()> {
        let target = self.new_target(rel)?;
        if target.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::IsADirectory,
                "Ziel ist ein Ordner",
            ));
        }
        check_write(&target, if_match)
    }

    /// Wie `write`, übernimmt aber die fertige Datei `src` (gleiche Platte) per rename statt zu kopieren.
    /// Scheitert die Prüfung (`if_match`, Ordner), bleibt `src` unberührt liegen.
    pub fn adopt(
        &self,
        rel: &str,
        src: &Path,
        hash: &str,
        if_match: Option<&str>,
    ) -> io::Result<fs::Entry> {
        let target = self.new_target(rel)?;
        let tmp = self.tmp_path();
        self.install(&target, &tmp, hash, |t| {
            if t.is_dir() {
                return Err(io::Error::new(
                    io::ErrorKind::IsADirectory,
                    "Ziel ist ein Ordner",
                ));
            }
            check_write(t, if_match)?;
            // erst nach bestandener Prüfung und unter der Sperre: sonst ginge der Upload bei 409 verloren
            std::fs::rename(src, &tmp)
        })
    }

    fn tmp_path(&self) -> PathBuf {
        let seq = self.tmp_seq.fetch_add(1, Ordering::Relaxed);
        self.meta.join("tmp").join(seq.to_string())
    }

    /// Setzt die fertige Zwischendatei `tmp` als `target` ein, nachdem `check` unter der Sperre passt.
    fn install(
        &self,
        target: &Path,
        tmp: &Path,
        hash: &str,
        check: impl FnOnce(&Path) -> io::Result<()>,
    ) -> io::Result<fs::Entry> {
        // Sperre über die ganze Übernahme: Version ablegen und neue Fassung einsetzen geschieht für
        // gleichzeitige Schreiber nacheinander, jede überschriebene Fassung landet in den Versionen.
        // Das Schreiben der Daten davor läuft bewusst ohne Sperre, sonst blockiert ein grosser Upload alle.
        let db = self.lock()?;
        let result = check(target).and_then(|()| self.commit_write(&db, tmp, target));
        if let Err(e) = result {
            let _ = std::fs::remove_file(tmp);
            return Err(e);
        }
        let mut e = self.entry_at(target)?;
        db.execute(
            "INSERT OR REPLACE INTO hashes (path, rev, blake3) VALUES (?1, ?2, ?3)",
            params![e.path, e.rev, hash],
        )
        .map_err(db_err)?;
        fill(&db, &mut e)?;
        journal(&db, ChangeKind::Upsert, &e)?;
        Ok(e)
    }

    /// Macht eine Version wieder zur aktuellen Fassung; die jetzige wird dabei selbst Version.
    /// Die Version bleibt erhalten, damit man den Schritt rückgängig machen kann.
    pub fn restore_version(&self, id: i64) -> io::Result<fs::Entry> {
        let path: String = self
            .lock()?
            .query_row("SELECT path FROM versions WHERE id = ?1", [id], |r| {
                r.get(0)
            })
            .optional()
            .map_err(db_err)?
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "Version gibt es nicht"))?;
        let target = self.new_target(&path)?;
        let tmp = self.tmp_path();
        // Versionsdateien ändern sich nie, Kopieren ohne Sperre ist sicher
        let copied =
            std::fs::copy(self.meta.join("versions").join(id.to_string()), &tmp).and_then(|_| {
                let mut h = blake3::Hasher::new();
                h.update_reader(std::fs::File::open(&tmp)?)?;
                Ok(h.finalize())
            });
        let hash = match copied {
            Ok(h) => h.to_hex().to_string(),
            Err(e) => {
                let _ = std::fs::remove_file(&tmp);
                return Err(e);
            }
        };
        self.install(&target, &tmp, &hash, |t| {
            if t.is_dir() {
                return Err(io::Error::new(
                    io::ErrorKind::IsADirectory,
                    "an der Stelle liegt jetzt ein Ordner",
                ));
            }
            Ok(())
        })
    }

    /// upsert für `abs` und, falls Ordner, für alles darin. Liest erst alles, schreibt dann:
    /// ein Lesefehler hinterlässt nie ein halbes Journal. Aufrufer hält die Sperre.
    fn journal_tree(
        &self,
        db: &Connection,
        abs: &Path,
        before: Option<&fs::Entry>,
    ) -> io::Result<()> {
        let mut tree = vec![self.entry_at(abs)?];
        if tree[0].is_dir {
            let base = tree[0].path.clone();
            for (rel, name, _) in fs::walk(abs, true)? {
                let mut e = fs::entry(&abs.join(&rel), name)?;
                e.path = join_rel(&base, &rel);
                tree.push(e);
            }
        }
        if let Some(old) = before {
            journal(db, ChangeKind::Delete, old)?;
        }
        for e in &mut tree {
            fill(db, e)?;
            journal(db, ChangeKind::Upsert, e)?;
        }
        Ok(())
    }

    /// Neuester Journal-Stand (0 = leer); Push vergleicht nur diesen Wert.
    pub fn cursor(&self) -> io::Result<i64> {
        self.lock()?
            .query_row("SELECT COALESCE(MAX(seq), 0) FROM journal", [], |r| {
                r.get(0)
            })
            .map_err(db_err)
    }

    /// Änderungen nach `since`. `since = 0`: Vollstand aller Einträge als upsert, Cursor = neuester Stand.
    // shortcut: Änderungen an der API vorbei (Samba) stehen nicht im Journal, nur im Vollstand; später per Abgleich-Scan nachtragen
    pub fn changes(&self, since: i64, limit: usize) -> io::Result<ChangesPage> {
        let db = self.lock()?;
        let newest: i64 = db
            .query_row("SELECT COALESCE(MAX(seq), 0) FROM journal", [], |r| {
                r.get(0)
            })
            .map_err(db_err)?;
        if since == 0 {
            drop(db);
            // strikt: ein ausgelassener Eintrag sähe für den Client wie gelöscht aus
            let mut items = fs::walk(&self.files, true)?;
            // Ordner vor ihrem Inhalt, wie walk sie liefert; Reihenfolge über Ordner hinweg stabil
            items.sort_by(|a, b| a.0.cmp(&b.0));
            let mut entries = Vec::new();
            for (rel, name, _) in items {
                match fs::entry(&self.files.join(&rel), name) {
                    Ok(mut e) => {
                        e.path = rel;
                        entries.push(e);
                    }
                    // seit dem Durchlauf wirklich verschwunden: fehlt zu Recht
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                    Err(e) => return Err(e),
                }
            }
            let mut db = self.lock()?;
            let tx = db.transaction().map_err(db_err)?;
            for e in &mut entries {
                fill(&tx, e)?;
            }
            tx.commit().map_err(db_err)?;
            let changes = entries
                .iter()
                .map(|e| change(newest, ChangeKind::Upsert, e))
                .collect();
            return Ok(ChangesPage {
                cursor: newest,
                changes,
                more: false,
            });
        }
        if since > newest {
            return Err(io::Error::other(CursorExpired));
        }
        let mut stmt = db
            .prepare(
                "SELECT seq, id, path, kind, is_dir, rev, size, blake3, modified FROM journal WHERE seq > ?1 ORDER BY seq LIMIT ?2",
            )
            .map_err(db_err)?;
        let changes: Vec<Change> = stmt
            .query_map(params![since, limit as i64], |r| {
                Ok(Change {
                    seq: r.get(0)?,
                    id: r.get(1)?,
                    path: r.get(2)?,
                    kind: if r.get::<_, String>(3)? == "delete" {
                        ChangeKind::Delete
                    } else {
                        ChangeKind::Upsert
                    },
                    is_dir: r.get(4)?,
                    rev: r.get(5)?,
                    size: r.get(6)?,
                    blake3: r.get(7)?,
                    modified: r.get(8)?,
                })
            })
            .map_err(db_err)?
            .collect::<Result<_, _>>()
            .map_err(db_err)?;
        let cursor = changes.last().map_or(since, |c| c.seq);
        let more = changes.len() == limit;
        Ok(ChangesPage {
            cursor,
            changes,
            more,
        })
    }

    /// Alle Dateien (keine Ordner), deren Name `q` enthält (ohne Gross/Klein); genaue Treffer zuerst,
    /// dann Namensanfang, dann der Rest, jeweils kürzerer Pfad zuerst.
    pub fn search(&self, q: &str, limit: usize) -> io::Result<Vec<fs::Entry>> {
        let q = q.to_lowercase();
        let mut hits: Vec<_> = files_only(fs::walk(&self.files, false)?)
            .filter(|(_, name)| name.to_lowercase().contains(&q))
            .collect();
        hits.sort_by_key(|(rel, name)| {
            let n = name.to_lowercase();
            (n != q, !n.starts_with(&q), rel.len())
        });
        self.entries(hits.into_iter().take(limit))
    }

    /// Bringt den Volltextindex auf den Stand der Ablage und gibt zurück, wie viele Dateien neu gelesen wurden.
    /// Schlüssel ist die stabile id: Umbenennen und Verschieben brauchen kein neues Lesen.
    pub fn reindex_text(&self) -> io::Result<usize> {
        let all = self.entries(files_only(fs::walk(&self.files, false)?))?;
        self.sync_catalog(&all)?;
        self.sync_photo_dates(&all)?;
        let current: Vec<fs::Entry> = all
            .into_iter()
            .filter(|e| text::supported(&e.name))
            .collect();
        let known: std::collections::HashMap<i64, String> = {
            let db = self.lock()?;
            let mut stmt = db
                .prepare("SELECT id, rev FROM text_state")
                .map_err(db_err)?;
            stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
                .map_err(db_err)?
                .collect::<Result<_, _>>()
                .map_err(db_err)?
        };
        // Weg oder nicht mehr lesbar: aus dem Index
        let live: std::collections::HashSet<i64> =
            current.iter().filter_map(|e| e.id.parse().ok()).collect();
        let gone: Vec<i64> = known
            .keys()
            .filter(|id| !live.contains(id))
            .copied()
            .collect();
        if !gone.is_empty() {
            let mut db = self.lock()?;
            let tx = db.transaction().map_err(db_err)?;
            for id in gone {
                tx.execute("DELETE FROM text WHERE rowid = ?1", [id])
                    .map_err(db_err)?;
                tx.execute("DELETE FROM text_state WHERE id = ?1", [id])
                    .map_err(db_err)?;
            }
            tx.commit().map_err(db_err)?;
        }
        let mut read = 0;
        for e in current {
            let Ok(id) = e.id.parse::<i64>() else {
                continue;
            };
            if known.get(&id) == Some(&e.rev) {
                continue;
            }
            read += 1;
            // Lesen ohne Sperre; eine kaputte Datei landet mit leerem Text im Stand und wird erst bei Änderung neu versucht
            let body = text::extract(&self.files.join(&e.path), &e.name)
                .ok()
                .flatten()
                .unwrap_or_default();
            let mut db = self.lock()?;
            let tx = db.transaction().map_err(db_err)?;
            tx.execute("DELETE FROM text WHERE rowid = ?1", [id])
                .map_err(db_err)?;
            if !body.trim().is_empty() {
                tx.execute(
                    "INSERT INTO text (rowid, body) VALUES (?1, ?2)",
                    params![id, body],
                )
                .map_err(db_err)?;
            }
            tx.execute(
                "INSERT OR REPLACE INTO text_state (id, rev) VALUES (?1, ?2)",
                params![id, e.rev],
            )
            .map_err(db_err)?;
            tx.commit().map_err(db_err)?;
        }
        Ok(read)
    }

    /// Volltextsuche im Inhalt, beste zuerst, je Treffer ein kurzer Ausschnitt mit `«…»` um die Fundstellen.
    /// Jedes Wort muss vorkommen, das letzte auch als Wortanfang (Suche beim Tippen).
    pub fn search_text(&self, q: &str, limit: usize) -> io::Result<Vec<(fs::Entry, String)>> {
        let words: Vec<String> = q
            .split_whitespace()
            // nur Satzzeichen ergäbe eine Phrase ohne Token
            .filter(|w| w.chars().any(char::is_alphanumeric))
            .map(|w| format!("\"{}\"", w.replace('"', "\"\"")))
            .collect();
        let Some(last) = words.last() else {
            return Ok(Vec::new());
        };
        let query = format!("{} {last}*", words[..words.len() - 1].join(" "));
        let hits: Vec<(i64, String)> = {
            let db = self.lock()?;
            let mut stmt = db
                .prepare(
                    "SELECT rowid, snippet(text, 0, '«', '»', '…', 16) FROM text WHERE text MATCH ?1
                     ORDER BY rank LIMIT ?2",
                )
                .map_err(db_err)?;
            stmt.query_map(params![query.trim(), limit as i64], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .map_err(db_err)?
            .collect::<Result<_, _>>()
            .map_err(db_err)?
        };
        let mut out = Vec::new();
        for (id, snippet) in hits {
            // Papierkorb und an der API vorbei Gelöschtes fallen hier heraus
            if let Some(path) = self.path_of(&id.to_string())?
                && let Ok(e) = self.entry(&path)
            {
                out.push((e, snippet));
            }
        }
        Ok(out)
    }

    /// Fotos mit Aufnahmetag aus `photo_dates`, neueste zuerst (Tag, dann Änderungszeit aus dem Katalog).
    /// Den Stand hält der Indexer-Lauf (`reindex_text`). Was seither verschwand, wird hier gleich ausgetragen
    /// und die Seite neu gelesen: eine zu kurze Seite hielte der Client für das Ende.
    pub fn photos(&self, offset: usize, limit: usize) -> io::Result<Vec<(fs::Entry, String)>> {
        loop {
            let rows: Vec<(i64, String)> = {
                let db = self.lock()?;
                let mut stmt = db
                    .prepare(
                        "SELECT p.id, p.taken_on FROM photo_dates p LEFT JOIN catalog c ON c.id = p.id
                         ORDER BY p.taken_on DESC, c.modified DESC, p.id DESC LIMIT ?1 OFFSET ?2",
                    )
                    .map_err(db_err)?;
                stmt.query_map(params![limit as i64, offset as i64], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })
                .map_err(db_err)?
                .collect::<Result<_, _>>()
                .map_err(db_err)?
            };
            let mut out = Vec::new();
            let mut gone = Vec::new();
            for (id, day) in rows {
                match self
                    .path_of(&id.to_string())?
                    .and_then(|p| self.entry(&p).ok())
                {
                    Some(e) => out.push((e, day)),
                    None => gone.push(id),
                }
            }
            if gone.is_empty() {
                return Ok(out);
            }
            // endet: jede Runde trägt mindestens eine Zeile aus
            let mut db = self.lock()?;
            let tx = db.transaction().map_err(db_err)?;
            for id in gone {
                tx.execute("DELETE FROM photo_dates WHERE id = ?1", [id])
                    .map_err(db_err)?;
            }
            tx.commit().map_err(db_err)?;
        }
    }

    /// Aufnahmetage je id und rev merken; EXIF wird nur bei neuen oder geänderten Fotos gelesen, ohne Sperre.
    fn sync_photo_dates(&self, all: &[fs::Entry]) -> io::Result<()> {
        let known: std::collections::HashMap<i64, (String, String)> = {
            let db = self.lock()?;
            let mut stmt = db
                .prepare("SELECT id, rev, taken_on FROM photo_dates")
                .map_err(db_err)?;
            stmt.query_map([], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?))))
                .map_err(db_err)?
                .collect::<Result<_, _>>()
                .map_err(db_err)?
        };
        let mut live = std::collections::HashSet::new();
        let mut fresh = Vec::new();
        for e in all.iter().filter(|e| photo::is_photo(&e.name)) {
            let Ok(id) = e.id.parse::<i64>() else {
                continue;
            };
            live.insert(id);
            if !matches!(known.get(&id), Some((rev, _)) if *rev == e.rev) {
                let day = photo::taken_on(&self.files.join(&e.path))
                    .unwrap_or_else(|| photo::day(e.modified));
                fresh.push((id, e.rev.clone(), day));
            }
        }
        let gone: Vec<i64> = known
            .keys()
            .filter(|id| !live.contains(id))
            .copied()
            .collect();
        if !fresh.is_empty() || !gone.is_empty() {
            let mut db = self.lock()?;
            let tx = db.transaction().map_err(db_err)?;
            for (id, rev, day) in fresh {
                tx.execute(
                    "INSERT OR REPLACE INTO photo_dates (id, rev, taken_on) VALUES (?1, ?2, ?3)",
                    params![id, rev, day],
                )
                .map_err(db_err)?;
            }
            for id in gone {
                tx.execute("DELETE FROM photo_dates WHERE id = ?1", [id])
                    .map_err(db_err)?;
            }
            tx.commit().map_err(db_err)?;
        }
        Ok(())
    }

    /// Katalog (id → Änderungszeit) auf den Stand eines Durchlaufs bringen; schreibt nur Abweichungen.
    fn sync_catalog(&self, all: &[fs::Entry]) -> io::Result<()> {
        let mut db = self.lock()?;
        let known: std::collections::HashMap<i64, i64> = {
            let mut stmt = db
                .prepare("SELECT id, modified FROM catalog")
                .map_err(db_err)?;
            stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
                .map_err(db_err)?
                .collect::<Result<_, _>>()
                .map_err(db_err)?
        };
        let live: std::collections::HashMap<i64, i64> = all
            .iter()
            .filter_map(|e| Some((e.id.parse().ok()?, e.modified as i64)))
            .collect();
        let tx = db.transaction().map_err(db_err)?;
        for (id, modified) in &live {
            if known.get(id) != Some(modified) {
                tx.execute(
                    "INSERT OR REPLACE INTO catalog (id, modified) VALUES (?1, ?2)",
                    params![id, modified],
                )
                .map_err(db_err)?;
            }
        }
        for id in known.keys().filter(|id| !live.contains_key(id)) {
            tx.execute("DELETE FROM catalog WHERE id = ?1", [id])
                .map_err(db_err)?;
        }
        tx.commit().map_err(db_err)
    }

    /// Zuletzt geänderte Dateien aus dem Katalog; was seit dem letzten Lauf verschwand, fällt heraus.
    pub fn recent(&self, limit: usize) -> io::Result<Vec<fs::Entry>> {
        let empty: bool = self
            .lock()?
            .query_row("SELECT NOT EXISTS (SELECT 1 FROM catalog)", [], |r| {
                r.get(0)
            })
            .map_err(db_err)?;
        if empty {
            // noch nie indexiert (oder wirklich leer, dann ist der Durchlauf billig)
            return self.recent_scan(limit);
        }
        let mut out = Vec::new();
        let mut offset = 0;
        while out.len() < limit {
            let ids: Vec<i64> = {
                let db = self.lock()?;
                let mut stmt = db
                    .prepare(
                        "SELECT id FROM catalog ORDER BY modified DESC, id DESC LIMIT ?1 OFFSET ?2",
                    )
                    .map_err(db_err)?;
                stmt.query_map(params![limit as i64, offset as i64], |r| r.get(0))
                    .map_err(db_err)?
                    .collect::<Result<_, _>>()
                    .map_err(db_err)?
            };
            if ids.is_empty() {
                break;
            }
            offset += ids.len();
            for id in ids {
                if out.len() < limit
                    && let Some(path) = self.path_of(&id.to_string())?
                    && let Ok(e) = self.entry(&path)
                {
                    out.push(e);
                }
            }
        }
        Ok(out)
    }

    fn recent_scan(&self, limit: usize) -> io::Result<Vec<fs::Entry>> {
        // erst nur Zeitstempel holen, sortieren und kürzen; volle Einträge (mit ids unter der Sperre) nur für die Treffer
        let mut stamped: Vec<_> = files_only(fs::walk(&self.files, false)?)
            .filter_map(|(rel, name)| {
                let modified = std::fs::metadata(self.files.join(&rel))
                    .and_then(|m| m.modified())
                    .ok()?;
                Some((modified, rel, name))
            })
            .collect();
        stamped.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        self.entries(
            stamped
                .into_iter()
                .take(limit)
                .map(|(_, rel, name)| (rel, name)),
        )
    }

    /// Volle Einträge zu (relativer Pfad, Name), in einer Transaktion für die ids.
    fn entries(&self, items: impl Iterator<Item = (String, String)>) -> io::Result<Vec<fs::Entry>> {
        let mut out = Vec::new();
        for (rel, name) in items {
            // Datei kann seit dem Durchlauf verschwunden sein: weglassen statt Fehler
            if let Ok(mut e) = fs::entry(&self.files.join(&rel), name) {
                e.path = rel;
                out.push(e);
            }
        }
        let mut db = self.lock()?;
        let tx = db.transaction().map_err(db_err)?;
        for e in &mut out {
            fill(&tx, e)?;
        }
        tx.commit().map_err(db_err)?;
        Ok(out)
    }

    /// Eintrag zu einem schon aufgelösten Pfad, ohne id (Aufrufer hält meist schon die Sperre).
    fn entry_at(&self, abs: &Path) -> io::Result<fs::Entry> {
        let path = self.rel_of(abs);
        let name = path.rsplit('/').next().unwrap_or_default().to_owned();
        let mut e = fs::entry(abs, name)?;
        e.path = path;
        Ok(e)
    }

    /// Ziel für einen neuen Eintrag: Elternordner muss existieren, der Name ist ein einzelnes
    /// gültiges Segment und auf oberster Ebene nicht `@…`/`~…` (reserviert für Bibliotheken/Geteiltes).
    fn new_target(&self, rel: &str) -> io::Result<PathBuf> {
        let rel = rel.trim_end_matches('/');
        let (parent_rel, name) = rel.rsplit_once('/').unwrap_or(("", rel));
        // Vertrauensgrenze: der Name ist ein einzelnes Segment, kein versteckter Pfad
        check_entry_name(name)?;
        let parent = fs::resolve(&self.files, parent_rel)?;
        if self.rel_of(&parent).is_empty() && name.starts_with(['@', '~']) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Namen mit @ oder ~ sind auf oberster Ebene reserviert",
            ));
        }
        Ok(parent.join(name))
    }

    /// Legt einen Ordner an; existiert der Pfad schon → `AlreadyExists`.
    pub fn create_folder(&self, rel: &str) -> io::Result<fs::Entry> {
        let target = self.new_target(rel)?;
        // unter der Sperre: sonst könnte ein gleichzeitiges rename den neuen, leeren Ordner ersetzen
        let db = self.lock()?;
        std::fs::create_dir(&target)?;
        let mut e = self.entry_at(&target)?;
        fill(&db, &mut e)?;
        journal(&db, ChangeKind::Upsert, &e)?;
        Ok(e)
    }

    /// Verschiebt oder benennt um. id, Versionen und Hash wandern mit, auch für alles in einem Ordner.
    pub fn rename(&self, from: &str, to: &str, if_match: Option<&str>) -> io::Result<fs::Entry> {
        let src = fs::resolve(&self.files, from)?;
        let from_path = self.rel_of(&src);
        if from_path.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Wurzelordner kann nicht verschoben werden",
            ));
        }
        let dst = self.new_target(to)?;
        let mut db = self.lock()?;
        check_rev(&src, if_match)?;
        // unter der Sperre prüfen: rename würde unter Linux eine Zieldatei still ersetzen
        if dst.exists() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "Ziel existiert schon",
            ));
        }
        if dst.starts_with(&src) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Ordner kann nicht in sich selbst verschoben werden",
            ));
        }
        // Vorab alles lesbar? Sonst könnte das Journal nach dem Verschieben nicht vollständig werden
        if src.is_dir() {
            fs::walk(&src, true)?;
        }
        let mut old = self.entry_at(&src)?;
        fill(&db, &mut old)?;
        std::fs::rename(&src, &dst)?;
        let to_path = self.rel_of(&dst);
        let moved = (|| {
            let tx = db.transaction().map_err(db_err)?;
            move_meta(&tx, &from_path, &to_path)?;
            tx.commit().map_err(db_err)
        })();
        if let Err(e) = moved {
            // Platte und Datenbank sollen zusammenpassen: Verschiebung zurücknehmen
            return Err(match std::fs::rename(&dst, &src) {
                Ok(()) => e,
                // beides im Fehler, damit der Server es protokolliert: Platte und DB passen jetzt nicht zusammen
                Err(back) => io::Error::other(format!(
                    "DB-Fehler beim Verschieben ({e}), Zurücknehmen gescheitert ({back}): {to_path} prüfen"
                )),
            });
        }
        // Vertrag: delete für den alten Pfad, dann upserts für alles am neuen Ort (gleiche ids)
        self.journal_tree(&db, &dst, Some(&old))?;
        let mut e = self.entry_at(&dst)?;
        fill(&db, &mut e)?;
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
            .prepare(&format!(
                "{VERSION_COLS} WHERE path = ?1 ORDER BY created_at DESC, id DESC"
            ))
            .map_err(db_err)?;
        let rows = stmt.query_map([path], version_row).map_err(db_err)?;
        rows.collect::<Result<_, _>>().map_err(db_err)
    }

    /// Name setzen (`Some("")` entfernt ihn) und/oder behalten; `None` lässt das Feld, wie es ist.
    pub fn update_version(
        &self,
        id: i64,
        label: Option<&str>,
        keep: Option<bool>,
    ) -> io::Result<Version> {
        let label = label.map(str::trim);
        if label.is_some_and(|l| l.chars().count() > 200) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Name höchstens 200 Zeichen",
            ));
        }
        let db = self.lock()?;
        let n = db
            .execute(
                "UPDATE versions SET label = CASE WHEN ?2 THEN NULLIF(?3, '') ELSE label END,
                 keep = COALESCE(?4, keep) WHERE id = ?1 AND path NOT LIKE ':%'",
                params![id, label.is_some(), label, keep],
            )
            .map_err(db_err)?;
        if n == 0 {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "Version gibt es nicht",
            ));
        }
        db.query_row(&format!("{VERSION_COLS} WHERE id = ?1"), [id], version_row)
            .map_err(db_err)
    }
}

const VERSION_COLS: &str = "SELECT id, size, created_at, label, keep FROM versions";

fn version_row(r: &rusqlite::Row) -> rusqlite::Result<Version> {
    Ok(Version {
        id: r.get(0)?,
        size: r.get(1)?,
        created_at: r.get(2)?,
        label: r.get(3)?,
        keep: r.get(4)?,
    })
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

    #[test]
    fn path_of_follows_rename_and_hides_trash() {
        let dir = std::env::temp_dir().join(format!("dr-store-path-of-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let s = Store::open(&dir).unwrap();
        let id = s.write("a.txt", b"x", None).unwrap().id;
        assert_eq!(s.path_of(&id).unwrap().as_deref(), Some("a.txt"));
        s.rename("a.txt", "b.txt", None).unwrap();
        assert_eq!(s.path_of(&id).unwrap().as_deref(), Some("b.txt"));
        s.trash("b.txt", None).unwrap();
        assert_eq!(s.path_of(&id).unwrap(), None);
        assert_eq!(s.path_of("kein-id").unwrap(), None);
    }

    fn store(name: &str) -> Store {
        let dir = std::env::temp_dir().join(format!("dr-store-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Store::open(&dir).unwrap()
    }

    #[test]
    fn purge_trash_removes_only_old_entries_and_keeps_versions() {
        let s = store("purge");
        let first = s.write("alt.txt", b"1", None).unwrap();
        s.write("alt.txt", b"2", Some(&first.rev)).unwrap();
        std::fs::create_dir_all(s.files.join("Ordner/sub")).unwrap();
        std::fs::write(s.files.join("Ordner/sub/x.txt"), b"x").unwrap();
        s.write("neu.txt", b"n", None).unwrap();
        let old = s.trash("alt.txt", None).unwrap();
        let dir = s.trash("Ordner", None).unwrap();
        let new = s.trash("neu.txt", None).unwrap();
        let cutoff = new.deleted_at;
        s.lock()
            .unwrap()
            .execute(
                "UPDATE trash SET deleted_at = ?1 WHERE id IN (?2, ?3)",
                params![cutoff - 1, old.id, dir.id],
            )
            .unwrap();

        assert_eq!(s.purge_trash(cutoff).unwrap(), 2);
        let left = s.list_trash().unwrap();
        assert_eq!((left.len(), left[0].id), (1, new.id));
        assert!(!s.meta.join("trash").join(old.id.to_string()).exists());
        assert!(!s.meta.join("trash").join(dir.id.to_string()).exists());
        assert!(s.meta.join("trash").join(new.id.to_string()).exists());
        // Die Version von alt.txt bleibt als Waise, nichts zeigt mehr auf den gelöschten Schlüssel
        let db = s.lock().unwrap();
        let orphans: i64 = db
            .query_row(
                "SELECT COUNT(*) FROM versions WHERE path LIKE ':orphan/:trash/%'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let stale: i64 = db
            .query_row(
                "SELECT COUNT(*) FROM ids WHERE path = ?1 OR path = ?2",
                [trash_key(old.id), trash_key(dir.id)],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!((orphans, stale), (1, 0));
        drop(db);
        assert_eq!(s.purge_trash(cutoff).unwrap(), 0);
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
        // benennen und behalten, Name wieder entfernen
        let id = v[0].id;
        let u = s
            .update_version(id, Some(" Entwurf 1 "), Some(true))
            .unwrap();
        assert_eq!((u.label.as_deref(), u.keep), (Some("Entwurf 1"), true));
        let u = s.update_version(id, None, Some(false)).unwrap();
        assert_eq!((u.label.as_deref(), u.keep), (Some("Entwurf 1"), false));
        assert_eq!(s.update_version(id, Some(""), None).unwrap().label, None);
        assert_eq!(
            s.update_version(id + 99, None, Some(true))
                .unwrap_err()
                .kind(),
            io::ErrorKind::NotFound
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

    #[test]
    fn write_stores_blake3_for_the_current_rev_only() {
        let s = store("blake3");
        let e = s.write("h.txt", b"hallo", None).unwrap();
        assert_eq!(
            e.blake3.as_deref(),
            Some(blake3::hash(b"hallo").to_hex().as_str())
        );
        // Änderung an der Datei vorbei (z. B. Samba): alter Hash darf nicht mehr gelten
        std::thread::sleep(std::time::Duration::from_millis(10));
        std::fs::write(s.files.join("h.txt"), b"anders").unwrap();
        assert_eq!(s.entry("h.txt").unwrap().blake3, None);
    }

    #[test]
    fn folders_and_reserved_names() {
        let s = store("folders");
        let f = s.create_folder("Fotos").unwrap();
        assert!(f.is_dir && f.mime.is_none());
        assert_eq!(
            s.create_folder("Fotos").unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(
            s.create_folder("fehlt/x").unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        for reserved in ["@Bibliothek", "~jemand"] {
            assert_eq!(
                s.create_folder(reserved).unwrap_err().kind(),
                io::ErrorKind::InvalidInput
            );
            assert_eq!(
                s.write(reserved, b"x", None).unwrap_err().kind(),
                io::ErrorKind::InvalidInput
            );
        }
        // nur oberste Ebene ist reserviert
        s.create_folder("Fotos/@ok").unwrap();
    }

    #[test]
    fn adopt_keeps_the_upload_when_the_check_fails() {
        let s = store("adopt");
        let src = s.files.parent().unwrap().join("upload.bin");
        std::fs::write(&src, b"gross").unwrap();
        let hash = blake3::hash(b"gross").to_hex().to_string();
        s.write("a.bin", b"alt", None).unwrap();

        // ohne if_match auf bestehende Datei: 409, der Upload bleibt liegen
        assert!(s.check_write_at("a.bin", None).is_err());
        assert!(s.adopt("a.bin", &src, &hash, None).is_err());
        assert!(src.exists());

        let rev = s.entry("a.bin").unwrap().rev;
        let e = s.adopt("a.bin", &src, &hash, Some(&rev)).unwrap();
        assert!(!src.exists());
        assert_eq!(e.blake3.as_deref(), Some(hash.as_str()));
        assert_eq!(std::fs::read(s.files.join("a.bin")).unwrap(), b"gross");
        assert_eq!(s.versions("a.bin").unwrap().len(), 1);
    }

    #[test]
    fn versions_follow_trash_and_never_attach_to_a_new_file() {
        let s = store("versionen-papierkorb");
        let e = s.write("doc.txt", b"1", None).unwrap();
        s.write("doc.txt", b"2", Some(&e.rev)).unwrap();
        let rev = s.entry("doc.txt").unwrap().rev;
        let trashed = s.trash("doc.txt", Some(&rev)).unwrap();
        s.write("doc.txt", b"neu", None).unwrap();
        assert!(s.versions("doc.txt").unwrap().is_empty(), "fremde Historie");
        let restored = s.restore(trashed.id).unwrap();
        assert_ne!(restored, "doc.txt");
        assert_eq!(s.versions(&restored).unwrap().len(), 1);
    }

    #[test]
    fn move_parks_stale_versions_at_target_instead_of_deleting() {
        let s = store("versionen-ziel");
        for name in ["a.txt", "b.txt"] {
            let e = s.write(name, b"1", None).unwrap();
            s.write(name, b"2", Some(&e.rev)).unwrap();
        }
        std::fs::remove_file(s.files.join("b.txt")).unwrap(); // z. B. über Samba gelöscht
        s.rename("a.txt", "b.txt", None).unwrap();
        assert_eq!(s.versions("b.txt").unwrap().len(), 1);
        let parked: i64 = s
            .lock()
            .unwrap()
            .query_row(
                "SELECT count(*) FROM versions WHERE path = ':orphan/b.txt'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(parked, 1);
    }

    #[test]
    fn rename_moves_ids_versions_and_hashes_with_folder() {
        let s = store("rename");
        s.create_folder("Alt").unwrap();
        let v1 = s.write("Alt/a.txt", b"v1", None).unwrap();
        let v2 = s.write("Alt/a.txt", b"v2", Some(&v1.rev)).unwrap();
        let folder_id = s.entry("Alt").unwrap().id;

        let moved = s.rename("Alt", "Neu", None).unwrap();
        assert_eq!(moved.id, folder_id);
        let a = s.entry("Neu/a.txt").unwrap();
        assert_eq!(a.id, v2.id);
        assert_eq!(a.blake3, v2.blake3);
        assert_eq!(s.versions("Neu/a.txt").unwrap().len(), 1);
        assert!(!s.files.join("Alt").exists());

        s.create_folder("Ziel").unwrap();
        assert_eq!(
            s.rename("Neu", "Ziel", None).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(
            s.rename("Neu", "Neu/innen", None).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
        assert!(is_precondition_failed(
            &s.rename("Neu/a.txt", "b.txt", Some("alt")).unwrap_err()
        ));
        assert_eq!(
            s.rename("", "x", None).unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
    }

    #[test]
    fn restore_version_makes_old_content_current_and_keeps_history() {
        let s = store("vrestore");
        let v1 = s.write("t.txt", b"eins", None).unwrap();
        s.write("t.txt", b"zwei", Some(&v1.rev)).unwrap();
        let old = s.versions("t.txt").unwrap()[0].id;

        let e = s.restore_version(old).unwrap();
        assert_eq!(std::fs::read(s.files.join("t.txt")).unwrap(), b"eins");
        assert_eq!(
            e.blake3.as_deref(),
            Some(blake3::hash(b"eins").to_hex().as_str())
        );
        assert_eq!(e.id, v1.id);
        // "zwei" ist jetzt Version, "eins" bleibt als Version erhalten
        assert_eq!(s.versions("t.txt").unwrap().len(), 2);
        assert_eq!(
            s.restore_version(9999).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
    }

    #[test]
    fn folder_moves_into_an_empty_store_with_versions() {
        let s = store("umwandeln");
        let lib = store("umwandeln-ziel");
        s.create_folder("Verein").unwrap();
        s.write("Verein/Protokoll.txt", b"v1", None).unwrap();
        let rev = s.entry("Verein/Protokoll.txt").unwrap().rev;
        s.write("Verein/Protokoll.txt", b"v2", Some(&rev)).unwrap();
        s.write("bleibt.txt", b"x", None).unwrap();
        let since = s.changes(0, 1).unwrap().cursor;
        assert!(s.move_into("", &lib).is_err(), "nie die Wurzel");
        assert!(s.move_into("bleibt.txt", &lib).is_err(), "nur Ordner");

        s.move_into("Verein", &lib).unwrap();
        assert!(s.entry("Verein").is_err());
        assert!(s.entry("bleibt.txt").is_ok());
        let page = s.changes(since, 10).unwrap();
        assert_eq!(page.changes.len(), 1);
        assert_eq!(page.changes[0].path, "Verein");
        let left: i64 = s
            .lock()
            .unwrap()
            .query_row("SELECT COUNT(*) FROM versions", [], |r| r.get(0))
            .unwrap();
        assert_eq!(left, 0, "Versionen sind mitgezogen");

        assert_eq!(
            std::fs::read(lib.files.join("Protokoll.txt")).unwrap(),
            b"v2"
        );
        let v = lib.versions("Protokoll.txt").unwrap();
        assert_eq!(v.len(), 1);
        lib.restore_version(v[0].id).unwrap();
        assert_eq!(
            std::fs::read(lib.files.join("Protokoll.txt")).unwrap(),
            b"v1"
        );
    }

    #[test]
    fn photos_take_exif_day_else_modified_newest_first() {
        let s = store("fotos");
        // kleinstes JPEG mit EXIF DateTimeOriginal 2019:07:14 (TIFF big-endian, IFD0 → Exif-IFD)
        let mut tiff = b"MM\0*\0\0\0\x08".to_vec();
        tiff.extend([0, 1, 0x87, 0x69, 0, 4, 0, 0, 0, 1, 0, 0, 0, 26, 0, 0, 0, 0]);
        tiff.extend([0, 1, 0x90, 0x03, 0, 2, 0, 0, 0, 20, 0, 0, 0, 44, 0, 0, 0, 0]);
        tiff.extend(b"2019:07:14 10:00:00\0");
        let mut jpg = vec![0xFF, 0xD8, 0xFF, 0xE1, 0, (tiff.len() + 8) as u8];
        jpg.extend(b"Exif\0\0");
        jpg.extend(&tiff);
        jpg.extend([0xFF, 0xD9]);
        s.write("strand.jpg", &jpg, None).unwrap();
        s.write("heute.png", b"kein exif", None).unwrap();
        s.write("notiz.txt", b"x", None).unwrap();

        let list = |s: &Store| -> Vec<(String, String)> {
            s.photos(0, 10)
                .unwrap()
                .into_iter()
                .map(|(e, d)| (e.path, d))
                .collect()
        };
        assert!(list(&s).is_empty(), "erst nach dem Indexer-Lauf");
        s.reindex_text().unwrap();
        let today = photo::day(s.entry("heute.png").unwrap().modified);
        assert_eq!(
            list(&s),
            [
                ("heute.png".into(), today.clone()),
                ("strand.jpg".into(), "2019-07-14".into())
            ]
        );
        assert_eq!(s.photos(1, 10).unwrap().len(), 1, "offset");
        // umbenannt: Tag bleibt gemerkt, Pfad folgt
        s.rename("strand.jpg", "meer.jpg", None).unwrap();
        assert_eq!(list(&s)[1], ("meer.jpg".into(), "2019-07-14".into()));
        s.trash("heute.png", None).unwrap();
        assert_eq!(list(&s), [("meer.jpg".into(), "2019-07-14".into())]);

        // an der API vorbei gelöscht, noch vor dem nächsten Lauf: die Seite bleibt trotzdem voll
        for n in ["a.png", "b.png", "c.png"] {
            s.write(n, b"x", None).unwrap();
        }
        s.reindex_text().unwrap();
        // c.png ist das neueste und stünde vorne auf der ersten Seite
        std::fs::remove_file(s.files.join("c.png")).unwrap();
        assert_eq!(s.photos(0, 2).unwrap().len(), 2);
        assert_eq!(s.photos(0, 10).unwrap().len(), 3);
    }

    #[test]
    fn text_index_finds_content_follows_renames_and_forgets_trash() {
        let s = store("volltext");
        s.write(
            "Notizen.md",
            b"Die Steuererklaerung fuer Zuerich ist faellig",
            None,
        )
        .unwrap();
        s.write("Brief.txt", "Grüsse aus München".as_bytes(), None)
            .unwrap();
        s.write("Bild.jpg", b"Steuer", None).unwrap();
        assert_eq!(s.reindex_text().unwrap(), 2);
        assert_eq!(
            s.reindex_text().unwrap(),
            0,
            "nichts geändert, nichts gelesen"
        );

        let paths = |q: &str| -> Vec<String> {
            s.search_text(q, 10)
                .unwrap()
                .into_iter()
                .map(|(e, _)| e.path)
                .collect()
        };
        // Wortanfang beim letzten Wort, Umlaute ohne Akzent, nie Bilder
        assert_eq!(paths("steuer"), ["Notizen.md"]);
        assert_eq!(paths("Munchen"), ["Brief.txt"]);
        assert_eq!(paths("\"kaputt"), Vec::<String>::new());
        assert_eq!(paths("- steuer"), ["Notizen.md"]);
        assert!(paths("-").is_empty());
        let (_, snippet) = &s.search_text("zuerich", 1).unwrap()[0];
        assert!(snippet.contains("«Zuerich»"), "{snippet}");

        s.rename("Notizen.md", "Archiv.md", None).unwrap();
        assert_eq!(s.reindex_text().unwrap(), 0, "Umbenennen ohne neues Lesen");
        assert_eq!(paths("steuer"), ["Archiv.md"]);
        s.trash("Archiv.md", None).unwrap();
        assert!(paths("steuer").is_empty());
        s.reindex_text().unwrap();
        let rows: i64 = s
            .lock()
            .unwrap()
            .query_row("SELECT count(*) FROM text_state", [], |r| r.get(0))
            .unwrap();
        assert_eq!(rows, 1, "Papierkorb fliegt aus dem Index");
    }

    #[test]
    fn search_ranks_exact_then_prefix_and_recent_sorts_by_time() {
        let s = store("search");
        s.create_folder("Ordner").unwrap();
        s.write("Ordner/Alter Bericht.txt", b"x", None).unwrap();
        s.write("bericht.txt", b"x", None).unwrap();
        s.write("Berichte 2026.pdf", b"x", None).unwrap();
        s.write("anderes.txt", b"x", None).unwrap();

        let names: Vec<_> = s
            .search("BERICHT", 10)
            .unwrap()
            .into_iter()
            .map(|e| e.path)
            .collect();
        assert_eq!(
            names,
            [
                "bericht.txt",
                "Berichte 2026.pdf",
                "Ordner/Alter Bericht.txt"
            ]
        );
        assert_eq!(s.search("bericht.txt", 10).unwrap()[0].path, "bericht.txt");
        assert_eq!(s.search("bericht", 1).unwrap().len(), 1);
        assert!(s.search("bericht", 10).unwrap().iter().all(|e| !e.is_dir));

        std::thread::sleep(std::time::Duration::from_millis(1100));
        s.write("neu.txt", b"x", None).unwrap();
        let recent = s.recent(2).unwrap();
        assert_eq!(recent.len(), 2);
        assert_eq!(recent[0].path, "neu.txt");
        assert!(!recent[0].id.is_empty());
    }

    #[test]
    fn recent_comes_from_the_catalog_and_catches_up_with_samba() {
        let s = store("katalog");
        let paths = |s: &Store| -> Vec<String> {
            s.recent(5).unwrap().into_iter().map(|e| e.path).collect()
        };
        // leerer Katalog: Durchlauf wie früher, auch für an der API vorbei Abgelegtes
        std::fs::write(s.files.join("samba.txt"), b"x").unwrap();
        assert_eq!(paths(&s), ["samba.txt"]);

        s.write("api.txt", b"x", None).unwrap();
        // jetzt aus dem Katalog: über die API sofort, über Samba erst nach dem nächsten Lauf
        assert_eq!(paths(&s), ["api.txt"]);
        s.reindex_text().unwrap();
        assert_eq!(paths(&s).len(), 2);

        s.rename("api.txt", "umbenannt.txt", None).unwrap();
        std::fs::remove_file(s.files.join("samba.txt")).unwrap();
        assert_eq!(paths(&s), ["umbenannt.txt"], "Verschwundenes fällt heraus");
        s.trash("umbenannt.txt", None).unwrap();
        assert!(paths(&s).is_empty());
    }

    #[test]
    fn trash_and_restore_keep_ids() {
        let s = store("trashids");
        s.create_folder("Ordner").unwrap();
        let f = s.write("Ordner/a.txt", b"x", None).unwrap();
        let folder = s.entry("Ordner").unwrap().id;
        let t = s.trash("Ordner", None).unwrap();
        // in der Zwischenzeit belegt: Wiederherstellen als "Ordner (2)", ids trotzdem dieselben
        s.create_folder("Ordner").unwrap();
        assert_eq!(s.restore(t.id).unwrap(), "Ordner (2)");
        assert_eq!(s.entry("Ordner (2)").unwrap().id, folder);
        let back = s.entry("Ordner (2)/a.txt").unwrap();
        assert_eq!(back.id, f.id);
        assert_eq!(back.blake3, f.blake3);
        assert_ne!(s.entry("Ordner").unwrap().id, folder);
    }

    #[test]
    fn journal_follows_the_contract_rules() {
        let s = store("journal");
        assert_eq!(s.changes(0, 100).unwrap().cursor, 0);
        s.create_folder("A").unwrap();
        let f = s.write("A/x.txt", b"x", None).unwrap();
        let start = s.changes(0, 100).unwrap();
        assert_eq!(
            start
                .changes
                .iter()
                .map(|c| c.path.as_str())
                .collect::<Vec<_>>(),
            ["A", "A/x.txt"]
        );
        assert!(start.changes[0].is_dir && !start.changes[1].is_dir);

        // Verschieben: delete alt, dann upserts für Ordner und Inhalt mit gleicher id und blake3
        s.rename("A", "B", None).unwrap();
        let moved = s.changes(start.cursor, 100).unwrap();
        let kinds: Vec<_> = moved
            .changes
            .iter()
            .map(|c| (c.kind, c.path.as_str()))
            .collect();
        assert_eq!(
            kinds,
            [
                (ChangeKind::Delete, "A"),
                (ChangeKind::Upsert, "B"),
                (ChangeKind::Upsert, "B/x.txt")
            ]
        );
        assert_eq!(moved.changes[2].id, f.id);
        assert_eq!(moved.changes[2].blake3, f.blake3);

        // Löschen eines Ordners: genau ein delete
        let t = s.trash("B", None).unwrap();
        let del = s.changes(moved.cursor, 100).unwrap();
        assert_eq!(del.changes.len(), 1);
        assert_eq!(
            (del.changes[0].kind, del.changes[0].is_dir),
            (ChangeKind::Delete, true)
        );

        // Wiederherstellen: upserts mit den alten ids
        s.restore(t.id).unwrap();
        let back = s.changes(del.cursor, 100).unwrap();
        assert_eq!(back.changes.len(), 2);
        assert_eq!(back.changes[1].id, f.id);

        // Seiten und Cursor
        let page = s.changes(start.cursor, 2).unwrap();
        assert!(page.more);
        assert_eq!(page.changes.len(), 2);
        assert!(!s.changes(back.cursor, 100).unwrap().more);
        assert!(is_cursor_expired(
            &s.changes(back.cursor + 1, 100).unwrap_err()
        ));
    }

    #[cfg(unix)]
    #[test]
    fn full_state_fails_instead_of_hiding_unreadable_folders() {
        use std::os::unix::fs::PermissionsExt;
        let s = store("unreadable");
        s.create_folder("zu").unwrap();
        s.write("zu/geheim.txt", b"x", None).unwrap();
        s.write("offen.txt", b"x", None).unwrap();
        let dir = s.files.join("zu");
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o000)).unwrap();
        // als root ist alles lesbar, dann gibt es nichts zu prüfen
        if std::fs::read_dir(&dir).is_ok() {
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
            return;
        }
        let full = s.changes(0, 100);
        let found = s.search("txt", 10).map(|r| r.len());
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(full.is_err(), "Vollstand darf nichts verschweigen");
        assert_eq!(found.unwrap(), 1, "Suche überspringt den Ordner");
    }
}
