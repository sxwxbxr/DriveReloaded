//! Passkey-Anmeldung (WebAuthn) und Einladung annehmen. Alle Routen hier gehen ohne Anmeldung.
//! Laufende Zeremonien liegen nur im Speicher, gefunden über die Challenge, die der Browser in
//! `clientDataJSON` zurückschickt; so braucht der Ablauf weder Cookie noch zusätzliches Feld.

use std::collections::HashMap;
use std::io;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch, post};
use axum::{Extension, Json, Router};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::Deserialize;
use serde_json::{Value, json};
use webauthn_rs::prelude::*;

use drivereloaded_core::accounts::passkeys::{PasskeyInfo, passkey_name};
use drivereloaded_core::accounts::{Accounts, Auth, SESSION_SECS, User, Via};

use crate::auth::{me_body, not_in_maintenance, session_cookie, unauthorized};
use crate::{ApiError, ApiResult, AppState, Shared};

const CEREMONY_TTL: Duration = Duration::from_secs(300);
/// Obergrenze gegen Speicherfluten durch anonyme start-Aufrufe.
// shortcut: wer 1000 Starts in 5 Minuten schickt, sperrt kurz alle Logins aus; mit Rate-Limit je IP (Cloudflare) ablösen, sobald online
const MAX_CEREMONIES: usize = 1000;

pub enum Ceremony {
    Login(DiscoverableAuthentication),
    Register {
        reg: PasskeyRegistration,
        invite: String,
        user_id: Uuid,
        name: String,
    },
    /// Weiterer Passkey für ein angemeldetes Konto.
    AddPasskey {
        reg: PasskeyRegistration,
        user_id: String,
        name: String,
    },
}

#[derive(Default)]
pub struct Ceremonies(Mutex<HashMap<Vec<u8>, (Instant, Ceremony)>>);

impl Ceremonies {
    fn put(&self, challenge: Vec<u8>, c: Ceremony) -> io::Result<()> {
        let mut map = self.0.lock().map_err(|_| io::Error::other("Sperre"))?;
        map.retain(|_, (t, _)| t.elapsed() < CEREMONY_TTL);
        if map.len() >= MAX_CEREMONIES {
            return Err(io::Error::other("zu viele offene Anmeldungen"));
        }
        map.insert(challenge, (Instant::now(), c));
        Ok(())
    }

    /// Einmal verwendbar: wird beim Abholen entfernt, auch wenn die Prüfung danach scheitert.
    fn take(&self, client_data_json: &[u8]) -> Option<Ceremony> {
        let challenge = serde_json::from_slice::<Value>(client_data_json).ok()?["challenge"]
            .as_str()
            .and_then(|c| URL_SAFE_NO_PAD.decode(c).ok())?;
        let (t, c) = self.0.lock().ok()?.remove(&challenge)?;
        (t.elapsed() < CEREMONY_TTL).then_some(c)
    }
}

/// Form, die Browser im Origin-Header schicken (klein, ohne Standard-Port, ohne `/`); sonst wäre jeder Schreibzugriff 403.
pub fn normalize_origin(origin: &str) -> io::Result<String> {
    let url = Url::parse(origin).map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
    let o = url.origin();
    if !o.is_tuple() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "DR_ORIGIN ist keine Web-Adresse",
        ));
    }
    Ok(o.ascii_serialization())
}

/// RP-ID ist der Host von `origin`, z. B. `https://drive.sweber.dev`.
pub fn webauthn(origin: &str) -> io::Result<Webauthn> {
    let url = Url::parse(origin).map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
    let rp_id = url
        .host_str()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "DR_ORIGIN ohne Host"))?;
    WebauthnBuilder::new(rp_id, &url)
        .and_then(|b| b.rp_name("DriveReloaded").build())
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))
}

pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/auth/login/start", post(login_start))
        .route("/api/auth/login/finish", post(login_finish))
        .route("/api/invites/{token}", get(invite))
        .route("/api/invites/{token}/register/start", post(register_start))
        .route(
            "/api/invites/{token}/register/finish",
            post(register_finish),
        )
}

/// Eigene Passkeys; hinter `auth::require`, nur mit Web-Sitzung.
pub fn me_routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/me/passkeys", get(my_passkeys))
        .route("/api/me/passkeys/register/start", post(add_start))
        .route("/api/me/passkeys/register/finish", post(add_finish))
        .route(
            "/api/me/passkeys/{id}",
            patch(rename_passkey).delete(delete_passkey),
        )
}

async fn my_passkeys(
    State(s): Shared,
    Extension(auth): Extension<Auth>,
) -> ApiResult<Json<Vec<PasskeyInfo>>> {
    Ok(Json(s.accounts.passkeys_of(&auth.user.id)?))
}

#[derive(Deserialize)]
struct AddStart {
    name: Option<String>,
}

/// Wie lange nach der Anmeldung Passkeys hinzugefügt oder entfernt werden dürfen.
const FRESH_SECS: i64 = 300;

fn is_fresh(started: i64, now: i64) -> bool {
    now - started <= FRESH_SECS
}

/// Ein erbeutetes Sitzungs-Cookie soll keinen eigenen Passkey anlegen oder fremde entfernen können.
pub(crate) fn require_fresh_login(s: &AppState, auth: &Auth) -> ApiResult<()> {
    let started = match &auth.via {
        Via::Session { id } => s.accounts.session_started(id)?,
        Via::Token { .. } => None,
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_secs() as i64;
    match started {
        Some(t) if is_fresh(t, now) => Ok(()),
        _ => Err(crate::auth::error(
            StatusCode::FORBIDDEN,
            "reauth_required",
            "Bitte zuerst neu mit dem Passkey anmelden",
        )),
    }
}

async fn add_start(
    State(s): Shared,
    Extension(auth): Extension<Auth>,
    body: Option<Json<AddStart>>,
) -> ApiResult<Json<Value>> {
    require_fresh_login(&s, &auth)?;
    let name = passkey_name(body.as_ref().and_then(|b| b.name.as_deref()))?;
    let user_uuid = Uuid::parse_str(&auth.user.id).map_err(io::Error::other)?;
    // Schon vorhandene nicht noch einmal auf demselben Gerät anlegen
    let exclude = s
        .accounts
        .passkey_data_of(&auth.user.id)?
        .iter()
        .filter_map(|d| serde_json::from_str::<Passkey>(d).ok())
        .map(|p| p.cred_id().clone())
        .collect();
    let (ccr, reg) = s
        .webauthn
        .start_passkey_registration(user_uuid, &auth.user.name, &auth.user.name, Some(exclude))
        .map_err(|e| io::Error::other(e.to_string()))?;
    let mut options = serde_json::to_value(&ccr.public_key).map_err(io::Error::other)?;
    options["authenticatorSelection"]["residentKey"] = "required".into();
    options["authenticatorSelection"]["requireResidentKey"] = true.into();
    s.ceremonies.put(
        ccr.public_key.challenge.to_vec(),
        Ceremony::AddPasskey {
            reg,
            user_id: auth.user.id.clone(),
            name,
        },
    )?;
    Ok(Json(json!({ "options": options })))
}

async fn add_finish(
    State(s): Shared,
    Extension(auth): Extension<Auth>,
    body: Result<Json<RegisterFinish>, JsonRejection>,
) -> ApiResult<(StatusCode, Json<PasskeyInfo>)> {
    let Json(b) = body?;
    let Some(Ceremony::AddPasskey { reg, user_id, name }) =
        s.ceremonies.take(&b.credential.response.client_data_json)
    else {
        return Err(unauthorized());
    };
    // Eine Challenge aus einer fremden Sitzung zählt nicht.
    if user_id != auth.user.id {
        return Err(unauthorized());
    }
    let passkey = s
        .webauthn
        .finish_passkey_registration(&b.credential, &reg)
        .map_err(webauthn_failed)?;
    let cred_id = URL_SAFE_NO_PAD.encode(passkey.cred_id());
    let data = serde_json::to_string(&passkey).map_err(io::Error::other)?;
    let info = s.accounts.add_passkey(&user_id, &cred_id, &data, &name)?;
    Ok((StatusCode::CREATED, Json(info)))
}

#[derive(Deserialize)]
struct Rename {
    name: String,
}

async fn rename_passkey(
    State(s): Shared,
    Extension(auth): Extension<Auth>,
    Path(id): Path<String>,
    body: Result<Json<Rename>, JsonRejection>,
) -> ApiResult<Json<PasskeyInfo>> {
    let Json(b) = body?;
    let name = passkey_name(Some(&b.name))?;
    Ok(Json(s.accounts.rename_passkey(
        &auth.user.id,
        &id,
        &name,
    )?))
}

async fn delete_passkey(
    State(s): Shared,
    Extension(auth): Extension<Auth>,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    require_fresh_login(&s, &auth)?;
    s.accounts.delete_passkey(&auth.user.id, &id)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Erster Start ohne Konto: Admin-Einladung (24 h), die `main` ins Log schreibt; nur wer den Pi bedient, sieht sie.
/// Liegt schon eine offene Admin-Einladung vor, steht ihr Link vom früheren Start im Journal; kein neuer bei jedem Neustart.
pub fn bootstrap_admin(s: &AppState) -> io::Result<Option<String>> {
    if s.accounts.user_count()? > 0 {
        // Reste aus der Zeit vor diesem Update, als jeder Neustart eine neue anlegte
        s.accounts.revoke_bootstrap_invites()?;
        return Ok(None);
    }
    if s.accounts.has_open_admin_invite()? {
        return Ok(None);
    }
    admin_invite(&s.accounts, &s.origin).map(Some)
}

/// Einladungslink, der einen weiteren Passkey an das Konto `name` hängt, 24 h gültig und nur einmal einlösbar.
pub fn passkey_invite(accounts: &Accounts, origin: &str, name: &str) -> io::Result<String> {
    let (_, secret) = accounts.create_passkey_invite(name, 24 * 3600)?;
    Ok(format!("{origin}/einladung/{secret}"))
}

/// Einladungslink für ein neues Admin-Konto, 24 h gültig und nur einmal einlösbar.
pub fn admin_invite(accounts: &Accounts, origin: &str) -> io::Result<String> {
    let (_, secret) = accounts.create_invite(None, None, true, 24 * 3600)?;
    Ok(format!("{origin}/einladung/{secret}"))
}

fn webauthn_failed(e: WebauthnError) -> ApiError {
    tracing::info!("Passkey abgelehnt: {e}");
    unauthorized()
}

fn signed_in(s: &AppState, user: &User, cred_id: &str) -> ApiResult<Response> {
    let secret = s.accounts.create_passkey_session(&user.id, cred_id)?;
    Ok((
        [(header::SET_COOKIE, session_cookie(&secret, SESSION_SECS))],
        Json({
            let mut body = me_body(user, s.max_upload);
            body["auth"] = "session".into();
            body
        }),
    )
        .into_response())
}

async fn login_start(State(s): Shared) -> ApiResult<Json<Value>> {
    let (rcr, state) = s
        .webauthn
        .start_discoverable_authentication()
        .map_err(|e| io::Error::other(e.to_string()))?;
    s.ceremonies
        .put(rcr.public_key.challenge.to_vec(), Ceremony::Login(state))?;
    Ok(Json(json!({ "options": rcr.public_key })))
}

#[derive(Deserialize)]
struct LoginFinish {
    credential: PublicKeyCredential,
}

async fn login_finish(
    State(s): Shared,
    body: Result<Json<LoginFinish>, JsonRejection>,
) -> ApiResult<Response> {
    let Json(b) = body?;
    let Some(Ceremony::Login(state)) = s.ceremonies.take(&b.credential.response.client_data_json)
    else {
        return Err(unauthorized());
    };
    let (user_handle, cred_id) = s
        .webauthn
        .identify_discoverable_authentication(&b.credential)
        .map_err(webauthn_failed)?;
    let cred_id = URL_SAFE_NO_PAD.encode(cred_id);
    let (user, data) = s.accounts.passkey(&cred_id)?.ok_or_else(unauthorized)?;
    // Der Passkey muss zu dem Nutzer gehören, den der Browser nennt.
    if user.id != user_handle.to_string() {
        return Err(unauthorized());
    }
    let mut passkey: Passkey = serde_json::from_str(&data).map_err(io::Error::other)?;
    let result = s
        .webauthn
        .finish_discoverable_authentication_v2(&b.credential, state, &passkey)
        .map_err(webauthn_failed)?;
    if passkey.update_credential(&result) == Some(true) {
        let data = serde_json::to_string(&passkey).map_err(io::Error::other)?;
        s.accounts.update_passkey(&cred_id, &data)?;
    }
    signed_in(&s, &user, &cred_id)
}

async fn invite(State(s): Shared, Path(token): Path<String>) -> ApiResult<Json<Value>> {
    let invite = s.accounts.invite(&token)?;
    Ok(Json(json!({
        "name": invite.name,
        "expires_at": invite.expires_at,
        "existing_account": invite.existing_account,
    })))
}

#[derive(Deserialize)]
struct RegisterStart {
    /// Bei Einladungen für ein bestehendes Konto ohne Bedeutung
    #[serde(default)]
    name: String,
}

async fn register_start(
    State(s): Shared,
    Path(token): Path<String>,
    body: Result<Json<RegisterStart>, JsonRejection>,
) -> ApiResult<Json<Value>> {
    // Wartung heisst nur lesen, also auch keine neuen Konten; anmelden geht weiter.
    not_in_maintenance(&s)?;
    let Json(b) = body?;
    let invite = s.accounts.invite(&token)?;
    let (user_id, name, exclude) = match (&invite.user_id, invite.name) {
        // Weiterer Passkey für ein bestehendes Konto: dessen id als WebAuthn-Nutzer, sonst findet die Anmeldung es nicht
        (Some(existing), Some(name)) => {
            let exclude = s
                .accounts
                .passkey_data_of(existing)?
                .iter()
                .filter_map(|d| serde_json::from_str::<Passkey>(d).ok())
                .map(|p| p.cred_id().clone())
                .collect();
            (
                Uuid::parse_str(existing).map_err(io::Error::other)?,
                name,
                Some(exclude),
            )
        }
        (Some(_), None) => {
            return Err(io::Error::other("Konto-Einladung ohne Kontonamen").into());
        }
        (None, _) => {
            drivereloaded_core::accounts::check_user_name(&b.name)?;
            if s.accounts.name_taken(&b.name)? {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "Name ist schon vergeben",
                )
                .into());
            }
            (Uuid::new_v4(), b.name, None)
        }
    };
    let (ccr, reg) = s
        .webauthn
        .start_passkey_registration(user_id, &name, &name, exclude)
        .map_err(|e| io::Error::other(e.to_string()))?;
    let mut options = serde_json::to_value(&ccr.public_key).map_err(io::Error::other)?;
    // Anmeldung ohne Nutzername geht nur mit Passkeys, die das Gerät selbst findet (discoverable).
    options["authenticatorSelection"]["residentKey"] = "required".into();
    options["authenticatorSelection"]["requireResidentKey"] = true.into();
    s.ceremonies.put(
        ccr.public_key.challenge.to_vec(),
        Ceremony::Register {
            reg,
            invite: token,
            user_id,
            name,
        },
    )?;
    Ok(Json(json!({ "options": options })))
}

#[derive(Deserialize)]
struct RegisterFinish {
    credential: RegisterPublicKeyCredential,
}

async fn register_finish(
    State(s): Shared,
    Path(token): Path<String>,
    body: Result<Json<RegisterFinish>, JsonRejection>,
) -> ApiResult<Response> {
    not_in_maintenance(&s)?;
    let Json(b) = body?;
    let Some(Ceremony::Register {
        reg,
        invite,
        user_id,
        name,
    }) = s.ceremonies.take(&b.credential.response.client_data_json)
    else {
        return Err(unauthorized());
    };
    // Challenge aus einer anderen Einladung zählt nicht.
    if invite != token {
        return Err(unauthorized());
    }
    let passkey = s
        .webauthn
        .finish_passkey_registration(&b.credential, &reg)
        .map_err(webauthn_failed)?;
    let cred_id = URL_SAFE_NO_PAD.encode(passkey.cred_id());
    let data = serde_json::to_string(&passkey).map_err(io::Error::other)?;
    let user = s
        .accounts
        .accept_invite(&token, &user_id.to_string(), &name, &cred_id, &data)?;
    signed_in(&s, &user, &cred_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{call, state};
    use axum::body::Body;
    use axum::http::Request;
    use axum::http::StatusCode;

    fn post_json(uri: &str, body: &str) -> Request<Body> {
        Request::post(uri)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_owned()))
            .unwrap()
    }

    #[tokio::test]
    async fn login_and_invite_routes_work_without_session() {
        let s = state("passkey-offen");
        let (status, body) = call(&s, post_json("/api/auth/login/start", "")).await;
        assert_eq!(status, StatusCode::OK);
        assert!(body["options"]["challenge"].is_string());
        assert_eq!(body["options"]["rpId"], "localhost");

        let (_, secret) = s
            .accounts
            .create_invite(Some("anna"), None, false, 3600)
            .unwrap();
        let req = Request::get(format!("/api/invites/{secret}"))
            .body(Body::empty())
            .unwrap();
        let (status, body) = call(&s, req).await;
        assert_eq!(
            (status, body["name"].as_str()),
            (StatusCode::OK, Some("anna"))
        );

        let uri = format!("/api/invites/{secret}/register/start");
        let (status, body) = call(&s, post_json(&uri, r#"{"name":"anna"}"#)).await;
        assert_eq!(status, StatusCode::OK);
        let sel = &body["options"]["authenticatorSelection"];
        assert_eq!(sel["residentKey"], "required");
        assert_eq!(body["options"]["user"]["name"], "anna");
    }

    #[tokio::test]
    async fn maintenance_blocks_registration_but_not_login() {
        let s = state("passkey-wartung");
        s.maintenance
            .store(true, std::sync::atomic::Ordering::Relaxed);
        let (_, secret) = s.accounts.create_invite(None, None, false, 3600).unwrap();
        for step in ["start", "finish"] {
            let uri = format!("/api/invites/{secret}/register/{step}");
            let (status, body) = call(&s, post_json(&uri, r#"{"name":"anna"}"#)).await;
            assert_eq!(
                (status, body["error"]["code"].as_str()),
                (StatusCode::SERVICE_UNAVAILABLE, Some("maintenance")),
                "{step}"
            );
        }
        let (status, _) = call(&s, post_json("/api/auth/login/start", "")).await;
        assert_eq!(status, StatusCode::OK);
    }

    /// Konto wie nach einer Einladung (UUID als id, ein Passkey) und seine Sitzung als Cookie.
    fn invited_user(s: &AppState, name: &str) -> String {
        let (_, secret) = s.accounts.create_invite(None, None, false, 3600).unwrap();
        let id = Uuid::new_v4().to_string();
        s.accounts
            .accept_invite(&secret, &id, name, &format!("{name}-k1"), "{}")
            .unwrap();
        let session = s.accounts.create_session(&id, "web", None).unwrap();
        format!("{}={session}", crate::auth::COOKIE)
    }

    fn with_cookie(method: &str, uri: &str, cookie: &str, body: &str) -> Request<Body> {
        Request::builder()
            .method(method)
            .uri(uri)
            .header(header::COOKIE, cookie)
            .header(header::ORIGIN, "http://localhost:8080")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_owned()))
            .unwrap()
    }

    #[tokio::test]
    async fn own_passkeys_list_rename_and_keep_the_last() {
        let s = state("profil-passkeys");
        let anna = invited_user(&s, "anna");
        let bert = invited_user(&s, "bert");

        let (status, body) = call(&s, with_cookie("GET", "/api/me/passkeys", &anna, "")).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body[0]["id"], "anna-k1");
        assert_eq!(body[0]["name"], "Passkey");

        let rename = |c: &str, id: &str| {
            with_cookie(
                "PATCH",
                &format!("/api/me/passkeys/{id}"),
                c,
                r#"{"name":"iPhone"}"#,
            )
        };
        let (status, body) = call(&s, rename(&anna, "anna-k1")).await;
        assert_eq!(
            (status, body["name"].as_str()),
            (StatusCode::OK, Some("iPhone"))
        );
        assert_eq!(
            call(&s, rename(&bert, "anna-k1")).await.0,
            StatusCode::NOT_FOUND
        );

        let (status, body) = call(
            &s,
            with_cookie("DELETE", "/api/me/passkeys/anna-k1", &anna, ""),
        )
        .await;
        assert_eq!(
            (status, body["error"]["code"].as_str()),
            (StatusCode::CONFLICT, Some("conflict")),
            "der letzte bleibt"
        );

        let (status, body) = call(
            &s,
            with_cookie(
                "POST",
                "/api/me/passkeys/register/start",
                &anna,
                r#"{"name":"Mac"}"#,
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["options"]["user"]["name"], "anna");
        assert_eq!(
            body["options"]["authenticatorSelection"]["residentKey"],
            "required"
        );
        // Ohne passende Challenge kein neuer Passkey
        let finish = r#"{"credential":{"id":"x","rawId":"eA","type":"public-key","response":{"attestationObject":"eA","clientDataJSON":"eA"}}}"#;
        let req = with_cookie("POST", "/api/me/passkeys/register/finish", &anna, finish);
        assert_eq!(call(&s, req).await.0, StatusCode::UNAUTHORIZED);
    }

    #[test]
    fn fresh_login_lasts_five_minutes() {
        assert!(is_fresh(1000, 1000 + FRESH_SECS));
        assert!(!is_fresh(1000, 1001 + FRESH_SECS));
    }

    #[tokio::test]
    async fn passkeys_need_a_web_session() {
        let s = state("profil-token");
        invited_user(&s, "anna");
        let user = s.accounts.passkey("anna-k1").unwrap().unwrap().0;
        let (_, token) = s
            .accounts
            .create_token(&user.id, "ki", "write", "mcp")
            .unwrap();
        let req = Request::get("/api/me/passkeys")
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::empty())
            .unwrap();
        assert_eq!(call(&s, req).await.0, StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn passkey_invite_registers_for_the_existing_account() {
        let s = state("passkey-einladung");
        invited_user(&s, "seya");
        let user = s.accounts.passkey("seya-k1").unwrap().unwrap().0;
        let url = passkey_invite(&s.accounts, &s.origin, "Seya").unwrap();
        let secret = url.rsplit('/').next().unwrap();

        let req = Request::get(format!("/api/invites/{secret}"))
            .body(Body::empty())
            .unwrap();
        let (_, body) = call(&s, req).await;
        assert_eq!(
            (body["name"].as_str(), body["existing_account"].as_bool()),
            (Some("seya"), Some(true))
        );

        // Ohne Namen: das Konto steht schon fest; der Name ist vergeben und trotzdem kein 409
        let uri = format!("/api/invites/{secret}/register/start");
        let (status, body) = call(&s, post_json(&uri, "{}")).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["options"]["user"]["name"], "seya");
        let handle = URL_SAFE_NO_PAD
            .decode(body["options"]["user"]["id"].as_str().unwrap())
            .unwrap();
        assert_eq!(Uuid::from_slice(&handle).unwrap().to_string(), user.id);
        let exclude = body["options"]["excludeCredentials"]
            .as_array()
            .map_or(0, Vec::len);
        assert_eq!(exclude, 0, "Test-Passkey ist kein echtes Passkey-JSON");
    }

    #[tokio::test]
    async fn invite_errors_have_stable_codes() {
        let s = state("passkey-fehler");
        let req = Request::get("/api/invites/unbekannt")
            .body(Body::empty())
            .unwrap();
        let (status, body) = call(&s, req).await;
        assert_eq!(
            (status, body["error"]["code"].as_str()),
            (StatusCode::NOT_FOUND, Some("not_found"))
        );

        let (_, old) = s.accounts.create_invite(None, None, false, 0).unwrap();
        let req = Request::get(format!("/api/invites/{old}"))
            .body(Body::empty())
            .unwrap();
        let (status, body) = call(&s, req).await;
        assert_eq!(
            (status, body["error"]["code"].as_str()),
            (StatusCode::GONE, Some("gone"))
        );

        s.accounts.create_user("anna", false, None).unwrap();
        let (_, secret) = s.accounts.create_invite(None, None, false, 3600).unwrap();
        let uri = format!("/api/invites/{secret}/register/start");
        let (status, body) = call(&s, post_json(&uri, r#"{"name":"Anna"}"#)).await;
        assert_eq!(
            (status, body["error"]["code"].as_str()),
            (StatusCode::CONFLICT, Some("conflict"))
        );
        let (status, _) = call(&s, post_json(&uri, r#"{"name":"a/b"}"#)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn finish_without_matching_start_is_401_and_bad_json_400() {
        let s = state("passkey-finish");
        let (status, body) = call(&s, post_json("/api/auth/login/finish", "{}")).await;
        assert_eq!(
            (status, body["error"]["code"].as_str()),
            (StatusCode::BAD_REQUEST, Some("invalid_input"))
        );

        // clientDataJSON = {"type":"webauthn.get","challenge":"AAAA"}, zu dieser Challenge gibt es keinen Start
        let cred = r#"{"credential":{"id":"AQ","rawId":"AQ","type":"public-key","response":{
            "authenticatorData":"AQ","signature":"AQ","userHandle":null,
            "clientDataJSON":"eyJ0eXBlIjoid2ViYXV0aG4uZ2V0IiwiY2hhbGxlbmdlIjoiQUFBQSJ9"},
            "clientExtensionResults":{},"authenticatorAttachment":"platform"}}"#;
        let (status, body) = call(&s, post_json("/api/auth/login/finish", cred)).await;
        assert_eq!(
            (status, body["error"]["code"].as_str()),
            (StatusCode::UNAUTHORIZED, Some("unauthorized"))
        );
    }

    #[test]
    fn origin_is_normalized_like_browsers_send_it() {
        assert_eq!(
            normalize_origin("HTTPS://Drive.Example:443/").unwrap(),
            "https://drive.example"
        );
        assert_eq!(
            normalize_origin("http://localhost:5173").unwrap(),
            "http://localhost:5173"
        );
        assert!(normalize_origin("drive.example").is_err());
    }

    #[test]
    fn unknown_challenge_finds_no_ceremony() {
        let c = Ceremonies::default();
        let client_data = br#"{"type":"webauthn.get","challenge":"AAAA"}"#;
        assert!(c.take(client_data).is_none());
        assert!(c.take(b"kein json").is_none());
    }

    #[test]
    fn first_start_gives_admin_invite_only_without_accounts() {
        let s = state("bootstrap");
        let url = bootstrap_admin(&s).unwrap().unwrap();
        let secret = url
            .strip_prefix("http://localhost:8080/einladung/")
            .unwrap();
        assert!(s.accounts.invite(secret).is_ok());
        // Neustart mit offener Einladung: keine zweite
        assert!(bootstrap_admin(&s).unwrap().is_none());
        assert_eq!(s.accounts.invites().unwrap().len(), 1);
        s.accounts.create_user("seya", true, None).unwrap();
        assert!(bootstrap_admin(&s).unwrap().is_none());
    }

    #[test]
    fn expired_admin_invite_gets_replaced_on_start() {
        let s = state("bootstrap-abgelaufen");
        s.accounts.create_invite(None, None, true, 0).unwrap();
        // eine offene Einladung ohne Admin-Recht zählt nicht
        s.accounts.create_invite(None, None, false, 3600).unwrap();
        assert!(bootstrap_admin(&s).unwrap().is_some());
    }
}
