//! Einstellungsfenster (System-Webview): Server, Token, Gerätename,
//! Sync-Ordner mit Auswahldialog und Autostart.

use tao::dpi::LogicalSize;
use tao::event_loop::{EventLoopProxy, EventLoopWindowTarget};
use tao::window::{Window, WindowBuilder, WindowId};
use wry::{WebView, WebViewBuilder};

use crate::AppResult;
use crate::settings_page::{StartValues, VaultChoice, page, script_literal};
use crate::tray::UserEvent;

pub struct SettingsWindow {
    // Die Webview muss vor ihrem Fenster verworfen werden.
    webview: WebView,
    window: Window,
}

impl SettingsWindow {
    pub fn open(
        target: &EventLoopWindowTarget<UserEvent>,
        start: &StartValues,
        proxy: EventLoopProxy<UserEvent>,
    ) -> AppResult<Self> {
        let window = WindowBuilder::new()
            .with_title("DriveReloaded")
            .with_inner_size(LogicalSize::new(440.0, 760.0))
            .with_resizable(false)
            .build(target)?;
        let webview = WebViewBuilder::new()
            .with_html(page(start)?)
            .with_ipc_handler(move |request| {
                let _ = proxy.send_event(UserEvent::Settings(request.into_body()));
            })
            .build(&window)?;
        Ok(Self { webview, window })
    }

    pub fn id(&self) -> WindowId {
        self.window.id()
    }

    pub fn focus(&self) {
        self.window.set_focus();
    }

    /// Zeigt den Ordner-Dialog über dem Fenster und trägt die Wahl ein.
    pub fn pick_folder(&self) {
        self.pick_into("setFolder");
    }

    pub fn pick_vault_folder(&self) {
        self.pick_into("setVaultFolder");
    }

    fn pick_into(&self, function: &str) {
        if let Some(folder) = rfd::FileDialog::new()
            .set_parent(&self.window)
            .pick_folder()
        {
            self.call(function, &folder.to_string_lossy());
        }
    }

    /// Tresore vom Server (ID und Name), oder warum es keine gibt.
    pub fn show_vaults(&self, vaults: &Result<Vec<VaultChoice>, String>) {
        self.call("setVaults", vaults);
    }

    pub fn show_error(&self, message: &str) {
        self.call("showError", message);
    }

    /// Ordner vom Server, oder warum es keine gibt.
    pub fn show_server_folders(&self, folders: &Result<Vec<String>, String>) {
        self.call("setServerFolders", folders);
    }

    fn call(&self, function: &str, argument: &(impl serde::Serialize + ?Sized)) {
        let result = script_literal(argument)
            .map_err(|e| e.to_string())
            .and_then(|literal| {
                self.webview
                    .evaluate_script(&format!("window.{function}({literal})"))
                    .map_err(|e| e.to_string())
            });
        if let Err(error) = result {
            tracing::warn!(%error, function, "Einstellungsfenster nicht aktualisiert");
        }
    }
}

fn launcher() -> AppResult<auto_launch::AutoLaunch> {
    let exe = std::env::current_exe()?;
    Ok(auto_launch::AutoLaunchBuilder::new()
        .set_app_name("DriveReloaded")
        .set_app_path(&exe.to_string_lossy())
        .build()?)
}

pub fn autostart_enabled() -> bool {
    launcher()
        .and_then(|l| Ok(l.is_enabled()?))
        .unwrap_or(false)
}

pub fn set_autostart(enabled: bool) -> AppResult<()> {
    let launcher = launcher()?;
    if enabled == launcher.is_enabled()? {
        return Ok(());
    }
    if enabled {
        launcher.enable()?;
    } else {
        launcher.disable()?;
    }
    Ok(())
}
