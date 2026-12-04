//! Aktivitätsprotokoll lesen: eigene Änderungen für jeden, alle für Admins.

use std::collections::HashMap;
use std::sync::Arc;

use axum::extract::{Query, State};
use axum::routing::get;
use axum::{Extension, Json, Router};
use serde::Deserialize;

use drivereloaded_core::accounts::Auth;
use drivereloaded_core::activity::Activity;

use crate::{ApiResult, AppState, Shared};

pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/activity", get(own))
        .route("/api/admin/activity", get(all))
}

#[derive(Deserialize)]
struct Page {
    before: Option<i64>,
    limit: Option<usize>,
    /// nur /admin/activity: Nutzername
    user: Option<String>,
}

impl Page {
    /// Standard 50, höchstens 200 (wie /recent).
    fn limit(&self) -> usize {
        self.limit.unwrap_or(50).min(200)
    }
}

/// ids durch Namen ersetzen; gelöschte Konten bleiben als id stehen.
fn with_names(s: &AppState, mut list: Vec<Activity>) -> ApiResult<Json<Vec<Activity>>> {
    let names: HashMap<String, String> = s.accounts.users()?.into_iter().collect();
    for a in &mut list {
        if let Some(name) = names.get(&a.user) {
            a.user = name.clone();
        }
    }
    Ok(Json(list))
}

async fn own(
    State(s): Shared,
    Extension(auth): Extension<Auth>,
    Query(p): Query<Page>,
) -> ApiResult<Json<Vec<Activity>>> {
    let list = s.activity.list(Some(&auth.user.id), p.before, p.limit())?;
    with_names(&s, list)
}

/// Nur Admins (prüft `auth::require` für alles unter /api/admin/).
async fn all(State(s): Shared, Query(p): Query<Page>) -> ApiResult<Json<Vec<Activity>>> {
    let user_id = match &p.user {
        Some(name) => Some(
            s.accounts
                .users()?
                .into_iter()
                .find(|(_, n)| n.eq_ignore_ascii_case(name))
                .map(|(id, _)| id)
                .ok_or_else(|| {
                    std::io::Error::new(std::io::ErrorKind::NotFound, "Nutzer unbekannt")
                })?,
        ),
        None => None,
    };
    let list = s.activity.list(user_id.as_deref(), p.before, p.limit())?;
    with_names(&s, list)
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use serde_json::json;

    use crate::tests::{call, login, state};

    #[tokio::test]
    async fn changes_land_in_the_log_with_name_and_access() {
        let s = state("aktivitaet");
        let (cookie, _) = login(&s, "seya");
        let (other, _) = login(&s, "gast");
        let post = |path: &str, body: serde_json::Value, cookie: &str| {
            Request::post(path)
                .header("cookie", cookie)
                .header("content-type", "application/json")
                .body(Body::from(body.to_string()))
                .unwrap()
        };
        let (st, _) = call(
            &s,
            post("/api/folders", json!({ "path": "Fotos" }), &cookie),
        )
        .await;
        assert_eq!(st, StatusCode::CREATED);
        let (st, _) = call(
            &s,
            post(
                "/api/files/move",
                json!({ "from": "Fotos", "to": "Bilder" }),
                &cookie,
            ),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        call(&s, post("/api/folders", json!({ "path": "Gast" }), &other)).await;

        let get = |path: &str, cookie: &str| {
            Request::get(path)
                .header("cookie", cookie)
                .body(Body::empty())
                .unwrap()
        };
        let (st, list) = call(&s, get("/api/activity", &cookie)).await;
        assert_eq!(st, StatusCode::OK);
        let list = list.as_array().unwrap();
        assert_eq!(list.len(), 2, "nur eigene");
        assert_eq!(list[0]["action"], "move");
        assert_eq!(list[0]["path"], "Fotos");
        assert_eq!(list[0]["to"], "Bilder");
        assert_eq!(list[0]["user"], "seya");
        assert_eq!(list[0]["via"], "session");
        assert_eq!(list[1]["action"], "create_folder");

        // Admin-Liste nur für Admins
        let (st, _) = call(&s, get("/api/admin/activity", &cookie)).await;
        assert_eq!(st, StatusCode::FORBIDDEN);
        let admin = crate::auth::test_login(&s, "chef", true);
        let (st, all) = call(&s, get("/api/admin/activity?user=gast", &admin)).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(all.as_array().unwrap().len(), 1);
        assert_eq!(all[0]["user"], "gast");
    }
}
