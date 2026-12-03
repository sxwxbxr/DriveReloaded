//! Admin-Bereich. Wer hier ankommt, ist schon als Admin mit Web-Sitzung geprüft (`auth::require`).

use std::sync::Arc;

use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{delete, get};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::Value;

use drivereloaded_core::accounts::Invite;

use crate::{ApiResult, AppState, Shared};

pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/admin/invites", get(invites).post(create_invite))
        .route("/api/admin/invites/{id}", delete(revoke_invite))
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
}
