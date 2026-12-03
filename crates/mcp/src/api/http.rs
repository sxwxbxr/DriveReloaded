use drivereloaded_protocol::ErrorBody;
use reqwest::{Method, RequestBuilder, Response};
use serde::de::DeserializeOwned;

use super::{ApiError, ApiResult, DriveApi, Entry, ErrorKind, TrashEntry, Version};

/// Spricht die REST-API des DriveReloaded-Servers mit dem Token eines Nutzers.
#[derive(Debug, Clone)]
pub struct HttpDriveApi {
    client: reqwest::Client,
    base_url: String,
    token: Option<String>,
}

impl HttpDriveApi {
    /// `base_url` ohne `/api`, z. B. `http://127.0.0.1:8080`.
    pub fn new(base_url: impl Into<String>, token: Option<String>) -> Self {
        Self {
            client: reqwest::Client::new(),
            base_url: base_url.into().trim_end_matches('/').to_owned(),
            token,
        }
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
            Err(_) => ApiError::new(ErrorKind::Internal, format!("HTTP {status}")),
        })
    }

    async fn json<T: DeserializeOwned>(&self, builder: RequestBuilder) -> ApiResult<T> {
        self.send(builder).await?.json().await.map_err(unreachable)
    }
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
}
