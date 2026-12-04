//! Favoriten je Nutzer: Pfade, wie der Nutzer sie sieht (eigene Ablage, `@Bibliothek/…`, `~Besitzer/…`).
//! Eigene kleine Datenbank `meta/favorites.db`; der Server löst die Pfade beim Lesen auf.

use std::io;
use std::path::Path;
use std::sync::Mutex;

use rusqlite::{Connection, params};

use crate::store::now;

pub struct Favorites {
    db: Mutex<Connection>,
}

fn db_err(e: rusqlite::Error) -> io::Error {
    io::Error::other(e)
}

impl Favorites {
    pub fn open(data_dir: &Path) -> io::Result<Self> {
        let meta = data_dir.join("meta");
        std::fs::create_dir_all(&meta)?;
        let conn = Connection::open(meta.join("favorites.db")).map_err(db_err)?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             CREATE TABLE IF NOT EXISTS favorites (user_id TEXT NOT NULL, path TEXT NOT NULL,
                 added_at INTEGER NOT NULL, PRIMARY KEY (user_id, path));",
        )
        .map_err(db_err)?;
        Ok(Self {
            db: Mutex::new(conn),
        })
    }

    fn lock(&self) -> io::Result<std::sync::MutexGuard<'_, Connection>> {
        self.db
            .lock()
            .map_err(|_| io::Error::other("Favoriten gesperrt"))
    }

    pub fn add(&self, user_id: &str, path: &str) -> io::Result<()> {
        self.lock()?
            .execute(
                "INSERT OR IGNORE INTO favorites (user_id, path, added_at) VALUES (?1, ?2, ?3)",
                params![user_id, path, now()],
            )
            .map_err(db_err)?;
        Ok(())
    }

    pub fn remove(&self, user_id: &str, path: &str) -> io::Result<()> {
        self.lock()?
            .execute(
                "DELETE FROM favorites WHERE user_id = ?1 AND path = ?2",
                params![user_id, path],
            )
            .map_err(db_err)?;
        Ok(())
    }

    /// Zuletzt hinzugefügte zuerst.
    pub fn list(&self, user_id: &str) -> io::Result<Vec<String>> {
        let db = self.lock()?;
        let mut stmt = db
            .prepare(
                "SELECT path FROM favorites WHERE user_id = ?1 ORDER BY added_at DESC, rowid DESC",
            )
            .map_err(db_err)?;
        stmt.query_map([user_id], |r| r.get(0))
            .map_err(db_err)?
            .collect::<Result<_, _>>()
            .map_err(db_err)
    }

    /// `from` (und alles darunter) heisst jetzt `to`.
    pub fn moved(&self, user_id: &str, from: &str, to: &str) -> io::Result<()> {
        self.lock()?
            .execute(
                "UPDATE OR REPLACE favorites SET path = ?3 || substr(path, length(?2) + 1)
                 WHERE user_id = ?1 AND (path = ?2 OR substr(path, 1, length(?2) + 1) = ?2 || '/')",
                params![user_id, from, to],
            )
            .map_err(db_err)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moves_carry_favorites_and_their_children() {
        let dir = std::env::temp_dir().join(format!("dr-favorites-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let f = Favorites::open(&dir).unwrap();
        for p in ["Fotos", "Fotos/2026/a.jpg", "Fotos-alt", "x.txt"] {
            f.add("u", p).unwrap();
        }
        f.add("u", "x.txt").unwrap();
        f.add("v", "Fotos").unwrap();
        f.moved("u", "Fotos", "Bilder").unwrap();
        let mut l = f.list("u").unwrap();
        l.sort();
        assert_eq!(l, ["Bilder", "Bilder/2026/a.jpg", "Fotos-alt", "x.txt"]);
        assert_eq!(f.list("v").unwrap(), ["Fotos"]);
        f.remove("u", "x.txt").unwrap();
        assert_eq!(f.list("u").unwrap().len(), 3);
    }
}
