//! Updates für den Sync-Client: der Server reicht nur aus, was im Datenordner liegt.
//! `data_dir/client-releases/<platform>/latest.json` = `{version, size, sha256, signature, file}`,
//! die Datei `file` daneben. Die Ed25519-Signatur prüft der Client, nicht der Server.

use std::io;
use std::path::PathBuf;
use std::sync::Arc;

use axum::extract::{Path, Query, Request, State};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use tower_http::services::ServeFile;

use crate::{ApiResult, AppState, Shared};

const PLATFORMS: [&str; 3] = ["windows-x86_64", "macos-aarch64", "macos-x86_64"];

pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/client/latest", get(latest))
        .route("/api/client/download/{file}", get(download))
}

fn not_found() -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, "kein Release")
}

fn dir(s: &AppState, platform: &str) -> PathBuf {
    s.data_dir.join("client-releases").join(platform)
}

#[derive(Deserialize)]
struct LatestFile {
    version: String,
    size: u64,
    sha256: String,
    signature: String,
    file: String,
}

#[derive(Serialize)]
struct Latest {
    version: String,
    size: u64,
    sha256: String,
    signature: String,
    url: String,
}

#[derive(Deserialize)]
struct PlatformQuery {
    platform: String,
}

/// Nur ein schlichter Dateiname, nie ein Pfad.
fn plain(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains(['/', '\\'])
        && name != "latest.json"
}

async fn latest(State(s): Shared, Query(q): Query<PlatformQuery>) -> ApiResult<Json<Latest>> {
    if !PLATFORMS.contains(&q.platform.as_str()) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "unbekannte platform").into());
    }
    let bytes = match tokio::fs::read(dir(&s, &q.platform).join("latest.json")).await {
        Ok(b) => b,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(not_found().into()),
        Err(e) => return Err(e.into()),
    };
    let l: LatestFile = serde_json::from_slice(&bytes)
        .map_err(|e| io::Error::other(format!("latest.json kaputt: {e}")))?;
    if !plain(&l.file) {
        return Err(io::Error::other("latest.json: file ist kein schlichter Dateiname").into());
    }
    Ok(Json(Latest {
        url: format!("/api/client/download/{}", crate::percent_encode(&l.file)),
        version: l.version,
        size: l.size,
        sha256: l.sha256,
        signature: l.signature,
    }))
}

/// Mit Range (Fortsetzen grosser Installer); die Datei liegt in einem der Plattformordner.
async fn download(State(s): Shared, Path(file): Path<String>, req: Request) -> ApiResult<Response> {
    if !plain(&file) {
        return Err(not_found().into());
    }
    let path = PLATFORMS
        .iter()
        .map(|p| dir(&s, p).join(&file))
        .find(|p| p.is_file())
        .ok_or_else(not_found)?;
    let res = ServeFile::new(path).try_call(req).await?;
    Ok(res.map(axum::body::Body::new).into_response())
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use serde_json::json;

    use crate::tests::{call, login, state};

    #[tokio::test]
    async fn latest_points_to_a_downloadable_file() {
        let s = state("client-updates");
        let (cookie, _) = login(&s, "seya");
        let get = |path: &str| {
            Request::get(path)
                .header("cookie", &cookie)
                .body(Body::empty())
                .unwrap()
        };
        let (st, _) = call(&s, get("/api/client/latest?platform=windows-x86_64")).await;
        assert_eq!(st, StatusCode::NOT_FOUND);
        let (st, _) = call(&s, get("/api/client/latest?platform=../etc")).await;
        assert_eq!(st, StatusCode::BAD_REQUEST);

        let dir = s.data_dir.join("client-releases/windows-x86_64");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("DriveReloaded 1.2.0.msi"), b"installer").unwrap();
        std::fs::write(
            dir.join("latest.json"),
            json!({ "version": "1.2.0", "size": 9, "sha256": "ab", "signature": "sig",
                    "file": "DriveReloaded 1.2.0.msi" })
            .to_string(),
        )
        .unwrap();
        let (st, l) = call(&s, get("/api/client/latest?platform=windows-x86_64")).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(l["version"], "1.2.0");
        assert_eq!(l["url"], "/api/client/download/DriveReloaded%201.2.0.msi");

        let res = {
            use tower::ServiceExt;
            crate::router(s.clone())
                .oneshot(get(l["url"].as_str().unwrap()))
                .await
                .unwrap()
        };
        assert_eq!(res.status(), StatusCode::OK);
        let body = axum::body::to_bytes(res.into_body(), 1024).await.unwrap();
        assert_eq!(&body[..], b"installer");
        let (st, _) = call(&s, get("/api/client/download/latest.json")).await;
        assert_eq!(st, StatusCode::NOT_FOUND);
        let (st, _) = call(&s, get("/api/client/download/..%2Fsecret")).await;
        assert_eq!(st, StatusCode::NOT_FOUND);
    }
}
