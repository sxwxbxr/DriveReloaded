//! Fernzugriff: MCP über Streamable HTTP unter `/mcp`, damit ein KI-Client ohne lokale
//! Installation zugreift. Jede Anfrage bringt ihr eigenes Bearer-Token mit; damit spricht
//! der MCP-Server die REST-API im Namen genau dieses Nutzers. Es gibt keinen Zustand
//! zwischen Anfragen (zustandsloser Modus), also auch kein Token, das hängen bleibt.

use std::sync::Arc;

use axum::Router;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::any;
use rmcp::transport::streamable_http_server::session::never::NeverSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};

use crate::api::{ErrorKind, HttpDriveApi};
use crate::policy::Policy;
use crate::tools::DriveTools;

pub struct Remote {
    /// Ohne Token; pro Anfrage kommt das Token des Aufrufers dazu.
    pub api: HttpDriveApi,
    pub policy: Policy,
    /// Hostnamen, unter denen der Dienst erreichbar sein darf (Schutz vor DNS-Rebinding).
    pub allowed_hosts: Vec<String>,
}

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
        .with_state(Arc::new(remote))
}

async fn handle(State(remote): State<Arc<Remote>>, request: Request) -> Response {
    let Some(token) = bearer(request.headers()) else {
        return unauthorized();
    };
    let api = remote.api.with_token(token);
    match api.check_token().await {
        Ok(()) => {}
        Err(e) if e.kind == ErrorKind::Unauthorized => return unauthorized(),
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
        .with_sse_keep_alive(None);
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

fn unauthorized() -> Response {
    (
        StatusCode::UNAUTHORIZED,
        [(header::WWW_AUTHENTICATE, "Bearer")],
        "API-Token mit kind mcp als Bearer mitschicken",
    )
        .into_response()
}
