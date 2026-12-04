//! Tray-Symbol (Windows) bzw. Menüleistensymbol (macOS) mit Statuszeile,
//! letzten Änderungen und den Aktionen.

use std::path::PathBuf;

use drivereloaded_sync_agent::Status;
use drivereloaded_sync_core::guard::MassDeletion;
use tao::event::{Event, StartCause, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy, EventLoopWindowTarget};
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

use drivereloaded_sync_http::HttpRemote;

use crate::config::{AppDir, Config, ConfigError, is_secure_url};
use crate::settings_page::{Form, Request, StartValues};
use crate::settings_window::{SettingsWindow, autostart_enabled, set_autostart};
use crate::status_view::{Badge, ICON_SIZE, RecentChanges, icon_rgba, status_line};
use crate::{AppResult, Running, default_device_name, report, start_agent, token, update};

pub enum UserEvent {
    /// In einer Box: Der Bericht darin ist gross, die anderen Ereignisse klein.
    Status(Box<Status>),
    Menu(MenuEvent),
    /// Nachricht der Seite im Einstellungsfenster (JSON).
    Settings(String),
    /// Ordner auf dem Server für die Auswahl im Einstellungsfenster.
    ServerFolders(Result<Vec<String>, String>),
    /// Ein geprüftes Update liegt bereit.
    Update(PathBuf),
}

struct Items {
    status: MenuItem,
    recent: Submenu,
    open_folder: MenuItem,
    open_web: MenuItem,
    open_log: MenuItem,
    pause: MenuItem,
    allow_deletions: MenuItem,
    settings: MenuItem,
    quit: MenuItem,
}

impl Items {
    fn new() -> Self {
        Self {
            status: MenuItem::new("Nicht eingerichtet", false, None),
            recent: Submenu::new("Letzte Änderungen", false),
            open_folder: MenuItem::new("Ordner öffnen", true, None),
            open_web: MenuItem::new("Web öffnen", true, None),
            open_log: MenuItem::new("Protokoll öffnen", true, None),
            pause: MenuItem::new("Pause", true, None),
            allow_deletions: MenuItem::new("Löschungen trotzdem ausführen", false, None),
            settings: MenuItem::new("Einstellungen", true, None),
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
            &self.open_log,
            &PredefinedMenuItem::separator(),
            &self.quit,
        ])?;
        Ok(menu)
    }
}

pub fn run(dir: AppDir) -> AppResult<()> {
    let Some(_lock) = dir.lock()? else {
        return Err("DriveReloaded läuft bereits.".into());
    };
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

    let items = Items::new();
    let menu = items.menu()?;
    let mut app = App {
        config: dir.load()?,
        dir,
        proxy: event_loop.create_proxy(),
        items,
        agent: None,
        tray: None,
        settings: None,
        recent: RecentChanges::default(),
        paused: false,
        held_back: None,
    };

    if let Some(config) = &app.config {
        spawn_update_check(&app.dir, config, event_loop.create_proxy());
    }

    event_loop.run(move |event, target, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            // Unter macOS darf das Symbol erst entstehen, wenn die Schleife läuft.
            Event::NewEvents(StartCause::Init) => {
                match build_tray(&menu) {
                    Ok(icon) => app.tray = Some(icon),
                    Err(error) => {
                        report(&format!("Tray-Symbol nicht erstellt: {error}"));
                        *control_flow = ControlFlow::Exit;
                        return;
                    }
                }
                match app.config.is_some() {
                    true => app.restart_agent(),
                    false => app.open_settings(target),
                }
            }
            Event::UserEvent(UserEvent::Status(status)) => app.show(*status),
            Event::UserEvent(UserEvent::Menu(event)) => {
                if app.handle_menu(&event, target) == Flow::Quit {
                    app.quit(control_flow);
                }
            }
            Event::UserEvent(UserEvent::Settings(message)) => app.handle_settings(&message),
            Event::UserEvent(UserEvent::ServerFolders(folders)) => {
                if let Some(window) = &app.settings {
                    window.show_server_folders(&folders);
                }
            }
            Event::UserEvent(UserEvent::Update(file)) => match update::install(&file) {
                Ok(()) => app.quit(control_flow),
                Err(error) => tracing::warn!(%error, "Update nicht installiert"),
            },
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                window_id,
                ..
            } if app.settings.as_ref().is_some_and(|w| w.id() == window_id) => {
                app.settings = None;
                // Ohne Einstellungen gibt es nichts abzugleichen.
                if app.config.is_none() {
                    app.quit(control_flow);
                }
            }
            _ => {}
        }
    })
}

#[derive(PartialEq, Eq)]
enum Flow {
    Continue,
    Quit,
}

struct App {
    dir: AppDir,
    config: Option<Config>,
    proxy: EventLoopProxy<UserEvent>,
    items: Items,
    agent: Option<Running>,
    tray: Option<TrayIcon>,
    settings: Option<SettingsWindow>,
    recent: RecentChanges,
    paused: bool,
    /// Zuletzt gemeldete Massenlöschung, die der Nutzer freigeben kann.
    held_back: Option<MassDeletion>,
}

impl App {
    fn restart_agent(&mut self) {
        // Erst den alten Dienst beenden, er hält den Abgleichsstand offen.
        self.agent = None;
        self.paused = false;
        self.items.pause.set_text("Pause");
        let Some(config) = &self.config else { return };
        let proxy = self.proxy.clone();
        match start_agent(&self.dir, config, move |status| {
            let _ = proxy.send_event(UserEvent::Status(Box::new(status)));
        }) {
            Ok(agent) => self.agent = Some(agent),
            Err(error) => self.show(Status::Failed(error.to_string())),
        }
    }

    fn show(&mut self, status: Status) {
        if let Status::UpToDate(report) | Status::Incomplete(report) = &status {
            self.recent.record(report);
            show_recent(&self.items.recent, &self.recent);
        }
        self.held_back = match &status {
            Status::NeedsConfirmation(mass) => Some(*mass),
            _ => None,
        };
        self.items
            .allow_deletions
            .set_enabled(self.held_back.is_some());
        if let Some(tray) = &self.tray {
            let note = self.agent.as_ref().and_then(|r| r.note);
            show_status(tray, &self.items, &status, note);
        }
    }

    fn handle_menu(
        &mut self,
        event: &MenuEvent,
        target: &EventLoopWindowTarget<UserEvent>,
    ) -> Flow {
        let id = &event.id;
        if id == self.items.quit.id() {
            return Flow::Quit;
        }
        if id == self.items.open_log.id() {
            open(&self.dir.log_file().to_string_lossy());
            return Flow::Continue;
        }
        if id == self.items.settings.id() {
            self.open_settings(target);
            return Flow::Continue;
        }
        let (Some(Running { agent, .. }), Some(config)) = (&self.agent, &self.config) else {
            return Flow::Continue;
        };
        if id == self.items.open_folder.id() {
            open(&config.sync_root.to_string_lossy());
        } else if id == self.items.open_web.id() {
            open(&config.server_url);
        } else if id == self.items.pause.id() {
            self.paused = !self.paused;
            if self.paused {
                agent.pause();
            } else {
                agent.resume();
            }
            let label = if self.paused { "Fortsetzen" } else { "Pause" };
            self.items.pause.set_text(label);
        } else if id == self.items.allow_deletions.id() {
            // Nur die angezeigte Zahl freigeben, nicht was danach dazukommt.
            if let Some(confirmed) = self.held_back.take() {
                self.items.allow_deletions.set_enabled(false);
                agent.allow_mass_deletion(confirmed);
            }
        }
        Flow::Continue
    }

    fn open_settings(&mut self, target: &EventLoopWindowTarget<UserEvent>) {
        if let Some(window) = &self.settings {
            window.focus();
            return;
        }
        let start = StartValues::new(
            self.config.as_ref(),
            default_device_name(),
            autostart_enabled(),
        );
        match SettingsWindow::open(target, &start, self.proxy.clone()) {
            Ok(window) => {
                // Menüleisten-Apps sind unter macOS nicht aktiv; Fenster nach vorn holen.
                window.focus();
                self.settings = Some(window);
            }
            Err(error) => report(&format!("Einstellungen nicht geöffnet: {error}")),
        }
    }

    fn handle_settings(&mut self, message: &str) {
        if self.settings.is_none() {
            return;
        }
        match serde_json::from_str::<Request>(message) {
            Ok(Request::Ordner) => {
                if let Some(window) = &self.settings {
                    window.pick_folder();
                }
            }
            Ok(Request::Serverordner { server_url, token }) => {
                self.spawn_folder_listing(server_url, token)
            }
            Ok(Request::Speichern(form)) => match self.save(form) {
                Ok(()) => self.settings = None,
                Err(error) => {
                    if let Some(window) = &self.settings {
                        window.show_error(&error.to_string());
                    }
                }
            },
            Err(error) => tracing::warn!(%error, "Unbekannte Nachricht des Einstellungsfensters"),
        }
    }

    /// Fragt den Server im Hintergrund, das Fenster bleibt bedienbar.
    fn spawn_folder_listing(&self, server_url: String, token: String) {
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let folders = list_server_folders(&server_url, &token).map_err(|e| e.to_string());
            let _ = proxy.send_event(UserEvent::ServerFolders(folders));
        });
    }

    fn save(&mut self, form: Form) -> AppResult<()> {
        let config = Config {
            server_url: form.server_url.trim().trim_end_matches('/').to_owned(),
            sync_root: PathBuf::from(form.sync_root.trim()),
            device_name: form.device_name.trim().to_owned(),
            files_on_demand: form.files_on_demand,
            selected_folders: form.selected_folders,
        };
        self.dir.validate(&config)?;
        let token = form.token.trim();
        if token.is_empty() && token::load(&config.server_url).is_err() {
            return Err("Bitte das Geräte-Token aus der Weboberfläche eintragen.".into());
        }
        if self.config.as_ref() != Some(&config) {
            // Anhalten, bevor `save` einen veralteten Abgleichsstand löscht.
            self.agent = None;
            if let Err(error) = self.dir.save(&config) {
                // Mit den bisherigen Einstellungen (und dem alten Token) weiter abgleichen.
                self.restart_agent();
                return Err(error.into());
            }
            self.config = Some(config.clone());
        }
        // Token und Autostart erst nach dem Speichern, damit ein Fehlschlag oben nichts halb ändert.
        let stored = match token {
            "" => Ok(()),
            token => token::store(&config.server_url, token),
        };
        self.restart_agent();
        stored?;
        set_autostart(form.autostart)?;
        Ok(())
    }

    fn quit(&mut self, control_flow: &mut ControlFlow) {
        // Erst den Dienst anhalten, damit kein Abgleich mittendrin abbricht.
        self.agent = None;
        self.settings = None;
        self.tray = None;
        *control_flow = ControlFlow::Exit;
    }
}

/// Sucht im Hintergrund nach Updates, bis eines bereitliegt.
// shortcut: läuft mit den Einstellungen vom Start; wer Server oder Token ändert, bekommt Updates erst nach einem Neustart.
fn spawn_update_check(dir: &AppDir, config: &Config, proxy: EventLoopProxy<UserEvent>) {
    let Ok(token) = token::load(&config.server_url) else {
        return;
    };
    let Ok(remote) = drivereloaded_sync_http::HttpRemote::new(&config.server_url, token) else {
        return;
    };
    let target = dir.update_dir();
    std::thread::spawn(move || {
        loop {
            match update::fetch(&remote, &target) {
                Ok(Some(file)) => {
                    let _ = proxy.send_event(UserEvent::Update(file));
                    return;
                }
                Ok(None) => {}
                Err(error) => tracing::warn!(%error, "Update-Suche fehlgeschlagen"),
            }
            std::thread::sleep(update::CHECK_EVERY);
        }
    });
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

fn show_status(tray: &TrayIcon, items: &Items, status: &Status, note: Option<&str>) {
    let line = match note {
        Some(note) => format!("{} · {note}", status_line(status)),
        None => status_line(status),
    };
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

fn list_server_folders(server_url: &str, token: &str) -> AppResult<Vec<String>> {
    let server_url = server_url.trim().trim_end_matches('/');
    // Das Token nie unverschlüsselt verschicken, auch nicht zur Vorschau.
    if !is_secure_url(server_url) {
        return Err(ConfigError::InsecureUrl.into());
    }
    let token = match token.trim() {
        "" => token::load(server_url)
            .map_err(|_| "Bitte das Geräte-Token aus der Weboberfläche eintragen.")?,
        token => token.to_owned(),
    };
    Ok(HttpRemote::new(server_url, token)?.top_level_folders()?)
}
