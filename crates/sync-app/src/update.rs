//! Automatische Updates vom eigenen Server.
//!
//! Der Server reicht nur weiter, was das Release-Skript ablegt. Vertraut wird
//! allein der Ed25519-Signatur mit dem eingebauten Schlüssel: Auch ein
//! übernommener Server kann so keine fremde Software verteilen.

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use drivereloaded_sync_http::HttpRemote;
use ring::signature::{ED25519, UnparsedPublicKey};

use crate::AppResult;

/// Öffentlicher Schlüssel (Base64, 32 Byte), vom Release-Skript beim Bauen
/// gesetzt. Ohne ihn sucht der Client keine Updates (Entwickler-Builds).
const UPDATE_KEY: Option<&str> = option_env!("DR_UPDATE_KEY");
pub const CHECK_EVERY: Duration = Duration::from_secs(6 * 60 * 60);
/// Mehr nimmt der Client nie an, egal was der Server behauptet.
const MAX_SIZE: u64 = 500 << 20;

pub fn platform() -> Option<&'static str> {
    if cfg!(all(windows, target_arch = "x86_64")) {
        Some("windows-x86_64")
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some("macos-aarch64")
    } else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
        Some("macos-x86_64")
    } else {
        None
    }
}

/// Sucht eine neuere Version, lädt sie nach `dir` und prüft die Signatur.
/// `Ok(None)`: nichts Neues oder Updates in diesem Build aus.
pub fn fetch(remote: &HttpRemote, dir: &Path) -> AppResult<Option<PathBuf>> {
    let (Some(key), Some(platform)) = (UPDATE_KEY, platform()) else {
        return Ok(None);
    };
    let Some(release) = remote.latest_client(platform)? else {
        return Ok(None);
    };
    if !is_newer(&release.version, env!("CARGO_PKG_VERSION")) {
        return Ok(None);
    }
    if release.size > MAX_SIZE {
        return Err("Update zu gross, verworfen".into());
    }
    // Signiert ist `<version>\n` samt Datei: Ein übernommener Server kann so
    // keine alte, echt signierte Fassung als neue Version ausgeben.
    let header = signed_header(&release.version);
    let mut bytes = Capped {
        max: header.len() as u64 + release.size,
        bytes: header,
    };
    remote.download_client(&release, &mut bytes)?;
    if bytes.bytes.len() as u64 != bytes.max || !verify(&bytes.bytes, &release.signature, key) {
        return Err("Update nicht gültig signiert, verworfen".into());
    }
    let file_bytes = &bytes.bytes[bytes.bytes.len() - release.size as usize..];
    std::fs::create_dir_all(dir)?;
    let file = dir.join(if cfg!(windows) {
        "DriveReloaded-Setup.exe"
    } else {
        "DriveReloaded-macOS.zip"
    });
    std::fs::write(&file, file_bytes)?;
    tracing::info!(version = release.version, "Update geladen und geprüft");
    Ok(Some(file))
}

/// Startet die Installation; danach muss sich die App beenden.
#[cfg(windows)]
pub fn install(file: &Path) -> io::Result<()> {
    // Das Setup schliesst die App, ersetzt sie und startet sie wieder (siehe windows.iss).
    std::process::Command::new(file)
        .args([
            "/VERYSILENT",
            "/SUPPRESSMSGBOXES",
            "/NORESTART",
            "/CLOSEAPPLICATIONS",
        ])
        .spawn()
        .map(drop)
}

/// Tauscht das App-Paket aus und startet das neue; danach muss sich die App beenden.
#[cfg(target_os = "macos")]
pub fn install(file: &Path) -> io::Result<()> {
    use std::process::Command;
    let exe = std::env::current_exe()?;
    let bundle = exe
        .ancestors()
        .nth(3)
        .filter(|b| b.extension().is_some_and(|e| e == "app"))
        .ok_or_else(|| io::Error::other("läuft nicht aus einem App-Paket"))?;
    let staging = file.with_extension("entpackt");
    let _ = std::fs::remove_dir_all(&staging);
    let unpacked = Command::new("ditto")
        .args(["-x", "-k"])
        .arg(file)
        .arg(&staging)
        .status()?;
    let fresh = staging.join("DriveReloaded.app");
    if !unpacked.success() || !fresh.is_dir() {
        return Err(io::Error::other("Update-Archiv nicht lesbar"));
    }
    let old = bundle.with_extension("app.alt");
    let _ = std::fs::remove_dir_all(&old);
    std::fs::rename(bundle, &old)?;
    if let Err(error) = std::fs::rename(&fresh, bundle) {
        std::fs::rename(&old, bundle)?;
        return Err(error);
    }
    // Erst starten, wenn diese App beendet ist, sonst hält sie noch die Sperre.
    Command::new("sh")
        .arg("-c")
        .arg(r#"while kill -0 "$1" 2>/dev/null; do sleep 0.2; done; open -n "$2""#)
        .arg("sh")
        .arg(std::process::id().to_string())
        .arg(bundle)
        .spawn()?;
    Ok(())
}

/// `candidate` ist neuer als `current`; beide in der Form `a.b.c`.
fn is_newer(candidate: &str, current: &str) -> bool {
    match (parse_version(candidate), parse_version(current)) {
        (Some(candidate), Some(current)) => candidate > current,
        _ => false,
    }
}

fn parse_version(raw: &str) -> Option<(u64, u64, u64)> {
    let mut parts = raw.split('.').map(|part| part.parse().ok());
    let version = (parts.next()??, parts.next()??, parts.next()??);
    parts.next().is_none().then_some(version)
}

fn signed_header(version: &str) -> Vec<u8> {
    format!("{version}\n").into_bytes()
}

/// `message` ist [`signed_header`] gefolgt von der Datei.
fn verify(message: &[u8], signature: &str, key: &str) -> bool {
    let (Ok(signature), Ok(key)) = (STANDARD.decode(signature), STANDARD.decode(key)) else {
        return false;
    };
    UnparsedPublicKey::new(&ED25519, key)
        .verify(message, &signature)
        .is_ok()
}

/// Nimmt höchstens `max` Bytes an; ein Server, der mehr schickt, bricht ab.
struct Capped {
    bytes: Vec<u8>,
    max: u64,
}

impl Write for Capped {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.bytes.len() as u64 + buf.len() as u64 > self.max {
            return Err(io::Error::other("Update grösser als angekündigt"));
        }
        self.bytes.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use ring::rand::SystemRandom;
    use ring::signature::{Ed25519KeyPair, KeyPair};

    use super::*;

    #[test]
    fn only_strictly_newer_plain_versions_count() {
        assert!(is_newer("0.2.0", "0.1.9"));
        assert!(is_newer("0.10.0", "0.9.0"));
        assert!(!is_newer("0.1.0", "0.1.0"));
        assert!(!is_newer("0.0.9", "0.1.0"));
        assert!(!is_newer("0.2.0-beta", "0.1.0"));
        assert!(!is_newer("1.0", "0.1.0"));
        assert!(!is_newer("1.0.0.0", "0.1.0"));
    }

    #[test]
    fn signature_must_match_key_and_content() {
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
        let pair = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap();
        let key = STANDARD.encode(pair.public_key().as_ref());
        let signature = STANDARD.encode(pair.sign(b"setup").as_ref());

        assert!(verify(b"setup", &signature, &key));
        assert!(!verify(b"setup!", &signature, &key));
        let other = Ed25519KeyPair::from_pkcs8(
            Ed25519KeyPair::generate_pkcs8(&SystemRandom::new())
                .unwrap()
                .as_ref(),
        )
        .unwrap();
        assert!(!verify(
            b"setup",
            &signature,
            &STANDARD.encode(other.public_key().as_ref())
        ));
        assert!(!verify(b"setup", "kein base64", &key));
    }

    /// So signiert scripts/release-sync-client.sh (openssl pkeyutl -rawin)
    /// die Datei `hallo\n` als Version 0.2.0.
    #[test]
    fn accepts_signatures_from_the_release_script_only_for_their_version() {
        let key = "8mcd2nFe4zgMXDxqv7nKNo0JViUPRnqq2mEfSZh27ds=";
        let signature = "PNxoL9hx44qzKjKIHDSmnKUTF7mC6x7BZ2rRXNKmy9daqv8ztSCZamYYx0CtN3n7JZ04Pv1J52Gx6/Sgg3DQDg==";
        let message = |version: &str| [signed_header(version), b"hallo\n".to_vec()].concat();
        assert!(verify(&message("0.2.0"), signature, key));
        assert!(!verify(&message("9.9.9"), signature, key));
        assert!(!verify(b"hallo\n", signature, key));
    }

    #[test]
    fn download_stops_beyond_the_announced_size() {
        let mut capped = Capped {
            bytes: Vec::new(),
            max: 3,
        };
        assert!(capped.write_all(b"abc").is_ok());
        assert!(capped.write_all(b"d").is_err());
    }
}
