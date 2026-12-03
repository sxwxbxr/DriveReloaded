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

use std::error::Error;
use std::process::ExitCode;

use config::{AppDir, Config};
use drivereloaded_sync_agent::{AgentHandle, AgentOptions, Status};
use drivereloaded_sync_core::{StateDb, SyncEngine, SyncOptions};
use drivereloaded_sync_http::HttpRemote;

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

/// Startet den Abgleich im Hintergrund; `on_status` meldet jeden Zustand.
fn start_agent(
    app: &AppDir,
    config: &Config,
    on_status: impl FnMut(Status) + Send + 'static,
) -> AppResult<AgentHandle> {
    let token = token::load(&config.server_url)
        .map_err(|_| "Kein Geräte-Token gespeichert. Bitte in den Einstellungen eintragen.")?;
    let engine = SyncEngine::new(
        config.sync_root.clone(),
        app.trash_dir(),
        StateDb::open(&app.state_file())?,
        HttpRemote::new(&config.server_url, token)?,
        SyncOptions::new(&config.device_name),
    );
    Ok(drivereloaded_sync_agent::start(
        engine,
        &config.sync_root,
        AgentOptions::default(),
        on_status,
    )?)
}

fn default_device_name() -> String {
    ["COMPUTERNAME", "HOSTNAME"]
        .iter()
        .find_map(|key| std::env::var(key).ok().filter(|name| !name.is_empty()))
        .unwrap_or_else(|| "Gerät".to_owned())
}
