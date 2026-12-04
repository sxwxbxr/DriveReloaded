//! Push über WebSocket gegen einen kleinen axum-Server.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use axum::Router;
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use drivereloaded_sync_http::{HttpRemote, Push};

static AUTHORIZATIONS: Mutex<Vec<String>> = Mutex::new(Vec::new());

async fn events(headers: HeaderMap, upgrade: WebSocketUpgrade) -> Response {
    let authorization = headers["authorization"].to_str().unwrap().to_owned();
    AUTHORIZATIONS.lock().unwrap().push(authorization);
    upgrade.on_upgrade(|mut socket: WebSocket| async move {
        for text in [
            r#"{"type":"hello","cursor":3}"#,
            r#"{"type":"neu","x":1}"#,
            r#"{"type":"vault","id":"v1","directory_rev":"7"}"#,
            r#"{"type":"changed","cursor":5}"#,
        ] {
            socket.send(Message::Text(text.into())).await.unwrap();
        }
        let _ = socket.recv().await;
    })
}

async fn overloaded(upgrade: WebSocketUpgrade) -> Response {
    upgrade.on_upgrade(|mut socket: WebSocket| async move {
        let frame = CloseFrame {
            code: 1013,
            reason: "".into(),
        };
        let _ = socket.send(Message::Close(Some(frame))).await;
    })
}

fn start_server(route: &str) -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    listener.set_nonblocking(true).unwrap();
    let app = match route {
        "events" => Router::new().route("/api/sync/events", get(events)),
        "overloaded" => Router::new().route("/api/sync/events", get(overloaded)),
        _ => Router::new().route(
            "/api/sync/events",
            get(|| async { StatusCode::NOT_FOUND.into_response() }),
        ),
    };
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async move {
            let listener = tokio::net::TcpListener::from_std(listener).unwrap();
            axum::serve(listener, app).await.unwrap();
        });
    });
    format!("http://{addr}")
}

#[test]
fn reports_hello_changes_and_vaults_and_ignores_unknown_events() {
    let remote = HttpRemote::new(&start_server("events"), "geheim").unwrap();
    let mut seen = Vec::new();

    remote.listen_for_changes(|push| {
        let more = push != Push::Changed(5);
        seen.push(push);
        more
    });

    assert_eq!(
        seen,
        [
            Push::Connected,
            Push::Changed(3),
            Push::Vault("v1".into()),
            Push::Changed(5)
        ]
    );
    assert!(
        AUTHORIZATIONS
            .lock()
            .unwrap()
            .contains(&"Bearer geheim".to_owned())
    );
}

#[test]
fn missing_endpoint_is_retried_without_connecting() {
    let remote = HttpRemote::new(&start_server("none"), "geheim").unwrap();
    let mut seen = Vec::new();

    remote.listen_for_changes(|push| {
        seen.push(push);
        false
    });

    assert_eq!(seen, [Push::Idle]);
}

#[test]
fn overload_waits_at_least_a_minute() {
    let remote = HttpRemote::new(&start_server("overloaded"), "geheim").unwrap();
    let mut seen = Vec::new();
    let mut disconnected_at = None;

    remote.listen_for_changes(|push| {
        seen.push(push.clone());
        match push {
            Push::Disconnected => disconnected_at = Some(Instant::now()),
            // Das erste Idle kommt nach einem Takt der Wartezeit; ein zweites
            // Verbinden in dieser Zeit wäre ein Fehler.
            Push::Idle => return false,
            _ => {}
        }
        true
    });

    assert_eq!(seen, [Push::Connected, Push::Disconnected, Push::Idle]);
    assert!(disconnected_at.unwrap().elapsed() >= Duration::from_secs(4));
}
