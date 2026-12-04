//! Push des Servers über `GET /api/sync/events` (WebSocket). Er weckt den
//! Client nur auf; die Änderungen selbst kommen weiter über `/sync/changes`.

use std::io::{self, ErrorKind};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use drivereloaded_protocol::SyncEvent;
use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection, StreamOwned};
use rustls_platform_verifier::BuilderVerifierExt;
use tungstenite::client::IntoClientRequest;
use tungstenite::handshake::HandshakeError;
use tungstenite::protocol::WebSocketConfig;
use tungstenite::protocol::frame::coding::CloseCode;
use tungstenite::{Error, Message, WebSocket};

use crate::HttpRemote;

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
/// So oft kehrt das Lesen zurück, damit der Aufrufer aufhören kann.
const READ_TICK: Duration = Duration::from_secs(5);
/// Der Server pingt alle 30 s; so lange Stille heisst, die Leitung ist tot.
const SILENCE_LIMIT: Duration = Duration::from_secs(75);
const FIRST_RETRY: Duration = Duration::from_secs(1);
const MAX_RETRY: Duration = Duration::from_secs(60);
/// Vertrag: nach Close 1013 (Überlast) mindestens so lange warten.
const OVERLOAD_PAUSE: Duration = Duration::from_secs(60);
/// Ereignisse sind ein paar Dutzend Byte; mehr nimmt der Client nicht an.
const MAX_MESSAGE: usize = 64 * 1024;

/// Was der Push meldet. Der Aufrufer antwortet jeweils, ob er weiter hören will.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Push {
    Connected,
    /// Journal-Stand des Servers, auch direkt nach dem Verbinden.
    Changed(i64),
    /// Neuer Verzeichnisstand des Tresors mit dieser ID, auch einmal direkt nach dem Verbinden.
    Vault(String),
    Disconnected,
    /// Nichts Neues, kommt alle paar Sekunden: Gelegenheit zum Aufhören.
    Idle,
}

trait Stream: io::Read + io::Write + Send {}
impl<T: io::Read + io::Write + Send> Stream for T {}
type Socket = WebSocket<Box<dyn Stream>>;

enum Ended {
    Stopped,
    Lost { overloaded: bool },
}

impl HttpRemote {
    /// Hört auf den Push, bis `on` `false` zurückgibt. Blockiert und verbindet
    /// nach Abbrüchen mit wachsender Pause neu.
    pub fn listen_for_changes(&self, mut on: impl FnMut(Push) -> bool) {
        let mut retry = FIRST_RETRY;
        loop {
            match self.connect_events() {
                Ok(socket) => {
                    if !on(Push::Connected) {
                        return;
                    }
                    let since = Instant::now();
                    let Ended::Lost { overloaded } = listen(socket, &mut on) else {
                        return;
                    };
                    if !on(Push::Disconnected) {
                        return;
                    }
                    if overloaded {
                        retry = OVERLOAD_PAUSE;
                    } else if since.elapsed() >= MAX_RETRY {
                        retry = FIRST_RETRY;
                    }
                }
                // Bis der Server S8 kann, antwortet er 404; das ist kein Fehler.
                Err(error) => tracing::debug!(%error, "Push nicht verfügbar"),
            }
            if !wait(retry + jitter(retry), &mut on) {
                return;
            }
            retry = (retry * 2).min(MAX_RETRY);
        }
    }

    // shortcut: ohne HTTP-Proxy (reqwest nimmt ihn, das hier nicht), hinter einem Proxy bleibt es beim Abfragen; bei Bedarf CONNECT über den Proxy.
    fn connect_events(&self) -> Result<Socket, Error> {
        let url = format!("{}/api/sync/events", self.base_url);
        let (secure, rest) = match url.split_once("://") {
            Some(("https", rest)) => (true, rest),
            Some(("http", rest)) => (false, rest),
            _ => {
                return Err(io::Error::new(ErrorKind::InvalidInput, "Adresse ohne http(s)").into());
            }
        };
        let mut request =
            format!("{}://{rest}", if secure { "wss" } else { "ws" }).into_client_request()?;
        request.headers_mut().insert(
            "authorization",
            format!("Bearer {}", self.token).parse().map_err(|_| {
                io::Error::new(ErrorKind::InvalidInput, "Token mit ungültigen Zeichen")
            })?,
        );
        let host = request
            .uri()
            .host()
            .unwrap_or_default()
            .trim_matches(['[', ']'])
            .to_owned();
        let port = request
            .uri()
            .port_u16()
            .unwrap_or(if secure { 443 } else { 80 });

        let tcp = connect_tcp(&host, port)?;
        tcp.set_read_timeout(Some(HANDSHAKE_TIMEOUT))?;
        tcp.set_write_timeout(Some(HANDSHAKE_TIMEOUT))?;
        let control = tcp.try_clone()?;
        let stream: Box<dyn Stream> = match secure {
            true => Box::new(StreamOwned::new(tls(&host)?, tcp)),
            false => Box::new(tcp),
        };
        let config = WebSocketConfig::default()
            .max_message_size(Some(MAX_MESSAGE))
            .max_frame_size(Some(MAX_MESSAGE));
        let (socket, _) = tungstenite::client::client_with_config(request, stream, Some(config))
            .map_err(|error| match error {
                HandshakeError::Failure(error) => error,
                HandshakeError::Interrupted(_) => io::Error::from(ErrorKind::TimedOut).into(),
            })?;
        control.set_read_timeout(Some(READ_TICK))?;
        Ok(socket)
    }
}

fn connect_tcp(host: &str, port: u16) -> io::Result<TcpStream> {
    let mut last = io::Error::new(ErrorKind::NotFound, "Server-Name nicht aufgelöst");
    for address in (host, port).to_socket_addrs()? {
        match TcpStream::connect_timeout(&address, HANDSHAKE_TIMEOUT) {
            Ok(stream) => return Ok(stream),
            Err(error) => last = error,
        }
    }
    Err(last)
}

/// Prüft das Zertifikat wie reqwest über den Zertifikatsspeicher des Systems.
fn tls(host: &str) -> io::Result<ClientConnection> {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .and_then(|builder| builder.with_platform_verifier())
        .map_err(io::Error::other)?
        .with_no_client_auth();
    let name = ServerName::try_from(host.to_owned()).map_err(io::Error::other)?;
    ClientConnection::new(Arc::new(config), name).map_err(io::Error::other)
}

fn listen(mut socket: Socket, on: &mut impl FnMut(Push) -> bool) -> Ended {
    let mut heard = Instant::now();
    loop {
        let keep_going = match socket.read() {
            Ok(Message::Text(text)) => {
                heard = Instant::now();
                match serde_json::from_str(text.as_str()) {
                    Ok(SyncEvent::Hello { cursor } | SyncEvent::Changed { cursor }) => {
                        on(Push::Changed(cursor))
                    }
                    Ok(SyncEvent::Vault { id, .. }) => on(Push::Vault(id)),
                    // Vertrag: unbekannte `type` ignorieren.
                    Err(_) => true,
                }
            }
            Ok(Message::Close(frame)) => {
                let overloaded = frame.is_some_and(|frame| frame.code == CloseCode::Again);
                return Ended::Lost { overloaded };
            }
            // Ping (das Pong schickt tungstenite selbst), Pong, Binärdaten.
            Ok(_) => {
                heard = Instant::now();
                true
            }
            Err(Error::Io(error))
                if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) =>
            {
                if heard.elapsed() >= SILENCE_LIMIT {
                    tracing::debug!("Push stumm, verbinde neu");
                    return Ended::Lost { overloaded: false };
                }
                on(Push::Idle)
            }
            Err(error) => {
                tracing::debug!(%error, "Push unterbrochen");
                return Ended::Lost { overloaded: false };
            }
        };
        if !keep_going {
            let _ = socket.close(None);
            let _ = socket.flush();
            return Ended::Stopped;
        }
    }
}

/// Wartet in kleinen Schritten, damit der Aufrufer zwischendurch aufhören kann.
fn wait(duration: Duration, on: &mut impl FnMut(Push) -> bool) -> bool {
    let until = Instant::now() + duration;
    loop {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return true;
        }
        std::thread::sleep(left.min(READ_TICK));
        if !on(Push::Idle) {
            return false;
        }
    }
}

/// Bis zu halb so lang zusätzlich, damit nach einem Neustart des Servers
/// nicht alle Clients im selben Moment anklopfen.
fn jitter(retry: Duration) -> Duration {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.subsec_nanos());
    retry.mul_f64(f64::from(nanos) / 2e9)
}
