//! Tray-Symbol (Windows) bzw. Menüleistensymbol (macOS) mit Statuszeile,
//! letzten Änderungen und den Aktionen.

use drivereloaded_sync_agent::{AgentHandle, Status};
use drivereloaded_sync_core::guard::MassDeletion;
use tao::event::{Event, StartCause};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

use crate::config::{AppDir, Config};
use crate::status_view::{Badge, ICON_SIZE, RecentChanges, icon_rgba, status_line};
use crate::{AppResult, start_agent};

enum UserEvent {
    Status(Status),
    Menu(MenuEvent),
}

struct Items {
    status: MenuItem,
    recent: Submenu,
    open_folder: MenuItem,
    open_web: MenuItem,
    pause: MenuItem,
    allow_deletions: MenuItem,
    settings: MenuItem,
    quit: MenuItem,
}

impl Items {
    fn new() -> Self {
        Self {
            status: MenuItem::new("Wird gestartet …", false, None),
            recent: Submenu::new("Letzte Änderungen", false),
            open_folder: MenuItem::new("Ordner öffnen", true, None),
            open_web: MenuItem::new("Web öffnen", true, None),
            pause: MenuItem::new("Pause", true, None),
            allow_deletions: MenuItem::new("Löschungen trotzdem ausführen", false, None),
            // shortcut: Einstellungen noch per `einrichten`; das Fenster mit Ordnerwahl folgt im nächsten PR.
            settings: MenuItem::new("Einstellungen", false, None),
            quit: MenuItem::new("Beenden", true, None),
        }
    }

    fn menu(&self) -> AppResult<Menu> {
        let menu = Menu::new();
        menu.append_items(&[
            &self.status,
            &self.recent,
            &PredefinedMenuItem::separator(),
            &self.open_folder,
            &self.open_web,
            &self.pause,
            &self.allow_deletions,
            &self.settings,
            &PredefinedMenuItem::separator(),
            &self.quit,
        ])?;
        Ok(menu)
    }
}

pub fn run(app: AppDir, config: Config) -> AppResult<()> {
    #[allow(unused_mut)] // nur unter macOS verändert
    let mut event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    #[cfg(target_os = "macos")]
    {
        use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS};
        // Nur Menüleiste, kein Dock-Symbol.
        event_loop.set_activation_policy(ActivationPolicy::Accessory);
    }

    let proxy = event_loop.create_proxy();
    MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |event| {
        let _ = proxy.send_event(UserEvent::Menu(event));
    })));
    let proxy = event_loop.create_proxy();
    let mut agent: Option<AgentHandle> = Some(start_agent(&app, &config, move |status| {
        let _ = proxy.send_event(UserEvent::Status(status));
    })?);

    let items = Items::new();
    let menu = items.menu()?;
    let mut tray: Option<TrayIcon> = None;
    let mut recent = RecentChanges::default();
    let mut paused = false;
    let mut held_back: Option<MassDeletion> = None;

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            // Unter macOS darf das Symbol erst entstehen, wenn die Schleife läuft.
            Event::NewEvents(StartCause::Init) => match build_tray(&menu) {
                Ok(icon) => tray = Some(icon),
                Err(error) => {
                    tracing::error!(%error, "Tray-Symbol nicht erstellt");
                    *control_flow = ControlFlow::Exit;
                }
            },
            Event::UserEvent(UserEvent::Status(status)) => {
                if let Status::UpToDate(report) | Status::Incomplete(report) = &status {
                    recent.record(report);
                    show_recent(&items.recent, &recent);
                }
                held_back = match &status {
                    Status::NeedsConfirmation(mass) => Some(*mass),
                    _ => None,
                };
                items.allow_deletions.set_enabled(held_back.is_some());
                if let Some(tray) = &tray {
                    show_status(tray, &items, &status);
                }
            }
            Event::UserEvent(UserEvent::Menu(event)) => {
                let Some(handle) = &agent else { return };
                let id = &event.id;
                if id == items.open_folder.id() {
                    open(&config.sync_root.to_string_lossy());
                } else if id == items.open_web.id() {
                    open(&config.server_url);
                } else if id == items.pause.id() {
                    paused = !paused;
                    if paused {
                        handle.pause();
                    } else {
                        handle.resume();
                    }
                    items
                        .pause
                        .set_text(if paused { "Fortsetzen" } else { "Pause" });
                } else if id == items.allow_deletions.id() {
                    // Nur die angezeigte Zahl freigeben, nicht was danach dazukommt.
                    if let Some(confirmed) = held_back.take() {
                        items.allow_deletions.set_enabled(false);
                        handle.allow_mass_deletion(confirmed);
                    }
                } else if id == items.quit.id() {
                    // Erst den Dienst anhalten, damit kein Abgleich mittendrin abbricht.
                    agent = None;
                    tray = None;
                    *control_flow = ControlFlow::Exit;
                }
            }
            _ => {}
        }
    })
}

fn build_tray(menu: &Menu) -> AppResult<TrayIcon> {
    Ok(TrayIconBuilder::new()
        .with_menu(Box::new(menu.clone()))
        .with_icon(icon(Badge::Busy)?)
        .with_tooltip("DriveReloaded")
        .build()?)
}

fn icon(badge: Badge) -> AppResult<Icon> {
    Ok(Icon::from_rgba(icon_rgba(badge), ICON_SIZE, ICON_SIZE)?)
}

fn show_status(tray: &TrayIcon, items: &Items, status: &Status) {
    let line = status_line(status);
    items.status.set_text(&line);
    let result = icon(Badge::of(status))
        .and_then(|icon| Ok(tray.set_icon(Some(icon))?))
        .and_then(|()| Ok(tray.set_tooltip(Some(format!("DriveReloaded – {line}")))?));
    if let Err(error) = result {
        tracing::warn!(%error, "Tray-Symbol nicht aktualisiert");
    }
}

fn show_recent(submenu: &Submenu, recent: &RecentChanges) {
    while submenu.remove_at(0).is_some() {}
    for entry in recent.entries() {
        let _ = submenu.append(&MenuItem::new(entry, false, None));
    }
    submenu.set_enabled(recent.entries().next().is_some());
}

fn open(target: &str) {
    if let Err(error) = open::that_detached(target) {
        tracing::warn!(%error, target, "Öffnen fehlgeschlagen");
    }
}
