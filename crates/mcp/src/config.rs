//! Einstellungen aus Umgebungsvariablen.

use crate::policy::Scope;

#[derive(Debug, Clone)]
pub struct Config {
    /// Adresse des DriveReloaded-Servers, z. B. `http://127.0.0.1:8080`.
    pub api_url: String,
    /// Zugangstoken des Nutzers für die REST-API.
    pub api_token: Option<String>,
    pub scope: Scope,
    /// Ordner auf oberster Ebene, die über MCP nie erreichbar sind.
    pub vault_folders: Vec<String>,
    /// Gesetzt: Fernzugriff per HTTP unter `/mcp` statt stdio, z. B. `127.0.0.1:8090`.
    pub bind: Option<String>,
    /// Hostname aus `DR_ORIGIN`, unter dem der Fernzugriff öffentlich erreichbar ist.
    pub public_host: Option<String>,
    /// `DR_ORIGIN` ohne `/` am Ende, Basis für die OAuth-Metadaten.
    pub origin: Option<String>,
}

impl Config {
    pub fn from_env() -> Result<Self, String> {
        Self::from_lookup(|key| std::env::var(key).ok())
    }

    fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Result<Self, String> {
        Ok(Self {
            api_url: get("DR_API_URL").unwrap_or_else(|| "http://127.0.0.1:8080".into()),
            api_token: get("DR_API_TOKEN").filter(|t| !t.is_empty()),
            scope: get("DR_MCP_SCOPE").as_deref().unwrap_or("read").parse()?,
            vault_folders: get("DR_MCP_VAULT_FOLDERS")
                .unwrap_or_else(|| "Tresor".into())
                .split(',')
                .map(str::to_owned)
                .collect(),
            bind: get("DR_MCP_BIND").filter(|b| !b.is_empty()),
            public_host: get("DR_ORIGIN").as_deref().and_then(host_of),
            origin: get("DR_ORIGIN")
                .map(|o| o.trim_end_matches('/').to_owned())
                .filter(|o| !o.is_empty()),
        })
    }
}

/// `https://drive.sweber.dev/` → `drive.sweber.dev`
fn host_of(origin: &str) -> Option<String> {
    let rest = origin.split_once("://").map_or(origin, |(_, rest)| rest);
    let host = rest.split('/').next()?;
    (!host.is_empty()).then(|| host.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_read_only_with_vault() {
        let config = Config::from_lookup(|_| None).unwrap();
        assert_eq!(config.scope, Scope::Read);
        assert_eq!(config.vault_folders, ["Tresor"]);
        assert_eq!(config.api_token, None);
    }

    #[test]
    fn reads_values_and_rejects_unknown_scope() {
        let config = Config::from_lookup(|key| match key {
            "DR_MCP_SCOPE" => Some("write".into()),
            "DR_MCP_VAULT_FOLDERS" => Some("Tresor,Privat".into()),
            _ => None,
        })
        .unwrap();
        assert_eq!(config.scope, Scope::ReadWrite);
        assert_eq!(config.vault_folders, ["Tresor", "Privat"]);
        assert!(Config::from_lookup(|k| (k == "DR_MCP_SCOPE").then(|| "root".into())).is_err());
    }

    #[test]
    fn remote_settings() {
        let config = Config::from_lookup(|key| match key {
            "DR_MCP_BIND" => Some("127.0.0.1:8090".into()),
            "DR_ORIGIN" => Some("https://drive.sweber.dev/".into()),
            _ => None,
        })
        .unwrap();
        assert_eq!(config.bind.as_deref(), Some("127.0.0.1:8090"));
        assert_eq!(config.public_host.as_deref(), Some("drive.sweber.dev"));
        assert_eq!(config.origin.as_deref(), Some("https://drive.sweber.dev"));
        assert_eq!(
            host_of("http://localhost:8080"),
            Some("localhost:8080".into())
        );
        assert_eq!(host_of("https://"), None);
    }
}
