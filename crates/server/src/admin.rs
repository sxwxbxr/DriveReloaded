//! Admin-Bereich. Wer hier ankommt, ist schon als Admin mit Web-Sitzung geprüft (`auth::require`).

use std::sync::Arc;
use std::sync::atomic::Ordering;

use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{delete, get, post, put};
use axum::{Extension, Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};

use drivereloaded_core::accounts::sharing::AdminLibrary;
use drivereloaded_core::accounts::{Auth, Invite};

use crate::{ApiResult, AppState, Shared, stats, sysinfo};

pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/admin/invites", get(invites).post(create_invite))
        .route("/api/admin/invites/{id}", delete(revoke_invite))
        .route("/api/admin/status", get(status))
        .route("/api/admin/errors", get(errors))
        .route("/api/admin/actions/{action}", post(action))
        .route("/api/admin/usage", get(usage))
        .route("/api/admin/users", get(users))
        .route("/api/admin/libraries", get(libraries).post(create_library))
        .route(
            "/api/admin/libraries/{id}/members/{user}",
            put(set_member).delete(remove_member),
        )
}

/// Bytes unter `dir`, ohne Symlinks zu folgen; Unlesbares zählt nicht (Statistik, kein Abbruch).
pub(crate) fn dir_size(dir: &std::path::Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .map(|e| match e.metadata() {
            Ok(m) if m.is_dir() => dir_size(&e.path()),
            Ok(m) => m.len(),
            Err(_) => 0,
        })
        .sum()
}

/// Wie lange eine ermittelte Ordnergrösse gilt; Ablagen auf der USB-Platte abzulaufen dauert bei grossen Ablagen lange.
const SIZE_TTL: std::time::Duration = std::time::Duration::from_secs(300);

/// Ordnergrössen für Anzeigen (GET /me, /admin/usage), höchstens [`SIZE_TTL`] alt.
/// Nicht für die Kontingentprüfung beim Hochladen, die rechnet genau.
// shortcut: erste Anzeige nach Ablauf läuft die Ablage noch ab; bei sehr grossen Ablagen die Belegung im Store mitführen
#[derive(Default)]
pub(crate) struct SizeCache(
    std::sync::Mutex<std::collections::HashMap<std::path::PathBuf, (std::time::Instant, u64)>>,
);

impl SizeCache {
    pub(crate) fn size(&self, dir: &std::path::Path) -> u64 {
        let cached = self.0.lock().ok().and_then(|m| m.get(dir).copied());
        if let Some((at, bytes)) = cached
            && at.elapsed() < SIZE_TTL
        {
            return bytes;
        }
        // Ohne Sperre zählen, damit eine grosse Ablage die anderen nicht aufhält
        let bytes = dir_size(dir);
        if let Ok(mut m) = self.0.lock() {
            m.insert(dir.to_owned(), (std::time::Instant::now(), bytes));
        }
        bytes
    }
}

/// Belegung je Nutzer, Bibliothek, Papierkorb und Versionen, grösste zuerst.
async fn usage(State(s): Shared) -> ApiResult<Json<Value>> {
    let users = s.accounts.users()?;
    let libraries = s.accounts.all_libraries()?;
    let dir = s.data_dir.clone();
    let st = s.clone();
    let rows = tokio::task::spawn_blocking(move || {
        let dir_size = |d: &std::path::Path| st.sizes.size(d);
        let mut rows: Vec<(&str, String, u64)> = Vec::new();
        let (mut trash, mut versions) = (0, 0);
        for (id, name) in users {
            let base = dir.join("users").join(&id);
            rows.push(("user", name, dir_size(&base.join("files"))));
            trash += dir_size(&base.join("meta/trash"));
            versions += dir_size(&base.join("meta/versions"));
        }
        for lib in libraries {
            let base = dir.join("libraries").join(&lib.id);
            rows.push(("library", lib.name, dir_size(&base.join("files"))));
            trash += dir_size(&base.join("meta/trash"));
            versions += dir_size(&base.join("meta/versions"));
        }
        rows.push(("trash", "Papierkorb".into(), trash));
        rows.push(("versions", "Versionen".into(), versions));
        rows.sort_by_key(|r| std::cmp::Reverse(r.2));
        rows
    })
    .await
    .map_err(std::io::Error::other)?;
    Ok(Json(
        rows.into_iter()
            .map(|(kind, name, bytes)| json!({ "kind": kind, "name": name, "bytes": bytes }))
            .collect::<Vec<_>>()
            .into(),
    ))
}

async fn users(State(s): Shared) -> ApiResult<Json<Value>> {
    let users: Vec<Value> = s
        .accounts
        .users()?
        .into_iter()
        .map(|(id, name)| json!({ "id": id, "name": name }))
        .collect();
    Ok(Json(users.into()))
}

async fn libraries(State(s): Shared) -> ApiResult<Json<Vec<AdminLibrary>>> {
    Ok(Json(s.accounts.all_libraries()?))
}

#[derive(Deserialize)]
struct NewLibrary {
    name: String,
    /// Ordner der eigenen Ablage, der zur Bibliothek wird (S10)
    from: Option<String>,
}

async fn create_library(
    State(s): Shared,
    drive: crate::drive::Drive,
    Extension(auth): Extension<Auth>,
    body: Result<Json<NewLibrary>, JsonRejection>,
) -> ApiResult<(StatusCode, Json<AdminLibrary>)> {
    let Json(b) = body?;
    // vorher prüfen, damit ein falscher Pfad keine leere Bibliothek hinterlässt
    let from = match &b.from {
        Some(path) => {
            let t = drive.at(path)?;
            if !t.is_own() || t.rel.is_empty() || !t.store.entry(&t.rel)?.is_dir {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "from: ein Ordner der eigenen Ablage, nicht die Wurzel",
                )
                .into());
            }
            Some(t)
        }
        None => None,
    };
    let lib = s.accounts.create_library(&b.name, &auth.user.id)?;
    if let Some(t) = from {
        // Freigaben im Ordner vorher bestimmen (danach kennt die eigene Ablage die ids nicht mehr),
        // aber erst nach geglücktem Umzug beenden
        let mut inside = Vec::new();
        for share in s.accounts.shares(&auth.user.id, true)? {
            if t.store.path_of(&share.entry_id)?.is_some_and(|p| {
                p == t.rel || p.strip_prefix(&t.rel).is_some_and(|r| r.starts_with('/'))
            }) {
                inside.push(share.id);
            }
        }
        let (own, rel) = (t.store.clone(), t.rel.clone());
        // shortcut: ein tus-Upload, der nach dem Umzug in den alten Ordner abschliesst, legt ihn in der eigenen Ablage neu an
        let moved = match s.store_at("libraries", &lib.id) {
            Ok(target) => crate::blocking(move || own.move_into(&rel, &target)).await,
            Err(e) => Err(e),
        };
        if let Err(e) = moved {
            // Nur eine leere Bibliothek zurückbauen (sonst wäre der Name für einen zweiten Versuch belegt).
            // Scheiterte es erst nach dem rename, liegt der Ordner schon dort: dann bleibt sie, sichtbar für den Admin.
            let files = s.data_dir.join("libraries").join(&lib.id).join("files");
            let empty =
                !files.exists() || std::fs::read_dir(&files).is_ok_and(|mut d| d.next().is_none());
            if empty {
                s.accounts.delete_library(&lib.id)?;
            }
            return Err(e.into());
        }
        // dort entscheidet jetzt die Mitgliedschaft
        for id in inside {
            s.accounts.delete_share(&auth.user.id, &id)?;
        }
        drive.favorite_moved(&t.rel, &lib.path)?;
        drive.record("move", &t.rel, Some(&lib.path));
    }
    Ok((StatusCode::CREATED, Json(lib)))
}

#[derive(Deserialize)]
struct Permission {
    permission: String,
}

async fn set_member(
    State(s): Shared,
    Path((id, user)): Path<(String, String)>,
    body: Result<Json<Permission>, JsonRejection>,
) -> ApiResult<StatusCode> {
    let Json(b) = body?;
    s.accounts.set_library_member(&id, &user, &b.permission)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn remove_member(
    State(s): Shared,
    Path((id, user)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    s.accounts.remove_library_member(&id, &user)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn invites(State(s): Shared) -> ApiResult<Json<Vec<Invite>>> {
    Ok(Json(s.accounts.invites()?))
}

#[derive(Deserialize)]
struct NewInvite {
    name: Option<String>,
    quota_bytes: Option<i64>,
    valid_hours: i64,
}

async fn create_invite(
    State(s): Shared,
    body: Result<Json<NewInvite>, JsonRejection>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let Json(b) = body?;
    if !(1..=720).contains(&b.valid_hours) || b.quota_bytes.is_some_and(|q| q < 0) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "valid_hours 1 bis 720, quota_bytes nicht negativ",
        )
        .into());
    }
    let (invite, secret) = s.accounts.create_invite(
        b.name.as_deref(),
        b.quota_bytes,
        false,
        b.valid_hours * 3600,
    )?;
    let mut body = serde_json::to_value(invite).map_err(std::io::Error::other)?;
    body["url"] = format!("{}/einladung/{secret}", s.origin).into();
    Ok((StatusCode::CREATED, Json(body)))
}

async fn revoke_invite(State(s): Shared, Path(id): Path<String>) -> ApiResult<StatusCode> {
    s.accounts.revoke_invite(&id)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn status(State(s): Shared) -> Json<Value> {
    let disk_dir = s.data_dir.clone();
    let smart_file = std::env::var_os("DR_SMART_JSON").map(std::path::PathBuf::from);
    // df blockiert kurz; nicht auf dem Async-Thread.
    let (usage, smart) = tokio::task::spawn_blocking(move || {
        (
            sysinfo::disk_usage(&disk_dir),
            sysinfo::smart(smart_file.as_deref()),
        )
    })
    .await
    .unwrap_or((None, json!({ "smart_ok": false })));
    let (total, used) = usage.unwrap_or((0, 0));
    let mut disk = smart;
    disk["total_bytes"] = total.into();
    disk["used_bytes"] = used.into();
    Json(json!({
        "uptime_secs": s.started.elapsed().as_secs(),
        "maintenance": s.maintenance.load(Ordering::Relaxed),
        // shortcut: Backup und Erreichbarkeitsverlauf gibt es noch nicht; kommt mit dem Backup-Dienst und Health-Proben
        "backup": { "result": "never", "last_run_at": null, "duration_secs": null, "target": null, "message": null },
        "disk": disk,
        "system": sysinfo::system().await,
    }))
}

#[derive(Deserialize)]
struct Window {
    window: Option<String>,
}

async fn errors(State(s): Shared, Query(q): Query<Window>) -> ApiResult<Json<Value>> {
    let window = q.window.unwrap_or_else(|| "24h".into());
    let hours = match window.as_str() {
        "24h" => 24,
        "7d" => 7 * 24,
        _ => {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "window: 24h oder 7d",
            )
            .into());
        }
    };
    let (areas, recent) = s.stats.report(stats::now(), hours);
    Ok(Json(
        json!({ "window": window, "areas": areas, "recent": recent }),
    ))
}

/// Aufbewahrungsfrist im Papierkorb (Seya, 3.12.: 30 Tage).
const TRASH_KEEP_SECS: i64 = 30 * 24 * 3600;

/// Leert die Papierkörbe aller Nutzer und Bibliotheken bis `before`; gibt die Zahl der gelöschten Einträge zurück.
fn purge_all_trash(s: &AppState, before: i64) -> std::io::Result<usize> {
    let users = s.accounts.users()?.into_iter().map(|(id, _)| ("users", id));
    let libraries = s
        .accounts
        .all_libraries()?
        .into_iter()
        .map(|l| ("libraries", l.id));
    let mut removed = 0;
    for (area, id) in users.chain(libraries) {
        removed += s.store_at(area, &id)?.purge_trash(before)?;
    }
    Ok(removed)
}

async fn action(State(s): Shared, Path(action): Path<String>) -> ApiResult<StatusCode> {
    match action.as_str() {
        "maintenance_on" | "maintenance_off" => {
            // shortcut: Wartungsmodus nur im Speicher, ein Neustart hebt ihn auf; in meta/ ablegen, sobald er länger dauern soll
            s.maintenance
                .store(action == "maintenance_on", Ordering::Relaxed);
            tracing::warn!("Wartungsmodus: {action}");
            Ok(StatusCode::ACCEPTED)
        }
        "restart_service" => {
            tracing::warn!("Neustart über Admin-Seite");
            // Antwort zuerst ausliefern; systemd (Restart=on-failure) startet den Dienst neu.
            // shortcut: hängt an Restart=on-failure der Unit und meldet sich als Fehler; mit systemctl-Recht sauber neu starten
            tokio::spawn(async {
                tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                std::process::exit(1);
            });
            Ok(StatusCode::ACCEPTED)
        }
        "smart_short_test" => {
            let file = std::env::var_os("DR_SMART_REQUEST").map(std::path::PathBuf::from);
            request_smart_test(file.as_deref())?;
            Ok(StatusCode::ACCEPTED)
        }
        "empty_trash_older" => {
            let before = stats::now() - TRASH_KEEP_SECS;
            let st = s.clone();
            let removed = tokio::task::spawn_blocking(move || purge_all_trash(&st, before))
                .await
                .map_err(std::io::Error::other)??;
            tracing::warn!("Papierkorb geleert: {removed} Einträge älter als 30 Tage");
            let keep = std::time::Duration::from_secs(TRASH_KEEP_SECS as u64);
            let data_dir = s.data_dir.clone();
            match tokio::task::spawn_blocking(move || {
                crate::thumbnails::prune(&data_dir, std::time::SystemTime::now() - keep)
            })
            .await
            {
                Ok(Ok(n)) => tracing::info!("{n} alte Vorschaubilder gelöscht"),
                Ok(Err(e)) => tracing::warn!("Vorschaubilder nicht aufgeräumt: {e}"),
                Err(e) => tracing::warn!("Vorschaubilder nicht aufgeräumt: {e}"),
            }
            Ok(StatusCode::ACCEPTED)
        }
        "backup_start" => Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "noch nicht umgesetzt",
        )
        .into()),
        _ => Err(std::io::Error::new(std::io::ErrorKind::NotFound, "unbekannte Aktion").into()),
    }
}

/// Der Dienst darf die Platte nicht roh lesen: er legt nur die Anforderung ab,
/// `deploy/drivereloaded-smart-test.path` (root) startet den Test, sobald die Datei da ist.
fn request_smart_test(file: Option<&std::path::Path>) -> std::io::Result<()> {
    let file = file.ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "SMART-Test ist auf diesem System nicht eingerichtet",
        )
    })?;
    std::fs::write(file, stats::now().to_string())?;
    tracing::info!("SMART-Kurztest angefordert");
    Ok(())
}

#[cfg(test)]
mod smart_request_tests {
    #[test]
    fn smart_test_needs_configured_request_file() {
        let e = super::request_smart_test(None).unwrap_err();
        assert_eq!(e.kind(), std::io::ErrorKind::InvalidInput);
        let f = std::env::temp_dir().join(format!("dr-smart-request-{}", std::process::id()));
        super::request_smart_test(Some(&f)).unwrap();
        assert!(f.is_file());
    }
}

#[cfg(test)]
mod tests {
    use crate::auth::test_login;
    use crate::tests::{call, state};
    use axum::body::Body;
    use axum::http::{Request, StatusCode, header};

    fn create(cookie: &str, body: &str) -> Request<Body> {
        Request::post("/api/admin/invites")
            .header(header::COOKIE, cookie)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_owned()))
            .unwrap()
    }

    #[test]
    fn size_cache_reuses_a_recent_count() {
        let dir = std::env::temp_dir().join(format!("dr-groesse-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("sub/a"), b"123").unwrap();
        let cache = super::SizeCache::default();
        assert_eq!(cache.size(&dir), 3);
        std::fs::write(dir.join("b"), b"45").unwrap();
        assert_eq!(cache.size(&dir), 3, "innerhalb der Frist aus dem Cache");
        assert_eq!(super::SizeCache::default().size(&dir), 5);
    }

    #[tokio::test]
    async fn usage_counts_files_trash_and_versions_per_user() {
        let s = state("admin-belegung");
        let admin = test_login(&s, "seya", true);
        let gast = test_login(&s, "gast", false);
        let put = |cookie: &str, path: &str, n: usize, if_match: Option<&str>| {
            let uri = match if_match {
                Some(rev) => format!("/api/files?path={path}&if_match={rev}"),
                None => format!("/api/files?path={path}"),
            };
            Request::put(uri)
                .header(header::COOKIE, cookie)
                .body(Body::from(vec![b'x'; n]))
                .unwrap()
        };
        let (st, e) = call(&s, put(&gast, "a.bin", 1000, None)).await;
        assert_eq!(st, StatusCode::OK, "{e}");
        let rev = e["rev"].as_str().unwrap().to_owned();
        call(&s, put(&gast, "a.bin", 300, Some(&rev))).await;
        call(&s, put(&admin, "b.bin", 10, None)).await;

        let get = Request::get("/api/admin/usage")
            .header(header::COOKIE, &admin)
            .body(Body::empty())
            .unwrap();
        let (st, rows) = call(&s, get).await;
        assert_eq!(st, StatusCode::OK);
        let bytes = |kind: &str, name: &str| {
            rows.as_array()
                .unwrap()
                .iter()
                .find(|r| r["kind"] == kind && r["name"] == name)
                .unwrap()["bytes"]
                .as_u64()
                .unwrap()
        };
        assert_eq!(bytes("user", "gast"), 300);
        assert_eq!(bytes("user", "seya"), 10);
        assert_eq!(bytes("versions", "Versionen"), 1000);
        assert_eq!(rows[0]["bytes"], 1000, "grösste zuerst");
    }

    #[tokio::test]
    async fn admin_manages_libraries_and_members_see_them() {
        let s = state("admin-bibliotheken");
        let admin = test_login(&s, "seya", true);
        let gast = test_login(&s, "gast", false);
        let req = |method: &str, uri: &str, cookie: &str, body: &str| {
            Request::builder()
                .method(method)
                .uri(uri)
                .header(header::COOKIE, cookie)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body.to_owned()))
                .unwrap()
        };

        let (st, users) = call(&s, req("GET", "/api/admin/users", &admin, "")).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(users[0]["name"], "gast");

        let (st, lib) = call(
            &s,
            req(
                "POST",
                "/api/admin/libraries",
                &admin,
                r#"{"name":"Familie"}"#,
            ),
        )
        .await;
        assert_eq!(st, StatusCode::CREATED);
        assert_eq!(lib["members"][0]["user"], "seya");
        let id = lib["id"].as_str().unwrap();
        let (st, _) = call(
            &s,
            req(
                "POST",
                "/api/admin/libraries",
                &admin,
                r#"{"name":"familie"}"#,
            ),
        )
        .await;
        assert_eq!(st, StatusCode::CONFLICT);

        let member = format!("/api/admin/libraries/{id}/members/gast");
        let (st, _) = call(&s, req("PUT", &member, &admin, r#"{"permission":"read"}"#)).await;
        assert_eq!(st, StatusCode::NO_CONTENT);
        let (_, mine) = call(&s, req("GET", "/api/libraries", &gast, "")).await;
        assert_eq!(
            (mine[0]["path"].as_str(), mine[0]["permission"].as_str()),
            (Some("@Familie"), Some("read"))
        );

        let (st, _) = call(&s, req("PUT", &member, &gast, r#"{"permission":"write"}"#)).await;
        assert_eq!(st, StatusCode::FORBIDDEN, "nur Admins");
        let (st, _) = call(&s, req("DELETE", &member, &admin, "")).await;
        assert_eq!(st, StatusCode::NO_CONTENT);
        let (_, mine) = call(&s, req("GET", "/api/libraries", &gast, "")).await;
        assert_eq!(mine, serde_json::json!([]));
    }

    #[tokio::test]
    async fn folder_becomes_library_with_content_and_ends_shares() {
        let s = state("admin-umwandeln");
        let admin = test_login(&s, "seya", true);
        let gast = test_login(&s, "gast", false);
        let req = |method: &str, uri: &str, cookie: &str, body: &str| {
            Request::builder()
                .method(method)
                .uri(uri)
                .header(header::COOKIE, cookie)
                .header(header::ORIGIN, &s.origin)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body.to_owned()))
                .unwrap()
        };
        call(
            &s,
            req("POST", "/api/folders", &admin, r#"{"path":"Verein"}"#),
        )
        .await;
        call(
            &s,
            req("POST", "/api/folders", &admin, r#"{"path":"Verein/Fotos"}"#),
        )
        .await;
        let (st, _) = call(
            &s,
            req(
                "POST",
                "/api/shares",
                &admin,
                r#"{"path":"Verein/Fotos","user":"gast","permission":"read"}"#,
            ),
        )
        .await;
        assert_eq!(st, StatusCode::CREATED);

        let (st, _) = call(
            &s,
            req(
                "POST",
                "/api/admin/libraries",
                &admin,
                r#"{"name":"Verein","from":"gibtsnicht"}"#,
            ),
        )
        .await;
        assert_eq!(st, StatusCode::NOT_FOUND);

        // Umzug scheitert (Bibliotheksordner nicht anlegbar): Freigabe bleibt, keine Bibliothek, Name frei
        let blocker = s.data_dir.join("libraries");
        std::fs::write(&blocker, b"").unwrap();
        let (st, _) = call(
            &s,
            req(
                "POST",
                "/api/admin/libraries",
                &admin,
                r#"{"name":"Verein","from":"Verein"}"#,
            ),
        )
        .await;
        assert!(!st.is_success(), "{st}");
        let (_, shared) = call(&s, req("GET", "/api/shared", &gast, "")).await;
        assert_eq!(shared.as_array().unwrap().len(), 1, "Freigabe noch da");
        let (_, libs) = call(&s, req("GET", "/api/admin/libraries", &admin, "")).await;
        assert_eq!(libs, serde_json::json!([]));
        std::fs::remove_file(&blocker).unwrap();

        let (st, lib) = call(
            &s,
            req(
                "POST",
                "/api/admin/libraries",
                &admin,
                r#"{"name":"Verein","from":"Verein"}"#,
            ),
        )
        .await;
        assert_eq!(st, StatusCode::CREATED, "{lib}");

        let (st, _) = call(&s, req("GET", "/api/files?path=Verein", &admin, "")).await;
        assert_eq!(st, StatusCode::NOT_FOUND);
        let (st, list) = call(&s, req("GET", "/api/files?path=@Verein", &admin, "")).await;
        assert_eq!(st, StatusCode::OK);
        assert!(list.to_string().contains("Fotos"), "{list}");
        let (_, shared) = call(&s, req("GET", "/api/shared", &gast, "")).await;
        assert_eq!(shared, serde_json::json!([]), "Freigabe beendet");
    }

    #[tokio::test]
    async fn admin_creates_lists_and_revokes_invite() {
        let s = state("admin-invites");
        let cookie = test_login(&s, "seya", true);
        let (status, invite) =
            call(&s, create(&cookie, r#"{"name":"anna","valid_hours":48}"#)).await;
        assert_eq!(status, StatusCode::CREATED);
        let url = invite["url"].as_str().unwrap();
        assert!(url.starts_with("http://localhost:8080/einladung/"), "{url}");

        let req = Request::get("/api/admin/invites")
            .header(header::COOKIE, &cookie)
            .body(Body::empty())
            .unwrap();
        let (_, list) = call(&s, req).await;
        assert_eq!(list[0]["name"], "anna");
        assert!(list[0].get("url").is_none(), "Link nur einmal");

        let id = invite["id"].as_str().unwrap();
        let req = Request::delete(format!("/api/admin/invites/{id}"))
            .header(header::COOKIE, &cookie)
            .body(Body::empty())
            .unwrap();
        assert_eq!(call(&s, req).await.0, StatusCode::NO_CONTENT);
        let (status, _) = call(&s, create(&cookie, r#"{"valid_hours":0}"#)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn non_admin_and_tokens_get_403() {
        let s = state("admin-403");
        let gast = test_login(&s, "gast", false);
        let (status, body) = call(&s, create(&gast, r#"{"valid_hours":1}"#)).await;
        assert_eq!(
            (status, body["error"]["code"].as_str()),
            (StatusCode::FORBIDDEN, Some("forbidden"))
        );

        let seya = s.accounts.create_user("seya", true, None).unwrap();
        let (_, token) = s
            .accounts
            .create_token(&seya.id, "Gemini", "write", "mcp")
            .unwrap();
        let req = Request::get("/api/admin/invites")
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            call(&s, req).await.0,
            StatusCode::FORBIDDEN,
            "Admin-Token reicht nicht"
        );
    }

    #[tokio::test]
    async fn empty_trash_older_keeps_young_entries_and_covers_libraries() {
        let s = state("papierkorb-leeren");
        let admin = test_login(&s, "seya", true);
        let (uid, _) = s.accounts.users().unwrap().remove(0);
        let lib = s.accounts.create_library("Familie", &uid).unwrap();
        let stores = [
            s.store_for(&uid).unwrap(),
            s.store_at("libraries", &lib.id).unwrap(),
        ];
        for store in &stores {
            store.write("weg.txt", b"x", None).unwrap();
            store.trash("weg.txt", None).unwrap();
        }
        let req = Request::post("/api/admin/actions/empty_trash_older")
            .header(header::COOKIE, &admin)
            .body(Body::empty())
            .unwrap();
        assert_eq!(call(&s, req).await.0, StatusCode::ACCEPTED);
        for store in &stores {
            assert_eq!(store.list_trash().unwrap().len(), 1, "jünger als 30 Tage");
        }
        // Mit einer Grenze in der Zukunft gilt alles als alt: Nutzer und Bibliothek werden geleert
        assert_eq!(
            super::purge_all_trash(&s, crate::stats::now() + 1).unwrap(),
            2
        );
        for store in &stores {
            assert!(store.list_trash().unwrap().is_empty());
        }
    }

    #[tokio::test]
    async fn maintenance_is_read_only_for_everyone_but_admins() {
        let s = state("wartung");
        let admin = test_login(&s, "seya", true);
        let gast = test_login(&s, "gast", false);
        let me = |c: &str| {
            Request::get("/api/me")
                .header(header::COOKIE, c)
                .body(Body::empty())
                .unwrap()
        };
        let req = Request::post("/api/admin/actions/maintenance_on")
            .header(header::COOKIE, &admin)
            .body(Body::empty())
            .unwrap();
        assert_eq!(call(&s, req).await.0, StatusCode::ACCEPTED);

        assert_eq!(
            call(&s, me(&gast)).await.0,
            StatusCode::OK,
            "lesen geht weiter"
        );
        let write = |c: &str| {
            Request::post("/api/folders")
                .header(header::COOKIE, c)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"path":"Neu"}"#))
                .unwrap()
        };
        let (status, body) = call(&s, write(&gast)).await;
        assert_eq!(
            (status, body["error"]["code"].as_str()),
            (StatusCode::SERVICE_UNAVAILABLE, Some("maintenance"))
        );
        assert_ne!(
            call(&s, write(&admin)).await.0,
            StatusCode::SERVICE_UNAVAILABLE
        );
        let logout = Request::post("/api/auth/logout")
            .header(header::COOKIE, &gast)
            .body(Body::empty())
            .unwrap();
        assert_ne!(
            call(&s, logout).await.0,
            StatusCode::SERVICE_UNAVAILABLE,
            "abmelden geht immer"
        );
        let health = Request::get("/api/health").body(Body::empty()).unwrap();
        assert_eq!(call(&s, health).await.1["status"], "maintenance");

        let req = Request::get("/api/admin/status")
            .header(header::COOKIE, &admin)
            .body(Body::empty())
            .unwrap();
        let (status, body) = call(&s, req).await;
        assert_eq!(
            (status, body["maintenance"].as_bool()),
            (StatusCode::OK, Some(true))
        );
        assert!(
            body["disk"]["smart_ok"].is_boolean() && body["system"]["ram_total_bytes"].is_u64()
        );

        let req = Request::post("/api/admin/actions/gibtsnicht")
            .header(header::COOKIE, &admin)
            .body(Body::empty())
            .unwrap();
        assert_eq!(call(&s, req).await.0, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn errors_count_own_requests_by_area() {
        let s = state("admin-fehler");
        let admin = test_login(&s, "seya", true);
        let get = |uri: &str| {
            Request::get(uri)
                .header(header::COOKIE, &admin)
                .body(Body::empty())
                .unwrap()
        };
        call(&s, get("/api/me")).await;
        let (status, body) = call(&s, get("/api/admin/errors?window=7d")).await;
        assert_eq!(
            (status, body["window"].as_str()),
            (StatusCode::OK, Some("7d"))
        );
        assert_eq!(body["areas"][0]["area"], "web");
        assert!(body["areas"][0]["requests"].as_u64().unwrap() >= 1);
        assert_eq!(
            call(&s, get("/api/admin/errors?window=1h")).await.0,
            StatusCode::BAD_REQUEST
        );
    }
}
