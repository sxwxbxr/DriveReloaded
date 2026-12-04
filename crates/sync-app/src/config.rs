//! Einstellungen des Sync-Clients und der Ordner für seine Programmdaten
//! (Einstellungen, Abgleichsstand, lokaler Papierkorb).

use std::path::{Path, PathBuf};
use std::{fs, io};

use serde::{Deserialize, Serialize};

const CONFIG_FILE: &str = "einstellungen.json";
const STATE_FILE: &str = "stand.sqlite";
const VAULT_STATE_FILE: &str = "tresor-stand.sqlite";
const TRASH_DIR: &str = "Papierkorb";
const VAULT_TRASH_DIR: &str = "Tresor-Papierkorb";
const FETCH_DIR: &str = "Abruf";
const LOCK_FILE: &str = "sperre";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Config {
    /// Ohne `/api`, z. B. `https://drive.sweber.dev`.
    pub server_url: String,
    pub sync_root: PathBuf,
    /// Erscheint im Namen von Konfliktkopien.
    pub device_name: String,
    /// Server-Dateien nur als Platzhalter anlegen (Windows).
    #[serde(default)]
    pub files_on_demand: bool,
    /// Nur diese Ordner der obersten Ebene abgleichen, `None` heisst alle (macOS).
    #[serde(default)]
    pub selected_folders: Option<Vec<String>>,
    /// Tresor, der auf diesem Gerät entschlüsselt in einem eigenen Ordner liegt.
    #[serde(default)]
    pub vault: Option<VaultConfig>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultConfig {
    pub id: String,
    pub name: String,
    pub folder: PathBuf,
}

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error(
        "Die Server-Adresse muss mit https:// beginnen (http:// nur für localhost und Tailscale)."
    )]
    InsecureUrl,
    #[error("Der Sync-Ordner muss ein vorhandener Ordner mit vollständigem Pfad sein.")]
    InvalidRoot,
    #[error("Sync-Ordner und Programmdaten dürfen nicht ineinander liegen.")]
    Overlap,
    #[error(
        "Der Tresor-Ordner muss ein vorhandener Ordner sein, ausserhalb von Sync-Ordner und Programmdaten."
    )]
    InvalidVaultFolder,
    #[error("Der Gerätename darf nicht leer sein.")]
    EmptyDeviceName,
    #[error("Die Einstellungsdatei ist beschädigt: {0}")]
    Format(#[from] serde_json::Error),
    #[error(transparent)]
    Io(#[from] io::Error),
}

/// Ordner mit den Programmdaten des Clients.
pub struct AppDir(PathBuf);

impl AppDir {
    pub fn new(dir: PathBuf) -> Self {
        Self(dir)
    }

    /// Der übliche Ort des Systems: `%APPDATA%\DriveReloaded` unter Windows,
    /// `~/Library/Application Support/DriveReloaded` unter macOS.
    pub fn locate() -> io::Result<Self> {
        let base = platform_data_dir().ok_or_else(|| {
            io::Error::new(io::ErrorKind::NotFound, "Benutzerordner nicht gefunden")
        })?;
        Ok(Self::new(base.join("DriveReloaded")))
    }

    pub fn state_file(&self) -> PathBuf {
        self.0.join(STATE_FILE)
    }

    pub fn log_file(&self) -> PathBuf {
        self.0.join("protokoll.txt")
    }

    pub fn trash_dir(&self) -> PathBuf {
        self.0.join(TRASH_DIR)
    }

    pub fn vault_state_file(&self) -> PathBuf {
        self.0.join(VAULT_STATE_FILE)
    }

    pub fn vault_trash_dir(&self) -> PathBuf {
        self.0.join(VAULT_TRASH_DIR)
    }

    /// Zwischendateien, während ein Platzhalter seinen Inhalt abruft.
    pub fn fetch_dir(&self) -> PathBuf {
        self.0.join(FETCH_DIR)
    }

    /// Geladene und geprüfte Updates.
    pub fn update_dir(&self) -> PathBuf {
        self.0.join("Update")
    }

    /// Sperrt den Ordner für diesen Prozess; `None`, wenn schon ein anderer
    /// Client läuft. Zwei Clients auf demselben Abgleichsstand würden sich
    /// gegenseitig Änderungen als Löschungen melden.
    pub fn lock(&self) -> io::Result<Option<fs::File>> {
        fs::create_dir_all(&self.0)?;
        let file = fs::File::create(self.0.join(LOCK_FILE))?;
        match file.try_lock() {
            Ok(()) => Ok(Some(file)),
            Err(fs::TryLockError::WouldBlock) => Ok(None),
            Err(fs::TryLockError::Error(e)) => Err(e),
        }
    }

    /// `None`, solange der Client nicht eingerichtet ist.
    pub fn load(&self) -> Result<Option<Config>, ConfigError> {
        match fs::read(self.0.join(CONFIG_FILE)) {
            Ok(bytes) => Ok(Some(serde_json::from_slice(&bytes)?)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    /// Prüft und speichert die Einstellungen. Wechseln Server oder Ordner,
    /// wird der alte Abgleichsstand verworfen: sonst hielte der Abgleich alle
    /// Dateien, die im neuen Ordner fehlen, für gelöscht und löschte sie auch
    /// auf dem Server.
    pub fn save(&self, config: &Config) -> Result<(), ConfigError> {
        self.validate(config)?;
        let previous = self.load()?;
        let target_changed = previous.as_ref().is_none_or(|old| {
            old.server_url != config.server_url || old.sync_root != config.sync_root
        });
        let vault_changed = previous
            .as_ref()
            .is_none_or(|old| old.server_url != config.server_url || old.vault != config.vault);
        if target_changed {
            remove_if_present(&self.state_file())?;
        }
        if vault_changed {
            remove_if_present(&self.vault_state_file())?;
        }
        let temp = self.0.join(format!("{CONFIG_FILE}.neu"));
        fs::write(&temp, serde_json::to_vec_pretty(config)?)?;
        fs::rename(&temp, self.0.join(CONFIG_FILE))?;
        Ok(())
    }

    /// Prüft, ohne zu speichern, damit der laufende Abgleich nur für gültige
    /// Einstellungen angehalten wird.
    pub fn validate(&self, config: &Config) -> Result<(), ConfigError> {
        // Zuerst anlegen, damit die Prüfung auf Verschachtelung echte Pfade vergleicht.
        fs::create_dir_all(&self.0)?;
        if !is_secure_url(&config.server_url) {
            return Err(ConfigError::InsecureUrl);
        }
        if config.device_name.trim().is_empty() {
            return Err(ConfigError::EmptyDeviceName);
        }
        if !config.sync_root.is_absolute() || !config.sync_root.is_dir() {
            return Err(ConfigError::InvalidRoot);
        }
        let root = config.sync_root.canonicalize()?;
        let app = self.0.canonicalize()?;
        if nested(&root, &app) {
            return Err(ConfigError::Overlap);
        }
        if let Some(vault) = &config.vault {
            // Lägen Tresor-Dateien im Sync-Ordner, gingen sie unverschlüsselt in die Ablage.
            if !vault.folder.is_absolute() || !vault.folder.is_dir() {
                return Err(ConfigError::InvalidVaultFolder);
            }
            let folder = vault.folder.canonicalize()?;
            if nested(&folder, &root) || nested(&folder, &app) {
                return Err(ConfigError::InvalidVaultFolder);
            }
        }
        Ok(())
    }
}

fn nested(a: &Path, b: &Path) -> bool {
    a.starts_with(b) || b.starts_with(a)
}

fn remove_if_present(file: &Path) -> io::Result<()> {
    match fs::remove_file(file) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Das Geräte-Token geht in jeder Anfrage mit, also nur verschlüsselt:
/// per https, oder per http über localhost bzw. Tailscale (WireGuard).
pub fn is_secure_url(raw: &str) -> bool {
    let Ok(url) = url::Url::parse(raw) else {
        return false;
    };
    // Zugangsdaten, Abfrage oder Anker gehören nicht in die Basis-Adresse.
    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return false;
    }
    match (url.scheme(), url.host()) {
        ("https", Some(_)) => true,
        ("http", Some(url::Host::Domain(name))) => name == "localhost" || name.ends_with(".ts.net"),
        ("http", Some(url::Host::Ipv4(ip))) => {
            // Tailscale vergibt Adressen aus 100.64.0.0/10.
            ip.is_loopback() || (ip.octets()[0] == 100 && ip.octets()[1] & 0xc0 == 64)
        }
        ("http", Some(url::Host::Ipv6(ip))) => ip.is_loopback(),
        _ => false,
    }
}

#[cfg(windows)]
fn platform_data_dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(PathBuf::from)
}

#[cfg(target_os = "macos")]
fn platform_data_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Library/Application Support"))
}

#[cfg(not(any(windows, target_os = "macos")))]
fn platform_data_dir() -> Option<PathBuf> {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> (tempfile::TempDir, AppDir, Config) {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("Drive");
        fs::create_dir(&root).unwrap();
        let app = AppDir::new(temp.path().join("app"));
        let config = Config {
            server_url: "https://drive.example".into(),
            sync_root: root,
            device_name: "PC".into(),
            files_on_demand: false,
            selected_folders: None,
            vault: None,
        };
        (temp, app, config)
    }

    #[test]
    fn saves_and_loads() {
        let (_temp, app, config) = setup();
        assert_eq!(app.load().unwrap(), None);
        app.save(&config).unwrap();
        assert_eq!(app.load().unwrap(), Some(config));
    }

    #[test]
    fn keeps_state_when_only_device_name_changes() {
        let (_temp, app, mut config) = setup();
        app.save(&config).unwrap();
        fs::write(app.state_file(), b"stand").unwrap();
        config.device_name = "Laptop".into();
        app.save(&config).unwrap();
        assert!(app.state_file().exists());
    }

    #[test]
    fn drops_state_when_folder_or_server_changes() {
        let (temp, app, mut config) = setup();
        app.save(&config).unwrap();

        fs::write(app.state_file(), b"stand").unwrap();
        config.sync_root = temp.path().join("Anderer");
        fs::create_dir(&config.sync_root).unwrap();
        app.save(&config).unwrap();
        assert!(!app.state_file().exists());

        fs::write(app.state_file(), b"stand").unwrap();
        config.server_url = "https://anderer.example".into();
        app.save(&config).unwrap();
        assert!(!app.state_file().exists());
    }

    #[test]
    fn only_one_client_at_a_time() {
        let (_temp, app, _) = setup();
        let first = app.lock().unwrap();
        assert!(first.is_some());
        assert!(app.lock().unwrap().is_none());
        drop(first);
        assert!(app.lock().unwrap().is_some());
    }

    #[test]
    fn rejects_unencrypted_server() {
        let (_temp, app, mut config) = setup();
        for url in [
            "http://drive.example",
            "ftp://x",
            "https://",
            "drive.example",
        ] {
            config.server_url = url.into();
            assert!(
                matches!(app.save(&config), Err(ConfigError::InsecureUrl)),
                "{url}"
            );
        }
        for url in [
            "http://localhost:8080",
            "http://127.0.0.1",
            "https://drive.example:8443",
        ] {
            config.server_url = url.into();
            app.save(&config).unwrap();
        }
    }

    #[test]
    fn rejects_missing_or_relative_folder() {
        let (temp, app, mut config) = setup();
        config.sync_root = temp.path().join("fehlt");
        assert!(matches!(app.save(&config), Err(ConfigError::InvalidRoot)));
        config.sync_root = PathBuf::from("Drive");
        assert!(matches!(app.save(&config), Err(ConfigError::InvalidRoot)));
    }

    #[test]
    fn rejects_nested_folders() {
        let (temp, _app, mut config) = setup();
        // Programmdaten im Sync-Ordner würden mit hochgeladen.
        let inside = AppDir::new(config.sync_root.join("app"));
        assert!(matches!(inside.save(&config), Err(ConfigError::Overlap)));
        // Sync-Ordner im Programmordner.
        let app = AppDir::new(temp.path().to_path_buf());
        assert!(matches!(app.save(&config), Err(ConfigError::Overlap)));
        config.device_name = " ".into();
        assert!(matches!(
            AppDir::new(temp.path().join("app")).save(&config),
            Err(ConfigError::EmptyDeviceName)
        ));
    }

    #[test]
    fn vault_folder_must_stay_outside_the_sync_folder() {
        let (temp, app, mut config) = setup();
        let vault = |folder: PathBuf| {
            Some(VaultConfig {
                id: "v1".into(),
                name: "Privat".into(),
                folder,
            })
        };
        // Im Sync-Ordner ginge der Klartext in die normale Ablage.
        let inside = config.sync_root.join("Tresor");
        fs::create_dir(&inside).unwrap();
        for folder in [
            inside,
            config.sync_root.clone(),
            temp.path().to_path_buf(),
            temp.path().join("fehlt"),
        ] {
            config.vault = vault(folder.clone());
            assert!(
                matches!(app.save(&config), Err(ConfigError::InvalidVaultFolder)),
                "{folder:?}"
            );
        }
        let outside = temp.path().join("Tresor");
        fs::create_dir(&outside).unwrap();
        config.vault = vault(outside);
        app.save(&config).unwrap();
    }

    #[test]
    fn drops_vault_state_only_when_the_vault_changes() {
        let (temp, app, mut config) = setup();
        let folder = temp.path().join("Tresor");
        fs::create_dir(&folder).unwrap();
        config.vault = Some(VaultConfig {
            id: "v1".into(),
            name: "Privat".into(),
            folder,
        });
        app.save(&config).unwrap();
        fs::write(app.vault_state_file(), b"stand").unwrap();
        fs::write(app.state_file(), b"stand").unwrap();

        config.device_name = "Laptop".into();
        app.save(&config).unwrap();
        assert!(app.vault_state_file().exists());

        config.vault = None;
        app.save(&config).unwrap();
        assert!(!app.vault_state_file().exists());
        assert!(app.state_file().exists());
    }
}
