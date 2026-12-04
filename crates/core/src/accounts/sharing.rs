//! Freigaben (ein Eintrag der eigenen Ablage für einen anderen Nutzer) und Bibliotheken (gemeinsame Ablagen mit Mitgliedern).
//! Hier stehen nur Rechte; welche Datei gemeint ist und wo sie liegt, löst der Server über die Ablagen auf.
//! Eine Freigabe merkt sich die stabile Entry-id, damit Umbenennen und Verschieben sie nicht brechen.

use super::*;

#[derive(Debug, Serialize, PartialEq)]
pub struct Share {
    pub id: String,
    /// Für die Ablage des Besitzers; nach aussen zählt nur der Name.
    #[serde(skip)]
    pub owner_id: String,
    /// Nutzername des Besitzers
    pub owner: String,
    /// Nutzername des Empfängers
    pub user: String,
    /// Stabile id des Eintrags beim Besitzer (`Entry.id`)
    // shortcut: stabil nur bei Änderungen über die API; wer an ihr vorbei umbenennt (Samba, direkt auf dem Pi), gibt die id und damit die Freigabe an einen neuen Eintrag am alten Pfad weiter, ausbauen mit Dateisystem-Überwachung der Ablage
    pub entry_id: String,
    /// Name unter `~<Besitzer>/` beim Empfänger
    pub name: String,
    pub permission: String,
    pub created_at: i64,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct Library {
    pub id: String,
    pub name: String,
    pub path: String,
    pub permission: String,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct AdminLibrary {
    pub id: String,
    pub name: String,
    pub path: String,
    pub members: Vec<Member>,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct Member {
    /// Nutzername
    pub user: String,
    pub permission: String,
}

fn check_permission(p: &str) -> io::Result<()> {
    if matches!(p, "read" | "write") {
        Ok(())
    } else {
        Err(invalid("permission read|write"))
    }
}

fn user_id_by_name(db: &Connection, name: &str) -> io::Result<String> {
    db.query_row(
        "SELECT id FROM users WHERE name_key = ?1",
        [name_key(name)],
        |r| r.get(0),
    )
    .optional()
    .map_err(db_err)?
    .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "Nutzer unbekannt"))
}

/// Eindeutigkeit verletzt → 409 mit `msg`, alles andere bleibt ein Datenbankfehler.
fn conflict(res: rusqlite::Result<usize>, msg: &str) -> io::Result<()> {
    match res {
        Err(rusqlite::Error::SqliteFailure(e, _))
            if e.code == rusqlite::ErrorCode::ConstraintViolation =>
        {
            Err(io::Error::new(io::ErrorKind::AlreadyExists, msg.to_owned()))
        }
        other => other.map(|_| ()).map_err(db_err),
    }
}

const SHARE_COLS: &str =
    "shares.id, shares.owner_id, o.name, g.name, entry_id, shares.name, permission, shares.created_at
     FROM shares JOIN users o ON o.id = shares.owner_id JOIN users g ON g.id = shares.grantee_id";

fn share_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Share> {
    Ok(Share {
        id: r.get(0)?,
        owner_id: r.get(1)?,
        owner: r.get(2)?,
        user: r.get(3)?,
        entry_id: r.get(4)?,
        name: r.get(5)?,
        permission: r.get(6)?,
        created_at: r.get(7)?,
    })
}

impl Accounts {
    /// Eintrag `entry_id` (Name `name`) von `owner_id` mit dem Nutzer `user` teilen.
    pub fn create_share(
        &self,
        owner_id: &str,
        entry_id: &str,
        name: &str,
        user: &str,
        permission: &str,
    ) -> io::Result<Share> {
        check_permission(permission)?;
        crate::store::check_entry_name(name)?;
        let db = self.lock()?;
        let grantee = user_id_by_name(&db, user)?;
        if grantee == owner_id {
            return Err(invalid("mit sich selbst teilen geht nicht"));
        }
        let id = random_id()?;
        conflict(
            db.execute(
                "INSERT INTO shares (id, owner_id, entry_id, name, name_key, grantee_id, permission, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![id, owner_id, entry_id, name, name_key(name), grantee, permission, now()],
            ),
            "schon geteilt oder Name beim Empfänger belegt",
        )?;
        db.query_row(
            &format!("SELECT {SHARE_COLS} WHERE shares.id = ?1"),
            [&id],
            share_from_row,
        )
        .map_err(db_err)
    }

    /// Eigene Freigaben (`outgoing`) oder die mit mir geteilten, neueste zuerst.
    pub fn shares(&self, user_id: &str, outgoing: bool) -> io::Result<Vec<Share>> {
        let db = self.lock()?;
        let col = if outgoing { "owner_id" } else { "grantee_id" };
        let mut stmt = db
            .prepare(&format!(
                "SELECT {SHARE_COLS} WHERE shares.{col} = ?1 ORDER BY shares.created_at DESC"
            ))
            .map_err(db_err)?;
        stmt.query_map([user_id], share_from_row)
            .map_err(db_err)?
            .collect::<Result<_, _>>()
            .map_err(db_err)
    }

    /// Besitzer und Empfänger dürfen eine Freigabe beenden; Dritte bekommen 403.
    pub fn delete_share(&self, user_id: &str, id: &str) -> io::Result<()> {
        let db = self.lock()?;
        let row: Option<(String, String)> = db
            .query_row(
                "SELECT owner_id, grantee_id FROM shares WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(db_err)?;
        match row {
            None => Err(io::Error::new(
                io::ErrorKind::NotFound,
                "Freigabe nicht gefunden",
            )),
            Some((o, g)) if o != user_id && g != user_id => Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "fremde Freigabe",
            )),
            Some(_) => {
                db.execute("DELETE FROM shares WHERE id = ?1", [id])
                    .map_err(db_err)?;
                Ok(())
            }
        }
    }

    /// `~<owner_name>/<name>` für `grantee_id` → (Besitzer-id, Entry-id, Recht); `None` heisst nicht geteilt.
    pub fn share_for(
        &self,
        grantee_id: &str,
        owner_name: &str,
        name: &str,
    ) -> io::Result<Option<(String, String, String)>> {
        self.lock()?
            .query_row(
                "SELECT shares.owner_id, entry_id, permission FROM shares JOIN users o ON o.id = shares.owner_id
                 WHERE grantee_id = ?1 AND o.name_key = ?2 AND shares.name_key = ?3",
                params![grantee_id, name_key(owner_name), name_key(name)],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(db_err)
    }

    /// Neue Bibliothek (nur Admin, prüft der Server); der Ersteller wird Mitglied mit Schreibrecht.
    /// Name nach denselben Regeln wie Nutzernamen.
    pub fn create_library(&self, name: &str, creator_id: &str) -> io::Result<AdminLibrary> {
        check_user_name(name)?;
        let id = random_id()?;
        let mut db = self.lock()?;
        let tx = db.transaction().map_err(db_err)?;
        conflict(
            tx.execute(
                "INSERT INTO libraries (id, name, name_key, created_at) VALUES (?1, ?2, ?3, ?4)",
                params![id, name, name_key(name), now()],
            ),
            "Bibliothek gibt es schon",
        )?;
        tx.execute(
            "INSERT INTO library_members (library_id, user_id, permission) VALUES (?1, ?2, 'write')",
            params![id, creator_id],
        )
        .map_err(db_err)?;
        let creator: String = tx
            .query_row("SELECT name FROM users WHERE id = ?1", [creator_id], |r| {
                r.get(0)
            })
            .map_err(db_err)?;
        tx.commit().map_err(db_err)?;
        Ok(AdminLibrary {
            path: format!("@{name}"),
            id,
            name: name.to_owned(),
            members: vec![Member {
                user: creator,
                permission: "write".into(),
            }],
        })
    }

    /// Nur für eine eben angelegte, noch leere Bibliothek (Rückbau, wenn das Umwandeln scheitert).
    pub fn delete_library(&self, id: &str) -> io::Result<()> {
        let mut db = self.lock()?;
        let tx = db.transaction().map_err(db_err)?;
        tx.execute("DELETE FROM library_members WHERE library_id = ?1", [id])
            .map_err(db_err)?;
        tx.execute("DELETE FROM libraries WHERE id = ?1", [id])
            .map_err(db_err)?;
        tx.commit().map_err(db_err)
    }

    /// Alle Bibliotheken mit Mitgliedern (Verwaltung), nach Name.
    pub fn all_libraries(&self) -> io::Result<Vec<AdminLibrary>> {
        let db = self.lock()?;
        let mut stmt = db
            .prepare(
                "SELECT l.id, l.name, u.name, m.permission FROM libraries l
                 LEFT JOIN library_members m ON m.library_id = l.id LEFT JOIN users u ON u.id = m.user_id
                 ORDER BY l.name_key, u.name_key",
            )
            .map_err(db_err)?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, Option<String>>(3)?,
                ))
            })
            .map_err(db_err)?;
        let mut out: Vec<AdminLibrary> = Vec::new();
        for row in rows {
            let (id, name, user, permission) = row.map_err(db_err)?;
            if out.last().is_none_or(|l| l.id != id) {
                out.push(AdminLibrary {
                    path: format!("@{name}"),
                    id,
                    name,
                    members: Vec::new(),
                });
            }
            if let (Some(user), Some(permission), Some(lib)) = (user, permission, out.last_mut()) {
                lib.members.push(Member { user, permission });
            }
        }
        Ok(out)
    }

    /// Mitglied aufnehmen oder sein Recht ändern.
    pub fn set_library_member(
        &self,
        library_id: &str,
        user: &str,
        permission: &str,
    ) -> io::Result<()> {
        check_permission(permission)?;
        let db = self.lock()?;
        let user_id = user_id_by_name(&db, user)?;
        let known: bool = db
            .query_row(
                "SELECT 1 FROM libraries WHERE id = ?1",
                [library_id],
                |_| Ok(true),
            )
            .optional()
            .map_err(db_err)?
            .is_some();
        if !known {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "Bibliothek unbekannt",
            ));
        }
        db.execute(
            "INSERT INTO library_members (library_id, user_id, permission) VALUES (?1, ?2, ?3)
             ON CONFLICT (library_id, user_id) DO UPDATE SET permission = excluded.permission",
            params![library_id, user_id, permission],
        )
        .map_err(db_err)?;
        Ok(())
    }

    pub fn remove_library_member(&self, library_id: &str, user: &str) -> io::Result<()> {
        let db = self.lock()?;
        let user_id = user_id_by_name(&db, user)?;
        let n = db
            .execute(
                "DELETE FROM library_members WHERE library_id = ?1 AND user_id = ?2",
                params![library_id, user_id],
            )
            .map_err(db_err)?;
        if n == 0 {
            return Err(io::Error::new(io::ErrorKind::NotFound, "kein Mitglied"));
        }
        Ok(())
    }

    /// Bibliotheken, in denen `user_id` Mitglied ist, nach Name.
    pub fn libraries(&self, user_id: &str) -> io::Result<Vec<Library>> {
        let db = self.lock()?;
        let mut stmt = db
            .prepare(
                "SELECT l.id, l.name, m.permission FROM libraries l JOIN library_members m ON m.library_id = l.id
                 WHERE m.user_id = ?1 ORDER BY l.name_key",
            )
            .map_err(db_err)?;
        stmt.query_map([user_id], |r| {
            let name: String = r.get(1)?;
            Ok(Library {
                id: r.get(0)?,
                path: format!("@{name}"),
                name,
                permission: r.get(2)?,
            })
        })
        .map_err(db_err)?
        .collect::<Result<_, _>>()
        .map_err(db_err)
    }

    /// `@<name>` für `user_id` → (Bibliotheks-id, Recht); `None` heisst unbekannt oder kein Mitglied.
    pub fn library_for(&self, user_id: &str, name: &str) -> io::Result<Option<(String, String)>> {
        self.lock()?
            .query_row(
                "SELECT l.id, m.permission FROM libraries l JOIN library_members m ON m.library_id = l.id
                 WHERE m.user_id = ?1 AND l.name_key = ?2",
                params![user_id, name_key(name)],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(db_err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::tests::accounts;

    fn users(name: &str) -> Accounts {
        let a = accounts(name);
        for (id, n) in [("u1", "seya"), ("u2", "gast"), ("u3", "dritt")] {
            a.lock()
                .unwrap()
                .execute(
                    "INSERT INTO users (id, name, name_key, is_admin, created_at) VALUES (?1, ?2, ?2, 0, 0)",
                    params![id, n],
                )
                .unwrap();
        }
        a
    }

    #[test]
    fn share_is_found_by_owner_and_name_and_only_parties_end_it() {
        let a = users("shares");
        let s = a.create_share("u1", "42", "Fotos", "Gast", "read").unwrap();
        assert_eq!((s.owner.as_str(), s.user.as_str()), ("seya", "gast"));
        assert_eq!(
            a.share_for("u2", "SEYA", "Fotos").unwrap(),
            Some(("u1".into(), "42".into(), "read".into()))
        );
        assert_eq!(
            a.share_for("u3", "seya", "Fotos").unwrap(),
            None,
            "nicht geteilt"
        );
        assert_eq!(a.shares("u2", false).unwrap(), vec![s]);
        assert!(a.shares("u1", false).unwrap().is_empty());

        let dup = a
            .create_share("u1", "42", "Fotos", "gast", "write")
            .unwrap_err();
        assert_eq!(dup.kind(), io::ErrorKind::AlreadyExists);
        let same_name = a
            .create_share("u1", "7", "Fotos", "gast", "read")
            .unwrap_err();
        assert_eq!(same_name.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(
            a.create_share("u1", "7", "X", "seya", "read")
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(
            a.create_share("u1", "7", "X", "niemand", "read")
                .unwrap_err()
                .kind(),
            io::ErrorKind::NotFound
        );
        for bad in ["a/b", "..", ".", "a:b", "a\\b"] {
            assert!(
                a.create_share("u1", "7", bad, "gast", "read").is_err(),
                "{bad}"
            );
        }
        let other_case = a
            .create_share("u1", "7", "fotos", "gast", "read")
            .unwrap_err();
        assert_eq!(
            other_case.kind(),
            io::ErrorKind::AlreadyExists,
            "ohne Gross/Klein eindeutig"
        );

        let id = a.shares("u1", true).unwrap()[0].id.clone();
        assert_eq!(
            a.delete_share("u3", &id).unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
        a.delete_share("u2", &id).unwrap();
        assert_eq!(a.share_for("u2", "seya", "Fotos").unwrap(), None);
    }

    #[test]
    fn library_rights_come_from_membership() {
        let a = users("libraries");
        let lib = a.create_library("Familie", "u1").unwrap();
        assert_eq!(
            a.create_library("familie", "u1").unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(
            a.library_for("u1", "familie").unwrap(),
            Some((lib.id.clone(), "write".into())),
            "Ersteller ist Mitglied"
        );
        assert_eq!(
            a.libraries("u1").unwrap().len(),
            1,
            "kein halber Eintrag nach Konflikt"
        );
        assert!(a.create_library("a/b", "u1").is_err());

        assert_eq!(a.library_for("u2", "Familie").unwrap(), None);
        a.set_library_member(&lib.id, "gast", "read").unwrap();
        a.set_library_member(&lib.id, "gast", "write").unwrap();
        assert_eq!(
            a.library_for("u2", "FAMILIE").unwrap(),
            Some((lib.id.clone(), "write".into()))
        );
        assert_eq!(a.libraries("u2").unwrap()[0].path, "@Familie");
        assert!(a.libraries("u3").unwrap().is_empty());
        assert_eq!(
            a.set_library_member("gibtsnicht", "gast", "read")
                .unwrap_err()
                .kind(),
            io::ErrorKind::NotFound
        );

        let all = a.all_libraries().unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(
            all[0]
                .members
                .iter()
                .map(|m| m.user.as_str())
                .collect::<Vec<_>>(),
            ["gast", "seya"]
        );
        a.create_library("Leer", "u1").unwrap();
        a.remove_library_member(&a.all_libraries().unwrap()[1].id, "seya")
            .unwrap();
        assert!(
            a.all_libraries().unwrap()[1].members.is_empty(),
            "Bibliothek ohne Mitglieder bleibt sichtbar"
        );
        a.remove_library_member(&lib.id, "gast").unwrap();
        assert_eq!(a.library_for("u2", "Familie").unwrap(), None);
        assert_eq!(
            a.remove_library_member(&lib.id, "gast").unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
    }
}
