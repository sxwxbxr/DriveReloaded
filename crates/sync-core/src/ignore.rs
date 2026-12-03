//! Dateien, die nie abgeglichen werden.

/// Präfix für Zwischendateien des Clients. Sie entstehen beim Herunterladen
/// und werden erst nach vollständigem Schreiben umbenannt.
pub const TEMP_PREFIX: &str = ".drsync-";

const IGNORED_NAMES: &[&str] = &["Thumbs.db", "desktop.ini", ".DS_Store"];
const IGNORED_PREFIXES: &[&str] = &[TEMP_PREFIX, "~$", ".~lock."];

/// Sperr- und Systemdateien von Office, Windows und macOS sowie eigene
/// Zwischendateien.
pub fn is_ignored(file_name: &str) -> bool {
    IGNORED_NAMES.contains(&file_name)
        || IGNORED_PREFIXES
            .iter()
            .any(|prefix| file_name.starts_with(prefix))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignores_lock_and_system_files() {
        for name in [
            "~$Bericht.docx",
            ".~lock.Tabelle.ods#",
            "Thumbs.db",
            ".DS_Store",
            ".drsync-123",
        ] {
            assert!(is_ignored(name), "{name}");
        }
        assert!(!is_ignored("Bericht.docx"));
    }
}
