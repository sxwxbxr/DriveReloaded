//! Fernzugriff: MCP über Streamable HTTP unter `/mcp`, damit ein KI-Client ohne lokale
//! Installation zugreift. Jede Anfrage bringt ihr eigenes Bearer-Token mit; damit spricht
//! der MCP-Server die REST-API im Namen genau dieses Nutzers. Es gibt keinen Zustand
//! zwischen Anfragen (zustandsloser Modus), also auch kein Token, das hängen bleibt.

use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get};
use axum::{Json, Router};
use rmcp::transport::streamable_http_server::session::never::NeverSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use serde_json::json;

use crate::api::{ErrorKind, HttpDriveApi};
use crate::policy::Policy;
use crate::tools::DriveTools;

pub struct Remote {
    /// Ohne Token; pro Anfrage kommt das Token des Aufrufers dazu.
    pub api: HttpDriveApi,
    pub policy: Policy,
    /// Hostnamen, unter denen der Dienst erreichbar sein darf (Schutz vor DNS-Rebinding).
    pub allowed_hosts: Vec<String>,
    /// Öffentliche Adresse (`DR_ORIGIN`); ohne sie gibt es keine OAuth-Metadaten.
    pub origin: Option<String>,
}

/// Platz für `write_file`: Base64 bläht um ein Drittel auf, also Dateien bis etwa 48 MB je Aufruf.
// shortcut: ganze Datei im Speicher und in einer Anfrage, grössere Dateien gehen über Sync oder Web (tus)
pub const MAX_REQUEST_BYTES: usize = 64 * 1024 * 1024;

/// Pfad der Protected-Resource-Metadaten (RFC 9728) zur Ressource `/mcp`.
const METADATA_PATH: &str = "/.well-known/oauth-protected-resource/mcp";

/// Lokale Namen plus der öffentliche Host aus `DR_ORIGIN`; ohne Port dort gilt jeder Port.
pub fn allowed_hosts(public_host: Option<String>) -> Vec<String> {
    let mut hosts = vec!["localhost".into(), "127.0.0.1".into(), "::1".into()];
    hosts.extend(public_host);
    hosts
}

pub fn router(remote: Remote) -> Router {
    // Auch unter `/`, falls der Proxy das Präfix `/mcp` abschneidet (tailscale serve --set-path).
    Router::new()
        .route("/mcp", any(handle))
        .route("/", any(handle))
        // Nicht auch an der Wurzel: dort müsste nach RFC 9728 §3.3 `resource` = Origin stehen.
        .route(METADATA_PATH, get(metadata))
        .with_state(Arc::new(remote))
}

async fn handle(State(remote): State<Arc<Remote>>, request: Request) -> Response {
    let Some(token) = bearer(request.headers()) else {
        return unauthorized(&remote);
    };
    let api = remote.api.with_token(token);
    match api.check_token().await {
        Ok(()) => {}
        Err(e) if e.kind == ErrorKind::Unauthorized => return unauthorized(&remote),
        Err(e) => {
            // Details (interne Adresse) nur ins Log, der Aufrufer ist noch nicht geprüft.
            tracing::warn!("Token-Prüfung gescheitert: {e}");
            return (
                StatusCode::BAD_GATEWAY,
                "DriveReloaded-Server nicht erreichbar",
            )
                .into_response();
        }
    }
    let policy = remote.policy.clone();
    let config = StreamableHttpServerConfig::default()
        .with_allowed_hosts(remote.allowed_hosts.clone())
        .with_legacy_session_mode(false)
        .with_json_response(true)
        .with_sse_keep_alive(None)
        .with_max_request_body_bytes(MAX_REQUEST_BYTES);
    let service = StreamableHttpService::new(
        move || Ok(DriveTools::new(api.clone(), policy.clone())),
        Arc::new(NeverSessionManager::default()),
        config,
    );
    service.handle(request).await.into_response()
}

fn bearer(headers: &HeaderMap) -> Option<&str> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    value.strip_prefix("Bearer ").filter(|t| !t.is_empty())
}

/// Mit `resource_metadata` findet ein OAuth-Client (claude.ai) den Weg zur Anmeldung.
fn unauthorized(remote: &Remote) -> Response {
    let challenge = match &remote.origin {
        Some(origin) => format!(r#"Bearer resource_metadata="{origin}{METADATA_PATH}""#),
        None => "Bearer".into(),
    };
    (
        StatusCode::UNAUTHORIZED,
        [(header::WWW_AUTHENTICATE, challenge)],
        "API-Token mit kind mcp als Bearer mitschicken",
    )
        .into_response()
}

/// Ressource und Autorisierungsserver; beide liegen unter derselben öffentlichen Adresse.
async fn metadata(State(remote): State<Arc<Remote>>) -> Response {
    let Some(origin) = &remote.origin else {
        return StatusCode::NOT_FOUND.into_response();
    };
    Json(json!({
        "resource": format!("{origin}/mcp"),
        "authorization_servers": [origin],
        "scopes_supported": ["read", "write"],
        "bearer_methods_supported": ["header"],
    }))
    .into_response()
}
