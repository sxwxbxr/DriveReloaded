//! Lokaler Papierkorb: Was der Abgleich im Sync-Ordner löscht, liegt hier noch eine Weile,
//! wie im Papierkorb des Servers.

use std::fs;
use std::io;
use std::path::Path;
use std::time::{Duration, SystemTime};

/// So lange wie auf dem Server (Seya, 30 Tage).
pub const KEEP: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// Löscht Dateien, die seit mehr als `keep` im Papierkorb liegen, und danach leere Ordner.
/// Das Alter ist die Änderungszeit, die [`mark_deleted_now`] beim Hineinlegen setzt.
pub fn purge(dir: &Path, keep: Duration, now: SystemTime) -> io::Result<()> {
    match purge_inside(dir, keep, now) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other.map(drop),
    }
}

/// Gibt zurück, ob `dir` danach leer ist.
fn purge_inside(dir: &Path, keep: Duration, now: SystemTime) -> io::Result<bool> {
    let mut empty = true;
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let kind = entry.file_type()?;
        let gone = if kind.is_dir() {
            purge_inside(&path, keep, now)? && fs::remove_dir(&path).is_ok()
        } else {
            let modified = entry.metadata()?.modified()?;
            let expired = now.duration_since(modified).is_ok_and(|age| age > keep);
            expired && fs::remove_file(&path).is_ok()
        };
        empty &= gone;
    }
    Ok(empty)
}

/// Startet die Frist: Umbenennen behält die alte Änderungszeit, die Datei soll aber ab jetzt zählen.
pub fn mark_deleted_now(file: &Path) -> io::Result<()> {
    fs::File::options()
        .write(true)
        .open(file)?
        .set_modified(SystemTime::now())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removes_only_expired_files_and_empty_folders() {
        let temp = tempfile::tempdir().unwrap();
        let trash = temp.path().join("Papierkorb");
        fs::create_dir_all(trash.join("alt/leer")).unwrap();
        fs::create_dir_all(trash.join("neu")).unwrap();
        fs::write(trash.join("alt/a.txt"), "a").unwrap();
        fs::write(trash.join("neu/b.txt"), "b").unwrap();
        let in_40_days = SystemTime::now() + Duration::from_secs(40 * 24 * 60 * 60);
        // b.txt kam erst später in den Papierkorb.
        fs::File::options()
            .write(true)
            .open(trash.join("neu/b.txt"))
            .unwrap()
            .set_modified(in_40_days - Duration::from_secs(24 * 60 * 60))
            .unwrap();

        purge(&trash, KEEP, in_40_days).unwrap();

        assert!(!trash.join("alt").exists());
        assert!(trash.join("neu/b.txt").exists());
        purge(&temp.path().join("fehlt"), KEEP, in_40_days).unwrap();
    }

    #[test]
    fn deleting_starts_the_period() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("a.txt");
        fs::write(&file, "a").unwrap();
        let long_ago = SystemTime::now() - Duration::from_secs(365 * 24 * 60 * 60);
        fs::File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(long_ago)
            .unwrap();

        mark_deleted_now(&file).unwrap();
        purge(temp.path(), KEEP, SystemTime::now()).unwrap();

        assert!(file.exists());
    }
}
