//! Pfade relativ zum Sync-Ordner, plattformunabhängig mit `/` getrennt.

use std::fmt;
use std::path::{Component, Path, PathBuf};

#[derive(Debug, thiserror::Error)]
#[error("ungültiger Pfad: {0:?}")]
pub struct InvalidPath(pub String);

/// Ein geprüfter, relativer Pfad innerhalb des Sync-Ordners.
///
/// Invariante: nicht leer, Teile mit `/` getrennt, kein Teil ist leer, `.`
/// oder `..`, und kein Teil enthält `\`, `:` oder NUL. So kann ein Pfad vom
/// Server nie aus dem Sync-Ordner herausführen.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SyncPath(String);

impl SyncPath {
    pub fn new(raw: impl Into<String>) -> Result<Self, InvalidPath> {
        let raw = raw.into();
        let valid = !raw.is_empty() && raw.split('/').all(is_valid_component);
        if valid {
            Ok(Self(raw))
        } else {
            Err(InvalidPath(raw))
        }
    }

    /// Wandelt einen Pfad unterhalb von `root` um.
    pub fn from_local(root: &Path, local: &Path) -> Result<Self, InvalidPath> {
        let invalid = || InvalidPath(local.display().to_string());
        let relative = local.strip_prefix(root).map_err(|_| invalid())?;
        let mut parts = Vec::new();
        for component in relative.components() {
            match component {
                Component::Normal(part) => parts.push(part.to_str().ok_or_else(invalid)?),
                _ => return Err(invalid()),
            }
        }
        Self::new(parts.join("/"))
    }

    pub fn to_local(&self, root: &Path) -> PathBuf {
        self.0
            .split('/')
            .fold(root.to_path_buf(), |path, part| path.join(part))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Liegt in einem fremden Bereich der Ablage: `@…` (Bibliotheken) oder
    /// `~<Besitzer>/…` (mit mir geteilt). Der Server nimmt dort keine
    /// Schreibzugriffe an, der Sync-Client gleicht sie nicht ab.
    pub fn is_reserved(&self) -> bool {
        let top = self.0.split('/').next().unwrap_or_default();
        top.starts_with('@') || top.starts_with('~')
    }

    /// Ein Teil des Pfads wird lokal nie eingelesen (Sperr- und
    /// Systemdateien). Abgeglichen würde er sonst als lokal gelöscht.
    pub fn is_ignored(&self) -> bool {
        self.0.split('/').any(crate::ignore::is_ignored)
    }

    /// Letzter Teil des Pfads, also der Datei- oder Ordnername.
    pub fn file_name(&self) -> &str {
        self.0.rsplit('/').next().unwrap_or(&self.0)
    }

    /// Ersetzt den Dateinamen und behält den Ordner.
    pub fn with_file_name(&self, name: &str) -> Result<Self, InvalidPath> {
        match self.0.rsplit_once('/') {
            Some((parent, _)) => Self::new(format!("{parent}/{name}")),
            None => Self::new(name),
        }
    }
}

/// `:` ist ausgeschlossen, weil `C:` unter Windows als Laufwerk gilt und
/// `PathBuf::join` dann den Sync-Ordner verwirft (auch NTFS-Datenströme wie
/// `a.txt:x` nutzen `:`). So verhält sich der Kern auf allen Systemen gleich.
fn is_valid_component(part: &str) -> bool {
    !part.is_empty() && part != "." && part != ".." && !part.contains(['\\', '\0', ':'])
}

impl fmt::Display for SyncPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_nested_relative_paths() {
        assert_eq!(
            SyncPath::new("Ordner/Bericht.docx").unwrap().as_str(),
            "Ordner/Bericht.docx"
        );
    }

    #[test]
    fn rejects_paths_that_could_escape_the_root() {
        for raw in [
            "C:/Windows",
            "a/C:",
            "a.txt:stream",
            "",
            "/etc/passwd",
            "a//b",
            "../x",
            "a/../b",
            "./a",
            "a\\..\\b",
            "a/",
        ] {
            assert!(
                SyncPath::new(raw).is_err(),
                "{raw:?} hätte abgelehnt werden müssen"
            );
        }
    }

    #[test]
    fn round_trips_through_local_paths() {
        let root = Path::new("sync-root");
        let path = SyncPath::new("a/b/c.txt").unwrap();
        let local = path.to_local(root);
        assert_eq!(SyncPath::from_local(root, &local).unwrap(), path);
    }

    #[test]
    fn libraries_and_shared_areas_are_reserved_only_at_the_top() {
        for raw in ["@", "@/Filme/a.mkv", "~anna/Urlaub/b.jpg"] {
            assert!(SyncPath::new(raw).unwrap().is_reserved(), "{raw}");
        }
        for raw in ["a.txt", "Ordner/@x", "Ordner/~y.txt", "a@b.txt"] {
            assert!(!SyncPath::new(raw).unwrap().is_reserved(), "{raw}");
        }
    }

    #[test]
    fn replaces_only_the_file_name() {
        let path = SyncPath::new("a/b.txt").unwrap();
        assert_eq!(path.with_file_name("c.txt").unwrap().as_str(), "a/c.txt");
        assert_eq!(
            SyncPath::new("b.txt")
                .unwrap()
                .with_file_name("c.txt")
                .unwrap()
                .as_str(),
            "c.txt"
        );
    }
}
