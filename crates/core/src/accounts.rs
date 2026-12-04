//! Konten, Passkeys, Sitzungen, API-Tokens und Einladungen.
//! Geheimnisse (Sitzungs-Cookie, Bearer-Token, Einladungslink) liegen nur als SHA-256 in der Datenbank;
//! wer die Datei liest, kann sich damit nicht anmelden. Passkeys speichert der Server als JSON, das er selbst prüft.

use std::io;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::store::now;

pub mod oauth;
pub mod passkeys;
pub mod sharing;

pub const SESSION_SECS: i64 = 30 * 24 * 3600;
/// `last_seen_at`/`last_used_at` höchstens einmal pro Minute schreiben, nicht bei jeder Anfrage.
const TOUCH_SECS: i64 = 60;

pub struct Accounts {
    db: Mutex<Connection>,
}

#[derive(Debug, Clone, Serialize)]
pub struct User {
    pub id: String,
    pub name: String,
    pub is_admin: bool,
    pub quota_bytes: Option<i64>,
    /// Frei wählbar, nur zur Anzeige; angemeldet wird weiter mit `name`
    pub display_name: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Session {
    pub id: String,
    /// Nutzername
    pub user: String,
    pub kind: String,
    pub device: Option<String>,
    pub created_at: i64,
    pub last_seen_at: i64,
}

#[derive(Debug, Serialize)]
pub struct Token {
    pub id: String,
    pub name: String,
    pub scope: String,
    pub kind: String,
    pub created_at: i64,
    pub last_used_at: Option<i64>,
    /// Nur bei Tokens aus OAuth; `None` = unbegrenzt.
    pub expires_at: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct Invite {
    pub id: String,
    pub name: Option<String>,
    pub quota_bytes: Option<i64>,
    pub is_admin: bool,
    /// Hängt den Passkey an ein bestehendes Konto statt eines neuen an (Umzug auf eine andere Adresse, verlorenes Gerät).
    pub existing_account: bool,
    #[serde(skip)]
    pub user_id: Option<String>,
    pub created_at: i64,
    pub expires_at: i64,
}

/// Wer eine Anfrage stellt und womit.
#[derive(Debug, Clone)]
pub struct Auth {
    pub user: User,
    pub via: Via,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Via {
    Session {
        id: String,
    },
    Token {
        id: String,
        scope: String,
        kind: String,
    },
}

/// Einladung ist abgelaufen oder schon eingelöst. Steckt in einem `io::Error`, der Server antwortet mit 410.
#[derive(Debug)]
pub struct Gone;

impl std::fmt::Display for Gone {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Einladung abgelaufen oder schon verwendet")
    }
}

impl std::error::Error for Gone {}

pub fn is_gone(e: &io::Error) -> bool {
    e.get_ref().is_some_and(|inner| inner.is::<Gone>())
}

fn db_err(e: rusqlite::Error) -> io::Error {
    io::Error::other(e)
}

fn invalid(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, msg.to_owned())
}

/// 32 zufällige Bytes, URL-sicher kodiert.
pub fn random_secret() -> io::Result<String> {
    let mut buf = [0u8; 32];
    getrandom::fill(&mut buf).map_err(|e| io::Error::other(e.to_string()))?;
    Ok(URL_SAFE_NO_PAD.encode(buf))
}

/// Öffentliche Kennung (in Listen, URLs zum Löschen), getrennt vom Geheimnis.
pub fn random_id() -> io::Result<String> {
    Ok(random_secret()?[..16].to_owned())
}

fn hash(secret: &str) -> Vec<u8> {
    Sha256::digest(secret.as_bytes()).to_vec()
}

/// Nutzernamen erscheinen in Pfaden (`~<Besitzer>/…`) und Freigaben: kurz, ohne Trenner und Sonderzeichen.
pub fn check_user_name(name: &str) -> io::Result<()> {
    let ok_len = (1..=32).contains(&name.chars().count());
    let ok_chars = name
        .chars()
        .all(|c| c.is_alphanumeric() || matches!(c, '.' | '_' | '-'));
    // Windows (Sync-Client) kann Ordner mit diesen Namen oder mit Punkt am Ende nicht anlegen.
    let stem = name_key(name.split('.').next().unwrap_or_default());
    let reserved = matches!(stem.as_str(), "con" | "prn" | "aux" | "nul")
        || (stem.len() == 4
            && (stem.starts_with("com") || stem.starts_with("lpt"))
            && stem.ends_with(|c: char| c.is_ascii_digit()));
    if ok_len && ok_chars && !reserved && !name.starts_with('.') && !name.ends_with('.') {
        Ok(())
    } else {
        Err(invalid(
            "Name: 1 bis 32 Zeichen, nur Buchstaben, Ziffern, Punkt, Unterstrich, Bindestrich",
        ))
    }
}

/// Vergleichsform für die Eindeutigkeit; SQLites NOCASE kennt nur ASCII, „Jörg“ und „jörg“ wären sonst zwei Konten.
fn name_key(name: &str) -> String {
    name.to_lowercase()
}

fn user_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<User> {
    Ok(User {
        id: r.get(0)?,
        name: r.get(1)?,
        is_admin: r.get(2)?,
        quota_bytes: r.get(3)?,
        display_name: r.get(4)?,
    })
}

/// Name prüfen und Konto einfügen; vergeben (ohne Gross/Klein) ist ein Konflikt.
fn insert_user(db: &Connection, user: &User) -> io::Result<()> {
    check_user_name(&user.name)?;
    let res = db.execute(
        "INSERT INTO users (id, name, name_key, is_admin, quota_bytes, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![user.id, user.name, name_key(&user.name), user.is_admin, user.quota_bytes, now()],
    );
    match res {
        Err(rusqlite::Error::SqliteFailure(e, _))
            if e.code == rusqlite::ErrorCode::ConstraintViolation =>
        {
            Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "Name ist schon vergeben",
            ))
        }
        other => other.map(|_| ()).map_err(db_err),
    }
}

/// Automatische Admin-Einladungen entstehen nur, solange es kein Konto gibt: offene Admin-Einladungen
/// von vor dem ersten Konto werden widerrufen, damit kein zweiter Weg zum Admin offen bleibt.
fn revoke_bootstrap_invites(db: &Connection) -> io::Result<usize> {
    db.execute(
        "UPDATE invites SET used_at = ?1 WHERE is_admin = 1 AND used_at IS NULL
         AND created_at <= (SELECT MIN(created_at) FROM users)",
        [now()],
    )
    .map_err(db_err)
}

/// Einladung samt is_admin, nur solange offen.
fn open_invite(db: &Connection, secret: &str) -> io::Result<(Invite, bool)> {
    let row = db
        .query_row(
            "SELECT id, name, quota_bytes, created_at, expires_at, is_admin, used_at, user_id FROM invites WHERE secret_hash = ?1",
            [hash(secret)],
            |r| {
                Ok((
                    Invite {
                        id: r.get(0)?,
                        name: r.get(1)?,
                        quota_bytes: r.get(2)?,
                        is_admin: r.get(5)?,
                        existing_account: r.get::<_, Option<String>>(7)?.is_some(),
                        user_id: r.get(7)?,
                        created_at: r.get(3)?,
                        expires_at: r.get(4)?,
                    },
                    r.get::<_, bool>(5)?,
                    r.get::<_, Option<i64>>(6)?,
                ))
            },
        )
        .optional()
        .map_err(db_err)?;
    match row {
        None => Err(io::Error::new(
            io::ErrorKind::NotFound,
            "Einladung unbekannt",
        )),
        Some((invite, _, used)) if used.is_some() || invite.expires_at <= now() => {
            Err(io::Error::other(Gone))
        }
        Some((invite, is_admin, _)) => Ok((invite, is_admin)),
    }
}

const USER_COLS: &str =
    "users.id, users.name, users.is_admin, users.quota_bytes, users.display_name";
/// Erste Spalte nach `USER_COLS`
const AFTER_USER: usize = 5;

impl Accounts {
    /// Eigene Datenbank `data_dir/meta/accounts.db`, getrennt von der Dateiablage.
    pub fn open(data_dir: &Path) -> io::Result<Self> {
        let meta = data_dir.join("meta");
        std::fs::create_dir_all(&meta)?;
        let conn = Connection::open(meta.join("accounts.db")).map_err(db_err)?;
        // WAL mit NORMAL: ein fsync je Checkpoint statt je Commit (auf der USB-Platte je ~33 ms); nach Stromausfall
        // fehlen höchstens die letzten Sitzungen oder Einladungen, die Datei bleibt heil. Schema in einer Transaktion.
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA synchronous=NORMAL;
             PRAGMA foreign_keys=ON;
             BEGIN;
             CREATE TABLE IF NOT EXISTS users (id TEXT PRIMARY KEY, name TEXT NOT NULL,
                 name_key TEXT NOT NULL UNIQUE, is_admin INTEGER NOT NULL, quota_bytes INTEGER, created_at INTEGER NOT NULL);
             CREATE TABLE IF NOT EXISTS passkeys (cred_id TEXT PRIMARY KEY, user_id TEXT NOT NULL REFERENCES users(id),
                 data TEXT NOT NULL, created_at INTEGER NOT NULL);
             CREATE TABLE IF NOT EXISTS sessions (id TEXT PRIMARY KEY, secret_hash BLOB NOT NULL UNIQUE,
                 user_id TEXT NOT NULL REFERENCES users(id), kind TEXT NOT NULL, device TEXT,
                 created_at INTEGER NOT NULL, last_seen_at INTEGER NOT NULL, expires_at INTEGER NOT NULL);
             CREATE TABLE IF NOT EXISTS tokens (id TEXT PRIMARY KEY, secret_hash BLOB NOT NULL UNIQUE,
                 user_id TEXT NOT NULL REFERENCES users(id), name TEXT NOT NULL, scope TEXT NOT NULL, kind TEXT NOT NULL,
                 created_at INTEGER NOT NULL, last_used_at INTEGER);
             CREATE TABLE IF NOT EXISTS invites (id TEXT PRIMARY KEY, secret_hash BLOB NOT NULL UNIQUE, name TEXT,
                 quota_bytes INTEGER, is_admin INTEGER NOT NULL, created_at INTEGER NOT NULL, expires_at INTEGER NOT NULL,
                 used_at INTEGER);
             CREATE TABLE IF NOT EXISTS oauth_codes (code_hash BLOB PRIMARY KEY, client_id TEXT NOT NULL,
                 user_id TEXT NOT NULL REFERENCES users(id), redirect_uri TEXT NOT NULL, challenge TEXT NOT NULL,
                 scope TEXT NOT NULL, expires_at INTEGER NOT NULL);
             CREATE TABLE IF NOT EXISTS shares (id TEXT PRIMARY KEY, owner_id TEXT NOT NULL REFERENCES users(id),
                 entry_id TEXT NOT NULL, name TEXT NOT NULL, name_key TEXT NOT NULL, grantee_id TEXT NOT NULL REFERENCES users(id),
                 permission TEXT NOT NULL, created_at INTEGER NOT NULL,
                 UNIQUE (owner_id, entry_id, grantee_id), UNIQUE (grantee_id, owner_id, name_key));
             CREATE TABLE IF NOT EXISTS libraries (id TEXT PRIMARY KEY, name TEXT NOT NULL, name_key TEXT NOT NULL UNIQUE,
                 created_at INTEGER NOT NULL);
             CREATE TABLE IF NOT EXISTS library_members (library_id TEXT NOT NULL REFERENCES libraries(id),
                 user_id TEXT NOT NULL REFERENCES users(id), permission TEXT NOT NULL, PRIMARY KEY (library_id, user_id));
             COMMIT;",
        )
        .map_err(db_err)?;
        // OAuth-Grants sind Tokens mit Ablauf, Client und Refresh-Geheimnis; ältere Datenbanken bekommen die Spalten nachgereicht, ganz oder gar nicht.
        if conn
            .prepare("SELECT expires_at FROM tokens LIMIT 0")
            .is_err()
        {
            conn.execute_batch(
                "BEGIN;
                 ALTER TABLE tokens ADD COLUMN expires_at INTEGER;
                 ALTER TABLE tokens ADD COLUMN client_id TEXT;
                 ALTER TABLE tokens ADD COLUMN refresh_hash BLOB;
                 ALTER TABLE tokens ADD COLUMN prev_refresh_hash BLOB;
                 COMMIT;",
            )
            .map_err(db_err)?;
        }
        // Passkeys tragen einen Namen (alte heissen `Passkey`), Sitzungen den Passkey, mit dem sie angemeldet wurden.
        if conn.prepare("SELECT name FROM passkeys LIMIT 0").is_err() {
            conn.execute_batch(
                "BEGIN;
                 ALTER TABLE passkeys ADD COLUMN name TEXT;
                 ALTER TABLE sessions ADD COLUMN cred_id TEXT;
                 COMMIT;",
            )
            .map_err(db_err)?;
        }
        if conn
            .prepare("SELECT display_name FROM users LIMIT 0")
            .is_err()
        {
            conn.execute("ALTER TABLE users ADD COLUMN display_name TEXT", [])
                .map_err(db_err)?;
        }
        // Einladungen können einen Passkey an ein bestehendes Konto hängen
        if conn.prepare("SELECT user_id FROM invites LIMIT 0").is_err() {
            conn.execute(
                "ALTER TABLE invites ADD COLUMN user_id TEXT REFERENCES users(id) ON DELETE CASCADE",
                [],
            )
            .map_err(db_err)?;
        }
        conn.execute_batch(
            "CREATE UNIQUE INDEX IF NOT EXISTS tokens_refresh ON tokens(refresh_hash);
             CREATE INDEX IF NOT EXISTS tokens_prev_refresh ON tokens(prev_refresh_hash);",
        )
        .map_err(db_err)?;
        Ok(Self {
            db: Mutex::new(conn),
        })
    }

    fn lock(&self) -> io::Result<MutexGuard<'_, Connection>> {
        self.db
            .lock()
            .map_err(|_| io::Error::other("Datenbanksperre nach Absturz unbrauchbar"))
    }

    /// Anzeigename setzen; leer entfernt ihn. Höchstens 60 Zeichen.
    pub fn set_display_name(&self, user_id: &str, name: &str) -> io::Result<Option<String>> {
        let name = name.trim();
        if name.chars().count() > 60 || name.chars().any(char::is_control) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Anzeigename höchstens 60 Zeichen, ohne Steuerzeichen",
            ));
        }
        let name = (!name.is_empty()).then(|| name.to_owned());
        self.lock()?
            .execute(
                "UPDATE users SET display_name = ?2 WHERE id = ?1",
                params![user_id, name],
            )
            .map_err(db_err)?;
        Ok(name)
    }

    /// Alle Konten (id, Name) nach Name, für Auswahllisten der Verwaltung.
    pub fn users(&self) -> io::Result<Vec<(String, String)>> {
        let db = self.lock()?;
        let mut stmt = db
            .prepare("SELECT id, name FROM users ORDER BY name_key")
            .map_err(db_err)?;
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(db_err)?
            .collect::<Result<_, _>>()
            .map_err(db_err)
    }

    /// Neues Konto. Name wird geprüft; vergeben (ohne Gross/Klein) ist ein Konflikt.
    pub fn create_user(
        &self,
        name: &str,
        is_admin: bool,
        quota_bytes: Option<i64>,
    ) -> io::Result<User> {
        let user = User {
            id: random_id()?,
            name: name.to_owned(),
            is_admin,
            quota_bytes,
            display_name: None,
        };
        insert_user(&*self.lock()?, &user)?;
        Ok(user)
    }

    pub fn user_count(&self) -> io::Result<i64> {
        self.lock()?
            .query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0))
            .map_err(db_err)
    }

    pub fn name_taken(&self, name: &str) -> io::Result<bool> {
        self.lock()?
            .query_row(
                "SELECT 1 FROM users WHERE name_key = ?1",
                [name_key(name)],
                |_| Ok(()),
            )
            .optional()
            .map(|r| r.is_some())
            .map_err(db_err)
    }

    // ---------- Passkeys ----------

    /// Gespeicherter Passkey (JSON) und sein Nutzer.
    pub fn passkey(&self, cred_id: &str) -> io::Result<Option<(User, String)>> {
        let sql = format!(
            "SELECT {USER_COLS}, passkeys.data FROM passkeys JOIN users ON users.id = passkeys.user_id WHERE cred_id = ?1"
        );
        self.lock()?
            .query_row(&sql, [cred_id], |r| {
                Ok((user_from_row(r)?, r.get(AFTER_USER)?))
            })
            .optional()
            .map_err(db_err)
    }

    /// Nach einer Anmeldung: Zähler und Backup-Status im gespeicherten Passkey nachführen.
    pub fn update_passkey(&self, cred_id: &str, data: &str) -> io::Result<()> {
        self.lock()?
            .execute(
                "UPDATE passkeys SET data = ?2 WHERE cred_id = ?1",
                [cred_id, data],
            )
            .map_err(db_err)?;
        Ok(())
    }

    // ---------- Einladungen ----------

    /// Neue Einladung; das Geheimnis kommt in den Link und wird nie wieder gezeigt.
    pub fn create_invite(
        &self,
        name: Option<&str>,
        quota_bytes: Option<i64>,
        is_admin: bool,
        valid_secs: i64,
    ) -> io::Result<(Invite, String)> {
        let secret = random_secret()?;
        let now = now();
        let invite = Invite {
            id: random_id()?,
            name: name.map(str::to_owned),
            quota_bytes,
            is_admin,
            existing_account: false,
            user_id: None,
            created_at: now,
            expires_at: now + valid_secs,
        };
        self.lock()?
            .execute(
                "INSERT INTO invites (id, secret_hash, name, quota_bytes, is_admin, created_at, expires_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![invite.id, hash(&secret), invite.name, quota_bytes, is_admin, now, invite.expires_at],
            )
            .map_err(db_err)?;
        Ok((invite, secret))
    }

    /// Einladung, die einen weiteren Passkey an das Konto `name` hängt (einmal einlösbar); unbekannt → NotFound.
    pub fn create_passkey_invite(
        &self,
        name: &str,
        valid_secs: i64,
    ) -> io::Result<(Invite, String)> {
        let db = self.lock()?;
        let (user_id, name): (String, String) = db
            .query_row(
                "SELECT id, name FROM users WHERE name_key = ?1",
                [name_key(name)],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(db_err)?
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "Konto unbekannt"))?;
        let secret = random_secret()?;
        let now = now();
        let invite = Invite {
            id: random_id()?,
            name: Some(name),
            quota_bytes: None,
            is_admin: false,
            existing_account: true,
            user_id: Some(user_id),
            created_at: now,
            expires_at: now + valid_secs,
        };
        db.execute(
            "INSERT INTO invites (id, secret_hash, name, is_admin, created_at, expires_at, user_id)
             VALUES (?1, ?2, ?3, 0, ?4, ?5, ?6)",
            params![
                invite.id,
                hash(&secret),
                invite.name,
                now,
                invite.expires_at,
                invite.user_id
            ],
        )
        .map_err(db_err)?;
        Ok((invite, secret))
    }

    /// Gültige Einladung zum Link-Geheimnis; unbekannt → NotFound, abgelaufen oder eingelöst → [`Gone`].
    pub fn invite(&self, secret: &str) -> io::Result<Invite> {
        open_invite(&*self.lock()?, secret).map(|(invite, _)| invite)
    }

    /// Widerruft die beim Start ohne Konto erzeugten Admin-Einladungen, sobald es ein Konto gibt.
    pub fn revoke_bootstrap_invites(&self) -> io::Result<usize> {
        revoke_bootstrap_invites(&*self.lock()?)
    }

    /// Gibt es eine offene Admin-Einladung (nicht abgelaufen, nicht eingelöst)?
    pub fn has_open_admin_invite(&self) -> io::Result<bool> {
        self.lock()?
            .query_row(
                "SELECT 1 FROM invites WHERE is_admin = 1 AND used_at IS NULL AND expires_at > ?1 LIMIT 1",
                [now()],
                |_| Ok(()),
            )
            .optional()
            .map(|r| r.is_some())
            .map_err(db_err)
    }

    /// Offene Einladungen (nicht abgelaufen, nicht eingelöst), neueste zuerst.
    pub fn invites(&self) -> io::Result<Vec<Invite>> {
        let db = self.lock()?;
        let mut stmt = db
            .prepare(
                "SELECT id, name, quota_bytes, created_at, expires_at, is_admin, user_id FROM invites
                 WHERE used_at IS NULL AND expires_at > ?1 ORDER BY created_at DESC",
            )
            .map_err(db_err)?;
        stmt.query_map([now()], |r| {
            Ok(Invite {
                id: r.get(0)?,
                name: r.get(1)?,
                quota_bytes: r.get(2)?,
                is_admin: r.get(5)?,
                existing_account: r.get::<_, Option<String>>(6)?.is_some(),
                user_id: r.get(6)?,
                created_at: r.get(3)?,
                expires_at: r.get(4)?,
            })
        })
        .map_err(db_err)?
        .collect::<Result<_, _>>()
        .map_err(db_err)
    }

    /// Einladung zurückziehen: gilt danach als eingelöst (410), die Zeile bleibt für die Nachvollziehbarkeit.
    pub fn revoke_invite(&self, id: &str) -> io::Result<()> {
        let n = self
            .lock()?
            .execute(
                "UPDATE invites SET used_at = ?2 WHERE id = ?1 AND used_at IS NULL",
                params![id, now()],
            )
            .map_err(db_err)?;
        if n == 0 {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "Einladung nicht offen",
            ));
        }
        Ok(())
    }

    /// Einladung einlösen: Konto mit Passkey anlegen und Einladung entwerten, alles oder nichts.
    pub fn accept_invite(
        &self,
        secret: &str,
        user_id: &str,
        name: &str,
        cred_id: &str,
        passkey: &str,
    ) -> io::Result<User> {
        let mut db = self.lock()?;
        let tx = db.transaction().map_err(db_err)?;
        let (invite, is_admin) = open_invite(&tx, secret)?;
        if let Some(existing) = &invite.user_id {
            // Weiterer Passkey für ein bestehendes Konto: Name und Rechte bleiben, wie sie sind
            tx.execute(
                "INSERT INTO passkeys (cred_id, user_id, data, created_at) VALUES (?1, ?2, ?3, ?4)",
                params![cred_id, existing, passkey, now()],
            )
            .map_err(db_err)?;
            tx.execute(
                "UPDATE invites SET used_at = ?2 WHERE id = ?1",
                params![invite.id, now()],
            )
            .map_err(db_err)?;
            let user = tx
                .query_row(
                    &format!("SELECT {USER_COLS} FROM users WHERE id = ?1"),
                    [existing],
                    user_from_row,
                )
                .map_err(db_err)?;
            tx.commit().map_err(db_err)?;
            return Ok(user);
        }
        let user = User {
            id: user_id.to_owned(),
            name: name.to_owned(),
            is_admin,
            quota_bytes: invite.quota_bytes,
            display_name: None,
        };
        insert_user(&tx, &user)?;
        revoke_bootstrap_invites(&tx)?;
        tx.execute(
            "INSERT INTO passkeys (cred_id, user_id, data, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![cred_id, user.id, passkey, now()],
        )
        .map_err(db_err)?;
        tx.execute(
            "UPDATE invites SET used_at = ?2 WHERE id = ?1",
            params![invite.id, now()],
        )
        .map_err(db_err)?;
        tx.commit().map_err(db_err)?;
        Ok(user)
    }

    /// Neue Sitzung; das zurückgegebene Geheimnis kommt in den Cookie und wird nie wieder gezeigt.
    pub fn create_session(
        &self,
        user_id: &str,
        kind: &str,
        device: Option<&str>,
    ) -> io::Result<String> {
        let secret = random_secret()?;
        let now = now();
        self.lock()?
            .execute(
                "INSERT INTO sessions (id, secret_hash, user_id, kind, device, created_at, last_seen_at, expires_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6, ?7)",
                params![random_id()?, hash(&secret), user_id, kind, device, now, now + SESSION_SECS],
            )
            .map_err(db_err)?;
        Ok(secret)
    }

    /// Sitzungs-Cookie oder Bearer-Token zu Nutzer. `None` heisst unbekannt, abgelaufen oder widerrufen.
    pub fn authenticate(&self, secret: &str) -> io::Result<Option<Auth>> {
        let db = self.lock()?;
        let h = hash(secret);
        let now = now();
        let session = db
            .query_row(
                &format!(
                    "SELECT {USER_COLS}, sessions.id, sessions.last_seen_at FROM sessions
                     JOIN users ON users.id = sessions.user_id WHERE secret_hash = ?1 AND expires_at > ?2"
                ),
                params![h, now],
                |r| {
                    Ok((
                        user_from_row(r)?,
                        r.get::<_, String>(AFTER_USER)?,
                        r.get::<_, i64>(AFTER_USER + 1)?,
                    ))
                },
            )
            .optional()
            .map_err(db_err)?;
        if let Some((user, id, last_seen)) = session {
            if now - last_seen >= TOUCH_SECS {
                db.execute(
                    "UPDATE sessions SET last_seen_at = ?2 WHERE id = ?1",
                    params![id, now],
                )
                .map_err(db_err)?;
            }
            return Ok(Some(Auth {
                user,
                via: Via::Session { id },
            }));
        }
        let token = db
            .query_row(
                &format!(
                    "SELECT {USER_COLS}, tokens.id, tokens.scope, tokens.kind, tokens.last_used_at FROM tokens
                     JOIN users ON users.id = tokens.user_id
                     WHERE secret_hash = ?1 AND (tokens.expires_at IS NULL OR tokens.expires_at > ?2)"
                ),
                params![h, now],
                |r| {
                    Ok((
                        user_from_row(r)?,
                        r.get::<_, String>(AFTER_USER)?,
                        r.get::<_, String>(AFTER_USER + 1)?,
                        r.get::<_, String>(AFTER_USER + 2)?,
                        r.get::<_, Option<i64>>(AFTER_USER + 3)?,
                    ))
                },
            )
            .optional()
            .map_err(db_err)?;
        let Some((user, id, scope, kind, last_used)) = token else {
            return Ok(None);
        };
        if last_used.is_none_or(|t| now - t >= TOUCH_SECS) {
            db.execute(
                "UPDATE tokens SET last_used_at = ?2 WHERE id = ?1",
                params![id, now],
            )
            .map_err(db_err)?;
        }
        Ok(Some(Auth {
            user,
            via: Via::Token { id, scope, kind },
        }))
    }

    /// Eigene Sitzungen; ein Admin sieht alle. Abgelaufene fehlen.
    pub fn sessions(&self, auth: &Auth) -> io::Result<Vec<Session>> {
        let db = self.lock()?;
        let mut stmt = db
            .prepare(
                "SELECT sessions.id, users.name, kind, device, sessions.created_at, last_seen_at FROM sessions
                 JOIN users ON users.id = sessions.user_id
                 WHERE expires_at > ?1 AND (?2 OR users.id = ?3) ORDER BY last_seen_at DESC",
            )
            .map_err(db_err)?;
        stmt.query_map(params![now(), auth.user.is_admin, auth.user.id], |r| {
            Ok(Session {
                id: r.get(0)?,
                user: r.get(1)?,
                kind: r.get(2)?,
                device: r.get(3)?,
                created_at: r.get(4)?,
                last_seen_at: r.get(5)?,
            })
        })
        .map_err(db_err)?
        .collect::<Result<_, _>>()
        .map_err(db_err)
    }

    /// Eigene Sitzung beenden; fremde nur als Admin.
    pub fn delete_session(&self, auth: &Auth, id: &str) -> io::Result<()> {
        let db = self.lock()?;
        let owner: Option<String> = db
            .query_row("SELECT user_id FROM sessions WHERE id = ?1", [id], |r| {
                r.get(0)
            })
            .optional()
            .map_err(db_err)?;
        match owner {
            None => Err(io::Error::new(
                io::ErrorKind::NotFound,
                "Sitzung nicht gefunden",
            )),
            Some(o) if o != auth.user.id && !auth.user.is_admin => Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "fremde Sitzung",
            )),
            Some(_) => {
                db.execute("DELETE FROM sessions WHERE id = ?1", [id])
                    .map_err(db_err)?;
                Ok(())
            }
        }
    }

    /// Neues API-Token; das Geheimnis gibt es nur in dieser Antwort.
    pub fn create_token(
        &self,
        user_id: &str,
        name: &str,
        scope: &str,
        kind: &str,
    ) -> io::Result<(Token, String)> {
        if name.trim().is_empty() || name.chars().count() > 100 {
            return Err(invalid("Name: 1 bis 100 Zeichen"));
        }
        if !matches!(scope, "read" | "write") || !matches!(kind, "mcp" | "device") {
            return Err(invalid("scope read|write, kind mcp|device"));
        }
        let secret = random_secret()?;
        let token = Token {
            id: random_id()?,
            name: name.to_owned(),
            scope: scope.to_owned(),
            kind: kind.to_owned(),
            created_at: now(),
            last_used_at: None,
            expires_at: None,
        };
        self.lock()?
            .execute(
                "INSERT INTO tokens (id, secret_hash, user_id, name, scope, kind, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![token.id, hash(&secret), user_id, token.name, token.scope, token.kind, token.created_at],
            )
            .map_err(db_err)?;
        Ok((token, secret))
    }

    pub fn tokens(&self, user_id: &str) -> io::Result<Vec<Token>> {
        let db = self.lock()?;
        let mut stmt = db
            .prepare(
                "SELECT id, name, scope, kind, created_at, last_used_at, expires_at FROM tokens WHERE user_id = ?1 ORDER BY created_at DESC, rowid DESC",
            )
            .map_err(db_err)?;
        stmt.query_map([user_id], |r| {
            Ok(Token {
                id: r.get(0)?,
                name: r.get(1)?,
                scope: r.get(2)?,
                kind: r.get(3)?,
                created_at: r.get(4)?,
                last_used_at: r.get(5)?,
                expires_at: r.get(6)?,
            })
        })
        .map_err(db_err)?
        .collect::<Result<_, _>>()
        .map_err(db_err)
    }

    /// Nur eigene Tokens; ein fremdes ist 403, ein unbekanntes 404.
    pub fn delete_token(&self, user_id: &str, id: &str) -> io::Result<()> {
        let db = self.lock()?;
        let owner: Option<String> = db
            .query_row("SELECT user_id FROM tokens WHERE id = ?1", [id], |r| {
                r.get(0)
            })
            .optional()
            .map_err(db_err)?;
        match owner {
            None => Err(io::Error::new(
                io::ErrorKind::NotFound,
                "Token nicht gefunden",
            )),
            Some(o) if o != user_id => Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "fremdes Token",
            )),
            Some(_) => {
                db.execute("DELETE FROM tokens WHERE id = ?1", [id])
                    .map_err(db_err)?;
                Ok(())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn accounts(name: &str) -> Accounts {
        let dir = std::env::temp_dir().join(format!("dr-accounts-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Accounts::open(&dir).unwrap()
    }

    #[test]
    fn passkey_invite_adds_a_passkey_to_the_existing_account() {
        let a = accounts("passkey-einladung");
        assert_eq!(
            a.create_passkey_invite("niemand", 3600).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        let (_, first) = a.create_invite(None, None, true, 3600).unwrap();
        let seya = a.accept_invite(&first, "u1", "Seya", "alt", "{}").unwrap();

        let (invite, secret) = a.create_passkey_invite("seya", 3600).unwrap();
        assert!(invite.existing_account && !invite.is_admin);
        assert_eq!(invite.name.as_deref(), Some("Seya"));
        let shown = a.invite(&secret).unwrap();
        assert_eq!(shown.user_id.as_deref(), Some("u1"));

        // Name und id aus dem Aufruf zählen nicht: das bestehende Konto bekommt den Passkey
        let user = a
            .accept_invite(&secret, "u2", "fremd", "neu", "{}")
            .unwrap();
        assert_eq!((user.id.as_str(), user.is_admin), ("u1", seya.is_admin));
        assert_eq!(a.user_count().unwrap(), 1);
        assert_eq!(a.passkey("neu").unwrap().unwrap().0.id, "u1");
        assert!(is_gone(&a.invite(&secret).unwrap_err()), "nur einmal");
    }

    #[test]
    fn first_account_revokes_automatic_admin_invites_but_not_later_ones() {
        let a = accounts("bootstrap-widerruf");
        let (first, secret) = a.create_invite(None, None, true, 3600).unwrap();
        let (stacked, _) = a.create_invite(None, None, true, 3600).unwrap();
        assert!(first.is_admin && stacked.is_admin);
        a.lock()
            .unwrap()
            .execute("UPDATE invites SET created_at = created_at - 10", [])
            .unwrap();
        a.accept_invite(&secret, "u1", "seya", "k1", "{}").unwrap();
        assert!(
            a.invites().unwrap().is_empty(),
            "gestapelte automatische verfallen"
        );

        // Später per CLI angelegt (nach dem ersten Konto): bleibt auch beim Neustart offen
        a.lock()
            .unwrap()
            .execute("UPDATE users SET created_at = created_at - 10", [])
            .unwrap();
        let (later, _) = a.create_invite(None, None, true, 3600).unwrap();
        assert_eq!(a.revoke_bootstrap_invites().unwrap(), 0);
        assert_eq!(a.invites().unwrap()[0].id, later.id);
    }

    fn add_user(a: &Accounts, id: &str, name: &str, admin: bool) -> Auth {
        a.lock()
            .unwrap()
            .execute(
                "INSERT INTO users (id, name, name_key, is_admin, created_at) VALUES (?1, ?2, ?2, ?3, 0)",
                params![id, name, admin],
            )
            .unwrap();
        let secret = a.create_session(id, "web", None).unwrap();
        a.authenticate(&secret).unwrap().unwrap()
    }

    #[test]
    fn session_secret_authenticates_and_is_not_stored_in_clear() {
        let a = accounts("session");
        let auth = add_user(&a, "u1", "seya", true);
        assert_eq!(auth.user.name, "seya");
        assert!(matches!(auth.via, Via::Session { .. }));
        assert!(a.authenticate("falsch").unwrap().is_none());
        let stored: i64 = a
            .lock()
            .unwrap()
            .query_row("SELECT COUNT(*) FROM sessions WHERE typeof(secret_hash) = 'blob' AND length(secret_hash) = 32", [], |r| r.get(0))
            .unwrap();
        assert_eq!(stored, 1);
    }

    #[test]
    fn expired_session_no_longer_authenticates() {
        let a = accounts("expired");
        add_user(&a, "u1", "seya", false);
        let secret = a.create_session("u1", "web", None).unwrap();
        a.lock()
            .unwrap()
            .execute("UPDATE sessions SET expires_at = 0", [])
            .unwrap();
        assert!(a.authenticate(&secret).unwrap().is_none());
    }

    #[test]
    fn token_roundtrip_and_foreign_delete_is_forbidden() {
        let a = accounts("token");
        let seya = add_user(&a, "u1", "seya", true);
        let gast = add_user(&a, "u2", "gast", false);
        let (token, secret) = a.create_token("u1", "Gemini", "read", "mcp").unwrap();
        let auth = a.authenticate(&secret).unwrap().unwrap();
        assert_eq!(auth.user.id, "u1");
        assert_eq!(
            auth.via,
            Via::Token {
                id: token.id.clone(),
                scope: "read".into(),
                kind: "mcp".into()
            }
        );
        assert!(a.tokens("u1").unwrap()[0].last_used_at.is_some());
        assert!(a.tokens("u2").unwrap().is_empty());

        let e = a.delete_token(&gast.user.id, &token.id).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::PermissionDenied);
        a.delete_token(&seya.user.id, &token.id).unwrap();
        assert!(a.authenticate(&secret).unwrap().is_none());
        let e = a.delete_token(&seya.user.id, &token.id).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn token_input_is_checked() {
        let a = accounts("token-input");
        add_user(&a, "u1", "seya", false);
        for (name, scope, kind) in [
            ("", "read", "mcp"),
            ("x", "admin", "mcp"),
            ("x", "read", "web"),
        ] {
            let e = a.create_token("u1", name, scope, kind).unwrap_err();
            assert_eq!(e.kind(), io::ErrorKind::InvalidInput);
        }
    }

    #[test]
    fn only_admin_sees_and_ends_foreign_sessions() {
        let a = accounts("sessions");
        let seya = add_user(&a, "u1", "seya", true);
        let gast = add_user(&a, "u2", "gast", false);
        assert_eq!(a.sessions(&seya).unwrap().len(), 2);
        let own = a.sessions(&gast).unwrap();
        assert_eq!(own.len(), 1);
        assert_eq!(own[0].user, "gast");

        let Via::Session { id: seya_session } = &seya.via else {
            unreachable!()
        };
        let e = a.delete_session(&gast, seya_session).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::PermissionDenied);
        a.delete_session(&seya, &own[0].id).unwrap();
        assert_eq!(a.sessions(&seya).unwrap().len(), 1);
    }

    #[test]
    fn user_name_is_unique_ignoring_case() {
        let a = accounts("unique");
        a.create_user("Seya", true, None).unwrap();
        let e = a.create_user("seya", false, None).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::AlreadyExists);
        a.create_user("Jörg", false, None).unwrap();
        let e = a.create_user("JÖRG", false, None).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(
            a.create_user("a/b", false, None).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
    }

    #[test]
    fn invite_is_accepted_once_and_expires() {
        let a = accounts("invite");
        let (invite, secret) = a
            .create_invite(Some("anna"), Some(10), false, 3600)
            .unwrap();
        assert_eq!(a.invite(&secret).unwrap().id, invite.id);
        assert_eq!(
            a.invite("falsch").unwrap_err().kind(),
            io::ErrorKind::NotFound
        );

        let user = a
            .accept_invite(&secret, "uid", "anna", "cred1", "{}")
            .unwrap();
        assert_eq!((user.is_admin, user.quota_bytes), (false, Some(10)));
        let (owner, data) = a.passkey("cred1").unwrap().unwrap();
        assert_eq!((owner.name.as_str(), data.as_str()), ("anna", "{}"));
        assert!(is_gone(&a.invite(&secret).unwrap_err()));
        assert!(is_gone(
            &a.accept_invite(&secret, "u2", "bob", "cred2", "{}")
                .unwrap_err()
        ));

        let (_, old) = a.create_invite(None, None, true, 0).unwrap();
        assert!(is_gone(&a.invite(&old).unwrap_err()));
    }

    #[test]
    fn revoked_invite_is_gone_and_not_listed() {
        let a = accounts("invite-revoke");
        let (invite, secret) = a.create_invite(None, None, false, 3600).unwrap();
        assert_eq!(a.invites().unwrap().len(), 1);
        a.revoke_invite(&invite.id).unwrap();
        assert!(a.invites().unwrap().is_empty());
        assert!(is_gone(&a.invite(&secret).unwrap_err()));
        assert_eq!(
            a.revoke_invite(&invite.id).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
    }

    #[test]
    fn taken_name_leaves_invite_open() {
        let a = accounts("invite-conflict");
        a.create_user("anna", false, None).unwrap();
        let (_, secret) = a.create_invite(None, None, true, 3600).unwrap();
        let e = a
            .accept_invite(&secret, "uid", "Anna", "cred1", "{}")
            .unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::AlreadyExists);
        assert!(a.passkey("cred1").unwrap().is_none());
        let user = a
            .accept_invite(&secret, "uid", "seya", "cred1", "{}")
            .unwrap();
        assert!(user.is_admin);
    }

    #[test]
    fn user_names_are_checked() {
        for ok in ["seya", "Anna-Lena", "max_1", "jörg", "console", "com10"] {
            check_user_name(ok).unwrap();
        }
        for bad in [
            "",
            "a/b",
            "@lib",
            "~x",
            ".",
            "..",
            "a b",
            "CON",
            "nul.txt",
            "Com1",
            "lpt9",
            "seya.",
            &"x".repeat(33),
        ] {
            assert!(check_user_name(bad).is_err(), "{bad:?}");
        }
    }
}
