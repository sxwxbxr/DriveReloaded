//! Typen, die über die Leitung gehen. Massgeblich ist docs/api/openapi.yaml;
//! diese Typen bilden sie für Rust-Clients (Server, Sync, MCP) ab.

use serde::{Deserialize, Serialize};

/// Jede Fehlerantwort der API: `{"error":{"code","message"}}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorBody {
    pub error: ErrorDetail,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorDetail {
    /// Maschinenlesbar, stabil; Liste in openapi.yaml unter `ErrorCode`.
    pub code: String,
    /// Für Menschen, kann sich ändern.
    pub message: String,
}

impl ErrorBody {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            error: ErrorDetail {
                code: code.into(),
                message: message.into(),
            },
        }
    }
}

/// Ein Eintrag im Änderungsjournal (`GET /api/sync/changes`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    pub seq: i64,
    pub id: String,
    pub path: String,
    pub kind: ChangeKind,
    pub is_dir: bool,
    pub rev: String,
    pub size: i64,
    /// BLAKE3 des Inhalts als Hex, nur bei Dateien.
    pub blake3: Option<String>,
    pub modified: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChangeKind {
    Upsert,
    Delete,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangesPage {
    /// Für den nächsten Aufruf als `since` mitgeben.
    pub cursor: i64,
    pub changes: Vec<Change>,
    /// true: es gibt weitere Seiten, sofort mit `cursor` nachfragen.
    pub more: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_body_has_the_documented_shape() {
        let json = serde_json::to_string(&ErrorBody::new("not_found", "fehlt")).unwrap();
        assert_eq!(json, r#"{"error":{"code":"not_found","message":"fehlt"}}"#);
    }

    #[test]
    fn change_kind_is_lowercase_on_the_wire() {
        assert_eq!(
            serde_json::to_string(&ChangeKind::Upsert).unwrap(),
            r#""upsert""#
        );
    }
}

/// Nachricht von `GET /api/sync/events` (WebSocket, Server → Client). Weckt den Client nur auf;
/// die Änderungen selbst kommen über `/api/sync/changes`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum SyncEvent {
    /// direkt nach dem Verbinden, aktueller Journal-Cursor
    Hello { cursor: i64 },
    /// neue sichtbare Journal-Einträge bis `cursor`
    Changed { cursor: i64 },
    /// S11: neuer Verzeichnisstand eines Tresors; `None`, wenn es keins (mehr) gibt.
    /// Auch einmal je Tresor direkt nach `Hello`.
    Vault {
        id: String,
        directory_rev: Option<String>,
    },
}
