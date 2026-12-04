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
    /// Stabil über Umbenennen und Verschieben.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub name: String,
    pub is_dir: bool,
    /// Bytes, 0 bei Ordnern
    pub size: u64,
    /// Unix-Sekunden (UTC)
    pub modified: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Stand des Eintrags; als `if_match` mitgeben, um nur diesen Stand zu überschreiben.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rev: Option<String>,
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

/// Antwort von `GET /files/text`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ExtractedText {
    pub text: String,
    /// Der Server liefert höchstens 2 MB Text.
    pub truncated: bool,
}

/// Treffer der Inhaltssuche, Schema `ContentHit` im Vertrag.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ContentHit {
    pub entry: Entry,
    /// Ausschnitt um die Fundstellen, Treffer in « ».
    pub snippet: String,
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
    /// `GET /files/text`: Text aus PDF, Office, OpenDocument und Textdateien.
    fn text(&self, path: &str) -> impl Future<Output = ApiResult<ExtractedText>> + Send;
    /// `GET /search/content`: Volltext, beste zuerst.
    fn search_content(
        &self,
        query: &str,
        limit: usize,
    ) -> impl Future<Output = ApiResult<Vec<ContentHit>>> + Send;
    /// `GET /recent`
    fn recent(&self, limit: usize) -> impl Future<Output = ApiResult<Vec<Entry>>> + Send;
    /// `GET /trash`
    fn list_trash(&self) -> impl Future<Output = ApiResult<Vec<TrashEntry>>> + Send;
    /// `GET /versions`
    fn versions(&self, path: &str) -> impl Future<Output = ApiResult<Vec<Version>>> + Send;

    /// `PUT /files`: ohne `if_match` nur Neuanlage, mit `if_match` Überschreiben dieses Stands.
    /// Die alte Fassung wird zur Version.
    fn write(
        &self,
        path: &str,
        content: Vec<u8>,
        if_match: Option<&str>,
    ) -> impl Future<Output = ApiResult<()>> + Send;
    /// `POST /folders`
    fn create_folder(&self, path: &str) -> impl Future<Output = ApiResult<Entry>> + Send;
    /// `POST /files/move`
    fn move_entry(&self, from: &str, to: &str) -> impl Future<Output = ApiResult<Entry>> + Send;
    /// `DELETE /files`: in den Papierkorb. Endgültiges Löschen bietet der MCP-Server bewusst nicht an.
    fn trash(&self, path: &str) -> impl Future<Output = ApiResult<TrashEntry>> + Send;
    /// `POST /trash/{id}/restore`, liefert den Pfad nach dem Wiederherstellen.
    fn restore(&self, trash_id: i64) -> impl Future<Output = ApiResult<String>> + Send;
}
