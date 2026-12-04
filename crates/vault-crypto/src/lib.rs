//! Ende-zu-Ende-Verschlüsselung des Tresors (Entwurf von Seya abgenommen am 4.12.2026).
//!
//! Schlüsselkette: Ein zufälliger Tresorschlüssel verschlüsselt alles. Er liegt beim Server nur
//! eingepackt, einmal je Entsperrweg (Passkey-PRF, Passphrase, Wiederherstellungsschlüssel).
//! Jede Datei hat einen eigenen Schlüssel, eingepackt mit dem Tresorschlüssel; ihr Inhalt wird in
//! Stücken zu 1 MiB mit AES-256-GCM verschlüsselt. Namen und Ordner stecken im Verzeichnis, das
//! selbst wie eine Datei verschlüsselt wird (Vertrag #204). Die Crate macht kein I/O; Zufall kommt
//! vom Betriebssystem bzw. Browser.

use aes_gcm::Aes256Gcm;
use aes_gcm::aead::{Aead, KeyInit, Payload};

type Nonce = aes_gcm::aead::Nonce<Aes256Gcm>;
use hkdf::Hkdf;
use sha2::Sha256;
use unicode_normalization::UnicodeNormalization;
use zeroize::Zeroize;

pub const KEY_LEN: usize = 32;
pub const SALT_LEN: usize = 16;
/// Klartext je Stück; jedes Stück wird um [`TAG_LEN`] länger.
pub const CHUNK_LEN: usize = 1024 * 1024;
pub const TAG_LEN: usize = 16;
const NONCE_LEN: usize = 12;
/// Zufälliger Teil der Stück-Nonce; dazu kommen Zähler (4 Byte) und Letzt-Flag (1 Byte).
const PREFIX_LEN: usize = 7;
const VERSION: u8 = 1;
/// Eingepackter Schlüssel: Nonce, verschlüsselter Schlüssel, Tag.
pub const WRAPPED_LEN: usize = NONCE_LEN + KEY_LEN + TAG_LEN;
/// Kopf jeder verschlüsselten Datei: Version, eingepackter Dateischlüssel, Nonce-Präfix.
pub const HEADER_LEN: usize = 1 + WRAPPED_LEN + PREFIX_LEN;

/// Argon2id mit 64 MiB und 3 Durchläufen (Entscheid „kdf“), ein Faden, weil der Browser nur einen hat.
const ARGON2_MIB: u32 = 64;
const ARGON2_PASSES: u32 = 3;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    /// Falscher Schlüssel, falsche Passphrase oder veränderte Daten; mehr verrät AES-GCM nicht.
    Decrypt,
    /// Eingabe hat die falsche Länge oder Form, z. B. ein Wiederherstellungsschlüssel mit Tippfehler.
    InvalidInput,
    /// Das System liefert keinen Zufall.
    Random,
}

pub type Result<T> = std::result::Result<T, Error>;

/// 32-Byte-Schlüssel, wird beim Verwerfen überschrieben.
#[derive(Clone)]
pub struct Key([u8; KEY_LEN]);

impl Drop for Key {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

impl Key {
    pub fn random() -> Result<Key> {
        let mut key = Key([0; KEY_LEN]);
        getrandom::fill(&mut key.0).map_err(|_| Error::Random)?;
        Ok(key)
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Key> {
        Ok(Key(bytes.try_into().map_err(|_| Error::InvalidInput)?))
    }

    pub fn as_bytes(&self) -> &[u8; KEY_LEN] {
        &self.0
    }

    fn cipher(&self) -> Aes256Gcm {
        Aes256Gcm::new(&self.0.into())
    }
}

impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Key(…)")
    }
}

pub fn random_salt() -> Result<[u8; SALT_LEN]> {
    let mut salt = [0; SALT_LEN];
    getrandom::fill(&mut salt).map_err(|_| Error::Random)?;
    Ok(salt)
}

/// Schlüssel zum Einpacken aus der Passphrase. Langsam gewollt (Argon2id, 64 MiB).
/// Vorher NFC: dasselbe „ä“ kommt je nach Gerät als ein oder zwei Zeichen und gäbe sonst einen
/// anderen Schlüssel.
pub fn kek_from_passphrase(passphrase: &str, salt: &[u8; SALT_LEN]) -> Result<Key> {
    argon2id(passphrase, salt, ARGON2_MIB * 1024, ARGON2_PASSES)
}

fn argon2id(passphrase: &str, salt: &[u8], kib: u32, passes: u32) -> Result<Key> {
    let mut normalized: String = passphrase.nfc().collect();
    let key = argon2id_raw(&normalized, salt, kib, passes);
    normalized.zeroize();
    key
}

fn argon2id_raw(passphrase: &str, salt: &[u8], kib: u32, passes: u32) -> Result<Key> {
    let params =
        argon2::Params::new(kib, passes, 1, Some(KEY_LEN)).map_err(|_| Error::InvalidInput)?;
    let argon = argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, params);
    let mut key = Key([0; KEY_LEN]);
    argon
        .hash_password_into(passphrase.as_bytes(), salt, &mut key.0)
        .map_err(|_| Error::InvalidInput)?;
    Ok(key)
}

/// Schlüssel zum Einpacken aus der PRF-Ausgabe des Passkeys (WebAuthn `prf`, 32 Byte).
pub fn kek_from_prf(prf_output: &[u8]) -> Result<Key> {
    if prf_output.len() < KEY_LEN {
        return Err(Error::InvalidInput);
    }
    Ok(hkdf(prf_output, "drivereloaded tresor prf"))
}

/// Neuer Wiederherstellungsschlüssel: 24 englische Wörter (BIP39) und der Schlüssel daraus.
pub fn new_recovery_phrase() -> Result<(String, Key)> {
    let entropy = Key::random()?;
    let words = bip39::Mnemonic::from_entropy(entropy.as_bytes())
        .map_err(|_| Error::Random)?
        .to_string();
    Ok((words, recovery_kek(&entropy)))
}

/// Gross/klein und Leerraum egal; die Prüfsumme der Wörter fängt Tippfehler ab.
pub fn kek_from_recovery_phrase(words: &str) -> Result<Key> {
    let normalized = words
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    let mnemonic =
        bip39::Mnemonic::parse_normalized(&normalized).map_err(|_| Error::InvalidInput)?;
    let mut entropy = mnemonic.to_entropy();
    let key = Key::from_bytes(&entropy);
    entropy.zeroize();
    Ok(recovery_kek(&key?))
}

fn recovery_kek(entropy: &Key) -> Key {
    hkdf(entropy.as_bytes(), "drivereloaded tresor wiederherstellung")
}

fn hkdf(input: &[u8], purpose: &str) -> Key {
    let mut key = Key([0; KEY_LEN]);
    Hkdf::<Sha256>::new(None, input)
        .expand(purpose.as_bytes(), &mut key.0)
        .expect("32 Byte liegen weit unter der HKDF-Grenze von 255 × 32");
    key
}

/// Zweck des eingepackten Schlüssels in der AAD, damit Tresor- und Dateischlüssel nie verwechselt werden.
const AAD_VAULT_KEY: &[u8] = b"drivereloaded tresorschluessel";
const AAD_FILE_KEY: &[u8] = b"drivereloaded dateischluessel";

/// Packt den Tresorschlüssel mit `kek` ein: Nonce ‖ Chiffrat ‖ Tag, [`WRAPPED_LEN`] Byte.
pub fn wrap(kek: &Key, vault: &Key) -> Result<Vec<u8>> {
    wrap_for(kek, vault, AAD_VAULT_KEY)
}

pub fn unwrap(kek: &Key, wrapped: &[u8]) -> Result<Key> {
    unwrap_for(kek, wrapped, AAD_VAULT_KEY)
}

fn wrap_for(kek: &Key, key: &Key, aad: &[u8]) -> Result<Vec<u8>> {
    seal(&kek.cipher(), key.as_bytes(), aad)
}

fn unwrap_for(kek: &Key, wrapped: &[u8], aad: &[u8]) -> Result<Key> {
    if wrapped.len() != WRAPPED_LEN {
        return Err(Error::InvalidInput);
    }
    let mut bytes = open(&kek.cipher(), wrapped, aad)?;
    let key = Key::from_bytes(&bytes);
    bytes.zeroize();
    key
}

fn seal(cipher: &Aes256Gcm, plain: &[u8], aad: &[u8]) -> Result<Vec<u8>> {
    let mut nonce = [0; NONCE_LEN];
    getrandom::fill(&mut nonce).map_err(|_| Error::Random)?;
    let sealed = cipher
        .encrypt(&Nonce::from(nonce), Payload { msg: plain, aad })
        .map_err(|_| Error::InvalidInput)?;
    Ok([&nonce[..], &sealed].concat())
}

fn open(cipher: &Aes256Gcm, sealed: &[u8], aad: &[u8]) -> Result<Vec<u8>> {
    if sealed.len() < NONCE_LEN + TAG_LEN {
        return Err(Error::Decrypt);
    }
    let (nonce, rest) = sealed.split_at(NONCE_LEN);
    let nonce: [u8; NONCE_LEN] = nonce.try_into().map_err(|_| Error::Decrypt)?;
    cipher
        .decrypt(&Nonce::from(nonce), Payload { msg: rest, aad })
        .map_err(|_| Error::Decrypt)
}

/// Verschlüsselt eine Datei Stück für Stück (STREAM nach Hoang/Reyhanitabar/Rogaway/Vizár):
/// Die Nonce jedes Stücks enthält seine Nummer und ob es das letzte ist. Vertauschen, Weglassen
/// oder Abschneiden von Stücken fällt daher beim Entschlüsseln auf.
pub struct FileEncryptor {
    cipher: Aes256Gcm,
    prefix: [u8; PREFIX_LEN],
    next: u32,
}

impl FileEncryptor {
    /// Neuer Dateischlüssel; der Kopf ([`HEADER_LEN`] Byte) gehört vor das erste Stück.
    pub fn new(vault: &Key) -> Result<(Vec<u8>, FileEncryptor)> {
        let file_key = Key::random()?;
        let mut prefix = [0; PREFIX_LEN];
        getrandom::fill(&mut prefix).map_err(|_| Error::Random)?;
        let header = [
            &[VERSION][..],
            &wrap_for(vault, &file_key, AAD_FILE_KEY)?,
            &prefix,
        ]
        .concat();
        Ok((
            header,
            FileEncryptor {
                cipher: file_key.cipher(),
                prefix,
                next: 0,
            },
        ))
    }

    /// `chunk` hat [`CHUNK_LEN`] Byte, nur das letzte darf kürzer (auch leer) sein.
    pub fn encrypt_chunk(&mut self, chunk: &[u8], last: bool) -> Result<Vec<u8>> {
        if chunk.len() > CHUNK_LEN || (!last && chunk.len() != CHUNK_LEN) {
            return Err(Error::InvalidInput);
        }
        let nonce = chunk_nonce(&self.prefix, self.next, last);
        self.next = self.next.checked_add(1).ok_or(Error::InvalidInput)?;
        self.cipher
            .encrypt(&nonce, chunk)
            .map_err(|_| Error::InvalidInput)
    }
}

pub struct FileDecryptor {
    cipher: Aes256Gcm,
    prefix: [u8; PREFIX_LEN],
    next: u32,
    done: bool,
}

impl FileDecryptor {
    pub fn new(vault: &Key, header: &[u8]) -> Result<FileDecryptor> {
        if header.len() != HEADER_LEN || header[0] != VERSION {
            return Err(Error::InvalidInput);
        }
        let file_key = unwrap_for(vault, &header[1..1 + WRAPPED_LEN], AAD_FILE_KEY)?;
        let prefix = header[1 + WRAPPED_LEN..]
            .try_into()
            .map_err(|_| Error::InvalidInput)?;
        Ok(FileDecryptor {
            cipher: file_key.cipher(),
            prefix,
            next: 0,
            done: false,
        })
    }

    /// Stücke in Reihenfolge, je [`CHUNK_LEN`] + [`TAG_LEN`] Byte; `last` für das letzte.
    /// Nach dem letzten Stück wird alles Weitere abgelehnt (angehängte Daten).
    pub fn decrypt_chunk(&mut self, chunk: &[u8], last: bool) -> Result<Vec<u8>> {
        if self.done {
            return Err(Error::Decrypt);
        }
        self.done = last;
        let nonce = chunk_nonce(&self.prefix, self.next, last);
        self.next = self.next.checked_add(1).ok_or(Error::Decrypt)?;
        self.cipher
            .decrypt(&nonce, chunk)
            .map_err(|_| Error::Decrypt)
    }
}

fn chunk_nonce(prefix: &[u8; PREFIX_LEN], index: u32, last: bool) -> Nonce {
    let mut nonce = [0; NONCE_LEN];
    nonce[..PREFIX_LEN].copy_from_slice(prefix);
    nonce[PREFIX_LEN..NONCE_LEN - 1].copy_from_slice(&index.to_be_bytes());
    nonce[NONCE_LEN - 1] = u8::from(last);
    Nonce::from(nonce)
}

/// Ganze Datei im Speicher verschlüsseln: Kopf und alle Stücke hintereinander.
pub fn encrypt_file(vault: &Key, plain: &[u8]) -> Result<Vec<u8>> {
    let (mut out, mut encryptor) = FileEncryptor::new(vault)?;
    let count = plain.len().div_ceil(CHUNK_LEN).max(1);
    for (i, chunk) in plain
        .chunks(CHUNK_LEN)
        .chain(plain.is_empty().then_some(&[][..]))
        .enumerate()
    {
        out.extend(encryptor.encrypt_chunk(chunk, i + 1 == count)?);
    }
    Ok(out)
}

pub fn decrypt_file(vault: &Key, sealed: &[u8]) -> Result<Vec<u8>> {
    if sealed.len() < HEADER_LEN + TAG_LEN {
        return Err(Error::Decrypt);
    }
    let (header, body) = sealed.split_at(HEADER_LEN);
    let mut decryptor = FileDecryptor::new(vault, header)?;
    let count = body.len().div_ceil(CHUNK_LEN + TAG_LEN);
    let mut out = Vec::with_capacity(body.len());
    for (i, chunk) in body.chunks(CHUNK_LEN + TAG_LEN).enumerate() {
        out.extend(decryptor.decrypt_chunk(chunk, i + 1 == count)?);
    }
    Ok(out)
}

mod directory;
mod wrapping;
pub use directory::{Directory, DirectoryFile, MAX_DIRECTORY_LEN, header_digest};
pub use wrapping::{PRF_SALT_LEN, Wrapping};

#[cfg(test)]
mod tests;
