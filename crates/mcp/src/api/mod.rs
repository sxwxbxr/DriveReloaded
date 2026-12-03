//! Schnittstelle zur REST-API des DriveReloaded-Servers (Vertrag: `docs/api/openapi.yaml`).
//!
//! Der MCP-Server greift nie direkt aufs Dateisystem zu. Rechte, Papierkorb und
//! Tresor-Sperre setzt der Server durch; dieses Modul beschreibt nur, was der
//! MCP-Server vom Server braucht. `HttpDriveApi` spricht die echte API,
//! Tests nutzen eine Implementierung im Speicher.

mod error;
mod http;

use std::future::Future;

use serde::{Deserialize, Serialize};

pub use error::{ApiError, ApiResult, ErrorKind};
pub use http::HttpDriveApi;

/// Datei oder Ordner, Schema `Entry` im Vertrag.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Entry {
    pub name: String,
    pub is_dir: bool,
    /// Bytes, 0 bei Ordnern
    pub size: u64,
    /// Unix-Sekunden (UTC)
    pub modified: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mime: Option<String>,
    /// Liegt im Tresor. Solche Einträge gibt der MCP-Server nie weiter.
    #[serde(default, skip_serializing)]
    pub vault: bool,
}

/// Eintrag im Papierkorb, Schema `TrashEntry` im Vertrag.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct TrashEntry {
    pub id: i64,
    pub path: String,
    pub is_dir: bool,
    /// Unix-Sekunden (UTC)
    pub deleted_at: i64,
}

/// Frühere Fassung einer Datei, Schema `Version` im Vertrag.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Version {
    pub id: i64,
    pub size: i64,
    /// Unix-Sekunden (UTC)
    pub created_at: i64,
}

/// Alles, was der MCP-Server vom DriveReloaded-Server braucht.
///
/// Pfade sind relativ zur Ablage des Nutzers, mit `/` getrennt, `""` ist die Wurzel.
/// Sie sind bereits durch [`crate::policy::Policy`] geprüft und normalisiert.
pub trait DriveApi: Send + Sync + 'static {
    /// `GET /files`
    fn list(&self, path: &str) -> impl Future<Output = ApiResult<Vec<Entry>>> + Send;
    /// `GET /files/meta`
    fn meta(&self, path: &str) -> impl Future<Output = ApiResult<Entry>> + Send;
    /// `GET /files/content`
    fn read(&self, path: &str) -> impl Future<Output = ApiResult<Vec<u8>>> + Send;
    /// `GET /search`, Treffer über die ganze Ablage, beste zuerst.
    fn search(
        &self,
        query: &str,
        limit: usize,
    ) -> impl Future<Output = ApiResult<Vec<Entry>>> + Send;
    /// `GET /recent`
    fn recent(&self, limit: usize) -> impl Future<Output = ApiResult<Vec<Entry>>> + Send;
    /// `GET /trash`
    fn list_trash(&self) -> impl Future<Output = ApiResult<Vec<TrashEntry>>> + Send;
    /// `GET /versions`
    fn versions(&self, path: &str) -> impl Future<Output = ApiResult<Vec<Version>>> + Send;
}
