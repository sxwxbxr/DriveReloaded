//! Ein Tresor als [`Remote`]: Der Sync-Kern gleicht einen lokalen Ordner damit ab wie die
//! Ablage. Ver- und entschlüsselt wird hier im Client; der Server sieht nur Chiffrat (Vertrag S11).
//!
//! Abbildung: Pfade und Ordner stehen im Verzeichnis, jede Fassung einer Datei ist ein eigener,
//! unveränderlicher Blob. Die Blob-ID dient dem Kern als Revision. Schreiben heisst: Blob
//! hochladen, dann das Verzeichnis mit `if_match` ersetzen, dann den alten Blob löschen (er
//! landet im Tresor-Papierkorb des Servers).

use std::io::{self, Read, Write};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use drivereloaded_sync_core::{
    ContentHash, Remote, RemoteChange, RemoteChanges, RemoteError, RemoteFile, Revision, SyncPath,
};
use drivereloaded_vault_crypto::{
    CHUNK_LEN, Directory, DirectoryFile, FileDecryptor, FileEncryptor, HEADER_LEN, Key, TAG_LEN,
    header_digest,
};
use reqwest::Method;
use serde::Deserialize;

use crate::{HttpRemote, header, unavailable};

/// So oft wird das Verzeichnis neu geladen und die Änderung erneut angewandt, wenn ein anderes
/// Gerät es gleichzeitig ersetzt hat (412).
const DIRECTORY_ATTEMPTS: u32 = 3;

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct VaultInfo {
    pub id: String,
    pub name: String,
    /// `None`, solange es noch kein Verzeichnis gibt.
    pub directory_rev: Option<String>,
}

#[derive(Deserialize)]
struct WrappingData {
    data: String,
}

impl HttpRemote {
    pub fn vaults(&self) -> Result<Vec<VaultInfo>, RemoteError> {
        let response = self.send(self.request(Method::GET, "/vaults"))?;
        response.json().map_err(unavailable)
    }

    /// Hüllen des Tresorschlüssels im Format von vault-crypto, eine je Entsperrweg.
    pub fn vault_wrappings(&self, vault: &str) -> Result<Vec<Vec<u8>>, RemoteError> {
        check_id(vault)?;
        let endpoint = format!("/vaults/{vault}/wrappings");
        let list: Vec<WrappingData> = self
            .send(self.request(Method::GET, &endpoint))?
            .json()
            .map_err(unavailable)?;
        list.into_iter()
            .map(|wrapping| {
                STANDARD
                    .decode(wrapping.data)
                    .map_err(|_| rejected("Hülle ungültig"))
            })
            .collect()
    }
}

pub struct VaultRemote {
    http: HttpRemote,
    id: String,
    key: Key,
    /// Zuletzt gelesenes Verzeichnis; `None` heisst neu laden.
    known: Mutex<Option<Known>>,
}

struct Known {
    directory: Directory,
    rev: Option<String>,
}

impl VaultRemote {
    pub fn new(http: HttpRemote, id: impl Into<String>, key: Key) -> Result<Self, RemoteError> {
        let id = id.into();
        check_id(&id)?;
        Ok(Self {
            http,
            id,
            key,
            known: Mutex::new(None),
        })
    }

    fn known(&self) -> std::sync::MutexGuard<'_, Option<Known>> {
        // Vergiftet heisst: ein anderer Aufruf ist abgestürzt; der Inhalt ist nur ein Zwischenspeicher.
        self.known
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn fetch(&self) -> Result<Known, RemoteError> {
        let endpoint = format!("/vaults/{}/directory", self.id);
        match self.http.send(self.http.request(Method::GET, &endpoint)) {
            Ok(response) => {
                let rev = header(&response, "etag").map(|tag| tag.trim_matches('"').to_owned());
                let sealed = response.bytes().map_err(unavailable)?;
                let directory = Directory::open(&self.key, &sealed)
                    .map_err(|_| rejected("Tresor-Verzeichnis nicht lesbar"))?;
                Ok(Known { directory, rev })
            }
            // Leer nur, wenn es den Tresor gibt: sonst räumte der Abgleich den lokalen Ordner leer.
            Err(RemoteError::NotFound) => {
                match self.http.vaults()?.iter().find(|v| v.id == self.id) {
                    Some(vault) if vault.directory_rev.is_none() => Ok(Known {
                        directory: Directory::default(),
                        rev: None,
                    }),
                    Some(_) => Err(RemoteError::Unavailable(
                        "Verzeichnis gerade nicht lesbar".into(),
                    )),
                    None => Err(rejected("Tresor gibt es nicht mehr")),
                }
            }
            Err(error) => Err(error),
        }
    }

    /// Wendet `change` auf das aktuelle Verzeichnis an und schreibt es zurück. Hat ein anderes
    /// Gerät es inzwischen ersetzt, wird neu geladen und `change` erneut angewandt; `change`
    /// prüft dabei selbst, ob seine Voraussetzung noch gilt.
    fn update<T>(
        &self,
        change: impl Fn(&mut Directory) -> Result<T, RemoteError>,
    ) -> Result<T, RemoteError> {
        let mut cached = self.known();
        for attempt in 1..=DIRECTORY_ATTEMPTS {
            let (mut known, fresh) = match cached.take() {
                Some(known) => (known, false),
                None => (self.fetch()?, true),
            };
            let result = match change(&mut known.directory) {
                // Der Zwischenspeicher kann veraltet sein; ein hochgeladener Blob soll daran nicht scheitern.
                Err(RemoteError::Conflict) if !fresh => {
                    known = self.fetch()?;
                    change(&mut known.directory)?
                }
                other => other?,
            };
            let sealed = known
                .directory
                .seal(&self.key)
                .map_err(|_| rejected("Tresor-Verzeichnis ungültig oder zu gross"))?;
            let mut builder = self
                .http
                .request(Method::PUT, &format!("/vaults/{}/directory", self.id))
                .body(sealed);
            if let Some(rev) = &known.rev {
                builder = builder.query(&[("if_match", rev.as_str())]);
            }
            match self.http.send(builder) {
                Ok(response) => {
                    let vault: VaultInfo = response.json().map_err(unavailable)?;
                    known.rev = vault.directory_rev;
                    *cached = Some(known);
                    return Ok(result);
                }
                Err(RemoteError::Conflict) if attempt < DIRECTORY_ATTEMPTS => {
                    tracing::debug!(attempt, "Tresor-Verzeichnis inzwischen geändert, lade neu");
                }
                Err(error) => return Err(error),
            }
        }
        Err(RemoteError::Conflict)
    }

    fn entry(&self, path: &SyncPath) -> Result<DirectoryFile, RemoteError> {
        let mut cached = self.known();
        if cached.is_none() {
            *cached = Some(self.fetch()?);
        }
        let known = cached.as_ref().expect("eben gesetzt");
        known
            .directory
            .files
            .iter()
            .find(|file| file.path == path.as_str())
            .cloned()
            .ok_or(RemoteError::NotFound)
    }

    fn blob_endpoint(&self, blob: &str) -> String {
        format!("/vaults/{}/blobs/{blob}", self.id)
    }

    /// Blob ablegen: klein per PUT, gross über /uploads mit `vault` und `blob`.
    fn put_blob(&self, blob: &str, sealed: &mut dyn Read, size: u64) -> Result<(), RemoteError> {
        if size > self.http.chunk_size {
            let metadata = format!(
                "vault {},blob {}",
                STANDARD.encode(&self.id),
                STANDARD.encode(blob)
            );
            return self
                .http
                .tus(&metadata, sealed, size, |builder| self.http.send(builder))
                .map(drop);
        }
        let mut bytes = Vec::new();
        sealed
            .read_to_end(&mut bytes)
            .map_err(|error| rejected(&format!("Datei nicht lesbar: {error}")))?;
        let builder = self
            .http
            .request(Method::PUT, &self.blob_endpoint(blob))
            .body(bytes);
        self.http.send(builder).map(drop)
    }

    /// Löscht Blobs, die kein Verzeichnis mehr nennt. Scheitert es, räumt später ein Client
    /// verwaiste Blobs auf; der Abgleich selbst ist schon fertig.
    fn discard_blobs(&self, blobs: impl IntoIterator<Item = String>) {
        for blob in blobs {
            let builder = self
                .http
                .request(Method::DELETE, &self.blob_endpoint(&blob));
            if let Err(error) = self.http.send(builder) {
                tracing::warn!(%error, "Alter Tresor-Blob nicht gelöscht");
            }
        }
    }
}

impl Remote for VaultRemote {
    /// Immer der ganze Stand: Das Verzeichnis ist klein und kennt kein Journal.
    fn changes_since(&self, _cursor: Option<u64>) -> Result<RemoteChanges, RemoteError> {
        let known = self.fetch()?;
        let mut folders: Vec<_> = known
            .directory
            .folders
            .iter()
            .filter_map(|folder| sync_path(folder))
            .collect();
        folders.sort();
        let files = known.directory.files.iter().filter_map(|file| {
            Some(RemoteChange::Upsert(remote_file(
                sync_path(&file.path)?,
                file,
            )))
        });
        let changes = folders
            .into_iter()
            .map(RemoteChange::Folder)
            .chain(files)
            .collect();
        *self.known() = Some(known);
        Ok(RemoteChanges {
            cursor: 0,
            changes,
            is_full_listing: true,
        })
    }

    fn download(&self, path: &SyncPath, out: &mut dyn Write) -> Result<RemoteFile, RemoteError> {
        let file = self.entry(path)?;
        let mut response = self.http.send(
            self.http
                .request(Method::GET, &self.blob_endpoint(&file.blob)),
        )?;
        let hash = decrypt_into(&self.key, &file, &mut response, out)?;
        if ContentHash::from_hex(&file.blake3) != Some(hash) {
            return Err(rejected("Tresor-Datei passt nicht zum Verzeichnis"));
        }
        Ok(remote_file(path.clone(), &file))
    }

    fn upload(
        &self,
        path: &SyncPath,
        content: &mut dyn Read,
        size: u64,
        expected: Option<&Revision>,
    ) -> Result<RemoteFile, RemoteError> {
        let blob = new_blob_id()?;
        let mut sealing = Sealing::new(&self.key, content, size)?;
        self.put_blob(&blob, &mut sealing, sealed_len(size))?;
        let entry = DirectoryFile {
            path: path.as_str().to_owned(),
            blob: blob.clone(),
            size,
            modified: now_millis(),
            blake3: sealing.hash().to_hex(),
            header: header_digest(&sealing.header),
            other: Default::default(),
        };
        let replaced = self.update(|directory| {
            let existing = directory.files.iter().position(|f| f.path == entry.path);
            match (existing, expected) {
                (Some(i), Some(rev)) if directory.files[i].blob == rev.0 => {
                    let mut entry = entry.clone();
                    entry.other = directory.files[i].other.clone();
                    Ok(Some(std::mem::replace(&mut directory.files[i], entry).blob))
                }
                (None, None) if !directory.folders.contains(&entry.path) => {
                    directory.files.push(entry.clone());
                    Ok(None)
                }
                _ => Err(RemoteError::Conflict),
            }
        });
        match replaced {
            Ok(old) => self.discard_blobs(old),
            // Nur bei einem klaren Nein; nach einer verlorenen Antwort kann das Verzeichnis schon auf
            // den neuen Blob zeigen. Verwaiste Blobs räumt der Server nach 24 h weg.
            Err(RemoteError::Conflict) => {
                self.discard_blobs([blob]);
                return Err(RemoteError::Conflict);
            }
            Err(error) => return Err(error),
        }
        Ok(RemoteFile {
            path: path.clone(),
            rev: Revision(blob),
            size,
            hash: Some(sealing.hash()),
        })
    }

    fn delete(&self, path: &SyncPath, expected: &Revision) -> Result<(), RemoteError> {
        let blob = self.update(|directory| {
            let i = directory
                .files
                .iter()
                .position(|f| f.path == path.as_str())
                .ok_or(RemoteError::NotFound)?;
            if directory.files[i].blob != expected.0 {
                return Err(RemoteError::Conflict);
            }
            Ok(directory.files.remove(i).blob)
        })?;
        self.discard_blobs([blob]);
        Ok(())
    }

    fn move_file(
        &self,
        from: &SyncPath,
        to: &SyncPath,
        expected: &Revision,
    ) -> Result<RemoteFile, RemoteError> {
        let moved = self.update(|directory| {
            let taken = directory.files.iter().any(|f| f.path == to.as_str())
                || directory.folders.iter().any(|f| f == to.as_str());
            let file = directory
                .files
                .iter_mut()
                .find(|f| f.path == from.as_str())
                .ok_or(RemoteError::NotFound)?;
            if taken || file.blob != expected.0 {
                return Err(RemoteError::Conflict);
            }
            file.path = to.as_str().to_owned();
            Ok(file.clone())
        })?;
        Ok(remote_file(to.clone(), &moved))
    }

    fn create_folder(&self, path: &SyncPath) -> Result<(), RemoteError> {
        self.update(|directory| {
            let taken = directory.folders.iter().any(|f| f == path.as_str())
                || directory.files.iter().any(|f| f.path == path.as_str());
            if taken {
                return Err(RemoteError::Conflict);
            }
            directory.folders.push(path.as_str().to_owned());
            Ok(())
        })
    }

    // shortcut: prüft die Revisionen der Dateien im Ordner nicht; eine gerade anderswo geänderte Datei
    // geht mit in den Tresor-Papierkorb (30 Tage). Ausbauen, falls das im Alltag stört.
    fn delete_folder(&self, path: &SyncPath) -> Result<(), RemoteError> {
        let inside = |candidate: &str| {
            candidate == path.as_str()
                || candidate
                    .strip_prefix(path.as_str())
                    .is_some_and(|rest| rest.starts_with('/'))
        };
        let blobs = self.update(|directory| {
            directory.folders.retain(|folder| !inside(folder));
            let (gone, kept) = std::mem::take(&mut directory.files)
                .into_iter()
                .partition(|file| inside(&file.path));
            directory.files = kept;
            Ok(gone
                .into_iter()
                .map(|file: DirectoryFile| file.blob)
                .collect::<Vec<_>>())
        })?;
        self.discard_blobs(blobs);
        Ok(())
    }
}

/// Verschlüsselt beim Lesen: Kopf, dann Stück für Stück. Liest genau `size` Byte aus `source`
/// und scheitert, wenn die Datei kürzer oder länger ist, statt eine halbe Fassung abzulegen.
struct Sealing<'a> {
    source: &'a mut dyn Read,
    encryptor: FileEncryptor,
    header: Vec<u8>,
    pending: Vec<u8>,
    position: usize,
    left: u64,
    finished: bool,
    hasher: blake3::Hasher,
}

impl<'a> Sealing<'a> {
    fn new(vault: &Key, source: &'a mut dyn Read, size: u64) -> Result<Self, RemoteError> {
        let (header, encryptor) =
            FileEncryptor::new(vault).map_err(|_| rejected("Kein Zufall vom System"))?;
        Ok(Self {
            source,
            encryptor,
            pending: header.clone(),
            header,
            position: 0,
            left: size,
            finished: false,
            hasher: blake3::Hasher::new(),
        })
    }

    fn hash(&self) -> ContentHash {
        ContentHash::from_bytes(*self.hasher.finalize().as_bytes())
    }

    fn next_chunk(&mut self) -> io::Result<()> {
        let take = self.left.min(CHUNK_LEN as u64);
        let mut chunk = Vec::with_capacity(take as usize);
        self.source.take(take).read_to_end(&mut chunk)?;
        let mut extra = [0; 1];
        let last = take == self.left;
        if chunk.len() as u64 != take || (last && self.source.read(&mut extra)? != 0) {
            return Err(io::Error::other("Datei hat sich beim Hochladen geändert"));
        }
        self.left -= take;
        self.hasher.update(&chunk);
        self.pending = self
            .encryptor
            .encrypt_chunk(&chunk, last)
            .map_err(|_| io::Error::other("Verschlüsseln fehlgeschlagen"))?;
        self.position = 0;
        self.finished = last;
        Ok(())
    }
}

impl Read for Sealing<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.position == self.pending.len() {
            if self.finished {
                return Ok(0);
            }
            self.next_chunk()?;
        }
        let n = buf.len().min(self.pending.len() - self.position);
        buf[..n].copy_from_slice(&self.pending[self.position..self.position + n]);
        self.position += n;
        Ok(n)
    }
}

/// Stücke einer Datei mit `size` Byte Klartext; auch eine leere hat eins.
fn chunk_count(size: u64) -> u64 {
    size.div_ceil(CHUNK_LEN as u64).max(1)
}

fn sealed_len(size: u64) -> u64 {
    HEADER_LEN as u64 + size + chunk_count(size) * TAG_LEN as u64
}

/// Entschlüsselt den Blob von `file` nach `out` und gibt den BLAKE3 des Klartexts zurück.
fn decrypt_into(
    vault: &Key,
    file: &DirectoryFile,
    sealed: &mut dyn Read,
    out: &mut dyn Write,
) -> Result<ContentHash, RemoteError> {
    let broken = |_| rejected("Tresor-Datei beschädigt oder vertauscht");
    let mut head = vec![0; HEADER_LEN];
    sealed.read_exact(&mut head).map_err(unavailable)?;
    Directory::check_header(file, &head).map_err(broken)?;
    let mut decryptor = FileDecryptor::new(vault, &head).map_err(broken)?;
    let count = chunk_count(file.size);
    let mut hasher = blake3::Hasher::new();
    for index in 0..count {
        let last = index + 1 == count;
        let plain_len = match last {
            true => file.size - index * CHUNK_LEN as u64,
            false => CHUNK_LEN as u64,
        };
        let mut chunk = vec![0; plain_len as usize + TAG_LEN];
        sealed.read_exact(&mut chunk).map_err(unavailable)?;
        let plain = decryptor.decrypt_chunk(&chunk, last).map_err(broken)?;
        hasher.update(&plain);
        out.write_all(&plain)
            .map_err(|error| rejected(&format!("Datei nicht schreibbar: {error}")))?;
    }
    if sealed.read(&mut [0; 1]).map_err(unavailable)? != 0 {
        return Err(rejected("Tresor-Datei länger als erwartet"));
    }
    Ok(ContentHash::from_bytes(*hasher.finalize().as_bytes()))
}

fn remote_file(path: SyncPath, file: &DirectoryFile) -> RemoteFile {
    RemoteFile {
        path,
        rev: Revision(file.blob.clone()),
        size: file.size,
        hash: ContentHash::from_hex(&file.blake3),
    }
}

/// Pfade aus dem Verzeichnis prüft schon vault-crypto; `SyncPath` ist strenger (Windows-Namen).
fn sync_path(raw: &str) -> Option<SyncPath> {
    SyncPath::new(raw)
        .inspect_err(|error| tracing::warn!(%error, "Tresor-Eintrag übersprungen"))
        .ok()
}

fn new_blob_id() -> Result<String, RemoteError> {
    let random = Key::random().map_err(|_| rejected("Kein Zufall vom System"))?;
    Ok(URL_SAFE_NO_PAD.encode(random.as_bytes()))
}

fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_millis() as i64)
}

/// IDs kommen vom Server und landen in der URL.
fn check_id(id: &str) -> Result<(), RemoteError> {
    let plain = (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_');
    plain
        .then_some(())
        .ok_or_else(|| rejected("Tresor-ID ungültig"))
}

fn rejected(message: &str) -> RemoteError {
    RemoteError::Rejected(message.to_owned())
}
