//! Protokoll als Datei im Programmordner, damit man es bei Problemen
//! einfach verschicken kann. Enthält nie das Token.

use std::fs::{self, OpenOptions};
use std::io;
use std::path::Path;
use std::sync::Mutex;

/// Darüber wird beim Start eine neue Datei begonnen, die alte bleibt als `.alt`.
const MAX_BYTES: u64 = 2 * 1024 * 1024;

pub fn init(log_file: &Path) -> io::Result<()> {
    if let Some(dir) = log_file.parent() {
        fs::create_dir_all(dir)?;
    }
    rotate(log_file, MAX_BYTES)?;
    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_file)?;
    tracing_subscriber::fmt()
        .with_writer(Mutex::new(file))
        .with_ansi(false)
        .init();
    // Abstürze landen sonst nirgends, weil es kein Konsolenfenster gibt.
    std::panic::set_hook(Box::new(|info| tracing::error!(%info, "Absturz")));
    Ok(())
}

fn rotate(log_file: &Path, max_bytes: u64) -> io::Result<()> {
    match fs::metadata(log_file) {
        Ok(meta) if meta.len() > max_bytes => fs::rename(log_file, log_file.with_extension("alt")),
        Ok(_) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_a_new_file_when_too_large() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("protokoll.txt");
        rotate(&log, 4).unwrap(); // fehlt noch: nichts zu tun

        fs::write(&log, b"klein").unwrap();
        rotate(&log, 10).unwrap();
        assert!(log.exists());

        rotate(&log, 4).unwrap();
        assert!(!log.exists());
        assert_eq!(
            fs::read(dir.path().join("protokoll.alt")).unwrap(),
            b"klein"
        );
    }
}
