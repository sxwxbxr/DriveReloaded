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
        })
    }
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
}
