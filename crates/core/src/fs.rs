use std::io;
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct Entry {
    /// Stabil über Umbenennen/Verschieben; vergibt der Store, hier leer.
    pub id: String,
    /// Relativ zur Ablage; setzt der Store, hier leer.
    pub path: String,
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    /// Sekunden seit 1970, UTC
    pub modified: u64,
    /// Ändert sich mit jeder Änderung des Inhalts, auch bei Änderungen über Samba.
    pub rev: String,
    /// Bei Ordnern `None`.
    pub mime: Option<String>,
    /// Inode auf der Platte: erkennt, ob am selben Pfad inzwischen eine andere Datei liegt (z. B. über Samba).
    #[serde(skip)]
    pub ino: Option<u64>,
    /// BLAKE3 (Hex); setzt der Store, wenn bekannt und zur aktuellen rev passend.
    pub blake3: Option<String>,
}

/// Eintrag aus den Metadaten der Datei; `id` und `path` bleiben leer.
#[cfg(unix)]
fn ino(meta: &std::fs::Metadata) -> Option<u64> {
    use std::os::unix::fs::MetadataExt;
    Some(meta.ino())
}

// shortcut: unter Windows (nur Entwicklung) keine Identitätsprüfung; der Pi läuft unter Linux
#[cfg(not(unix))]
fn ino(_: &std::fs::Metadata) -> Option<u64> {
    None
}

pub fn entry(path: &Path, name: String) -> io::Result<Entry> {
    let meta = std::fs::metadata(path)?;
    let since_epoch = meta
        .modified()?
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let size = if meta.is_dir() { 0 } else { meta.len() };
    let mime = (!meta.is_dir()).then(|| {
        mime_guess::from_path(&name)
            .first_raw()
            .unwrap_or("application/octet-stream")
            .to_owned()
    });
    Ok(Entry {
        id: String::new(),
        path: String::new(),
        is_dir: meta.is_dir(),
        size,
        modified: since_epoch.as_secs(),
        // shortcut: rev aus mtime (ns) und Grösse statt Inhalts-Hash; reicht, weil jedes Schreiben eine neue Datei per rename einsetzt
        rev: format!("{:x}-{size:x}", since_epoch.as_nanos()),
        mime,
        blake3: None,
        ino: ino(&meta),
        name,
    })
}

/// Löst einen vom Client gelieferten relativen Pfad unterhalb von `root` auf.
/// Vertrauensgrenze: lehnt absolute Pfade, `..` und Symlinks ab, die aus `root` herausführen.
pub fn resolve(root: &Path, rel: &str) -> io::Result<PathBuf> {
    let denied = || {
        io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Pfad ausserhalb des Datenordners",
        )
    };
    let mut path = root.to_path_buf();
    for c in Path::new(rel).components() {
        match c {
            Component::Normal(part) => path.push(part),
            Component::CurDir => {}
            _ => return Err(denied()),
        }
    }
    let real = path.canonicalize()?;
    if !real.starts_with(root.canonicalize()?) {
        return Err(denied());
    }
    Ok(real)
}

pub fn list(dir: &Path) -> io::Result<Vec<Entry>> {
    let mut out = Vec::new();
    for item in std::fs::read_dir(dir)? {
        let item = item?;
        out.push(entry(
            &item.path(),
            item.file_name().to_string_lossy().into_owned(),
        )?);
    }
    // Ordner zuerst, dann nach Name, wie in Drive
    out.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Ok(out)
}

/// Alle Dateien und Ordner unter `root` als (relativer Pfad mit `/`, Name, ist Ordner).
/// Ordner kommen vor ihrem Inhalt. Symlinks werden übersprungen, damit nichts ausserhalb der Ablage auftaucht.
// shortcut: läuft bei jeder Suche über die ganze Ablage; reicht für einige zehntausend Dateien, danach Index in SQLite
/// `strict`: jeder Lesefehler wird zum Fehler (für den Vollstand, aus dem Clients Löschungen ableiten).
/// Sonst werden nicht lesbare Unterordner und Einträge übersprungen (für Suche und Zuletzt).
pub fn walk(root: &Path, strict: bool) -> io::Result<Vec<(String, String, bool)>> {
    let mut out = Vec::new();
    let mut stack = vec![(root.to_path_buf(), String::new())];
    while let Some((dir, rel)) = stack.pop() {
        let items = match std::fs::read_dir(&dir) {
            Ok(items) => items,
            // ein nicht lesbarer Unterordner (z. B. fremde Rechte über Samba) soll nicht die ganze Suche kippen
            Err(_) if !strict && !rel.is_empty() => continue,
            Err(e) => return Err(e),
        };
        for item in items {
            let (item, kind) = match item.and_then(|i| i.file_type().map(|k| (i, k))) {
                Ok(found) => found,
                Err(e) if strict => return Err(e),
                Err(_) => continue,
            };
            let name = item.file_name().to_string_lossy().into_owned();
            let child = if rel.is_empty() {
                name.clone()
            } else {
                format!("{rel}/{name}")
            };
            if kind.is_dir() {
                out.push((child.clone(), name, true));
                stack.push((item.path(), child));
            } else if kind.is_file() {
                out.push((child, name, false));
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_root(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("dr-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("Ordner")).unwrap();
        std::fs::write(root.join("b.txt"), "hallo").unwrap();
        root
    }

    #[test]
    fn resolve_rejects_escapes() {
        let root = tmp_root("resolve");
        assert!(resolve(&root, "").is_ok());
        assert!(resolve(&root, "Ordner").is_ok());
        assert!(resolve(&root, "./b.txt").is_ok());
        assert_eq!(
            resolve(&root, "../").unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
        assert_eq!(
            resolve(&root, "Ordner/../../x").unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
        let abs = if cfg!(windows) { "C:\\Windows" } else { "/etc" };
        assert_eq!(
            resolve(&root, abs).unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
        assert_eq!(
            resolve(&root, "fehlt").unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
    }

    #[test]
    fn list_puts_folders_first() {
        let root = tmp_root("list");
        let entries = list(&root).unwrap();
        let names: Vec<_> = entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["Ordner", "b.txt"]);
        assert_eq!(entries[1].size, 5);
    }
}
