//! Inhalt des Einstellungsfensters: Startwerte hinein, Anfragen heraus.

use serde::{Deserialize, Serialize};

use crate::config::{Config, VaultConfig};

const PAGE: &str = include_str!("einstellungen.html");
/// Vorschlag bei der ersten Einrichtung; eigene Server trägt man selbst ein.
const DEFAULT_SERVER: &str = "https://drive.sweber.dev";

/// Was das Formular beim Öffnen zeigt.
#[derive(Serialize)]
pub struct StartValues {
    pub server_url: String,
    pub device_name: String,
    pub sync_root: String,
    pub autostart: bool,
    pub has_token: bool,
    pub files_on_demand: bool,
    /// Nur unter Windows gibt es Platzhalter.
    pub on_demand_supported: bool,
    pub selected_folders: Option<Vec<String>>,
    /// Ordnerwahl ersetzt auf dem Mac die Platzhalter.
    pub folders_supported: bool,
    pub vault: Option<VaultConfig>,
    /// Der Schlüssel liegt schon im Schlüsselbund, die Passphrase ist dann nicht nötig.
    pub vault_unlocked: bool,
}

impl StartValues {
    pub fn new(
        config: Option<&Config>,
        default_device_name: String,
        autostart: bool,
        vault_unlocked: bool,
    ) -> Self {
        Self {
            server_url: config.map_or_else(|| DEFAULT_SERVER.into(), |c| c.server_url.clone()),
            device_name: config.map_or(default_device_name, |c| c.device_name.clone()),
            sync_root: config
                .map(|c| c.sync_root.to_string_lossy().into_owned())
                .unwrap_or_default(),
            autostart,
            has_token: config.is_some(),
            files_on_demand: config.is_some_and(|c| c.files_on_demand),
            on_demand_supported: cfg!(windows),
            selected_folders: config.and_then(|c| c.selected_folders.clone()),
            folders_supported: cfg!(target_os = "macos"),
            vault: config.and_then(|c| c.vault.clone()),
            vault_unlocked,
        }
    }
}

/// Nachrichten der Seite an die App.
#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(tag = "aktion", rename_all = "lowercase")]
pub enum Request {
    Ordner,
    /// Ordner auf dem Server zur Auswahl; leeres Token heisst das gespeicherte.
    Serverordner {
        server_url: String,
        token: String,
    },
    /// Tresore auf dem Server zur Auswahl, wie `Serverordner`.
    Tresore {
        server_url: String,
        token: String,
    },
    Tresorordner,
    Speichern(Form),
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
pub struct Form {
    pub server_url: String,
    /// Leer heisst: das gespeicherte Token behalten.
    pub token: String,
    pub device_name: String,
    pub sync_root: String,
    pub autostart: bool,
    #[serde(default)]
    pub files_on_demand: bool,
    #[serde(default)]
    pub selected_folders: Option<Vec<String>>,
    #[serde(default)]
    pub vault: Option<VaultForm>,
}

/// Eintrag der Tresor-Auswahl im Fenster.
#[derive(Debug, Serialize)]
pub struct VaultChoice {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
pub struct VaultForm {
    pub id: String,
    pub name: String,
    pub folder: String,
    /// Passphrase oder Wiederherstellungsschlüssel; leer heisst: gespeicherten Schlüssel behalten.
    #[serde(default)]
    pub secret: String,
}

pub fn page(start: &StartValues) -> serde_json::Result<String> {
    Ok(PAGE.replace("/*START*/", &script_literal(start)?))
}

/// JSON, das auch innerhalb von `<script>` nichts beenden kann (`</script>`).
pub fn script_literal(value: &(impl Serialize + ?Sized)) -> serde_json::Result<String> {
    Ok(serde_json::to_string(value)?.replace('<', "\\u003c"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_setup_suggests_the_own_server() {
        let start = StartValues::new(None, "PC".into(), false, false);
        assert_eq!(start.server_url, DEFAULT_SERVER);
        assert!(crate::config::is_secure_url(&start.server_url));
    }

    #[test]
    fn start_values_cannot_break_out_of_the_script() {
        let start = StartValues {
            server_url: "</script><script>alert(1)</script>".into(),
            device_name: "PC".into(),
            sync_root: String::new(),
            autostart: false,
            has_token: false,
            files_on_demand: false,
            on_demand_supported: false,
            selected_folders: None,
            folders_supported: false,
            vault: None,
            vault_unlocked: false,
        };
        let html = page(&start).unwrap();
        assert_eq!(html.matches("</script>").count(), 1);
        assert!(html.contains(r#""server_url":"\u003c/script>"#));
    }

    #[test]
    fn parses_requests_from_the_page() {
        let save = r#"{"aktion":"speichern","server_url":"https://x","token":"","device_name":"PC","sync_root":"C:\\Drive","autostart":true,"files_on_demand":true}"#;
        match serde_json::from_str::<Request>(save).unwrap() {
            Request::Speichern(form) => {
                assert_eq!(form.sync_root, r"C:\Drive");
                assert!(form.autostart);
                assert!(form.files_on_demand);
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(
            serde_json::from_str::<Request>(r#"{"aktion":"ordner"}"#).unwrap(),
            Request::Ordner
        );
        let with_folders = r#"{"aktion":"speichern","server_url":"https://x","token":"","device_name":"Mac","sync_root":"/Drive","autostart":false,"selected_folders":["Arbeit"]}"#;
        match serde_json::from_str::<Request>(with_folders).unwrap() {
            Request::Speichern(form) => {
                assert_eq!(form.selected_folders, Some(vec!["Arbeit".into()]))
            }
            other => panic!("{other:?}"),
        }
        assert!(serde_json::from_str::<Request>(r#"{"aktion":"loeschen"}"#).is_err());
        let with_vault = r#"{"aktion":"speichern","server_url":"https://x","token":"","device_name":"PC","sync_root":"/Drive","autostart":false,"vault":{"id":"v1","name":"Privat","folder":"/Tresor","secret":"geheim"}}"#;
        match serde_json::from_str::<Request>(with_vault).unwrap() {
            Request::Speichern(form) => assert_eq!(
                form.vault,
                Some(VaultForm {
                    id: "v1".into(),
                    name: "Privat".into(),
                    folder: "/Tresor".into(),
                    secret: "geheim".into(),
                })
            ),
            other => panic!("{other:?}"),
        }
    }
}
