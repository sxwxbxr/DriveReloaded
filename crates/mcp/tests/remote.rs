//! Fernzugriff Ende-zu-Ende: echter MCP-Client über Streamable HTTP, REST-API als Nachbau.

use axum::http::{HeaderMap, StatusCode};
use axum::routing::get;
use axum::{Json, Router};
use drivereloaded_mcp::api::HttpDriveApi;
use drivereloaded_mcp::policy::{Policy, Scope};
use drivereloaded_mcp::remote::{self, Remote};
use drivereloaded_protocol::ErrorBody;
use rmcp::ServiceExt;
use rmcp::model::CallToolRequestParams;
use rmcp::transport::StreamableHttpClientTransport;
use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
use serde_json::{Value, json};

type Reply = Result<Json<Value>, (StatusCode, Json<ErrorBody>)>;

/// `gut` ist ein Token der Art mcp, `geraet` eines der Art device.
fn check(headers: &HeaderMap) -> Result<&'static str, (StatusCode, Json<ErrorBody>)> {
    match headers.get("authorization").and_then(|v| v.to_str().ok()) {
        Some("Bearer gut") => Ok("mcp"),
        Some("Bearer geraet") => Ok("device"),
        _ => Err((
            StatusCode::UNAUTHORIZED,
            Json(ErrorBody::new("unauthorized", "")),
        )),
    }
}

async fn me(headers: HeaderMap) -> Reply {
    let auth = check(&headers)?;
    Ok(Json(
        json!({ "id": "1", "name": "seya", "is_admin": true, "used_bytes": 0, "auth": auth }),
    ))
}

async fn files(headers: HeaderMap) -> Reply {
    check(&headers)?;
    Ok(Json(json!([
        { "name": "notiz.txt", "is_dir": false, "size": 5, "modified": 0 },
        { "name": "Tresor", "is_dir": true, "size": 0, "modified": 0 }
    ])))
}

async fn spawn(router: Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    format!("http://{address}")
}

async fn start() -> String {
    start_with(vec!["127.0.0.1".into()]).await
}

async fn start_with(allowed_hosts: Vec<String>) -> String {
    start_full(allowed_hosts, None).await
}

async fn start_full(allowed_hosts: Vec<String>, origin: Option<String>) -> String {
    let rest = spawn(
        Router::new()
            .route("/api/me", get(me))
            .route("/api/files", get(files)),
    )
    .await;
    let remote = Remote {
        api: HttpDriveApi::new(rest, None).unwrap(),
        policy: Policy::new(Scope::Read, ["Tresor".to_owned()]),
        allowed_hosts,
        origin,
    };
    format!("{}/mcp", spawn(remote::router(remote)).await)
}

#[tokio::test]
async fn client_with_token_lists_files_without_vault() {
    let url = start().await;
    let config = StreamableHttpClientTransportConfig::with_uri(url).auth_header("gut");
    let client = ().serve(StreamableHttpClientTransport::from_config(config)).await.unwrap();

    let tools = client.list_all_tools().await.unwrap();
    assert!(tools.iter().any(|t| t.name == "list_folder"));
    assert!(
        tools.iter().all(|t| t.name != "write_text_file"),
        "Scope read"
    );

    let result = client
        .call_tool(CallToolRequestParams::new("list_folder"))
        .await
        .unwrap();
    let entries = &result.structured_content.unwrap()["entries"];
    assert_eq!(entries.as_array().unwrap().len(), 1);
    assert_eq!(entries[0]["path"], "notiz.txt");
    client.cancel().await.unwrap();
}

#[tokio::test]
async fn also_served_without_path_prefix() {
    let url = start().await.trim_end_matches("mcp").to_owned();
    let config = StreamableHttpClientTransportConfig::with_uri(url).auth_header("gut");
    let client = ().serve(StreamableHttpClientTransport::from_config(config)).await.unwrap();
    assert!(!client.list_all_tools().await.unwrap().is_empty());
    client.cancel().await.unwrap();
}

fn initialize() -> Value {
    json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
        "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "t", "version": "1" } } })
}

#[tokio::test]
async fn only_local_and_public_host_are_accepted() {
    // `DR_ORIGIN` → Host mit Port prüft config::tests::remote_settings.
    let public = Some("drive.sweber.dev:8443".to_owned());
    let url = start_with(remote::allowed_hosts(public)).await;
    let http = reqwest::Client::new();
    let port = url.split(':').nth(2).unwrap().split('/').next().unwrap();
    for (host, allowed) in [
        ("evil.example".to_owned(), false),
        ("drive.sweber.dev:8443".to_owned(), true),
        ("drive.sweber.dev:9999".to_owned(), false),
        (format!("localhost:{port}"), true),
    ] {
        let response = http
            .post(&url)
            .header("Host", &host)
            .header("Authorization", "Bearer gut")
            .header("Accept", "application/json, text/event-stream")
            .json(&initialize())
            .send()
            .await
            .unwrap();
        assert_eq!(
            response.status().is_success(),
            allowed,
            "{host}: {}",
            response.status()
        );
    }
}

#[tokio::test]
async fn missing_wrong_or_device_token_is_401() {
    let url = start().await;
    let http = reqwest::Client::new();
    for auth in [None, Some("Bearer falsch"), Some("Bearer geraet")] {
        let mut request = http
            .post(&url)
            .header("Accept", "application/json, text/event-stream")
            .json(&initialize());
        if let Some(auth) = auth {
            request = request.header("Authorization", auth);
        }
        let response = request.send().await.unwrap();
        assert_eq!(response.status(), 401, "{auth:?}");
        assert_eq!(response.headers()["www-authenticate"], "Bearer");
    }
}

#[tokio::test]
async fn oauth_client_finds_metadata_from_401() {
    let url = start_full(
        vec!["127.0.0.1".into()],
        Some("https://drive.sweber.dev".into()),
    )
    .await;
    let http = reqwest::Client::new();
    let response = http
        .post(&url)
        .header("Accept", "application/json, text/event-stream")
        .json(&initialize())
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 401);
    assert_eq!(
        response.headers()["www-authenticate"],
        r#"Bearer resource_metadata="https://drive.sweber.dev/.well-known/oauth-protected-resource/mcp""#
    );

    let base = url.trim_end_matches("/mcp");
    let root = http
        .get(format!("{base}/.well-known/oauth-protected-resource"))
        .send()
        .await
        .unwrap();
    assert_eq!(root.status(), 404, "nur mit Ressourcenpfad (RFC 9728 §3.3)");
    for path in ["/.well-known/oauth-protected-resource/mcp"] {
        let metadata: Value = http
            .get(format!("{base}{path}"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(
            metadata["resource"], "https://drive.sweber.dev/mcp",
            "{path}"
        );
        assert_eq!(
            metadata["authorization_servers"][0],
            "https://drive.sweber.dev"
        );
    }
}

#[tokio::test]
async fn without_origin_there_is_no_metadata() {
    let url = start().await;
    let base = url.trim_end_matches("/mcp");
    let response = reqwest::get(format!("{base}/.well-known/oauth-protected-resource/mcp"))
        .await
        .unwrap();
    assert_eq!(response.status(), 404);
}

#[tokio::test]
async fn large_write_file_call_is_not_rejected_by_body_limit() {
    // rmcp nimmt von sich aus nur 4 MB an; write_file braucht mehr.
    let url = start().await;
    let call = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {
        "name": "list_folder", "arguments": { "path": "", "padding": "x".repeat(6 * 1024 * 1024) } } });
    let response = reqwest::Client::new()
        .post(&url)
        .header("Authorization", "Bearer gut")
        .header("Accept", "application/json, text/event-stream")
        .json(&call)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
}
