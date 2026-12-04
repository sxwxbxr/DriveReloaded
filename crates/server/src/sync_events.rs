//! S8: Push bei neuen Journal-Einträgen (`GET /api/sync/events`, WebSocket).
//! Weckt den Client nur auf; was sich geändert hat, holt er über `/sync/changes`.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use axum::extract::State;
use axum::extract::ws::rejection::WebSocketUpgradeRejection;
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::Response;
use axum::routing::get;
use axum::{Extension, Router};

use drivereloaded_core::accounts::{Auth, Via};
use drivereloaded_core::store::Store;
use drivereloaded_protocol::SyncEvent;

use crate::auth::error;
use crate::{ApiResult, AppState, Shared, blocking};

/// Mehr gleichzeitige Verbindungen bekommen Close 1013; Clients fragen dann wieder ab.
const MAX_CONNS: usize = 64;
const PING: Duration = Duration::from_secs(30);
/// Höchstens ein `changed` je Sekunde und Verbindung (Vertrag).
const TICK: Duration = Duration::from_secs(1);
/// Nachsehen auch ohne Weckruf, falls eine Änderung am Protokoll vorbei ins Journal kam
const FALLBACK: Duration = Duration::from_secs(30);

pub fn routes() -> Router<Arc<AppState>> {
    Router::new().route("/api/sync/events", get(events))
}

async fn events(
    State(s): Shared,
    Extension(auth): Extension<Auth>,
    headers: HeaderMap,
    ws: Result<WebSocketUpgrade, WebSocketUpgradeRejection>,
) -> ApiResult<Response> {
    // Cookies schickt der Browser auch für fremde Seiten mit: ohne diese Prüfung liesse sich die Verbindung kapern
    let same_origin =
        headers.get(header::ORIGIN).map(|o| o.as_bytes()) == Some(s.origin.as_bytes());
    if matches!(auth.via, Via::Session { .. }) && !same_origin {
        return Err(error(
            StatusCode::FORBIDDEN,
            "forbidden",
            "Origin passt nicht",
        ));
    }
    let ws = ws.map_err(|_| {
        error(
            StatusCode::UPGRADE_REQUIRED,
            "upgrade_required",
            "WebSocket-Upgrade nötig",
        )
    })?;
    let store = s.store_for(&auth.user.id)?;
    // MCP-Tokens erfahren nichts über Tresore
    let vault_user = (!matches!(&auth.via, Via::Token { kind, .. } if kind == "mcp"))
        .then(|| auth.user.id.clone());
    Ok(ws
        .max_message_size(1024)
        .max_frame_size(1024)
        .on_upgrade(move |socket| serve(s, store, vault_user, socket)))
}

async fn serve(
    s: Arc<AppState>,
    store: Arc<Store>,
    vault_user: Option<String>,
    mut socket: WebSocket,
) {
    if s.push_conns.fetch_add(1, Ordering::SeqCst) >= MAX_CONNS {
        let close = CloseFrame {
            code: 1013,
            reason: "zu viele Verbindungen".into(),
        };
        let _ = socket.send(Message::Close(Some(close))).await;
    } else {
        // Abbruch durch den Client ist der normale Weg hinaus
        let _ = run(&s, store, vault_user, &mut socket).await;
    }
    s.push_conns.fetch_sub(1, Ordering::SeqCst);
}

fn text(e: SyncEvent) -> Message {
    Message::Text(serde_json::to_string(&e).unwrap_or_default().into())
}

/// Stand je Tresor des Nutzers; leer ohne Tresor-Zugang.
async fn vault_revs(
    s: &Arc<AppState>,
    user: &Option<String>,
) -> std::io::Result<HashMap<String, Option<String>>> {
    let Some(user) = user.clone() else {
        return Ok(HashMap::new());
    };
    let s = s.clone();
    blocking(move || {
        Ok(s.vaults
            .list(&user)?
            .into_iter()
            .map(|v| (v.id, v.directory_rev))
            .collect())
    })
    .await
}

async fn run(
    s: &Arc<AppState>,
    store: Arc<Store>,
    vault_user: Option<String>,
    socket: &mut WebSocket,
) -> Result<(), Box<dyn std::error::Error>> {
    let cursor = |store: &Arc<Store>| {
        let store = store.clone();
        blocking(move || store.cursor())
    };
    let mut wake = s.push_wake.subscribe();
    let mut sent = cursor(&store).await?;
    socket.send(text(SyncEvent::Hello { cursor: sent })).await?;
    // anfangs leer: so meldet der erste Abgleich jeden Tresor einmal
    let mut vaults = HashMap::new();
    send_vaults(s, &vault_user, &mut vaults, socket).await?;
    let mut ping = tokio::time::interval_at(tokio::time::Instant::now() + PING, PING);
    let check = tokio::time::sleep(FALLBACK);
    tokio::pin!(check);
    loop {
        tokio::select! {
            // jede Änderung über die API weckt alle Verbindungen; nachgesehen wird im eigenen Journal
            r = wake.changed() => r?,
            () = &mut check => {}
            _ = ping.tick() => {
                socket.send(Message::Ping(Default::default())).await?;
                continue;
            }
            // Nachrichten vom Client sind nicht vorgesehen; zu grosse Frames beendet axum mit einem Fehler
            msg = socket.recv() => match msg {
                None | Some(Err(_)) | Some(Ok(Message::Close(_))) => return Ok(()),
                Some(Ok(_)) => continue,
            },
        }
        check.as_mut().reset(tokio::time::Instant::now() + FALLBACK);
        let now = cursor(&store).await?;
        let mut any = send_vaults(s, &vault_user, &mut vaults, socket).await?;
        if now != sent {
            socket
                .send(text(SyncEvent::Changed { cursor: now }))
                .await?;
            sent = now;
            any = true;
        }
        if any {
            // höchstens eins pro Sekunde: Weckrufe in dieser Zeit fasst `watch` zu einem zusammen
            tokio::time::sleep(TICK).await;
        }
    }
}

/// Meldet jeden Tresor, dessen Stand sich gegenüber `known` geändert hat (gelöschte mit `None`).
async fn send_vaults(
    s: &Arc<AppState>,
    user: &Option<String>,
    known: &mut HashMap<String, Option<String>>,
    socket: &mut WebSocket,
) -> Result<bool, Box<dyn std::error::Error>> {
    let now = vault_revs(s, user).await?;
    let gone = known
        .keys()
        .filter(|id| !now.contains_key(*id))
        .map(|id| (id.clone(), None));
    let changed: Vec<_> = now
        .iter()
        .filter(|(id, rev)| known.get(*id) != Some(rev))
        .map(|(id, rev)| (id.clone(), rev.clone()))
        .chain(gone)
        .collect();
    for (id, directory_rev) in &changed {
        let e = SyncEvent::Vault {
            id: id.clone(),
            directory_rev: directory_rev.clone(),
        };
        socket.send(text(e)).await?;
    }
    *known = now;
    Ok(!changed.is_empty())
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::{Request, StatusCode, header};
    use futures_util::StreamExt;
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;

    use crate::tests::{call, login, state};

    #[tokio::test]
    async fn push_says_hello_then_changed_and_checks_origin() {
        let s = state("push");
        let (cookie, _) = login(&s, "seya");

        // ohne Upgrade 426, Sitzung mit fremdem Origin 403
        let get = |origin: &str| {
            Request::get("/api/sync/events")
                .header(header::COOKIE, &cookie)
                .header(header::ORIGIN, origin)
                .body(Body::empty())
                .unwrap()
        };
        let (st, body) = call(&s, get(&s.origin)).await;
        assert_eq!(st, StatusCode::UPGRADE_REQUIRED);
        assert_eq!(body["error"]["code"], "upgrade_required");
        let (st, _) = call(&s, get("https://blog.sweber.dev")).await;
        assert_eq!(st, StatusCode::FORBIDDEN);

        // echter Server, weil das Upgrade eine echte Verbindung braucht
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(axum::serve(listener, crate::router(s.clone())).into_future());
        let mut req = format!("ws://{addr}/api/sync/events")
            .into_client_request()
            .unwrap();
        req.headers_mut()
            .insert(header::COOKIE, cookie.parse().unwrap());
        req.headers_mut()
            .insert(header::ORIGIN, s.origin.parse().unwrap());
        let (mut ws, _) = tokio_tungstenite::connect_async(req).await.unwrap();
        let next = async |ws: &mut tokio_tungstenite::WebSocketStream<_>| -> serde_json::Value {
            loop {
                let m = ws.next().await.unwrap().unwrap();
                if m.is_text() {
                    return serde_json::from_str(m.to_text().unwrap()).unwrap();
                }
            }
        };
        let hello = next(&mut ws).await;
        assert_eq!(hello["type"], "hello");
        assert_eq!(hello["cursor"], 0);

        // über die API, damit der Weckruf kommt (ohne ihn käme `changed` erst nach FALLBACK)
        let mkdir = Request::post("/api/folders")
            .header(header::COOKIE, &cookie)
            .header(header::ORIGIN, &s.origin)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(r#"{"path":"Neu"}"#))
            .unwrap();
        assert_eq!(call(&s, mkdir).await.0, StatusCode::CREATED);
        let changed = tokio::time::timeout(std::time::Duration::from_secs(3), next(&mut ws))
            .await
            .unwrap();
        assert_eq!(changed["type"], "changed");
        assert!(changed["cursor"].as_i64().unwrap() > 0);

        // neuer Verzeichnisstand eines Tresors kommt als eigener Typ
        let new_vault = Request::post("/api/vaults")
            .header(header::COOKIE, &cookie)
            .header(header::ORIGIN, &s.origin)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                r#"{"name":"T","wrappings":[{"kind":"recovery","data":"eA=="}]}"#,
            ))
            .unwrap();
        let id = call(&s, new_vault).await.1["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let put = Request::put(format!("/api/vaults/{id}/directory"))
            .header(header::COOKIE, &cookie)
            .header(header::ORIGIN, &s.origin)
            .body(Body::from("chiffrat"))
            .unwrap();
        let rev = call(&s, put).await.1["directory_rev"].clone();
        let mut last = serde_json::Value::Null;
        while last["directory_rev"] != rev {
            last = tokio::time::timeout(std::time::Duration::from_secs(3), next(&mut ws))
                .await
                .unwrap();
            assert_eq!(
                (last["type"].as_str(), last["id"].as_str()),
                (Some("vault"), Some(id.as_str()))
            );
        }
    }
}
