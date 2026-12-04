//! S11 Tresor: der Server hält nur Chiffrat. Hüllen und Verzeichnis-Stand in `data_dir/vaults/vaults.db`,
//! Verzeichnis und Blobs als Dateien unter `data_dir/vaults/<nutzer>/<tresor>/`, damit eine Ordnergrösse
//! je Nutzer die ganze Belegung ergibt. Was drinsteht, weiss nur die Crate `vault-crypto` der Clients.

use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

use crate::accounts::random_id;
use crate::store::now;

/// Höchstens so viele Entsperrwege je Tresor (Vertrag)
pub const MAX_WRAPPINGS: usize = 16;
/// Grösste Hülle (base64), Vertrag: 4 KB
const MAX_WRAPPING: usize = 4096;
/// Grösstes Verzeichnis, Vertrag: 16 MB
pub const MAX_DIRECTORY: u64 = 16 << 20;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Vault {
    pub id: String,
    pub name: String,
    pub created_at: i64,
    pub directory_rev: Option<String>,
    pub used_bytes: u64,
    pub blobs: u64,
    pub trash_bytes: u64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Wrapping {
    pub id: String,
    pub kind: String,
    pub label: Option<String>,
    pub data: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Blob {
    pub id: String,
    pub size: u64,
    pub created_at: i64,
}

pub struct NewWrapping<'a> {
    pub kind: &'a str,
    pub label: Option<&'a str>,
    pub data: &'a str,
}

pub struct Vaults {
    root: PathBuf,
    db: Mutex<Connection>,
}

fn db_err(e: rusqlite::Error) -> io::Error {
    io::Error::other(e)
}

fn invalid(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, msg.to_owned())
}

fn not_found() -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, "kein solcher Tresor")
}

fn conflict(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::AlreadyExists, msg.to_owned())
}

/// Blob-IDs wählt der Client; sie werden Dateinamen, also nur base64url (Vertrag: 16–64 Zeichen).
pub fn check_blob_id(id: &str) -> io::Result<()> {
    let ok = (16..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if ok {
        Ok(())
    } else {
        Err(invalid("ungültige Blob-ID"))
    }
}

fn check_wrapping(w: &NewWrapping) -> io::Result<()> {
    if !matches!(w.kind, "passkey" | "passphrase" | "recovery") {
        return Err(invalid("kind: passkey, passphrase oder recovery"));
    }
    if w.label.is_some_and(|l| l.chars().count() > 64) {
        return Err(invalid("label höchstens 64 Zeichen"));
    }
    let base64 = w
        .data
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'=' | b'-' | b'_'));
    if w.data.is_empty() || w.data.len() > MAX_WRAPPING || !base64 {
        return Err(invalid("data: base64, höchstens 4 KB"));
    }
    Ok(())
}

impl Vaults {
    pub fn open(data_dir: &Path) -> io::Result<Self> {
        let root = data_dir.join("vaults");
        fs::create_dir_all(&root)?;
        let conn = Connection::open(root.join("vaults.db")).map_err(db_err)?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA synchronous=NORMAL;
             PRAGMA foreign_keys=ON;
             CREATE TABLE IF NOT EXISTS vaults (id TEXT PRIMARY KEY, user_id TEXT NOT NULL, name TEXT NOT NULL,
                 name_key TEXT NOT NULL, created_at INTEGER NOT NULL, directory_rev TEXT,
                 UNIQUE (user_id, name_key));
             CREATE TABLE IF NOT EXISTS wrappings (id TEXT PRIMARY KEY,
                 vault_id TEXT NOT NULL REFERENCES vaults(id) ON DELETE CASCADE,
                 kind TEXT NOT NULL, label TEXT, data TEXT NOT NULL, created_at INTEGER NOT NULL);",
        )
        .map_err(db_err)?;
        Ok(Self {
            root,
            db: Mutex::new(conn),
        })
    }

    fn lock(&self) -> io::Result<MutexGuard<'_, Connection>> {
        self.db
            .lock()
            .map_err(|_| io::Error::other("Tresor-Datenbank nach Absturz unbrauchbar"))
    }

    /// Belegung aller Tresore eines Nutzers ohne Papierkorb und alte Stände; für Kontingent und `used_bytes`.
    pub fn used_bytes(&self, user_id: &str) -> io::Result<u64> {
        Ok(self.list(user_id)?.iter().map(|v| v.used_bytes).sum())
    }

    /// Was aufs Kontingent geht: auch Papierkorb und alte Stände, sonst füllte ein Token die Platte über Löschen
    pub fn quota_bytes(&self, user_id: &str) -> io::Result<u64> {
        Ok(self
            .list(user_id)?
            .iter()
            .map(|v| v.used_bytes + v.trash_bytes)
            .sum())
    }

    fn dir(&self, user_id: &str, id: &str) -> PathBuf {
        self.root.join(user_id).join(id)
    }

    pub fn create(
        &self,
        user_id: &str,
        name: &str,
        wrappings: &[NewWrapping],
    ) -> io::Result<Vault> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 64 {
            return Err(invalid("Name: 1–64 Zeichen"));
        }
        if wrappings.is_empty() || wrappings.len() > MAX_WRAPPINGS {
            return Err(invalid("1–16 Hüllen"));
        }
        for w in wrappings {
            check_wrapping(w)?;
        }
        let (id, at) = (random_id()?, now());
        let mut db = self.lock()?;
        let tx = db.transaction().map_err(db_err)?;
        let taken: bool = tx
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM vaults WHERE user_id = ?1 AND name_key = ?2)",
                params![user_id, name.to_lowercase()],
                |r| r.get(0),
            )
            .map_err(db_err)?;
        if taken {
            return Err(conflict("Tresor mit diesem Namen gibt es schon"));
        }
        tx.execute(
            "INSERT INTO vaults (id, user_id, name, name_key, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![id, user_id, name, name.to_lowercase(), at],
        )
        .map_err(db_err)?;
        for w in wrappings {
            tx.execute(
                "INSERT INTO wrappings (id, vault_id, kind, label, data, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![random_id()?, id, w.kind, w.label, w.data, at],
            )
            .map_err(db_err)?;
        }
        tx.commit().map_err(db_err)?;
        drop(db);
        fs::create_dir_all(self.dir(user_id, &id).join("blobs"))?;
        self.get(user_id, &id)
    }

    /// Älteste zuerst
    pub fn list(&self, user_id: &str) -> io::Result<Vec<Vault>> {
        let rows: Vec<(String, String, i64, Option<String>)> = {
            let db = self.lock()?;
            let mut q = db
                .prepare(
                    "SELECT id, name, created_at, directory_rev FROM vaults WHERE user_id = ?1
                     ORDER BY created_at, rowid",
                )
                .map_err(db_err)?;
            q.query_map([user_id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })
            .map_err(db_err)?
            .collect::<Result<_, _>>()
            .map_err(db_err)?
        };
        rows.into_iter()
            .map(|(id, name, created_at, directory_rev)| {
                let dir = self.dir(user_id, &id);
                let sum = |v: &[Blob]| v.iter().map(|b| b.size).sum::<u64>();
                let blobs = files_in(&dir.join("blobs"))?;
                let (current, old): (Vec<_>, Vec<_>) = files_in(&dir.join("directory"))?
                    .into_iter()
                    .partition(|d| Some(&d.id) == directory_rev.as_ref());
                Ok(Vault {
                    used_bytes: sum(&blobs) + sum(&current),
                    blobs: blobs.len() as u64,
                    trash_bytes: sum(&files_in(&dir.join("trash"))?) + sum(&old),
                    id,
                    name,
                    created_at,
                    directory_rev,
                })
            })
            .collect()
    }

    /// Nur eigene Tresore; fremde sind 404 wie unbekannte.
    pub fn get(&self, user_id: &str, id: &str) -> io::Result<Vault> {
        self.list(user_id)?
            .into_iter()
            .find(|v| v.id == id)
            .ok_or_else(not_found)
    }

    fn check(&self, user_id: &str, id: &str) -> io::Result<()> {
        let found: bool = self
            .lock()?
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM vaults WHERE id = ?1 AND user_id = ?2)",
                params![id, user_id],
                |r| r.get(0),
            )
            .map_err(db_err)?;
        if found { Ok(()) } else { Err(not_found()) }
    }

    /// Endgültig, mit allen Blobs. Erst die Zeile, dann die Dateien: ein Abbruch lässt nur Waisen auf der Platte.
    pub fn delete(&self, user_id: &str, id: &str) -> io::Result<()> {
        let n = self
            .lock()?
            .execute(
                "DELETE FROM vaults WHERE id = ?1 AND user_id = ?2",
                params![id, user_id],
            )
            .map_err(db_err)?;
        if n == 0 {
            return Err(not_found());
        }
        match fs::remove_dir_all(self.dir(user_id, id)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }

    pub fn wrappings(&self, user_id: &str, id: &str) -> io::Result<Vec<Wrapping>> {
        self.check(user_id, id)?;
        let db = self.lock()?;
        let mut q = db
            .prepare(
                "SELECT id, kind, label, data, created_at FROM wrappings WHERE vault_id = ?1
                 ORDER BY created_at, rowid",
            )
            .map_err(db_err)?;
        q.query_map([id], |r| {
            Ok(Wrapping {
                id: r.get(0)?,
                kind: r.get(1)?,
                label: r.get(2)?,
                data: r.get(3)?,
                created_at: r.get(4)?,
            })
        })
        .map_err(db_err)?
        .collect::<Result<_, _>>()
        .map_err(db_err)
    }

    pub fn add_wrapping(&self, user_id: &str, id: &str, w: &NewWrapping) -> io::Result<Wrapping> {
        check_wrapping(w)?;
        self.check(user_id, id)?;
        let (wid, at) = (random_id()?, now());
        let mut db = self.lock()?;
        let tx = db.transaction().map_err(db_err)?;
        let n: i64 = tx
            .query_row(
                "SELECT COUNT(*) FROM wrappings WHERE vault_id = ?1",
                [id],
                |r| r.get(0),
            )
            .map_err(db_err)?;
        if n >= MAX_WRAPPINGS as i64 {
            return Err(conflict("höchstens 16 Hüllen je Tresor"));
        }
        tx.execute(
            "INSERT INTO wrappings (id, vault_id, kind, label, data, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![wid, id, w.kind, w.label, w.data, at],
        )
        .map_err(db_err)?;
        tx.commit().map_err(db_err)?;
        Ok(Wrapping {
            id: wid,
            kind: w.kind.to_owned(),
            label: w.label.map(str::to_owned),
            data: w.data.to_owned(),
            created_at: at,
        })
    }

    /// Die letzte Hülle bleibt, sonst wäre der Tresor für immer zu.
    pub fn delete_wrapping(&self, user_id: &str, id: &str, wrapping: &str) -> io::Result<()> {
        self.check(user_id, id)?;
        let mut db = self.lock()?;
        let tx = db.transaction().map_err(db_err)?;
        let n: i64 = tx
            .query_row(
                "SELECT COUNT(*) FROM wrappings WHERE vault_id = ?1",
                [id],
                |r| r.get(0),
            )
            .map_err(db_err)?;
        let found: bool = tx
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM wrappings WHERE id = ?1 AND vault_id = ?2)",
                params![wrapping, id],
                |r| r.get(0),
            )
            .map_err(db_err)?;
        if !found {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "keine solche Hülle",
            ));
        }
        if n <= 1 {
            return Err(conflict("die letzte Hülle bleibt"));
        }
        tx.execute("DELETE FROM wrappings WHERE id = ?1", [wrapping])
            .map_err(db_err)?;
        tx.commit().map_err(db_err)
    }

    fn rev(&self, user_id: &str, id: &str) -> io::Result<Option<String>> {
        self.lock()?
            .query_row(
                "SELECT directory_rev FROM vaults WHERE id = ?1 AND user_id = ?2",
                params![id, user_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(db_err)?
            .ok_or_else(not_found)
    }

    /// Verzeichnis als (Stand, Datei): ohne `rev` das aktuelle (`None`, solange es keins gibt),
    /// mit `rev` ein früherer Stand (404, wenn schon weg). Jeder Stand ist eine eigene Datei
    /// `directory/<rev>`, so passen Datei und Stand immer zusammen.
    pub fn directory(
        &self,
        user_id: &str,
        id: &str,
        rev: Option<&str>,
    ) -> io::Result<Option<(String, fs::File)>> {
        let rev = match rev {
            Some(r) => {
                check_blob_id(r).map_err(|_| invalid("ungültiger Stand"))?;
                self.check(user_id, id)?;
                r.to_owned()
            }
            None => match self.rev(user_id, id)? {
                Some(r) => r,
                None => return Ok(None),
            },
        };
        let f = fs::File::open(self.dir(user_id, id).join("directory").join(&rev))?;
        Ok(Some((rev, f)))
    }

    /// Ersetzt das Verzeichnis, wenn `if_match` dem Stand entspricht (`None`: es gibt noch keins).
    /// `body` ist schon begrenzt (Grösse, Platz). Der alte Stand bleibt als Version.
    pub fn put_directory(
        &self,
        user_id: &str,
        id: &str,
        if_match: Option<&str>,
        body: impl Read,
    ) -> io::Result<Vault> {
        self.check(user_id, id)?;
        let dir = self.dir(user_id, id).join("directory");
        let rev = random_id()?;
        let path = dir.join(&rev);
        write_new(&dir, &path, body)?;
        // Vergleichen und Setzen in einer Anweisung: zwei gleichzeitige PUTs mit demselben Stand, nur einer gewinnt
        let n = self
            .lock()?
            .execute(
                "UPDATE vaults SET directory_rev = ?1 WHERE id = ?2 AND directory_rev IS ?3",
                params![rev, id, if_match],
            )
            .map_err(db_err);
        match n {
            Ok(1) => {}
            other => {
                let _ = fs::remove_file(&path);
                other?;
                return Err(match if_match {
                    None => conflict("Verzeichnis gibt es schon: mit if_match ersetzen"),
                    Some(_) => io::Error::other(crate::store::PreconditionFailed),
                });
            }
        }
        self.purge(user_id, id)?;
        self.get(user_id, id)
    }

    /// Verzeichnisstände, neuster zuerst
    pub fn directory_versions(&self, user_id: &str, id: &str) -> io::Result<Vec<Blob>> {
        self.check(user_id, id)?;
        let mut v = files_in(&self.dir(user_id, id).join("directory"))?;
        v.sort_by(|a, b| {
            b.created_at
                .cmp(&a.created_at)
                .then_with(|| b.id.cmp(&a.id))
        });
        Ok(v)
    }

    /// Alte Stände und Papierkorb ausdünnen (Vertrag): die letzten 10 Stände, dazu der jüngste je Stunde
    /// der letzten 24 h und je Tag der letzten 30 Tage. Eine Flut von PUTs verdrängt so nur Stände
    /// derselben Stunde, nie ältere gute. Papierkorb 30 Tage.
    // shortcut: läuft nur bei Änderungen an diesem Tresor; ein danach nie mehr berührter behält seinen Papierkorb, ausbauen mit einem Lauf im Indexer
    fn purge(&self, user_id: &str, id: &str) -> io::Result<()> {
        let cutoff = now() - KEEP_SECS;
        let current = self.rev(user_id, id)?;
        let dir = self.dir(user_id, id);
        // gleiche Sekunde: nach Datei-Zeit allein wäre die Reihenfolge offen, der aktuelle Stand kommt immer zuerst
        let mut versions = self.directory_versions(user_id, id)?;
        versions.sort_by_key(|v| Some(&v.id) != current.as_ref());
        let now = now();
        let mut buckets = std::collections::HashSet::new();
        for (i, v) in versions.iter().enumerate() {
            let age = now - v.created_at;
            let bucket = if age < 86_400 {
                Some(("stunde", v.created_at.div_euclid(3600)))
            } else if age < KEEP_SECS {
                Some(("tag", v.created_at.div_euclid(86_400)))
            } else {
                None
            };
            // neuster zuerst: der erste je Fach bleibt, auch wenn er schon zu den letzten 10 zählt
            let first_in_bucket = bucket.is_some_and(|b| buckets.insert(b));
            if i >= 10 && !first_in_bucket {
                fs::remove_file(dir.join("directory").join(&v.id))?;
            }
        }
        for b in files_in(&dir.join("trash"))? {
            if b.created_at < cutoff {
                fs::remove_file(dir.join("trash").join(&b.id))?;
            }
        }
        Ok(())
    }

    pub fn blobs(&self, user_id: &str, id: &str) -> io::Result<Vec<Blob>> {
        self.check(user_id, id)?;
        files_in(&self.dir(user_id, id).join("blobs"))
    }

    pub fn directory_path(&self, user_id: &str, id: &str, rev: &str) -> io::Result<PathBuf> {
        check_blob_id(rev)?;
        self.check(user_id, id)?;
        Ok(self.dir(user_id, id).join("directory").join(rev))
    }

    pub fn blob_path(&self, user_id: &str, id: &str, blob: &str) -> io::Result<PathBuf> {
        check_blob_id(blob)?;
        self.check(user_id, id)?;
        Ok(self.dir(user_id, id).join("blobs").join(blob))
    }

    fn trash_path(&self, user_id: &str, id: &str, blob: &str) -> io::Result<PathBuf> {
        check_blob_id(blob)?;
        self.check(user_id, id)?;
        Ok(self.dir(user_id, id).join("trash").join(blob))
    }

    /// Unveränderlich: gibt es die ID schon, auch im Papierkorb → 409. `body` ist schon begrenzt.
    pub fn put_blob(
        &self,
        user_id: &str,
        id: &str,
        blob: &str,
        body: impl Read,
    ) -> io::Result<Blob> {
        let path = self.blob_path(user_id, id, blob)?;
        if path.exists() || self.trash_path(user_id, id, blob)?.exists() {
            return Err(conflict("Blob gibt es schon"));
        }
        let dir = path.parent().ok_or_else(not_found)?.to_owned();
        write_new(&dir, &path, body)?;
        blob_at(&path)
    }

    /// Fertige Datei (z. B. aus einem tus-Upload) als Blob einsetzen, ohne zu überschreiben.
    pub fn adopt_blob(&self, user_id: &str, id: &str, blob: &str, from: &Path) -> io::Result<Blob> {
        let path = self.blob_path(user_id, id, blob)?;
        if self.trash_path(user_id, id, blob)?.exists() {
            return Err(conflict("Blob gibt es schon"));
        }
        link_new(from, &path)?;
        blob_at(&path)
    }

    /// In den Papierkorb; die Datei-Zeit wird der Löschzeitpunkt.
    pub fn delete_blob(&self, user_id: &str, id: &str, blob: &str) -> io::Result<()> {
        let (from, to) = (
            self.blob_path(user_id, id, blob)?,
            self.trash_path(user_id, id, blob)?,
        );
        move_touched(&from, &to)?;
        self.purge(user_id, id)
    }

    /// Papierkorb, zuletzt gelöschte zuerst
    pub fn trash(&self, user_id: &str, id: &str) -> io::Result<Vec<Blob>> {
        self.check(user_id, id)?;
        self.purge(user_id, id)?;
        let mut v = files_in(&self.dir(user_id, id).join("trash"))?;
        v.sort_by(|a, b| {
            b.created_at
                .cmp(&a.created_at)
                .then_with(|| a.id.cmp(&b.id))
        });
        Ok(v)
    }

    /// Zurückholen mit neuer Zeit, damit kein Client ihn gleich wieder als verwaist aufräumt.
    pub fn restore_blob(&self, user_id: &str, id: &str, blob: &str) -> io::Result<Blob> {
        let (to, from) = (
            self.blob_path(user_id, id, blob)?,
            self.trash_path(user_id, id, blob)?,
        );
        if to.exists() {
            return Err(conflict("Blob gibt es schon"));
        }
        move_touched(&from, &to)?;
        blob_at(&to)
    }
}

/// So lange bleiben Papierkorb und alte Verzeichnisstände (Seyas Papierkorb-Entscheid)
const KEEP_SECS: i64 = 30 * 24 * 3600;

/// Verschieben und die Datei-Zeit auf jetzt setzen (sie trägt `created_at` bzw. den Löschzeitpunkt).
fn move_touched(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to.parent().ok_or_else(not_found)?)?;
    fs::OpenOptions::new()
        .write(true)
        .open(from)?
        .set_modified(std::time::SystemTime::now())?;
    fs::rename(from, to)
}

fn blob_at(path: &Path) -> io::Result<Blob> {
    let m = fs::metadata(path)?;
    Ok(Blob {
        id: path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_owned(),
        size: m.len(),
        created_at: m
            .modified()?
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64),
    })
}

/// Dateien eines Ordners nach Name; halbe Uploads (`.tmp-…`) zählen nicht.
fn files_in(dir: &Path) -> io::Result<Vec<Blob>> {
    let entries = match fs::read_dir(dir) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        r => r?,
    };
    let mut out = Vec::new();
    for e in entries {
        let path = e?.path();
        if path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| check_blob_id(n).is_ok())
        {
            out.push(blob_at(&path)?);
        }
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(out)
}

// Über eine Zwischendatei im selben Ordner schreiben, dann ohne Überschreiben einsetzen.
fn write_new(dir: &Path, path: &Path, mut body: impl Read) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let tmp = dir.join(format!(".tmp-{}", random_id()?));
    let r = (|| {
        let mut f = fs::File::create(&tmp)?;
        io::copy(&mut body, &mut f)?;
        f.flush()?;
        f.sync_all()?;
        link_new(&tmp, path)
    })();
    let _ = fs::remove_file(&tmp);
    r
}

/// `hard_link` scheitert, wenn das Ziel existiert: so gewinnt bei zwei gleichzeitigen PUTs genau einer.
fn link_new(from: &Path, to: &Path) -> io::Result<()> {
    fs::hard_link(from, to).map_err(|e| {
        if e.kind() == io::ErrorKind::AlreadyExists {
            conflict("Blob gibt es schon")
        } else {
            e
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp() -> PathBuf {
        let d = std::env::temp_dir().join(format!("dr-vault-{}", random_id().unwrap()));
        fs::create_dir_all(&d).unwrap();
        d
    }

    const W: NewWrapping = NewWrapping {
        kind: "passphrase",
        label: None,
        data: "aGVsbG8=",
    };

    #[test]
    fn vault_keeps_its_last_wrapping_and_stays_with_its_owner() {
        let v = Vaults::open(&tmp()).unwrap();
        assert_eq!(
            v.create("u", "x", &[]).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
        let t = v.create("u", "Tresor", &[W]).unwrap();
        assert_eq!(
            v.create("u", "tresor", &[W]).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(
            v.wrappings("other", &t.id).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        let only = v.wrappings("u", &t.id).unwrap().remove(0);
        assert_eq!(
            v.delete_wrapping("u", &t.id, &only.id).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        let second = v
            .add_wrapping(
                "u",
                &t.id,
                &NewWrapping {
                    kind: "passkey",
                    label: Some("Handy"),
                    data: "eA==",
                },
            )
            .unwrap();
        v.delete_wrapping("u", &t.id, &only.id).unwrap();
        assert_eq!(v.wrappings("u", &t.id).unwrap(), [second]);
        v.delete("u", &t.id).unwrap();
        assert!(v.list("u").unwrap().is_empty());
    }

    #[test]
    fn directory_needs_the_current_rev_and_blobs_never_change() {
        let v = Vaults::open(&tmp()).unwrap();
        let t = v.create("u", "T", &[W]).unwrap();
        assert!(v.directory("u", &t.id, None).unwrap().is_none());
        let r1 = v
            .put_directory("u", &t.id, None, &b"eins"[..])
            .unwrap()
            .directory_rev
            .unwrap();
        assert_eq!(
            v.put_directory("u", &t.id, None, &b"x"[..])
                .unwrap_err()
                .kind(),
            io::ErrorKind::AlreadyExists
        );
        let r2 = v
            .put_directory("u", &t.id, Some(&r1), &b"zwei"[..])
            .unwrap()
            .directory_rev
            .unwrap();
        assert!(crate::store::is_precondition_failed(
            &v.put_directory("u", &t.id, Some(&r1), &b"x"[..])
                .unwrap_err()
        ));
        let read = |rev: Option<&str>| {
            let (rev, mut f) = v.directory("u", &t.id, rev).unwrap().unwrap();
            let mut s = String::new();
            f.read_to_string(&mut s).unwrap();
            (rev, s)
        };
        assert_eq!(read(None), (r2.clone(), "zwei".into()));
        // ein kaputter Stand lässt sich zurückholen: der alte bleibt lesbar
        assert_eq!(read(Some(&r1)), (r1.clone(), "eins".into()));
        let versions: Vec<_> = v
            .directory_versions("u", &t.id)
            .unwrap()
            .into_iter()
            .map(|b| b.id)
            .collect();
        assert_eq!(versions.len(), 2);
        let got = v.get("u", &t.id).unwrap();
        assert_eq!((got.used_bytes, got.trash_bytes), (4, 4));

        let id = "abcdefghijklmnop";
        assert_eq!(
            v.put_blob("u", &t.id, "../x", &b""[..]).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(
            v.put_blob("u", &t.id, id, &b"chiffrat"[..]).unwrap().size,
            8
        );
        assert_eq!(
            v.put_blob("u", &t.id, id, &b"anders"[..])
                .unwrap_err()
                .kind(),
            io::ErrorKind::AlreadyExists
        );
        let got = v.get("u", &t.id).unwrap();
        assert_eq!((got.blobs, got.used_bytes), (1, 8 + 4));
        v.delete_blob("u", &t.id, id).unwrap();
        assert!(v.blobs("u", &t.id).unwrap().is_empty());
        // im Papierkorb: ID bleibt belegt, zurückholen geht
        assert_eq!(v.trash("u", &t.id).unwrap().len(), 1);
        assert_eq!(
            v.put_blob("u", &t.id, id, &b"x"[..]).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(v.restore_blob("u", &t.id, id).unwrap().size, 8);
        assert!(v.trash("u", &t.id).unwrap().is_empty());
    }

    #[test]
    fn purge_keeps_recent_states_and_the_last_ten() {
        let v = Vaults::open(&tmp()).unwrap();
        let t = v.create("u", "T", &[W]).unwrap();
        let mut rev = None;
        for i in 0..12 {
            rev = v
                .put_directory("u", &t.id, rev.as_deref(), format!("{i}").as_bytes())
                .unwrap()
                .directory_rev;
        }
        let dir = v.dir("u", &t.id).join("directory");
        let old =
            std::time::SystemTime::now() - std::time::Duration::from_secs(KEEP_SECS as u64 + 60);
        for b in files_in(&dir).unwrap() {
            fs::OpenOptions::new()
                .write(true)
                .open(dir.join(&b.id))
                .unwrap()
                .set_modified(old)
                .unwrap();
        }
        v.put_directory("u", &t.id, rev.as_deref(), &b"neu"[..])
            .unwrap();
        let left = v.directory_versions("u", &t.id).unwrap();
        assert_eq!(left.len(), 10);
        assert_eq!(
            left[0].id,
            v.get("u", &t.id).unwrap().directory_rev.unwrap()
        );
    }

    #[test]
    fn a_flood_of_puts_keeps_the_good_state_from_an_earlier_hour() {
        let v = Vaults::open(&tmp()).unwrap();
        let t = v.create("u", "T", &[W]).unwrap();
        let mut rev = v
            .put_directory("u", &t.id, None, &b"gut"[..])
            .unwrap()
            .directory_rev;
        let dir = v.dir("u", &t.id).join("directory");
        let good = rev.clone().unwrap();
        let earlier = std::time::SystemTime::now() - std::time::Duration::from_secs(3 * 3600);
        fs::OpenOptions::new()
            .write(true)
            .open(dir.join(&good))
            .unwrap()
            .set_modified(earlier)
            .unwrap();
        for i in 0..30 {
            rev = v
                .put_directory("u", &t.id, rev.as_deref(), format!("müll {i}").as_bytes())
                .unwrap()
                .directory_rev;
        }
        let left: Vec<_> = v
            .directory_versions("u", &t.id)
            .unwrap()
            .into_iter()
            .map(|b| b.id)
            .collect();
        assert_eq!(left.len(), 11);
        assert!(left.contains(&good));
    }
}
