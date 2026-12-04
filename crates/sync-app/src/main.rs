//! Sync-Client für Windows und macOS: Tray-Symbol, Einstellungsfenster und
//! Abgleich im Hintergrund.

// Kein Konsolenfenster neben dem Tray-Symbol.
#![cfg_attr(windows, windows_subsystem = "windows")]
// Unter Linux wird nur die plattformunabhängige Logik übersetzt und getestet.
#![cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]

mod config;
mod logging;
mod settings_page;
#[cfg(any(windows, target_os = "macos"))]
mod settings_window;
mod status_view;
mod token;
#[cfg(any(windows, target_os = "macos"))]
mod tray;
mod update;
mod vault_key;

use std::error::Error;
use std::process::ExitCode;

use config::{AppDir, Config};
use drivereloaded_sync_agent::{AgentHandle, AgentOptions, PushNotifier, Status};
use drivereloaded_sync_core::{StateDb, SyncEngine, SyncOptions};
use drivereloaded_sync_http::{HttpRemote, Push, VaultRemote};

type AppResult<T> = Result<T, Box<dyn Error>>;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            report(&error.to_string());
            ExitCode::FAILURE
        }
    }
}

#[cfg(any(windows, target_os = "macos"))]
fn run() -> AppResult<()> {
    let dir = AppDir::locate()?;
    // Ohne Protokoll weiterlaufen, statt deswegen gar nicht zu starten.
    if let Err(error) = logging::init(&dir.log_file()) {
        eprintln!("Protokoll nicht verfügbar: {error}");
    }
    tracing::info!(version = env!("CARGO_PKG_VERSION"), "DriveReloaded startet");
    tray::run(dir)
}

#[cfg(not(any(windows, target_os = "macos")))]
fn run() -> AppResult<()> {
    Err("Der Sync-Client läuft nur unter Windows und macOS.".into())
}

#[cfg(any(windows, target_os = "macos"))]
fn report(message: &str) {
    rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title("DriveReloaded")
        .set_description(message)
        .show();
}

#[cfg(not(any(windows, target_os = "macos")))]
fn report(message: &str) {
    eprintln!("{message}");
}

/// Der laufende Abgleich. Felder enden in dieser Reihenfolge: erst der
/// Abgleich, dann der Anbieter, der Platzhalter füllt.
pub struct Running {
    pub agent: AgentHandle,
    /// Hinweis für die Statuszeile, etwa wenn Dateien bei Bedarf hier nicht gehen.
    pub note: Option<&'static str>,
    #[cfg(windows)]
    _provider: Option<drivereloaded_sync_cfapi::Provider<HttpRemote>>,
}

/// Startet den Abgleich im Hintergrund; `on_status` meldet jeden Zustand.
/// `vault` weckt den Abgleich des Tresors mit dieser ID, wenn der Push dessen Änderung meldet.
fn start_agent(
    app: &AppDir,
    config: &Config,
    vault: Option<(String, PushNotifier)>,
    on_status: impl FnMut(Status) + Send + 'static,
) -> AppResult<Running> {
    let token = token::load(&config.server_url)
        .map_err(|_| "Kein Geräte-Token gespeichert. Bitte in den Einstellungen eintragen.")?;
    #[allow(unused_mut)] // nur unter Windows verändert
    let mut engine = SyncEngine::new(
        config.sync_root.clone(),
        app.trash_dir(),
        StateDb::open(&app.state_file())?,
        HttpRemote::new(&config.server_url, token.clone())?,
        SyncOptions {
            selected_folders: config
                .selected_folders
                .as_ref()
                .map(|folders| folders.iter().cloned().collect()),
            ..SyncOptions::new(&config.device_name)
        },
    );
    #[cfg(windows)]
    let (provider, note) = files_on_demand(app, config, &token, &mut engine)?;
    #[cfg(not(windows))]
    let note = None;
    let agent = drivereloaded_sync_agent::start(
        engine,
        &config.sync_root,
        AgentOptions::default(),
        on_status,
    )?;
    listen_for_push(
        HttpRemote::new(&config.server_url, token)?,
        agent.push_notifier(),
        vault,
    );
    Ok(Running {
        agent,
        note,
        #[cfg(windows)]
        _provider: provider,
    })
}

/// Startet den Abgleich des Tresors in seinen eigenen Ordner, falls einer eingerichtet ist.
fn start_vault(
    app: &AppDir,
    config: &Config,
    on_status: impl FnMut(Status) + Send + 'static,
) -> AppResult<Option<AgentHandle>> {
    let Some(vault) = &config.vault else {
        return Ok(None);
    };
    let token = token::load(&config.server_url)
        .map_err(|_| "Kein Geräte-Token gespeichert. Bitte in den Einstellungen eintragen.")?;
    let key = vault_key::load(&config.server_url, &vault.id).ok_or(
        "Tresor nicht freigeschaltet. Bitte in den Einstellungen die Passphrase eintragen.",
    )?;
    let engine = SyncEngine::new(
        vault.folder.clone(),
        app.vault_trash_dir(),
        StateDb::open(&app.vault_state_file())?,
        VaultRemote::new(HttpRemote::new(&config.server_url, token)?, &vault.id, key)?,
        SyncOptions::new(&config.device_name),
    );
    let agent =
        drivereloaded_sync_agent::start(engine, &vault.folder, AgentOptions::default(), on_status)?;
    Ok(Some(agent))
}

/// Hört im Hintergrund auf den Push des Servers, solange der Abgleich läuft.
fn listen_for_push(remote: HttpRemote, push: PushNotifier, vault: Option<(String, PushNotifier)>) {
    std::thread::spawn(move || {
        remote.listen_for_changes(|event| route_push(event, &push, vault.as_ref()))
    });
}

/// Leitet ein Push-Ereignis an den Abgleich weiter, den es betrifft. Gehört wird, solange der
/// normale Abgleich läuft; der Tresor-Abgleich endet nie später.
fn route_push(event: Push, push: &PushNotifier, vault: Option<&(String, PushNotifier)>) -> bool {
    let vault_push = vault.map(|(_, notifier)| notifier);
    match event {
        Push::Connected | Push::Disconnected => {
            let connected = event == Push::Connected;
            if let Some(vault_push) = vault_push {
                vault_push.connected(connected);
            }
            push.connected(connected)
        }
        Push::Changed(cursor) => push.remote_changed(cursor),
        Push::Vault(id) => {
            if let Some((_, vault_push)) = vault.filter(|(wanted, _)| *wanted == id) {
                vault_push.changed();
            }
            push.is_alive()
        }
        Push::Idle => push.is_alive(),
    }
}

/// Verbindet den Anbieter für Platzhalter. Auch ausgeschaltet, solange der
/// Ordner noch angemeldet ist: sonst liessen sich vorhandene Platzhalter
/// nicht mehr öffnen.
#[cfg(windows)]
fn files_on_demand(
    app: &AppDir,
    config: &Config,
    token: &str,
    engine: &mut SyncEngine<HttpRemote>,
) -> AppResult<(
    Option<drivereloaded_sync_cfapi::Provider<HttpRemote>>,
    Option<&'static str>,
)> {
    use drivereloaded_sync_cfapi as cfapi;
    const UNAVAILABLE: &str = "Dateien bei Bedarf hier nicht möglich";
    let registered = if config.files_on_demand {
        cfapi::register(&config.sync_root, "Standard").map(drop)
    } else {
        Ok(())
    };
    let provider = registered.and_then(|()| {
        cfapi::connect(
            &config.sync_root,
            HttpRemote::new(&config.server_url, token).map_err(std::io::Error::other)?,
            app.fetch_dir(),
        )
    });
    match provider {
        Ok(provider) => {
            if config.files_on_demand {
                engine.use_placeholders(Box::new(cfapi::CloudPlaceholders));
            }
            Ok((Some(provider), None))
        }
        // Etwa auf einem Dev Drive: dann eben alles ganz herunterladen.
        Err(error) if config.files_on_demand => {
            tracing::warn!(%error, "{UNAVAILABLE}, lade Dateien ganz herunter");
            Ok((None, Some(UNAVAILABLE)))
        }
        // Ausgeschaltet und nie angemeldet: nichts zu tun.
        Err(_) => Ok((None, None)),
    }
}

fn default_device_name() -> String {
    ["COMPUTERNAME", "HOSTNAME"]
        .iter()
        .find_map(|key| std::env::var(key).ok().filter(|name| !name.is_empty()))
        .unwrap_or_else(|| "Gerät".to_owned())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::mpsc::{self, Receiver};
    use std::time::Duration;

    use drivereloaded_sync_core::testing::FakeRemote;
    use tempfile::TempDir;

    use super::*;

    struct Agent {
        handle: AgentHandle,
        remote: Arc<FakeRemote>,
        statuses: Receiver<Status>,
        _dir: TempDir,
    }

    /// Ein Abgleich, der nur auf Push hin etwas tut.
    fn agent() -> Agent {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Drive");
        std::fs::create_dir_all(&root).unwrap();
        let remote = Arc::new(FakeRemote::new());
        let engine = SyncEngine::new(
            root.clone(),
            dir.path().join("trash"),
            StateDb::open(&dir.path().join("state.db")).unwrap(),
            Arc::clone(&remote),
            SyncOptions::new("Test"),
        );
        let options = AgentOptions {
            debounce: Duration::from_millis(50),
            poll_interval: Duration::from_secs(3600),
            ..AgentOptions::default()
        };
        let (sender, statuses) = mpsc::channel();
        let handle = drivereloaded_sync_agent::start(engine, &root, options, move |status| {
            let _ = sender.send(status);
        })
        .unwrap();
        let agent = Agent {
            handle,
            remote,
            statuses,
            _dir: dir,
        };
        agent.next_up_to_date();
        agent
    }

    impl Agent {
        fn next_up_to_date(&self) -> Status {
            loop {
                let status = self.statuses.recv_timeout(Duration::from_secs(10)).unwrap();
                if matches!(status, Status::UpToDate(_)) {
                    return status;
                }
            }
        }
    }

    #[test]
    fn vault_push_wakes_only_the_matching_vault() {
        let main = agent();
        let vault = agent();
        vault.remote.put("geheim.txt", b"x");
        let target = Some(("v1".to_owned(), vault.handle.push_notifier()));
        let push = main.handle.push_notifier();

        assert!(route_push(Push::Vault("v2".into()), &push, target.as_ref()));
        let quiet = vault.statuses.recv_timeout(Duration::from_millis(500));
        assert!(quiet.is_err(), "fremder Tresor weckt: {quiet:?}");

        assert!(route_push(Push::Vault("v1".into()), &push, target.as_ref()));
        assert!(matches!(vault.next_up_to_date(), Status::UpToDate(r) if !r.downloaded.is_empty()));
        assert!(
            main.statuses.try_recv().is_err(),
            "normaler Abgleich geweckt"
        );
    }

    #[test]
    fn push_stops_with_the_normal_sync_not_with_the_vault() {
        let main = agent();
        let vault = agent();
        let target = Some(("v1".to_owned(), vault.handle.push_notifier()));
        let push = main.handle.push_notifier();
        drop(vault);
        assert!(route_push(Push::Idle, &push, target.as_ref()));
        assert!(route_push(Push::Connected, &push, target.as_ref()));

        drop(main);
        assert!(!route_push(Push::Idle, &push, target.as_ref()));
        assert!(!route_push(
            Push::Vault("v1".into()),
            &push,
            target.as_ref()
        ));
    }
}
