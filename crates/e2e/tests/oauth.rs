//! OAuth wie ein claude.ai-Connector: echter Server (eigener Prozess) und MCP-Fernzugriff,
//! vom 401 über Registrierung, Zustimmung und Token bis zum Werkzeugaufruf und Refresh.

use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use drivereloaded_core::accounts::Accounts;
use drivereloaded_mcp::api::HttpDriveApi;
use drivereloaded_mcp::policy::{Policy, Scope};
use drivereloaded_mcp::remote::{self, Remote};
use reqwest::header::{AUTHORIZATION, COOKIE, LOCATION, ORIGIN, WWW_AUTHENTICATE};
use reqwest::{Client, StatusCode, Url};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const CALLBACK: &str = "http://localhost/callback";

/// Beendet den Server auch, wenn eine Prüfung scheitert.
struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
    }
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// Startet das Server-Binary aus `target/`; ein verschachteltes `cargo build` würde mit dem
/// äusseren cargo um das Lock streiten. Deshalb vor jedem Lauf `cargo build -p drivereloaded-server`
/// (CI macht das), sonst läuft der Test gegen ein altes Binary.
async fn start_server(data: &Path, port: u16, origin: &str) -> Server {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let target = std::env::var("CARGO_TARGET_DIR").map_or(root.join("target"), PathBuf::from);
    let binary = target.join("debug/drivereloaded-server");
    assert!(
        binary.is_file(),
        "{} fehlt: vorher `cargo build -p drivereloaded-server` ausführen",
        binary.display()
    );
    let child = Command::new(binary)
        .env("DR_DATA_DIR", data)
        .env("DR_BIND", format!("127.0.0.1:{port}"))
        .env("DR_ORIGIN", origin)
        .env("DR_WEB_DIR", data.join("ohne-web"))
        .spawn()
        .unwrap();
    let server = Server(child);
    for _ in 0..100 {
        if reqwest::get(format!("http://127.0.0.1:{port}/api/health"))
            .await
            .is_ok_and(|r| r.status().is_success())
        {
            return server;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("Server antwortet nicht");
}

async fn start_mcp(api_port: u16, origin: &str) -> String {
    let api = HttpDriveApi::new(format!("http://127.0.0.1:{api_port}"), None).unwrap();
    let app = remote::router(Remote {
        api,
        policy: Policy::new(Scope::ReadWrite, ["Tresor".to_owned()]),
        allowed_hosts: remote::allowed_hosts(None),
        origin: Some(origin.to_owned()),
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/mcp", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    url
}

fn pkce() -> (String, String) {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).unwrap();
    let verifier = URL_SAFE_NO_PAD.encode(bytes);
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    (verifier, challenge)
}

fn query(url: &str, key: &str) -> Option<String> {
    Url::parse(url)
        .unwrap()
        .query_pairs()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.into_owned())
}

async fn mcp(
    http: &Client,
    url: &str,
    token: &str,
    method: &str,
    params: Value,
) -> (StatusCode, Value) {
    let response = http
        .post(url)
        .header(AUTHORIZATION, format!("Bearer {token}"))
        .header("Accept", "application/json, text/event-stream")
        .json(&json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }))
        .send()
        .await
        .unwrap();
    let status = response.status();
    (status, response.json().await.unwrap_or(Value::Null))
}

#[tokio::test]
async fn connector_logs_in_uses_tools_and_refreshes() {
    let data = std::env::temp_dir().join(format!("dr-e2e-oauth-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    std::fs::create_dir_all(&data).unwrap();
    // Passkeys lassen sich hier nicht bedienen: Web-Sitzung direkt anlegen, wie nach dem Login.
    let session = {
        let accounts = Accounts::open(&data).unwrap();
        let user = accounts.create_user("seya", true, None).unwrap();
        accounts.create_session(&user.id, "web", None).unwrap()
    };
    let port = free_port();
    let origin = format!("http://localhost:{port}");
    let _server = start_server(&data, port, &origin).await;
    let mcp_url = start_mcp(port, &origin).await;
    let http = Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();

    // 1. Ohne Token: 401 zeigt auf die Metadaten der Ressource.
    let (status, _) = mcp(&http, &mcp_url, "", "tools/list", json!({})).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let challenge = http.post(&mcp_url).send().await.unwrap();
    let challenge = challenge.headers()[WWW_AUTHENTICATE].to_str().unwrap();
    let metadata_path = "/.well-known/oauth-protected-resource/mcp";
    assert_eq!(
        challenge,
        format!(r#"Bearer resource_metadata="{origin}{metadata_path}""#)
    );

    // 2. Metadaten: Ressource beim MCP-Dienst, Autorisierungsserver beim Server.
    let mcp_base = mcp_url.trim_end_matches("/mcp");
    let resource: Value = http
        .get(format!("{mcp_base}{metadata_path}"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(resource["resource"], format!("{origin}/mcp"));
    assert_eq!(resource["authorization_servers"][0], origin.as_str());
    let server: Value = http
        .get(format!("{origin}/.well-known/oauth-authorization-server"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(server["issuer"], origin.as_str());
    let endpoint = |name: &str| server[name].as_str().unwrap().to_owned();

    // 3. Registrierung (DCR); fremde Rücksprungadressen werden abgewiesen.
    let register = |uri: &str| {
        http.post(endpoint("registration_endpoint"))
            .json(&json!({ "client_name": "Claude", "redirect_uris": [uri] }))
            .send()
    };
    assert_eq!(
        register("https://evil.example/cb").await.unwrap().status(),
        StatusCode::BAD_REQUEST
    );
    let client: Value = register(CALLBACK).await.unwrap().json().await.unwrap();
    let client_id = client["client_id"].as_str().unwrap().to_owned();

    // 4. Autorisierung leitet zur Zustimmungsseite, die mit Web-Sitzung zustimmt.
    let (verifier, challenge) = pkce();
    let resource_url = format!("{origin}/mcp");
    let authorize = http
        .get(endpoint("authorization_endpoint"))
        .query(&[
            ("response_type", "code"),
            ("client_id", &client_id),
            ("redirect_uri", CALLBACK),
            ("code_challenge", &challenge),
            ("code_challenge_method", "S256"),
            ("scope", "read write"),
            ("state", "zustand"),
            ("resource", &resource_url),
        ])
        .send()
        .await
        .unwrap();
    assert!(authorize.status().is_redirection());
    let consent_page = authorize.headers()[LOCATION].to_str().unwrap().to_owned();
    assert!(consent_page.starts_with(&format!("{origin}/oauth/zustimmung?")));
    let mut consent: serde_json::Map<String, Value> = Url::parse(&consent_page)
        .unwrap()
        .query_pairs()
        .map(|(k, v)| (k.into_owned(), Value::from(v.into_owned())))
        .collect();
    consent.insert("approve".into(), true.into());
    let consent: Value = http
        .post(format!("{origin}/api/oauth/consent"))
        .header(COOKIE, format!("dr_session={session}"))
        .header(ORIGIN, &origin)
        .json(&consent)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let back = consent["redirect"].as_str().unwrap();
    assert!(back.starts_with(CALLBACK));
    assert_eq!(query(back, "state").as_deref(), Some("zustand"));
    assert_eq!(query(back, "iss").as_deref(), Some(origin.as_str()));
    let code = query(back, "code").unwrap();

    // 5. Token gegen Code und PKCE; ein Code gilt nur einmal.
    let token =
        |form: Vec<(&str, String)>| http.post(endpoint("token_endpoint")).form(&form).send();
    let exchange = vec![
        ("grant_type", "authorization_code".to_owned()),
        ("code", code),
        ("redirect_uri", CALLBACK.to_owned()),
        ("client_id", client_id.clone()),
        ("code_verifier", verifier),
        ("resource", resource_url.clone()),
    ];
    let grant: Value = token(exchange.clone()).await.unwrap().json().await.unwrap();
    assert_eq!(grant["token_type"], "Bearer");
    assert_eq!(grant["scope"], "write");
    assert_eq!(
        token(exchange).await.unwrap().status(),
        StatusCode::BAD_REQUEST
    );
    let access = grant["access_token"].as_str().unwrap().to_owned();
    let refresh = grant["refresh_token"].as_str().unwrap().to_owned();

    // 6. Mit dem Access-Token arbeitet der MCP-Dienst im Namen des Nutzers.
    let (status, written) = mcp(
        &http,
        &mcp_url,
        &access,
        "tools/call",
        json!({ "name": "write_text_file", "arguments": { "path": "oauth.txt", "content": "hallo" } }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(written["result"]["isError"], false, "{written}");
    let (_, listed) = mcp(
        &http,
        &mcp_url,
        &access,
        "tools/call",
        json!({ "name": "list_folder", "arguments": {} }),
    )
    .await;
    assert_eq!(
        listed["result"]["structuredContent"]["entries"][0]["path"],
        "oauth.txt"
    );

    // 7. Refresh rotiert; das neue Token gilt, der alte Refresh beendet die ganze Freigabe.
    let refresh_form = vec![
        ("grant_type", "refresh_token".to_owned()),
        ("refresh_token", refresh.clone()),
        ("client_id", client_id),
        ("resource", resource_url),
    ];
    let renewed: Value = token(refresh_form.clone())
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let new_access = renewed["access_token"].as_str().unwrap().to_owned();
    assert_ne!(renewed["refresh_token"].as_str(), Some(refresh.as_str()));
    assert_eq!(
        mcp(&http, &mcp_url, &new_access, "tools/list", json!({}))
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(
        token(refresh_form).await.unwrap().status(),
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        mcp(&http, &mcp_url, &new_access, "tools/list", json!({}))
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
}
