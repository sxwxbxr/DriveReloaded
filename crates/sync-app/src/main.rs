//! Sync-Client für Windows und macOS.
//!
//! `drivereloaded-sync-app einrichten <server> <ordner> [gerätename]` speichert
//! die Einstellungen und liest das Geräte-Token von der Standardeingabe, damit
//! es nicht im Verlauf der Kommandozeile landet. Ohne Argumente läuft der Abgleich.

mod config;
// Nur das Tray nutzt die Anzeige; unter Linux wird sie bloss getestet.
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
mod status_view;
mod token;
#[cfg(any(windows, target_os = "macos"))]
mod tray;

use std::error::Error;
use std::io::BufRead;
use std::path::PathBuf;
use std::process::ExitCode;
#[cfg(not(any(windows, target_os = "macos")))]
use std::sync::mpsc;

use config::{AppDir, Config};
use drivereloaded_sync_agent::{AgentHandle, AgentOptions, Status};
use drivereloaded_sync_core::{StateDb, SyncEngine, SyncOptions};
use drivereloaded_sync_http::HttpRemote;

type AppResult<T> = Result<T, Box<dyn Error>>;

fn main() -> ExitCode {
    tracing_subscriber::fmt().init();
    if !cfg!(any(windows, target_os = "macos")) {
        eprintln!("Der Sync-Client läuft nur unter Windows und macOS.");
        return ExitCode::FAILURE;
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        None => run(),
        Some("einrichten") => set_up(&args[1..]),
        Some(_) => Err(usage().into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn usage() -> &'static str {
    "Aufruf: drivereloaded-sync-app [einrichten <server> <ordner> [gerätename]]"
}

fn set_up(args: &[String]) -> AppResult<()> {
    let [server_url, sync_root, rest @ ..] = args else {
        return Err(usage().into());
    };
    let device_name = match rest {
        [] => default_device_name(),
        [name] => name.clone(),
        _ => return Err(usage().into()),
    };
    let config = Config {
        server_url: server_url.trim_end_matches('/').to_owned(),
        sync_root: PathBuf::from(sync_root),
        device_name,
    };
    eprintln!("Geräte-Token eingeben:");
    let mut token = String::new();
    std::io::stdin().lock().read_line(&mut token)?;
    let token = token.trim();
    if token.is_empty() {
        return Err("Kein Token eingegeben.".into());
    }
    AppDir::locate()?.save(&config)?;
    token::store(&config.server_url, token)?;
    eprintln!("Eingerichtet. Ohne Argumente starten, um abzugleichen.");
    Ok(())
}

fn run() -> AppResult<()> {
    let app = AppDir::locate()?;
    let config = app
        .load()?
        .ok_or("Noch nicht eingerichtet: drivereloaded-sync-app einrichten <server> <ordner>")?;
    #[cfg(any(windows, target_os = "macos"))]
    return tray::run(app, config);
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let (statuses, inbox) = mpsc::channel();
        let _agent = start_agent(&app, &config, move |status| {
            let _ = statuses.send(status);
        })?;
        for status in inbox {
            tracing::info!(?status);
        }
        Ok(())
    }
}

/// Startet den Abgleich im Hintergrund; `on_status` meldet jeden Zustand.
fn start_agent(
    app: &AppDir,
    config: &Config,
    on_status: impl FnMut(Status) + Send + 'static,
) -> AppResult<AgentHandle> {
    let token = token::load(&config.server_url)?;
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
