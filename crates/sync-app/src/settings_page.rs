//! Inhalt des Einstellungsfensters: Startwerte hinein, Anfragen heraus.

use serde::{Deserialize, Serialize};

use crate::config::Config;

const PAGE: &str = include_str!("einstellungen.html");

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
}

impl StartValues {
    pub fn new(config: Option<&Config>, default_device_name: String, autostart: bool) -> Self {
        Self {
            server_url: config.map(|c| c.server_url.clone()).unwrap_or_default(),
            device_name: config.map_or(default_device_name, |c| c.device_name.clone()),
            sync_root: config
                .map(|c| c.sync_root.to_string_lossy().into_owned())
                .unwrap_or_default(),
            autostart,
            has_token: config.is_some(),
            files_on_demand: config.is_some_and(|c| c.files_on_demand),
            on_demand_supported: cfg!(windows),
        }
    }
}

/// Nachrichten der Seite an die App.
#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(tag = "aktion", rename_all = "lowercase")]
pub enum Request {
    Ordner,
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
}

pub fn page(start: &StartValues) -> serde_json::Result<String> {
    Ok(PAGE.replace("/*START*/", &script_literal(start)?))
}

/// JSON, das auch innerhalb von `<script>` nichts beenden kann (`</script>`).
pub fn script_literal(value: &impl Serialize) -> serde_json::Result<String> {
    Ok(serde_json::to_string(value)?.replace('<', "\\u003c"))
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert!(serde_json::from_str::<Request>(r#"{"aktion":"loeschen"}"#).is_err());
    }
}
