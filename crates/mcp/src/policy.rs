//! Was ein KI-Client darf: Pfade prüfen, Tresor ausblenden, Schreibrechte.
//!
//! Der Server prüft dieselben Regeln noch einmal. Diese Schicht sorgt dafür,
//! dass ein KI-Client Tresor-Bereiche gar nicht erst sieht und dass ein
//! Lese-Token keine Schreibwerkzeuge angeboten bekommt.

use std::fmt;

/// Umfang eines KI-Zugangs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Read,
    ReadWrite,
}

impl std::str::FromStr for Scope {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.trim().to_ascii_lowercase().as_str() {
            "read" => Ok(Self::Read),
            "write" | "readwrite" => Ok(Self::ReadWrite),
            other => Err(format!(
                "unbekannter Scope `{other}`, erlaubt sind read und write"
            )),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Denied {
    InvalidPath(String),
    Vault,
    ReadOnly,
    ForeignArea,
}

impl fmt::Display for Denied {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidPath(reason) => write!(f, "ungültiger Pfad: {reason}"),
            Self::Vault => f.write_str("dieser Bereich ist für KI-Zugriff gesperrt"),
            Self::ReadOnly => f.write_str("dieser Zugang darf nur lesen"),
            Self::ForeignArea => {
                f.write_str("Bibliotheken (@…) und Geteiltes (~…) sind über KI-Zugriff nur lesbar")
            }
        }
    }
}

/// Ein geprüfter, normalisierter Pfad relativ zur Wurzel des Nutzers (`""` = Wurzel).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DrivePath(String);

impl DrivePath {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn is_root(&self) -> bool {
        self.0.is_empty()
    }

    /// Hängt einen Namen aus einer Ordnerliste an.
    pub fn join(&self, name: &str) -> DrivePath {
        if self.is_root() {
            DrivePath(name.to_owned())
        } else {
            DrivePath(format!("{}/{name}", self.0))
        }
    }

    /// Elternordner; `None` für die Wurzel.
    pub fn parent(&self) -> Option<DrivePath> {
        if self.is_root() {
            return None;
        }
        let parent = self.0.rsplit_once('/').map_or("", |(parent, _)| parent);
        Some(DrivePath(parent.to_owned()))
    }

    fn first_segment(&self) -> &str {
        self.0.split('/').next().unwrap_or_default()
    }
}

impl fmt::Display for DrivePath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(if self.is_root() { "/" } else { &self.0 })
    }
}

#[derive(Debug, Clone)]
pub struct Policy {
    scope: Scope,
    vault_folders: Vec<String>,
}

impl Policy {
    /// `vault_folders`: Ordner auf oberster Ebene, die nie über MCP erreichbar sind.
    pub fn new(scope: Scope, vault_folders: impl IntoIterator<Item = String>) -> Self {
        let vault_folders = vault_folders
            .into_iter()
            .map(|name| name.trim().to_lowercase())
            .filter(|n| !n.is_empty())
            .collect();
        Self {
            scope,
            vault_folders,
        }
    }

    pub fn scope(&self) -> Scope {
        self.scope
    }

    /// Prüft einen Pfad für lesenden Zugriff.
    pub fn readable(&self, raw: &str) -> Result<DrivePath, Denied> {
        let path = normalize(raw)?;
        if self.is_vault(&path) {
            return Err(Denied::Vault);
        }
        Ok(path)
    }

    /// Prüft einen Pfad für schreibenden Zugriff. Die Wurzel selbst ist nie schreibbar.
    pub fn writable(&self, raw: &str) -> Result<DrivePath, Denied> {
        if self.scope == Scope::Read {
            return Err(Denied::ReadOnly);
        }
        let path = self.readable(raw)?;
        if path.is_root() {
            return Err(Denied::InvalidPath(
                "die Wurzel kann nicht verändert werden".into(),
            ));
        }
        if path.first_segment().starts_with(['@', '~']) {
            return Err(Denied::ForeignArea);
        }
        Ok(path)
    }

    /// Ob ein Pfad in Listen erscheinen darf. Blendet Tresor-Bereiche aus.
    pub fn is_visible(&self, path: &DrivePath) -> bool {
        !self.is_vault(path)
    }

    fn is_vault(&self, path: &DrivePath) -> bool {
        !path.is_root()
            && self
                .vault_folders
                .contains(&path.first_segment().to_lowercase())
    }
}

fn normalize(raw: &str) -> Result<DrivePath, Denied> {
    let mut segments = Vec::new();
    for segment in raw.split(['/', '\\']) {
        match segment {
            "" | "." => {}
            ".." => return Err(Denied::InvalidPath("`..` ist nicht erlaubt".into())),
            s if s.contains(':') || s.chars().any(char::is_control) => {
                return Err(Denied::InvalidPath(format!(
                    "unzulässiges Zeichen in `{s}`"
                )));
            }
            s => segments.push(s),
        }
    }
    Ok(DrivePath(segments.join("/")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy(scope: Scope) -> Policy {
        Policy::new(scope, ["Tresor".to_owned()])
    }

    #[test]
    fn normalizes_slashes_and_dots() {
        let p = policy(Scope::Read);
        assert_eq!(
            p.readable("/Fotos//2024/./a.jpg").unwrap().as_str(),
            "Fotos/2024/a.jpg"
        );
        assert_eq!(p.readable("Fotos\\a.jpg").unwrap().as_str(), "Fotos/a.jpg");
        assert!(p.readable("/").unwrap().is_root());
    }

    #[test]
    fn rejects_escapes_and_drive_letters() {
        let p = policy(Scope::Read);
        assert!(matches!(p.readable("../etc"), Err(Denied::InvalidPath(_))));
        assert!(matches!(
            p.readable("a/../../b"),
            Err(Denied::InvalidPath(_))
        ));
        assert!(matches!(
            p.readable("C:/Windows"),
            Err(Denied::InvalidPath(_))
        ));
    }

    #[test]
    fn vault_is_blocked_case_insensitive() {
        let p = policy(Scope::ReadWrite);
        assert_eq!(p.readable("Tresor"), Err(Denied::Vault));
        assert_eq!(p.readable("/tresor/geheim.txt"), Err(Denied::Vault));
        assert_eq!(p.writable("TRESOR/x"), Err(Denied::Vault));
        assert!(
            p.readable("Fotos/Tresor").is_ok(),
            "nur die oberste Ebene ist Tresor"
        );
    }

    #[test]
    fn vault_is_hidden_only_at_top_level() {
        let p = policy(Scope::Read);
        assert!(!p.is_visible(&p.readable("").unwrap().join("Tresor")));
        assert!(p.is_visible(&p.readable("Fotos/Tresor").unwrap()));
    }

    #[test]
    fn read_scope_cannot_write() {
        assert_eq!(policy(Scope::Read).writable("a.txt"), Err(Denied::ReadOnly));
        assert!(policy(Scope::ReadWrite).writable("a.txt").is_ok());
        assert!(matches!(
            policy(Scope::ReadWrite).writable("/"),
            Err(Denied::InvalidPath(_))
        ));
    }

    #[test]
    fn parent_of_nested_top_level_and_root() {
        let p = policy(Scope::Read);
        assert_eq!(
            p.readable("a/b/c.txt").unwrap().parent().unwrap().as_str(),
            "a/b"
        );
        assert!(p.readable("c.txt").unwrap().parent().unwrap().is_root());
        assert!(p.readable("").unwrap().parent().is_none());
    }

    #[test]
    fn libraries_and_shared_are_read_only() {
        let p = policy(Scope::ReadWrite);
        assert!(p.readable("@Familie/Fotos").is_ok());
        assert!(p.readable("~anna/Urlaub/a.jpg").is_ok());
        assert_eq!(p.writable("@Familie/x.txt"), Err(Denied::ForeignArea));
        assert_eq!(p.writable("~anna/Urlaub"), Err(Denied::ForeignArea));
        assert!(p.writable("Ordner/@notiz.txt").is_ok());
    }

    #[test]
    fn parses_scope() {
        assert_eq!("read".parse(), Ok(Scope::Read));
        assert_eq!(" Write ".parse(), Ok(Scope::ReadWrite));
        assert!("admin".parse::<Scope>().is_err());
    }
}
