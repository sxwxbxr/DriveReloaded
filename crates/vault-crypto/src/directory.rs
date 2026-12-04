//! Verzeichnis eines Tresors: Ordner und Dateien mit ihren Blobs, als JSON verschlüsselt wie eine
//! Datei (`GET/PUT /vaults/{id}/directory`). Browser und Sync-Client lesen und schreiben dasselbe.
//!
//! ```json
//! {"version":1,"folders":["Steuern"],"files":[{"path":"Steuern/2025.pdf","blob":"…","size":123,
//!  "modified":1733300000000,"blake3":"<hex Klartext>","header":"<hex SHA-256 des Blob-Kopfs>"}]}
//! ```
//! Pfade wie in der API: relativ, `/` als Trenner, NFC. Unbekannte Felder bleiben beim
//! Zurückschreiben erhalten, damit ein älterer Client nichts von einem neueren löscht.
//!
//! Bedrohungsmodell: Der Server kann das Verzeichnis weder lesen noch unbemerkt ändern, und dank
//! [`Directory::check_header`] auch keinen Blob gegen einen anderen tauschen. Er kann aber einen
//! älteren, gültigen Verzeichnisstand (samt dessen Blobs) erneut ausliefern; ein solcher Rollback
//! fällt mit diesem Format nicht auf. Pfade prüft [`Directory::validate`] beim Lesen und
//! Schreiben, weil Clients sie auf die Platte schreiben.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::HashSet;

use sha2::{Digest, Sha256};
use unicode_normalization::is_nfc;

use crate::{Error, HEADER_LEN, Key, Result, decrypt_file, encrypt_file};

const DIRECTORY_VERSION: u32 = 1;
/// Grenze des Servers für das verschlüsselte Verzeichnis (Vertrag: 16 MB, sonst 413).
pub const MAX_DIRECTORY_LEN: usize = 16 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Directory {
    pub version: u32,
    /// Ordner, auch leere. Eltern von Dateien müssen nicht drinstehen.
    #[serde(default)]
    pub folders: Vec<String>,
    #[serde(default)]
    pub files: Vec<DirectoryFile>,
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DirectoryFile {
    pub path: String,
    /// ID unter `/vaults/{id}/blobs/{blob}`.
    pub blob: String,
    /// Grösse des Klartexts in Byte.
    pub size: u64,
    /// Änderungszeit in Millisekunden seit 1970.
    pub modified: i64,
    /// BLAKE3 des Klartexts (Hex), damit Clients Änderungen ohne Download erkennen.
    pub blake3: String,
    /// SHA-256 der ersten [`HEADER_LEN`] Byte des Blobs (Hex), siehe [`Directory::check_header`].
    pub header: String,
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

impl Default for Directory {
    fn default() -> Self {
        Self {
            version: DIRECTORY_VERSION,
            folders: Vec::new(),
            files: Vec::new(),
            other: Map::new(),
        }
    }
}

impl Directory {
    /// Verschlüsselt das Verzeichnis für `PUT …/directory`.
    pub fn seal(&self, vault: &Key) -> Result<Vec<u8>> {
        self.validate()?;
        let plain = serde_json::to_vec(self).map_err(|_| Error::InvalidInput)?;
        let sealed = encrypt_file(vault, &plain)?;
        if sealed.len() > MAX_DIRECTORY_LEN {
            return Err(Error::InvalidInput);
        }
        Ok(sealed)
    }

    /// Entschlüsselt die Antwort von `GET …/directory`. Ein Verzeichnis aus einer neueren
    /// Version lehnt der Client ab, statt es beim Zurückschreiben zu beschädigen.
    pub fn open(vault: &Key, sealed: &[u8]) -> Result<Directory> {
        if sealed.len() > MAX_DIRECTORY_LEN {
            return Err(Error::InvalidInput);
        }
        let plain = decrypt_file(vault, sealed)?;
        let directory: Directory =
            serde_json::from_slice(&plain).map_err(|_| Error::InvalidInput)?;
        if directory.version != DIRECTORY_VERSION {
            return Err(Error::InvalidInput);
        }
        directory.validate()?;
        Ok(directory)
    }

    /// Pfade sicher und eindeutig, keine Datei zugleich Ordner oder
    /// Elternordner, Blob-IDs nach Vertrag. Ein Pfad wie `../x` landete sonst ausserhalb des
    /// Sync-Ordners.
    pub fn validate(&self) -> Result<()> {
        let files: HashSet<&str> = self.files.iter().map(|file| file.path.as_str()).collect();
        let mut seen = HashSet::new();
        let paths = self
            .folders
            .iter()
            .chain(self.files.iter().map(|file| &file.path));
        let valid = paths.into_iter().all(|path| {
            is_safe_path(path)
                && seen.insert(path.as_str())
                && !path
                    .match_indices('/')
                    .any(|(end, _)| files.contains(&path[..end]))
        }) && self.files.iter().all(|file| is_blob_id(&file.blob));
        valid.then_some(()).ok_or(Error::InvalidInput)
    }

    /// Prüft, ob der Kopf eines geladenen Blobs zu `file` gehört. Ohne diese Prüfung könnte der
    /// Server einen Blob gegen einen anderen desselben Tresors tauschen: Beide entschlüsseln
    /// fehlerfrei, denn jeder trägt seinen eigenen Dateischlüssel im Kopf.
    pub fn check_header(file: &DirectoryFile, header: &[u8]) -> Result<()> {
        match header.get(..HEADER_LEN) {
            Some(head) if header_digest(head) == file.header => Ok(()),
            _ => Err(Error::Decrypt),
        }
    }
}

/// Wert für [`DirectoryFile::header`] aus den ersten [`HEADER_LEN`] Byte des verschlüsselten Blobs.
pub fn header_digest(header: &[u8]) -> String {
    let digest = Sha256::digest(&header[..HEADER_LEN.min(header.len())]);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Relativ, `/` als Trenner, keine leeren, `.`- oder `..`-Segmente, kein `\\`, keine
/// Steuerzeichen, in NFC (sonst gäbe es denselben Namen zweimal in verschiedener Form).
fn is_safe_path(path: &str) -> bool {
    !path.contains(|c: char| c == '\\' || c.is_control())
        && is_nfc(path)
        && path
            .split('/')
            .all(|segment| !matches!(segment, "" | "." | ".."))
}

/// Wie im Vertrag: `^[A-Za-z0-9_-]{16,64}$`.
fn is_blob_id(id: &str) -> bool {
    (16..=64).contains(&id.len())
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}
