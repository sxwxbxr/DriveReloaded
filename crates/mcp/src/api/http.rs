use std::time::Duration;

use drivereloaded_protocol::ErrorBody;
use reqwest::{Method, RequestBuilder, Response};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::json;

use super::{
    ApiError, ApiResult, ContentHit, DriveApi, Entry, ErrorKind, ExtractedText, TrashEntry, Version,
};

/// Ohne Grenzen hinge ein Werkzeugaufruf unbegrenzt, wenn der Server hängt.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// Reicht für eine Textdatei bis zur Lesegrenze auch über eine langsame Leitung.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);

/// Spricht die REST-API des DriveReloaded-Servers mit dem Token eines Nutzers.
#[derive(Debug, Clone)]
pub struct HttpDriveApi {
    client: reqwest::Client,
    base_url: String,
    token: Option<String>,
}

impl HttpDriveApi {
    /// `base_url` ohne `/api`, z. B. `http://127.0.0.1:8080`.
    pub fn new(base_url: impl Into<String>, token: Option<String>) -> ApiResult<Self> {
        let client = reqwest::Client::builder()
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(REQUEST_TIMEOUT)
            .build()
            .map_err(|e| ApiError::new(ErrorKind::Internal, format!("HTTP-Client: {e}")))?;
        Ok(Self {
            client,
            base_url: base_url.into().trim_end_matches('/').to_owned(),
            token,
        })
    }

    /// Derselbe Server mit dem Token eines anderen Nutzers; teilt den Verbindungs-Pool.
    pub fn with_token(&self, token: impl Into<String>) -> Self {
        Self {
            token: Some(token.into()),
            ..self.clone()
        }
    }

    /// Prüft das Token mit `GET /me`, bevor eine Fernsitzung es benutzen darf. Nur Tokens der
    /// Art `mcp`: nur für sie sperrt der Server den Tresor, Geräte-Tokens und Sitzungen nicht.
    pub async fn check_token(&self) -> ApiResult<()> {
        let me: serde_json::Value = self.json(self.get("/me")).await?;
        if me["auth"] != "mcp" {
            return Err(ApiError::new(
                ErrorKind::Unauthorized,
                "nur Tokens der Art mcp",
            ));
        }
        Ok(())
    }

    fn get(&self, endpoint: &str) -> RequestBuilder {
        self.request(Method::GET, endpoint)
    }

    fn request(&self, method: Method, endpoint: &str) -> RequestBuilder {
        let builder = self
            .client
            .request(method, format!("{}/api{endpoint}", self.base_url));
        match &self.token {
            Some(token) => builder.bearer_auth(token),
            None => builder,
        }
    }

    async fn send(&self, builder: RequestBuilder) -> ApiResult<Response> {
        let response = builder.send().await.map_err(unreachable)?;
        if response.status().is_success() {
            return Ok(response);
        }
        let status = response.status();
        let body = response.bytes().await.map_err(unreachable)?;
        Err(match serde_json::from_slice::<ErrorBody>(&body) {
            Ok(ErrorBody { error }) => {
                ApiError::new(ErrorKind::from_code(&error.code), error.message)
            }
            // Ohne Fehlerkörper nach Vertrag kennt der Server den Endpunkt nicht.
            Err(_) if matches!(status.as_u16(), 404 | 405) => {
                // Status mitgeben: eine falsche DR_API_URL sieht genauso aus.
                ApiError::new(ErrorKind::NotAvailable, format!("HTTP {status}"))
            }
            Err(_) => ApiError::new(ErrorKind::Internal, format!("HTTP {status}")),
        })
    }

    async fn json<T: DeserializeOwned>(&self, builder: RequestBuilder) -> ApiResult<T> {
        let body = self
            .send(builder)
            .await?
            .bytes()
            .await
            .map_err(unreachable)?;
        serde_json::from_slice(&body).map_err(|e| {
            ApiError::new(
                ErrorKind::Internal,
                format!("Antwort passt nicht zum API-Vertrag: {e}"),
            )
        })
    }
}

#[derive(Deserialize)]
struct Restored {
    path: String,
}

fn unreachable(error: reqwest::Error) -> ApiError {
    ApiError::new(ErrorKind::Unreachable, error.to_string())
}

impl DriveApi for HttpDriveApi {
    async fn list(&self, path: &str) -> ApiResult<Vec<Entry>> {
        self.json(self.get("/files").query(&[("path", path)])).await
    }

    async fn meta(&self, path: &str) -> ApiResult<Entry> {
        self.json(self.get("/files/meta").query(&[("path", path)]))
            .await
    }

    async fn read(&self, path: &str) -> ApiResult<Vec<u8>> {
        let response = self
            .send(self.get("/files/content").query(&[("path", path)]))
            .await?;
        Ok(response.bytes().await.map_err(unreachable)?.to_vec())
    }

    async fn search(&self, query: &str, limit: usize) -> ApiResult<Vec<Entry>> {
        self.json(
            self.get("/search")
                .query(&[("q", query)])
                .query(&[("limit", limit)]),
        )
        .await
    }

    async fn text(&self, path: &str) -> ApiResult<ExtractedText> {
        self.json(self.get("/files/text").query(&[("path", path)]))
            .await
    }

    async fn search_content(&self, query: &str, limit: usize) -> ApiResult<Vec<ContentHit>> {
        self.json(
            self.get("/search/content")
                .query(&[("q", query)])
                .query(&[("limit", limit)]),
        )
        .await
    }

    async fn recent(&self, limit: usize) -> ApiResult<Vec<Entry>> {
        self.json(self.get("/recent").query(&[("limit", limit)]))
            .await
    }

    async fn list_trash(&self) -> ApiResult<Vec<TrashEntry>> {
        self.json(self.get("/trash")).await
    }

    async fn versions(&self, path: &str) -> ApiResult<Vec<Version>> {
        self.json(self.get("/versions").query(&[("path", path)]))
            .await
    }

    async fn write(&self, path: &str, content: Vec<u8>, if_match: Option<&str>) -> ApiResult<()> {
        let mut request = self.request(Method::PUT, "/files").query(&[("path", path)]);
        if let Some(rev) = if_match {
            request = request.query(&[("if_match", rev)]);
        }
        self.send(request.body(content)).await.map(drop)
    }

    async fn create_folder(&self, path: &str) -> ApiResult<Entry> {
        self.json(
            self.request(Method::POST, "/folders")
                .json(&json!({ "path": path })),
        )
        .await
    }

    async fn move_entry(&self, from: &str, to: &str) -> ApiResult<Entry> {
        self.json(
            self.request(Method::POST, "/files/move")
                .json(&json!({ "from": from, "to": to })),
        )
        .await
    }

    async fn trash(&self, path: &str) -> ApiResult<TrashEntry> {
        self.json(
            self.request(Method::DELETE, "/files")
                .query(&[("path", path)]),
        )
        .await
    }

    async fn restore(&self, trash_id: i64) -> ApiResult<String> {
        let endpoint = format!("/trash/{trash_id}/restore");
        let restored: Restored = self.json(self.request(Method::POST, &endpoint)).await?;
        Ok(restored.path)
    }
}
