//! Eigene Passkeys verwalten: auflisten, hinzufügen, umbenennen, entfernen (nie den letzten).

use super::*;

#[derive(Debug, Serialize, PartialEq)]
pub struct PasskeyInfo {
    pub id: String,
    pub name: String,
    pub created_at: i64,
}

/// Ohne eigenen Namen (alte Passkeys, leere Eingabe) heisst er so.
const DEFAULT_NAME: &str = "Passkey";

/// Leer heisst `Passkey`; sonst 1 bis 64 Zeichen ohne Steuerzeichen.
pub fn passkey_name(name: Option<&str>) -> io::Result<String> {
    let name = name.map(str::trim).unwrap_or_default();
    if name.is_empty() {
        return Ok(DEFAULT_NAME.into());
    }
    if name.chars().count() > 64 || name.chars().any(char::is_control) {
        return Err(invalid("Name: höchstens 64 Zeichen, keine Steuerzeichen"));
    }
    Ok(name.into())
}

fn info_from_row(r: &rusqlite::Row) -> rusqlite::Result<PasskeyInfo> {
    Ok(PasskeyInfo {
        id: r.get(0)?,
        name: r
            .get::<_, Option<String>>(1)?
            .unwrap_or_else(|| DEFAULT_NAME.into()),
        created_at: r.get(2)?,
    })
}

const COLS: &str = "cred_id, name, created_at";

fn own(db: &Connection, user_id: &str, id: &str) -> io::Result<PasskeyInfo> {
    db.query_row(
        &format!("SELECT {COLS} FROM passkeys WHERE cred_id = ?1 AND user_id = ?2"),
        [id, user_id],
        info_from_row,
    )
    .optional()
    .map_err(db_err)?
    .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "Passkey nicht gefunden"))
}

impl Accounts {
    /// Passkeys eines Nutzers, älteste zuerst.
    pub fn passkeys_of(&self, user_id: &str) -> io::Result<Vec<PasskeyInfo>> {
        let db = self.lock()?;
        let mut stmt = db
            .prepare(&format!(
                "SELECT {COLS} FROM passkeys WHERE user_id = ?1 ORDER BY created_at, cred_id"
            ))
            .map_err(db_err)?;
        stmt.query_map([user_id], info_from_row)
            .map_err(db_err)?
            .collect::<Result<_, _>>()
            .map_err(db_err)
    }

    /// Gespeicherte Passkeys (JSON) eines Nutzers, damit das Gerät keinen doppelten anlegt.
    pub fn passkey_data_of(&self, user_id: &str) -> io::Result<Vec<String>> {
        let db = self.lock()?;
        let mut stmt = db
            .prepare("SELECT data FROM passkeys WHERE user_id = ?1")
            .map_err(db_err)?;
        stmt.query_map([user_id], |r| r.get(0))
            .map_err(db_err)?
            .collect::<Result<_, _>>()
            .map_err(db_err)
    }

    pub fn add_passkey(
        &self,
        user_id: &str,
        cred_id: &str,
        data: &str,
        name: &str,
    ) -> io::Result<PasskeyInfo> {
        let db = self.lock()?;
        db.execute(
            "INSERT INTO passkeys (cred_id, user_id, data, created_at, name) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![cred_id, user_id, data, now(), name],
        )
        .map_err(|e| match e.sqlite_error_code() {
            Some(rusqlite::ErrorCode::ConstraintViolation) => {
                io::Error::new(io::ErrorKind::AlreadyExists, "Passkey ist schon registriert")
            }
            _ => db_err(e),
        })?;
        own(&db, user_id, cred_id)
    }

    pub fn rename_passkey(&self, user_id: &str, id: &str, name: &str) -> io::Result<PasskeyInfo> {
        let db = self.lock()?;
        db.execute(
            "UPDATE passkeys SET name = ?3 WHERE cred_id = ?1 AND user_id = ?2",
            [id, user_id, name],
        )
        .map_err(db_err)?;
        own(&db, user_id, id)
    }

    /// Sitzung nach einer Passkey-Anmeldung; sie endet, wenn dieser Passkey entfernt wird.
    pub fn create_passkey_session(&self, user_id: &str, cred_id: &str) -> io::Result<String> {
        let secret = self.create_session(user_id, "web", None)?;
        self.lock()?
            .execute(
                "UPDATE sessions SET cred_id = ?2 WHERE secret_hash = ?1",
                params![hash(&secret), cred_id],
            )
            .map_err(db_err)?;
        Ok(secret)
    }

    /// Wann die Sitzung angemeldet wurde; `None`, wenn es sie nicht gibt.
    pub fn session_started(&self, session_id: &str) -> io::Result<Option<i64>> {
        self.lock()?
            .query_row(
                "SELECT created_at FROM sessions WHERE id = ?1",
                [session_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(db_err)
    }

    /// Entfernt einen eigenen Passkey samt der mit ihm angemeldeten Sitzungen; den letzten nicht,
    /// sonst käme niemand mehr ins Konto (409).
    pub fn delete_passkey(&self, user_id: &str, id: &str) -> io::Result<()> {
        let mut db = self.lock()?;
        own(&db, user_id, id)?;
        let tx = db.transaction().map_err(db_err)?;
        // Prüfen und Löschen in einer Anweisung: zwei gleichzeitige Aufrufe können nicht beide den vorletzten entfernen
        let n = tx
            .execute(
                "DELETE FROM passkeys WHERE cred_id = ?1 AND user_id = ?2
                 AND (SELECT COUNT(*) FROM passkeys WHERE user_id = ?2) > 1",
                [id, user_id],
            )
            .map_err(db_err)?;
        if n == 0 {
            // AlreadyExists wird zu 409 `conflict`
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "Der letzte Passkey lässt sich nicht entfernen",
            ));
        }
        tx.execute(
            "DELETE FROM sessions WHERE cred_id = ?1 AND user_id = ?2",
            [id, user_id],
        )
        .map_err(db_err)?;
        tx.commit().map_err(db_err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::tests::accounts;

    #[test]
    fn manage_own_passkeys_but_never_the_last_or_foreign_ones() {
        let a = accounts("passkeys");
        a.create_user("anna", false, None).unwrap();
        a.create_user("bert", false, None).unwrap();
        let users = a.users().unwrap();
        let (anna, bert) = (&users[0].0, &users[1].0);
        a.add_passkey(anna, "k1", "{}", "Handy").unwrap();
        a.add_passkey(bert, "b1", "{}", "Passkey").unwrap();
        assert_eq!(
            a.add_passkey(anna, "k1", "{}", "x").unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );

        assert_eq!(
            a.delete_passkey(anna, "k1").unwrap_err().kind(),
            io::ErrorKind::AlreadyExists,
            "letzter bleibt"
        );
        a.add_passkey(anna, "k2", "{}", "Mac").unwrap();
        assert_eq!(
            a.rename_passkey(anna, "k2", "MacBook").unwrap().name,
            "MacBook"
        );
        assert_eq!(
            a.rename_passkey(anna, "b1", "fremd").unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        assert_eq!(
            a.delete_passkey(anna, "b1").unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        let with_k1 = a.create_passkey_session(anna, "k1").unwrap();
        let with_k2 = a.create_passkey_session(anna, "k2").unwrap();
        let Via::Session { id } = a.authenticate(&with_k2).unwrap().unwrap().via else {
            unreachable!()
        };
        assert!(a.session_started(&id).unwrap().is_some());
        a.delete_passkey(anna, "k1").unwrap();
        assert!(
            a.authenticate(&with_k1).unwrap().is_none(),
            "Sitzung des entfernten Passkeys endet"
        );
        assert!(a.authenticate(&with_k2).unwrap().is_some());
        let left = a.passkeys_of(anna).unwrap();
        assert_eq!((left.len(), left[0].name.as_str()), (1, "MacBook"));
        assert_eq!(a.passkey_data_of(anna).unwrap().len(), 1);
    }

    #[test]
    fn passkey_names() {
        assert_eq!(passkey_name(None).unwrap(), "Passkey");
        assert_eq!(passkey_name(Some("  ")).unwrap(), "Passkey");
        assert_eq!(passkey_name(Some(" iPhone ")).unwrap(), "iPhone");
        assert!(passkey_name(Some("a\nb")).is_err());
        assert!(passkey_name(Some(&"x".repeat(65))).is_err());
    }
}
