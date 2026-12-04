//! S11 Tresor über HTTP (`/api/vaults/…`). Nur Chiffrat rein und raus; was es bedeutet, weiss der Server nicht.
//! MCP-Tokens sehen keine Tresore: Liste leer, alles andere 403 `vault_locked`.

use std::io;
use std::sync::Arc;

use axum::extract::{Path, Query, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use futures_util::TryStreamExt;
use serde::Deserialize;
use tokio_util::io::{StreamReader, SyncIoBridge};
use tower_http::services::ServeFile;

use drivereloaded_core::accounts::{Auth, Via};
use drivereloaded_core::vault::{self, Blob, NewWrapping, Vault, Wrapping};

use crate::auth::error;
use crate::passkey::require_fresh_login;
use crate::{ApiResult, AppState, Capped, Shared, blocking, no_room, too_large};

pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/vaults", get(list).post(create))
        .route("/api/vaults/{id}", axum::routing::delete(delete))
        .route(
            "/api/vaults/{id}/wrappings",
            get(wrappings).post(add_wrapping),
        )
        .route(
            "/api/vaults/{id}/wrappings/{wrapping}",
            axum::routing::delete(delete_wrapping),
        )
        .route(
            "/api/vaults/{id}/directory",
            get(directory).put(put_directory),
        )
        .route("/api/vaults/{id}/directory/versions", get(versions))
        .route("/api/vaults/{id}/blobs", get(blobs))
        .route(
            "/api/vaults/{id}/blobs/{blob}",
            get(blob).put(put_blob).delete(delete_blob),
        )
        .route("/api/vaults/{id}/trash", get(trash))
        .route("/api/vaults/{id}/trash/{blob}/restore", post(restore))
}

fn is_mcp(auth: &Auth) -> bool {
    matches!(&auth.via, Via::Token { kind, .. } if kind == "mcp")
}

/// Jeder Tresor-Aufruf ausser der Liste prüft das zuerst.
pub(crate) fn allowed(auth: &Auth) -> ApiResult<&str> {
    if is_mcp(auth) {
        return Err(error(
            StatusCode::FORBIDDEN,
            "vault_locked",
            "Tresore sind für diesen Zugang gesperrt",
        ));
    }
    Ok(&auth.user.id)
}

/// Platz für ein Schreiben in den Tresor: Platte abzüglich Reserve und Rest des Kontingents.
/// Blockiert (df, Ordner zählen), also nur in `spawn_blocking`.
pub(crate) fn room(s: &AppState, auth: &Auth) -> io::Result<Option<u64>> {
    let disk =
        crate::sysinfo::disk_avail(&s.data_dir).map(|a| a.saturating_sub(crate::DISK_RESERVE));
    Ok(disk.into_iter().chain(quota_left(s, auth)?).min())
}

/// Rest des Kontingents (eigene Ablage plus Tresore samt Papierkorb), `None` ohne Kontingent.
pub(crate) fn quota_left(s: &AppState, auth: &Auth) -> io::Result<Option<u64>> {
    let Some(q) = auth.user.quota_bytes else {
        return Ok(None);
    };
    let used = crate::admin::dir_size(&s.store_for(&auth.user.id)?.files)
        + s.vaults.quota_bytes(&auth.user.id)?;
    Ok(Some(u64::try_from(q).unwrap_or(0).saturating_sub(used)))
}

/// Körper gestreamt und begrenzt: höchstens `max` (413), höchstens der freie Platz (507).
fn body_reader(req: Request, max: u64, room: Option<u64>) -> io::Result<impl io::Read> {
    let announced = req
        .headers()
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok()?.parse::<u64>().ok());
    if announced.is_some_and(|n| n > max) {
        return Err(too_large(max));
    }
    if let (Some(n), Some(room)) = (announced, room)
        && n > room
    {
        return Err(no_room(room));
    }
    let stream = req
        .into_body()
        .into_data_stream()
        .map_err(|e| io::Error::new(io::ErrorKind::ConnectionAborted, e));
    let inner = SyncIoBridge::new(StreamReader::new(stream));
    Ok(match room {
        Some(room) if room < max => Capped {
            inner,
            left: room,
            max: room,
            over: no_room,
        },
        _ => Capped {
            inner,
            left: max,
            max,
            over: too_large,
        },
    })
}

/// Neues Verzeichnis: Push an die Sync-Verbindungen (Typ `vault`).
fn changed(s: &AppState) {
    s.push_wake.send_replace(());
}

async fn list(State(s): Shared, Extension(auth): Extension<Auth>) -> ApiResult<Json<Vec<Vault>>> {
    if is_mcp(&auth) {
        return Ok(Json(Vec::new()));
    }
    Ok(Json(blocking(move || s.vaults.list(&auth.user.id)).await?))
}

#[derive(Deserialize)]
struct WrappingBody {
    kind: String,
    label: Option<String>,
    data: String,
}

impl WrappingBody {
    fn as_new(&self) -> NewWrapping<'_> {
        NewWrapping {
            kind: &self.kind,
            label: self.label.as_deref(),
            data: &self.data,
        }
    }
}

#[derive(Deserialize)]
struct NewVault {
    name: String,
    wrappings: Vec<WrappingBody>,
}

async fn create(
    State(s): Shared,
    Extension(auth): Extension<Auth>,
    Json(b): Json<NewVault>,
) -> ApiResult<(StatusCode, Json<Vault>)> {
    let user = allowed(&auth)?.to_owned();
    let w: Vec<_> = b.wrappings.iter().map(WrappingBody::as_new).collect();
    let v = s.vaults.create(&user, &b.name, &w)?;
    changed(&s);
    Ok((StatusCode::CREATED, Json(v)))
}

async fn delete(
    State(s): Shared,
    Extension(auth): Extension<Auth>,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    let user = allowed(&auth)?.to_owned();
    require_fresh_login(&s, &auth)?;
    let st = s.clone();
    blocking(move || st.vaults.delete(&user, &id)).await?;
    changed(&s);
    Ok(StatusCode::NO_CONTENT)
}

async fn wrappings(
    State(s): Shared,
    Extension(auth): Extension<Auth>,
    Path(id): Path<String>,
) -> ApiResult<Json<Vec<Wrapping>>> {
    Ok(Json(s.vaults.wrappings(allowed(&auth)?, &id)?))
}

async fn add_wrapping(
    State(s): Shared,
    Extension(auth): Extension<Auth>,
    Path(id): Path<String>,
    Json(b): Json<WrappingBody>,
) -> ApiResult<(StatusCode, Json<Wrapping>)> {
    let w = s.vaults.add_wrapping(allowed(&auth)?, &id, &b.as_new())?;
    Ok((StatusCode::CREATED, Json(w)))
}

async fn delete_wrapping(
    State(s): Shared,
    Extension(auth): Extension<Auth>,
    Path((id, wrapping)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    let user = allowed(&auth)?;
    require_fresh_login(&s, &auth)?;
    s.vaults.delete_wrapping(user, &id, &wrapping)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct RevQuery {
    rev: Option<String>,
    if_match: Option<String>,
}

/// Chiffrat als Datei, mit Range; nie inline, nie von einem Skript im eigenen Ursprung lesbar.
async fn serve(path: std::path::PathBuf, req: Request, etag: Option<&str>) -> ApiResult<Response> {
    let mut res = ServeFile::new(path)
        .try_call(req)
        .await?
        .map(axum::body::Body::new);
    if res.status() == StatusCode::NOT_FOUND {
        return Err(io::Error::new(io::ErrorKind::NotFound, "nicht gefunden").into());
    }
    let h = res.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/octet-stream"),
    );
    h.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_static("attachment"),
    );
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("sandbox; default-src 'none'"),
    );
    match etag.and_then(|e| HeaderValue::from_str(&format!("\"{e}\"")).ok()) {
        // Verzeichnis: ein Stand je ETag, neu nur mit neuem Stand
        Some(e) => {
            h.insert(header::ETAG, e);
            h.insert(
                header::CACHE_CONTROL,
                HeaderValue::from_static("private, no-cache"),
            );
        }
        None => {
            h.insert(
                header::CACHE_CONTROL,
                HeaderValue::from_static("private, max-age=31536000, immutable"),
            );
        }
    }
    Ok(res)
}

async fn directory(
    State(s): Shared,
    Extension(auth): Extension<Auth>,
    Path(id): Path<String>,
    Query(q): Query<RevQuery>,
    headers: HeaderMap,
    req: Request,
) -> ApiResult<Response> {
    let user = allowed(&auth)?;
    let Some((rev, file)) = s.vaults.directory(user, &id, q.rev.as_deref())? else {
        return Err(io::Error::new(io::ErrorKind::NotFound, "noch kein Verzeichnis").into());
    };
    drop(file);
    let unchanged = headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.trim_matches('"') == rev);
    if unchanged {
        return Ok(StatusCode::NOT_MODIFIED.into_response());
    }
    // shortcut: liest per Pfad; ein PUT dazwischen ändert den Stand, die Datei dieses Stands bleibt als Version liegen
    let path = s.vaults.directory_path(user, &id, &rev)?;
    serve(path, req, Some(&rev)).await
}

async fn put_directory(
    State(s): Shared,
    Extension(auth): Extension<Auth>,
    Path(id): Path<String>,
    Query(q): Query<RevQuery>,
    req: Request,
) -> ApiResult<Json<Vault>> {
    allowed(&auth)?;
    let st = s.clone();
    let v = blocking(move || {
        let body = body_reader(req, vault::MAX_DIRECTORY, room(&st, &auth)?)?;
        st.vaults
            .put_directory(&auth.user.id, &id, q.if_match.as_deref(), body)
    })
    .await?;
    changed(&s);
    Ok(Json(v))
}

async fn versions(
    State(s): Shared,
    Extension(auth): Extension<Auth>,
    Path(id): Path<String>,
) -> ApiResult<Json<Vec<Blob>>> {
    Ok(Json(s.vaults.directory_versions(allowed(&auth)?, &id)?))
}

async fn blobs(
    State(s): Shared,
    Extension(auth): Extension<Auth>,
    Path(id): Path<String>,
) -> ApiResult<Json<Vec<Blob>>> {
    let user = allowed(&auth)?.to_owned();
    Ok(Json(blocking(move || s.vaults.blobs(&user, &id)).await?))
}

async fn blob(
    State(s): Shared,
    Extension(auth): Extension<Auth>,
    Path((id, blob)): Path<(String, String)>,
    req: Request,
) -> ApiResult<Response> {
    let path = s.vaults.blob_path(allowed(&auth)?, &id, &blob)?;
    serve(path, req, None).await
}

async fn put_blob(
    State(s): Shared,
    Extension(auth): Extension<Auth>,
    Path((id, blob)): Path<(String, String)>,
    req: Request,
) -> ApiResult<(StatusCode, Json<Blob>)> {
    allowed(&auth)?;
    let b = blocking(move || {
        let body = body_reader(req, s.max_upload, room(&s, &auth)?)?;
        s.vaults.put_blob(&auth.user.id, &id, &blob, body)
    })
    .await?;
    Ok((StatusCode::CREATED, Json(b)))
}

async fn delete_blob(
    State(s): Shared,
    Extension(auth): Extension<Auth>,
    Path((id, blob)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    let user = allowed(&auth)?.to_owned();
    blocking(move || s.vaults.delete_blob(&user, &id, &blob)).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn trash(
    State(s): Shared,
    Extension(auth): Extension<Auth>,
    Path(id): Path<String>,
) -> ApiResult<Json<Vec<Blob>>> {
    let user = allowed(&auth)?.to_owned();
    Ok(Json(blocking(move || s.vaults.trash(&user, &id)).await?))
}

async fn restore(
    State(s): Shared,
    Extension(auth): Extension<Auth>,
    Path((id, blob)): Path<(String, String)>,
) -> ApiResult<Json<Blob>> {
    Ok(Json(s.vaults.restore_blob(allowed(&auth)?, &id, &blob)?))
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::{Request, StatusCode, header};
    use serde_json::json;

    use crate::tests::{call, login, state};

    #[tokio::test]
    async fn vault_round_trip_with_trash_versions_and_mcp_locked_out() {
        let s = state("tresor");
        let (cookie, _) = login(&s, "seya");
        let json_req = |method: &str, uri: &str, body: serde_json::Value| {
            Request::builder()
                .method(method)
                .uri(uri)
                .header(header::COOKIE, &cookie)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body.to_string()))
                .unwrap()
        };
        let raw = |method: &str, uri: &str, body: &'static [u8]| {
            Request::builder()
                .method(method)
                .uri(uri)
                .header(header::COOKIE, &cookie)
                .body(Body::from(body))
                .unwrap()
        };
        let w = json!({ "kind": "passphrase", "data": "aGVsbG8=" });
        let (st, v) = call(
            &s,
            json_req(
                "POST",
                "/api/vaults",
                json!({ "name": "Tresor", "wrappings": [w] }),
            ),
        )
        .await;
        assert_eq!(st, StatusCode::CREATED);
        let base = format!("/api/vaults/{}", v["id"].as_str().unwrap());

        let (st, v) = call(&s, raw("PUT", &format!("{base}/directory"), b"eins")).await;
        assert_eq!(st, StatusCode::OK);
        let r1 = v["directory_rev"].as_str().unwrap().to_owned();
        let (st, _) = call(&s, raw("PUT", &format!("{base}/directory"), b"zwei")).await;
        assert_eq!(st, StatusCode::CONFLICT);
        let (st, _) = call(
            &s,
            raw("PUT", &format!("{base}/directory?if_match={r1}"), b"zwei"),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        let (st, _) = call(
            &s,
            raw("PUT", &format!("{base}/directory?if_match={r1}"), b"drei"),
        )
        .await;
        assert_eq!(st, StatusCode::PRECONDITION_FAILED);
        let (_, list) = call(&s, raw("GET", &format!("{base}/directory/versions"), b"")).await;
        assert_eq!(list.as_array().unwrap().len(), 2);

        let blob = format!("{base}/blobs/abcdefghijklmnop");
        assert_eq!(
            call(&s, raw("PUT", &blob, b"chiffrat")).await.0,
            StatusCode::CREATED
        );
        assert_eq!(
            call(&s, raw("PUT", &blob, b"chiffrat")).await.0,
            StatusCode::CONFLICT
        );
        assert_eq!(
            call(&s, raw("DELETE", &blob, b"")).await.0,
            StatusCode::NO_CONTENT
        );
        let (_, t) = call(&s, raw("GET", &format!("{base}/trash"), b"")).await;
        assert_eq!(t[0]["size"], 8);
        let restore = format!("{base}/trash/abcdefghijklmnop/restore");
        assert_eq!(call(&s, raw("POST", &restore, b"")).await.0, StatusCode::OK);

        // Inhalt mit Range, als Anhang
        let res = {
            use tower::ServiceExt;
            let req = Request::get(&blob)
                .header(header::COOKIE, &cookie)
                .header(header::RANGE, "bytes=2-4")
                .body(Body::empty())
                .unwrap();
            crate::router(s.clone()).oneshot(req).await.unwrap()
        };
        assert_eq!(res.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(res.headers()[header::CONTENT_DISPOSITION], "attachment");
        let body = axum::body::to_bytes(res.into_body(), 64).await.unwrap();
        assert_eq!(&body[..], b"iff");

        // MCP sieht nichts und kommt nicht hinein
        let user = s.accounts.users().unwrap().remove(0).0;
        let mcp = format!(
            "Bearer {}",
            s.accounts
                .create_token(&user, "Claude", "write", "mcp")
                .unwrap()
                .1
        );
        let as_mcp = |uri: &str| {
            Request::get(uri)
                .header(header::AUTHORIZATION, &mcp)
                .body(Body::empty())
                .unwrap()
        };
        assert_eq!(call(&s, as_mcp("/api/vaults")).await.1, json!([]));
        let (st, e) = call(&s, as_mcp(&format!("{base}/wrappings"))).await;
        assert_eq!(
            (st, e["error"]["code"].clone()),
            (StatusCode::FORBIDDEN, json!("vault_locked"))
        );
    }
}
