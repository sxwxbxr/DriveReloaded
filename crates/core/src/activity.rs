//! Aktivitätsprotokoll: wer hat über welchen Zugang wann was geändert. Eigene Datenbank
//! `meta/activity.db`, damit viele Einträge die Konten nicht ausbremsen. Nur Änderungen, kein Lesen.

use std::io;
use std::path::Path;
use std::sync::Mutex;

use rusqlite::{Connection, params};
use serde::Serialize;

use crate::store::now;

/// So lange bleiben Einträge, danach räumt `record` sie weg.
const KEEP_SECS: i64 = 90 * 24 * 3600;

pub struct Log {
    db: Mutex<Connection>,
}

/// Ein Eintrag, wie /activity ihn liefert (`user` ist hier noch die id, der Server setzt den Namen ein).
#[derive(Debug, Serialize, PartialEq)]
pub struct Activity {
    pub id: i64,
    pub at: i64,
    pub user: String,
    /// `session`, `mcp` oder `device`
    pub via: String,
    /// id der Sitzung oder des Tokens (Namen über /sessions und /tokens)
    pub client_id: String,
    pub action: String,
    pub path: String,
    /// Ziel bei `move`
    pub to: Option<String>,
}

/// Was ein Eintrag beschreibt; `at` und `id` vergibt das Protokoll.
pub struct New<'a> {
    pub user_id: &'a str,
    pub via: &'a str,
    pub client_id: &'a str,
    pub action: &'a str,
    pub path: &'a str,
    pub to: Option<&'a str>,
}

fn db_err(e: rusqlite::Error) -> io::Error {
    io::Error::other(e)
}

impl Log {
    pub fn open(data_dir: &Path) -> io::Result<Self> {
        let meta = data_dir.join("meta");
        std::fs::create_dir_all(&meta)?;
        let conn = Connection::open(meta.join("activity.db")).map_err(db_err)?;
        // Protokoll, kein Datenbestand: verliert ein Stromausfall die letzten Zeilen, ist das hinnehmbar
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA synchronous=NORMAL;
             CREATE TABLE IF NOT EXISTS activity (id INTEGER PRIMARY KEY AUTOINCREMENT, at INTEGER NOT NULL,
                 user_id TEXT NOT NULL, via TEXT NOT NULL, client_id TEXT NOT NULL, action TEXT NOT NULL,
                 path TEXT NOT NULL, dest TEXT);
             CREATE INDEX IF NOT EXISTS activity_user ON activity (user_id, id);",
        )
        .map_err(db_err)?;
        Ok(Self {
            db: Mutex::new(conn),
        })
    }

    pub fn record(&self, n: &New) -> io::Result<()> {
        let db = self
            .db
            .lock()
            .map_err(|_| io::Error::other("Protokoll gesperrt"))?;
        let at = now();
        db.execute(
            "INSERT INTO activity (at, user_id, via, client_id, action, path, dest) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![at, n.user_id, n.via, n.client_id, n.action, n.path, n.to],
        )
        .map_err(db_err)?;
        // Alte Einträge mit wegräumen; der Index auf at fehlt bewusst, das läuft selten genug
        if db.last_insert_rowid() % 1000 == 0 {
            db.execute("DELETE FROM activity WHERE at < ?1", [at - KEEP_SECS])
                .map_err(db_err)?;
        }
        Ok(())
    }

    /// Neueste zuerst, höchstens `limit`, nur ältere als `before` (id). `user_id = None`: alle (Admin).
    pub fn list(
        &self,
        user_id: Option<&str>,
        before: Option<i64>,
        limit: usize,
    ) -> io::Result<Vec<Activity>> {
        let db = self
            .db
            .lock()
            .map_err(|_| io::Error::other("Protokoll gesperrt"))?;
        let mut stmt = db
            .prepare(
                "SELECT id, at, user_id, via, client_id, action, path, dest FROM activity
                 WHERE (?1 IS NULL OR user_id = ?1) AND id < ?2 ORDER BY id DESC LIMIT ?3",
            )
            .map_err(db_err)?;
        stmt.query_map(
            params![user_id, before.unwrap_or(i64::MAX), limit as i64],
            |r| {
                Ok(Activity {
                    id: r.get(0)?,
                    at: r.get(1)?,
                    user: r.get(2)?,
                    via: r.get(3)?,
                    client_id: r.get(4)?,
                    action: r.get(5)?,
                    path: r.get(6)?,
                    to: r.get(7)?,
                })
            },
        )
        .map_err(db_err)?
        .collect::<Result<_, _>>()
        .map_err(db_err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_newest_first_per_user_and_pages_with_before() {
        let dir = std::env::temp_dir().join(format!("dr-activity-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let log = Log::open(&dir).unwrap();
        for (user, path) in [("a", "1"), ("b", "x"), ("a", "2"), ("a", "3")] {
            log.record(&New {
                user_id: user,
                via: "session",
                client_id: "s1",
                action: "upload",
                path,
                to: None,
            })
            .unwrap();
        }
        let mine = log.list(Some("a"), None, 2).unwrap();
        assert_eq!(
            mine.iter().map(|a| a.path.as_str()).collect::<Vec<_>>(),
            ["3", "2"]
        );
        let older = log.list(Some("a"), Some(mine[1].id), 10).unwrap();
        assert_eq!(older.len(), 1);
        assert_eq!(older[0].path, "1");
        assert_eq!(log.list(None, None, 10).unwrap().len(), 4);
    }
}
