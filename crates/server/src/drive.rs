//! Löst einen Client-Pfad auf die richtige Ablage auf: eigene Ablage, `@<Bibliothek>/…` oder
//! `~<Besitzer>/<Name>/…` (mit mir geteilt). Rechte prüft der Server hier, nie nur die Oberfläche.

use std::io;
use std::sync::Arc;

use axum::extract::FromRequestParts;
use axum::http::request::Parts;

use drivereloaded_core::accounts::Auth;
use drivereloaded_core::fs;
use drivereloaded_core::store::Store;

use crate::{ApiError, ApiResult, AppState, auth};

/// Der angemeldete Nutzer samt Serverzustand; Datei-Routen lösen damit ihre Pfade auf.
pub struct Drive {
    state: Arc<AppState>,
    auth: Auth,
}

impl FromRequestParts<Arc<AppState>> for Drive {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, s: &Arc<AppState>) -> ApiResult<Self> {
        let auth = parts
            .extensions
            .get::<Auth>()
            .cloned()
            .ok_or_else(auth::unauthorized)?;
        Ok(Self {
            state: s.clone(),
            auth,
        })
    }
}

/// Wo ein Pfad wirklich liegt.
pub struct Target {
    pub store: Arc<Store>,
    /// Pfad in `store`
    pub rel: String,
    write: bool,
    /// Bei Fremdem: (Wurzel in `store`, wie der Client sie nennt), um Antwortpfade zurückzuschreiben.
    mount: Option<(String, String)>,
}

fn not_found() -> io::Error {
    // 404 statt 403: niemand soll fremde Namen abfragen können
    io::Error::new(io::ErrorKind::NotFound, "gibt es nicht")
}

fn join(root: &str, rest: &str) -> String {
    match (root.is_empty(), rest.is_empty()) {
        (_, true) => root.to_owned(),
        (true, false) => rest.to_owned(),
        (false, false) => format!("{root}/{rest}"),
    }
}

impl Drive {
    /// Favoriten des Nutzers mit verschieben (Pfade wie der Client sie sieht).
    pub fn favorite_moved(&self, from: &str, to: &str) -> io::Result<()> {
        self.state
            .favorites
            .moved(&self.auth.user.id, from.trim_matches('/'), to)
    }

    pub fn favorites(&self) -> io::Result<Vec<String>> {
        self.state.favorites.list(&self.auth.user.id)
    }

    pub fn set_favorite(&self, path: &str, on: bool) -> io::Result<()> {
        let f = &self.state.favorites;
        if on {
            f.add(&self.auth.user.id, path)
        } else {
            f.remove(&self.auth.user.id, path)
        }
    }

    /// Ins Aktivitätsprotokoll, mit dem Pfad, wie der Client ihn kennt.
    pub fn record(&self, action: &str, path: &str, to: Option<&str>) {
        crate::record(&self.state, &self.auth, action, path, to);
    }

    pub fn own(&self) -> io::Result<Arc<Store>> {
        self.state.store_for(&self.auth.user.id)
    }

    pub fn at(&self, path: &str) -> io::Result<Target> {
        let path = path.trim_matches('/');
        let (head, rest) = path.split_once('/').unwrap_or((path, ""));
        if let Some(lib) = head.strip_prefix('@') {
            let (lib_id, permission) = self
                .state
                .accounts
                .library_for(&self.auth.user.id, lib)?
                .ok_or_else(not_found)?;
            return Ok(Target {
                store: self.state.store_at("libraries", &lib_id)?,
                rel: rest.to_owned(),
                write: permission == "write",
                mount: Some((String::new(), head.to_owned())),
            });
        }
        if let Some(owner) = head.strip_prefix('~') {
            let (name, rest) = rest.split_once('/').unwrap_or((rest, ""));
            let (owner_id, entry_id, permission) = self
                .state
                .accounts
                .share_for(&self.auth.user.id, owner, name)?
                .ok_or_else(not_found)?;
            let store = self.state.store_for(&owner_id)?;
            // Freigabe hängt an der id: der Eintrag darf beim Besitzer umbenannt oder verschoben sein
            let root = store.path_of(&entry_id)?.ok_or_else(not_found)?;
            return Ok(Target {
                rel: join(&root, rest),
                store,
                write: permission == "write",
                mount: Some((root, format!("{head}/{name}"))),
            });
        }
        Ok(Target {
            store: self.own()?,
            rel: path.to_owned(),
            write: true,
            mount: None,
        })
    }
}

impl Target {
    /// Für jeden schreibenden Aufruf; geteilt mit Leserecht → 403.
    pub fn writable(self) -> io::Result<Self> {
        if self.write {
            Ok(self)
        } else {
            Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "nur Leserecht",
            ))
        }
    }

    pub fn is_own(&self) -> bool {
        self.mount.is_none()
    }

    /// Der geteilte Eintrag oder die Bibliothek selbst, nicht etwas darin.
    pub fn is_mount_root(&self) -> bool {
        matches!(&self.mount, Some((root, _)) if *root == self.rel)
    }

    /// Pfad aus `store` so, wie der Client ihn kennt.
    pub fn client_path(&self, path: &str) -> String {
        match &self.mount {
            None => path.to_owned(),
            Some((root, shown)) => {
                let rest = if root.is_empty() || path == root {
                    path.strip_prefix(root.as_str()).unwrap_or(path)
                } else {
                    path.strip_prefix(&format!("{root}/")).unwrap_or(path)
                };
                join(shown, rest)
            }
        }
    }

    pub fn entry(&self, mut e: fs::Entry) -> fs::Entry {
        e.path = self.client_path(&e.path);
        e
    }
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::{Request, StatusCode, header};
    use serde_json::Value;

    use crate::tests::{call, login, state};

    fn user_id(s: &crate::AppState, cookie: &str) -> String {
        let secret = cookie.split_once('=').unwrap().1;
        s.accounts.authenticate(secret).unwrap().unwrap().user.id
    }

    #[tokio::test]
    async fn shared_folder_resolves_to_owner_with_permission_and_own_paths() {
        let s = state("geteilt");
        let (seya_cookie, seya) = login(&s, "seya");
        let (gast, _) = login(&s, "gast");
        seya.create_folder("Fotos").unwrap();
        let bild = seya.write("Fotos/a.jpg", b"jpg", None).unwrap();
        seya.write("Privat.txt", b"geheim", None).unwrap();
        let fotos = seya.entry("Fotos").unwrap();
        let owner = user_id(&s, &seya_cookie);
        s.accounts
            .create_share(&owner, &fotos.id, "Fotos", "gast", "read")
            .unwrap();

        let get = |uri: &str| {
            Request::get(uri)
                .header(header::COOKIE, &gast)
                .body(Body::empty())
                .unwrap()
        };
        let (status, list) = call(&s, get("/api/files?path=~seya/Fotos")).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(list[0]["path"], "~seya/Fotos/a.jpg");
        assert_eq!(list[0]["id"], Value::from(bild.id.clone()));

        // Umbenennen beim Besitzer: die Freigabe folgt der id
        seya.rename("Fotos", "Bilder", None).unwrap();
        let (status, _) = call(&s, get("/api/files/meta?path=~seya/Fotos/a.jpg")).await;
        assert_eq!(status, StatusCode::OK);

        // Nur Leserecht, nichts ausserhalb, fremde Namen sind 404
        let put = Request::put("/api/files?path=~seya/Fotos/neu.txt")
            .header(header::COOKIE, &gast)
            .header(header::ORIGIN, s.origin.as_str())
            .body(Body::from("x"))
            .unwrap();
        assert_eq!(call(&s, put).await.0, StatusCode::FORBIDDEN);
        assert_ne!(
            call(&s, get("/api/files/meta?path=~seya/Fotos/../Privat.txt"))
                .await
                .0,
            StatusCode::OK
        );
        assert_eq!(
            call(&s, get("/api/files?path=~seya/Privat.txt")).await.0,
            StatusCode::NOT_FOUND
        );
    }

    #[tokio::test]
    async fn write_share_allows_changes_inside_but_not_deleting_the_share() {
        let s = state("geteilt-schreiben");
        let (seya_cookie, seya) = login(&s, "seya");
        let (gast, _) = login(&s, "gast");
        seya.create_folder("Team").unwrap();
        let team = seya.entry("Team").unwrap();
        let owner = user_id(&s, &seya_cookie);
        s.accounts
            .create_share(&owner, &team.id, "Team", "gast", "write")
            .unwrap();

        let write = |method: &str, uri: &str, body: &'static str| {
            Request::builder()
                .method(method)
                .uri(uri)
                .header(header::COOKIE, &gast)
                .header(header::ORIGIN, s.origin.as_str())
                .body(Body::from(body))
                .unwrap()
        };
        let (status, e) = call(&s, write("PUT", "/api/files?path=~seya/Team/n.txt", "hi")).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(e["path"], "~seya/Team/n.txt");
        assert_eq!(std::fs::read(seya.files.join("Team/n.txt")).unwrap(), b"hi");
        let (status, _) = call(&s, write("DELETE", "/api/files?path=~seya/Team", "")).await;
        assert_eq!(status, StatusCode::FORBIDDEN);

        // Gelöschtes landet beim Besitzer; der Empfänger bekommt keine id, die in seinem Papierkorb nichts bedeutet
        let (status, body) =
            call(&s, write("DELETE", "/api/files?path=~seya/Team/n.txt", "")).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        assert_eq!(body, Value::Null);
        assert_eq!(seya.list_trash().unwrap().len(), 1);
    }
}
