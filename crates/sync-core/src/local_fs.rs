//! Schreibzugriffe im Sync-Ordner, die nie aus ihm herausführen.

use std::io;
use std::path::{Path, PathBuf};

use crate::path::SyncPath;

/// Lokaler Pfad für `path`, nachdem geprüft ist, dass jeder Ordner auf dem
/// Weg ein echter Ordner ist. Ein Symlink oder eine Verknüpfung (Junction)
/// im Sync-Ordner könnte sonst Dateien vom Server nach außerhalb lenken.
/// Mit `create` werden fehlende Ordner angelegt.
pub fn checked_target(root: &Path, path: &SyncPath, create: bool) -> io::Result<PathBuf> {
    let mut dir = root.to_path_buf();
    let parts: Vec<&str> = path.as_str().split('/').collect();
    let (file_name, parents) = parts.split_last().expect("SyncPath ist nie leer");
    for part in parents {
        dir.push(part);
        match std::fs::symlink_metadata(&dir) {
            Ok(meta) if meta.file_type().is_symlink() => return Err(not_a_real_dir(&dir)),
            Ok(meta) if !meta.is_dir() => return Err(not_a_real_dir(&dir)),
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound && create => create_dir(&dir)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    Ok(dir.join(file_name))
}

fn create_dir(dir: &Path) -> io::Result<()> {
    match std::fs::create_dir(dir) {
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        result => result,
    }
}

fn not_a_real_dir(dir: &Path) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        format!("{} ist kein echter Ordner", dir.display()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(raw: &str) -> SyncPath {
        SyncPath::new(raw).unwrap()
    }

    #[test]
    fn creates_missing_folders() {
        let root = tempfile::tempdir().unwrap();
        let target = checked_target(root.path(), &path("a/b/c.txt"), true).unwrap();
        assert_eq!(target, root.path().join("a").join("b").join("c.txt"));
        assert!(root.path().join("a/b").is_dir());
    }

    #[test]
    fn rejects_a_file_in_place_of_a_folder() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("a"), "x").unwrap();
        assert!(checked_target(root.path(), &path("a/c.txt"), true).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn refuses_to_follow_symlinked_folders() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(outside.path(), root.path().join("link")).unwrap();

        let error = checked_target(root.path(), &path("link/neu.txt"), true).unwrap_err();

        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    }
}
