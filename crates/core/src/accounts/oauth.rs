//! OAuth 2.1 für MCP-Clients (claude.ai-Connector): Registrierung, Einmal-Code mit PKCE, Tokens mit Refresh-Rotation.
//! Ein Grant ist eine Zeile in `tokens` (kind `mcp`): sie steht in GET /tokens und lässt sich dort widerrufen.

use super::*;

/// Lebensdauer eines Access-Tokens; danach holt der Client per Refresh-Token ein neues.
pub const ACCESS_SECS: i64 = 3600;
const CODE_SECS: i64 = 60;
/// Wer so lange nicht erneuert hat, muss neu zustimmen; ein vergessener Client hält keinen ewigen Zugang.
const IDLE_SECS: i64 = 30 * 24 * 3600;

/// Code, Verifier oder Refresh-Token passt nicht. Steckt in einem `io::Error`, der Server antwortet mit `invalid_grant`.
#[derive(Debug)]
pub struct InvalidGrant;

impl std::fmt::Display for InvalidGrant {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Code oder Refresh-Token ungültig")
    }
}

impl std::error::Error for InvalidGrant {}

pub fn is_invalid_grant(e: &io::Error) -> bool {
    e.get_ref().is_some_and(|inner| inner.is::<InvalidGrant>())
}

fn invalid_grant() -> io::Error {
    io::Error::other(InvalidGrant)
}

/// Erlaubte Rückruf-Adressen: claude.ai, ChatGPT und lokale Clients (`/callback` auf beliebigem Port).
pub fn allowed_redirect(uri: &str) -> bool {
    // ChatGPT: fester Rückruf, weil wir `iss` (RFC 9207) liefern; sonst einer je Konnektor mit eigener Kennung
    if matches!(
        uri,
        "https://claude.ai/api/mcp/auth_callback"
            | "https://chatgpt.com/connector_platform_oauth_redirect"
    ) {
        return true;
    }
    if let Some(id) = uri.strip_prefix("https://chatgpt.com/connector/oauth/") {
        // Nur eine Kennung, kein weiterer Pfad, keine Query
        return (1..=128).contains(&id.len())
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    }
    let Some(rest) = uri
        .strip_prefix("http://localhost")
        .or_else(|| uri.strip_prefix("http://127.0.0.1"))
    else {
        return false;
    };
    let rest = match rest.strip_prefix(':') {
        Some(r) => {
            let digits = r.len() - r.trim_start_matches(|c: char| c.is_ascii_digit()).len();
            if !(1..=5).contains(&digits) {
                return false;
            }
            &r[digits..]
        }
        None => rest,
    };
    rest == "/callback"
}

#[derive(Debug, PartialEq)]
pub struct Client {
    pub name: String,
    pub redirect_uris: Vec<String>,
}

/// Dynamische Registrierung ohne Datenbank: die client_id ist die kodierte Registrierung selbst.
/// So kann niemand ohne Anmeldung die Datenbank füllen; was zählt, prüfen `client` und die Zustimmung.
pub fn register(name: &str, redirect_uris: &[String]) -> io::Result<String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 100 || name.chars().any(char::is_control) {
        return Err(invalid("client_name: 1 bis 100 Zeichen"));
    }
    if redirect_uris.is_empty()
        || redirect_uris.len() > 5
        || !redirect_uris.iter().all(|u| allowed_redirect(u))
    {
        return Err(invalid(
            "redirect_uris: nur claude.ai oder http://localhost/callback",
        ));
    }
    let mut parts = vec![name];
    parts.extend(redirect_uris.iter().map(String::as_str));
    Ok(URL_SAFE_NO_PAD.encode(parts.join("\n")))
}

/// Registrierung zur client_id; `None` heisst kaputt oder manipuliert.
pub fn client(client_id: &str) -> Option<Client> {
    let raw = String::from_utf8(URL_SAFE_NO_PAD.decode(client_id).ok()?).ok()?;
    let mut parts = raw.split('\n').map(str::to_owned);
    let name = parts.next()?;
    let redirect_uris: Vec<String> = parts.collect();
    register(&name, &redirect_uris).ok()?;
    Some(Client {
        name,
        redirect_uris,
    })
}

/// PKCE S256: base64url(SHA-256(verifier)) muss der Challenge aus der Autorisierung entsprechen.
fn pkce_ok(verifier: &str, challenge: &str) -> bool {
    (43..=128).contains(&verifier.len())
        && verifier
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._~".contains(&b))
        && URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes())) == challenge
}

#[derive(Debug, Serialize)]
pub struct Grant {
    pub access_token: String,
    pub refresh_token: String,
    pub scope: String,
    pub expires_in: i64,
}

impl Accounts {
    /// Nach der Zustimmung: Einmal-Code, 60 s gültig, gebunden an Client, Rückruf und PKCE-Challenge.
    pub fn create_code(
        &self,
        user_id: &str,
        client_id: &str,
        redirect_uri: &str,
        challenge: &str,
        scope: &str,
    ) -> io::Result<String> {
        let c = client(client_id).ok_or_else(|| invalid("client_id unbekannt"))?;
        if !c.redirect_uris.iter().any(|u| u == redirect_uri) {
            return Err(invalid("redirect_uri nicht registriert"));
        }
        if !matches!(scope, "read" | "write") {
            return Err(invalid("scope read|write"));
        }
        // base64url eines SHA-256 ist immer 43 Zeichen; anderes ist kein S256.
        if challenge.len() != 43 || URL_SAFE_NO_PAD.decode(challenge).is_err() {
            return Err(invalid("code_challenge: nur S256"));
        }
        let code = random_secret()?;
        let now = now();
        let db = self.lock()?;
        db.execute("DELETE FROM oauth_codes WHERE expires_at <= ?1", [now])
            .map_err(db_err)?;
        db.execute(
            "INSERT INTO oauth_codes (code_hash, client_id, user_id, redirect_uri, challenge, scope, expires_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![hash(&code), client_id, user_id, redirect_uri, challenge, scope, now + CODE_SECS],
        )
        .map_err(db_err)?;
        Ok(code)
    }

    /// Code gegen Tokens. Jeder Code gilt einmal, auch ein Fehlversuch verbraucht ihn.
    pub fn redeem_code(
        &self,
        code: &str,
        client_id: &str,
        redirect_uri: &str,
        verifier: &str,
    ) -> io::Result<Grant> {
        let mut db = self.lock()?;
        let tx = db.transaction().map_err(db_err)?;
        let h = hash(code);
        let row = tx
            .query_row(
                "SELECT client_id, user_id, redirect_uri, challenge, scope, expires_at FROM oauth_codes WHERE code_hash = ?1",
                [&h],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, String>(4)?,
                        r.get::<_, i64>(5)?,
                    ))
                },
            )
            .optional()
            .map_err(db_err)?;
        tx.execute("DELETE FROM oauth_codes WHERE code_hash = ?1", [&h])
            .map_err(db_err)?;
        tx.commit().map_err(db_err)?;
        let Some((c, user_id, r, challenge, scope, expires_at)) = row else {
            return Err(invalid_grant());
        };
        if c != client_id
            || r != redirect_uri
            || expires_at <= now()
            || !pkce_ok(verifier, &challenge)
        {
            return Err(invalid_grant());
        }
        let name = client(client_id).ok_or_else(invalid_grant)?.name;
        let (access, refresh) = (random_secret()?, random_secret()?);
        db.execute(
            "INSERT INTO tokens (id, secret_hash, user_id, name, scope, kind, created_at, expires_at, client_id, refresh_hash)
             VALUES (?1, ?2, ?3, ?4, ?5, 'mcp', ?6, ?7, ?8, ?9)",
            params![random_id()?, hash(&access), user_id, name, scope, now(), now() + ACCESS_SECS, client_id, hash(&refresh)],
        )
        .map_err(db_err)?;
        Ok(Grant {
            access_token: access,
            refresh_token: refresh,
            scope,
            expires_in: ACCESS_SECS,
        })
    }

    /// Neues Token-Paar; das alte Refresh- und Access-Token gelten danach nicht mehr (Rotation).
    /// Kommt das zuletzt ersetzte Refresh-Token noch einmal, hat es jemand kopiert: die ganze Freigabe endet.
    // shortcut: erkennt nur die Wiedervorlage des direkt vorherigen Refresh-Tokens, ältere sind bloss ungültig; reicht, weil der Dieb mit dem kopierten Token sofort selbst rotieren müsste
    pub fn refresh(&self, refresh_token: &str, client_id: &str) -> io::Result<Grant> {
        let db = self.lock()?;
        let h = hash(refresh_token);
        let row = db
            .query_row(
                "SELECT id, scope FROM tokens WHERE refresh_hash = ?1 AND client_id = ?2 AND expires_at > ?3",
                params![h, client_id, now() - IDLE_SECS],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
            )
            .optional()
            .map_err(db_err)?;
        let Some((id, scope)) = row else {
            db.execute("DELETE FROM tokens WHERE prev_refresh_hash = ?1", [&h])
                .map_err(db_err)?;
            return Err(invalid_grant());
        };
        let (access, refresh) = (random_secret()?, random_secret()?);
        db.execute(
            "UPDATE tokens SET secret_hash = ?2, refresh_hash = ?3, prev_refresh_hash = refresh_hash, expires_at = ?4
             WHERE id = ?1",
            params![id, hash(&access), hash(&refresh), now() + ACCESS_SECS],
        )
        .map_err(db_err)?;
        Ok(Grant {
            access_token: access,
            refresh_token: refresh,
            scope,
            expires_in: ACCESS_SECS,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::tests::accounts;

    #[test]
    fn only_claude_chatgpt_and_loopback_callbacks_are_allowed() {
        assert!(allowed_redirect("https://claude.ai/api/mcp/auth_callback"));
        assert!(allowed_redirect(
            "https://chatgpt.com/connector_platform_oauth_redirect"
        ));
        assert!(allowed_redirect(
            "https://chatgpt.com/connector/oauth/abc_DEF-123"
        ));
        assert!(allowed_redirect("http://localhost/callback"));
        assert!(allowed_redirect("http://127.0.0.1:53682/callback"));
        for bad in [
            "https://claude.ai.evil.com/api/mcp/auth_callback",
            "http://localhost.evil.com/callback",
            "http://localhost:/callback",
            "http://localhost:123456/callback",
            "http://localhost/callback?x=1",
            "http://127.0.0.1@evil.com/callback",
            "https://evil.com/callback",
            "https://chatgpt.com/connector_platform_oauth_redirect?x=1",
            "https://chatgpt.com/connector/oauth/",
            "https://chatgpt.com/connector/oauth/a/b",
            "https://chatgpt.com/connector/oauth/a?x=1",
            "https://chatgpt.com/connector/oauth/a#x",
            "https://chatgpt.com/connector/oauth/a%2Fb",
            "https://chatgpt.com.evil.com/connector/oauth/a",
            "http://chatgpt.com/connector/oauth/a",
        ] {
            assert!(!allowed_redirect(bad), "{bad}");
        }
    }

    #[test]
    fn client_id_carries_registration_and_rejects_tampering() {
        let uris = vec!["https://claude.ai/api/mcp/auth_callback".to_owned()];
        let id = register("Claude", &uris).unwrap();
        assert_eq!(
            client(&id),
            Some(Client {
                name: "Claude".into(),
                redirect_uris: uris
            })
        );
        let forged = URL_SAFE_NO_PAD.encode("Claude\nhttps://evil.com/cb");
        assert_eq!(client(&forged), None);
        assert_eq!(client("kein base64!"), None);
        assert!(register("Claude", &["https://evil.com/cb".into()]).is_err());
    }

    fn setup(name: &str) -> (Accounts, String, String) {
        let a = accounts(name);
        a.lock()
            .unwrap()
            .execute(
                "INSERT INTO users (id, name, name_key, is_admin, created_at) VALUES ('u1', 'seya', 'seya', 0, 0)",
                [],
            )
            .unwrap();
        let client_id = register("Claude", &["http://localhost/callback".into()]).unwrap();
        let verifier = "v".repeat(43);
        (a, client_id, verifier)
    }

    fn challenge(verifier: &str) -> String {
        URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
    }

    #[test]
    fn code_needs_matching_verifier_and_works_once() {
        let (a, cid, v) = setup("oauth-code");
        let cb = "http://localhost/callback";
        assert!(
            a.create_code(
                "u1",
                &cid,
                "http://127.0.0.1/callback",
                &challenge(&v),
                "read"
            )
            .is_err()
        );
        assert!(a.create_code("u1", &cid, cb, "plain", "read").is_err());

        let code = a
            .create_code("u1", &cid, cb, &challenge(&v), "read")
            .unwrap();
        let wrong = "w".repeat(43);
        assert!(is_invalid_grant(
            &a.redeem_code(&code, &cid, cb, &wrong).unwrap_err()
        ));
        assert!(
            is_invalid_grant(&a.redeem_code(&code, &cid, cb, &v).unwrap_err()),
            "Fehlversuch verbraucht den Code"
        );

        let code = a
            .create_code("u1", &cid, cb, &challenge(&v), "read")
            .unwrap();
        let g = a.redeem_code(&code, &cid, cb, &v).unwrap();
        let auth = a.authenticate(&g.access_token).unwrap().unwrap();
        assert!(
            matches!(auth.via, Via::Token { ref scope, ref kind, .. } if scope == "read" && kind == "mcp")
        );
        assert!(a.redeem_code(&code, &cid, cb, &v).is_err(), "nur einmal");
        assert_eq!(a.tokens("u1").unwrap()[0].name, "Claude");
    }

    #[test]
    fn refresh_rotates_expiry_is_enforced_and_revoke_ends_grant() {
        let (a, cid, v) = setup("oauth-refresh");
        let cb = "http://localhost/callback";
        let code = a
            .create_code("u1", &cid, cb, &challenge(&v), "write")
            .unwrap();
        let g1 = a.redeem_code(&code, &cid, cb, &v).unwrap();

        let other = register("Anderer", &[cb.into()]).unwrap();
        assert!(is_invalid_grant(
            &a.refresh(&g1.refresh_token, &other).unwrap_err()
        ));

        let g2 = a.refresh(&g1.refresh_token, &cid).unwrap();
        assert_eq!(g2.scope, "write");
        assert!(a.authenticate(&g1.access_token).unwrap().is_none());
        assert!(a.authenticate(&g2.access_token).unwrap().is_some());

        a.lock()
            .unwrap()
            .execute("UPDATE tokens SET expires_at = ?1", [now() - 1])
            .unwrap();
        assert!(
            a.authenticate(&g2.access_token).unwrap().is_none(),
            "abgelaufen"
        );
        let g3 = a.refresh(&g2.refresh_token, &cid).unwrap();
        assert!(a.authenticate(&g3.access_token).unwrap().is_some());
        assert!(a.tokens("u1").unwrap()[0].expires_at.is_some());
        a.lock()
            .unwrap()
            .execute("UPDATE tokens SET expires_at = ?1", [now() - IDLE_SECS])
            .unwrap();
        assert!(
            a.refresh(&g3.refresh_token, &cid).is_err(),
            "30 Tage nicht erneuert"
        );
        a.lock()
            .unwrap()
            .execute("UPDATE tokens SET expires_at = ?1", [now()])
            .unwrap();

        let id = a.tokens("u1").unwrap()[0].id.clone();
        a.delete_token("u1", &id).unwrap();
        assert!(a.refresh(&g3.refresh_token, &cid).is_err(), "widerrufen");
    }

    #[test]
    fn reused_refresh_token_ends_the_whole_grant() {
        let (a, cid, v) = setup("oauth-reuse");
        let cb = "http://localhost/callback";
        let code = a
            .create_code("u1", &cid, cb, &challenge(&v), "read")
            .unwrap();
        let g1 = a.redeem_code(&code, &cid, cb, &v).unwrap();
        let g2 = a.refresh(&g1.refresh_token, &cid).unwrap();
        assert!(is_invalid_grant(
            &a.refresh(&g1.refresh_token, &cid).unwrap_err()
        ));
        assert!(a.authenticate(&g2.access_token).unwrap().is_none());
        assert!(a.refresh(&g2.refresh_token, &cid).is_err());
        assert!(a.tokens("u1").unwrap().is_empty());
    }
}

#[cfg(test)]
mod upgrade_tests {
    use super::*;

    #[test]
    fn database_from_before_oauth_gets_new_columns() {
        let dir = std::env::temp_dir().join(format!("dr-accounts-upgrade-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("meta")).unwrap();
        Connection::open(dir.join("meta/accounts.db"))
            .unwrap()
            .execute_batch(
                "CREATE TABLE tokens (id TEXT PRIMARY KEY, secret_hash BLOB NOT NULL UNIQUE, user_id TEXT NOT NULL,
                 name TEXT NOT NULL, scope TEXT NOT NULL, kind TEXT NOT NULL, created_at INTEGER NOT NULL, last_used_at INTEGER);
                 INSERT INTO tokens VALUES ('t1', x'00', 'u1', 'alt', 'read', 'device', 0, NULL);",
            )
            .unwrap();
        let a = Accounts::open(&dir).unwrap();
        assert_eq!(a.tokens("u1").unwrap()[0].name, "alt");
        drop(a);
        Accounts::open(&dir).unwrap();
    }
}
