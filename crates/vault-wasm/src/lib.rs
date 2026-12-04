//! Dünne Browser-Anbindung von vault-crypto. Schlüssel bleiben im WASM-Speicher (`VaultKey`) und
//! werden beim `free()` überschrieben. Fehler kommen als `Error` mit dem Code als `message`:
//! `decrypt`, `invalid_input` oder `random`.

use drivereloaded_vault_crypto as vc;
use wasm_bindgen::prelude::*;

fn js(err: vc::Error) -> JsError {
    JsError::new(match err {
        vc::Error::Decrypt => "decrypt",
        vc::Error::InvalidInput => "invalid_input",
        vc::Error::Random => "random",
    })
}

#[wasm_bindgen]
pub struct VaultKey(vc::Key);

#[wasm_bindgen]
impl VaultKey {
    /// Neuer Tresorschlüssel beim Anlegen des Tresors.
    pub fn generate() -> Result<VaultKey, JsError> {
        vc::Key::random().map(VaultKey).map_err(js)
    }
}

#[wasm_bindgen(getter_with_clone)]
pub struct RecoveryWrapping {
    pub words: String,
    pub data: Vec<u8>,
}

/// Was der Browser vor dem Entsperren über eine Hülle wissen muss.
#[wasm_bindgen(getter_with_clone)]
pub struct WrappingInfo {
    /// `passphrase`, `passkey` oder `recovery` wie `kind` im Vertrag.
    pub kind: String,
    #[wasm_bindgen(js_name = credentialId)]
    pub credential_id: Option<Vec<u8>>,
    #[wasm_bindgen(js_name = prfSalt)]
    pub prf_salt: Option<Vec<u8>>,
}

#[wasm_bindgen(js_name = describeWrapping)]
pub fn describe_wrapping(data: &[u8]) -> Result<WrappingInfo, JsError> {
    Ok(match vc::Wrapping::from_bytes(data).map_err(js)? {
        vc::Wrapping::Passphrase { .. } => info("passphrase", None, None),
        vc::Wrapping::Passkey {
            prf_salt,
            credential_id,
            ..
        } => info("passkey", Some(credential_id), Some(prf_salt.to_vec())),
        vc::Wrapping::Recovery { .. } => info("recovery", None, None),
    })
}

fn info(kind: &str, credential_id: Option<Vec<u8>>, prf_salt: Option<Vec<u8>>) -> WrappingInfo {
    WrappingInfo {
        kind: kind.into(),
        credential_id,
        prf_salt,
    }
}

#[wasm_bindgen(js_name = wrapPassphrase)]
pub fn wrap_passphrase(vault: &VaultKey, passphrase: &str) -> Result<Vec<u8>, JsError> {
    vc::Wrapping::for_passphrase(&vault.0, passphrase)
        .and_then(|w| w.to_bytes())
        .map_err(js)
}

#[wasm_bindgen(js_name = newPrfSalt)]
pub fn new_prf_salt() -> Result<Vec<u8>, JsError> {
    vc::Wrapping::new_prf_salt().map(Vec::from).map_err(js)
}

#[wasm_bindgen(js_name = wrapPasskey)]
pub fn wrap_passkey(
    vault: &VaultKey,
    credential_id: &[u8],
    prf_salt: &[u8],
    prf_output: &[u8],
) -> Result<Vec<u8>, JsError> {
    let prf_salt = prf_salt
        .try_into()
        .map_err(|_| js(vc::Error::InvalidInput))?;
    vc::Wrapping::for_passkey(&vault.0, credential_id, prf_salt, prf_output)
        .and_then(|w| w.to_bytes())
        .map_err(js)
}

#[wasm_bindgen(js_name = wrapRecovery)]
pub fn wrap_recovery(vault: &VaultKey) -> Result<RecoveryWrapping, JsError> {
    let (words, wrapping) = vc::Wrapping::for_recovery(&vault.0).map_err(js)?;
    Ok(RecoveryWrapping {
        words,
        data: wrapping.to_bytes().map_err(js)?,
    })
}

#[wasm_bindgen(js_name = unlockWithPassphrase)]
pub fn unlock_with_passphrase(data: &[u8], passphrase: &str) -> Result<VaultKey, JsError> {
    parse(data)?
        .open_with_passphrase(passphrase)
        .map(VaultKey)
        .map_err(js)
}

#[wasm_bindgen(js_name = unlockWithPrf)]
pub fn unlock_with_prf(data: &[u8], prf_output: &[u8]) -> Result<VaultKey, JsError> {
    parse(data)?
        .open_with_prf(prf_output)
        .map(VaultKey)
        .map_err(js)
}

#[wasm_bindgen(js_name = unlockWithRecovery)]
pub fn unlock_with_recovery(data: &[u8], words: &str) -> Result<VaultKey, JsError> {
    parse(data)?
        .open_with_recovery(words)
        .map(VaultKey)
        .map_err(js)
}

fn parse(data: &[u8]) -> Result<vc::Wrapping, JsError> {
    vc::Wrapping::from_bytes(data).map_err(js)
}

/// Ganze Datei im Speicher, z. B. das Verzeichnis (höchstens 16 MB laut Vertrag).
#[wasm_bindgen(js_name = encryptFile)]
pub fn encrypt_file(vault: &VaultKey, plain: &[u8]) -> Result<Vec<u8>, JsError> {
    vc::encrypt_file(&vault.0, plain).map_err(js)
}

#[wasm_bindgen(js_name = decryptFile)]
pub fn decrypt_file(vault: &VaultKey, sealed: &[u8]) -> Result<Vec<u8>, JsError> {
    vc::decrypt_file(&vault.0, sealed).map_err(js)
}

/// Grosse Dateien Stück für Stück: `header` zuerst hochladen, dann je Stück `encryptChunk`.
#[wasm_bindgen]
pub struct FileEncryptor {
    inner: vc::FileEncryptor,
    header: Vec<u8>,
}

#[wasm_bindgen]
impl FileEncryptor {
    #[wasm_bindgen(constructor)]
    pub fn new(vault: &VaultKey) -> Result<FileEncryptor, JsError> {
        let (header, inner) = vc::FileEncryptor::new(&vault.0).map_err(js)?;
        Ok(FileEncryptor { inner, header })
    }

    #[wasm_bindgen(getter)]
    pub fn header(&self) -> Vec<u8> {
        self.header.clone()
    }

    #[wasm_bindgen(js_name = encryptChunk)]
    pub fn encrypt_chunk(&mut self, chunk: &[u8], last: bool) -> Result<Vec<u8>, JsError> {
        self.inner.encrypt_chunk(chunk, last).map_err(js)
    }
}

#[wasm_bindgen]
pub struct FileDecryptor(vc::FileDecryptor);

#[wasm_bindgen]
impl FileDecryptor {
    #[wasm_bindgen(constructor)]
    pub fn new(vault: &VaultKey, header: &[u8]) -> Result<FileDecryptor, JsError> {
        vc::FileDecryptor::new(&vault.0, header)
            .map(FileDecryptor)
            .map_err(js)
    }

    #[wasm_bindgen(js_name = decryptChunk)]
    pub fn decrypt_chunk(&mut self, chunk: &[u8], last: bool) -> Result<Vec<u8>, JsError> {
        self.0.decrypt_chunk(chunk, last).map_err(js)
    }
}

/// Grössen für Aufrufer, die Stücke selbst schneiden.
#[wasm_bindgen(js_name = chunkLen)]
pub fn chunk_len() -> usize {
    vc::CHUNK_LEN
}

#[wasm_bindgen(js_name = headerLen)]
pub fn header_len() -> usize {
    vc::HEADER_LEN
}

#[wasm_bindgen(js_name = tagLen)]
pub fn tag_len() -> usize {
    vc::TAG_LEN
}

/// Entschlüsselt das Verzeichnis (`GET …/directory`) und gibt es als JSON zurück, mit allen
/// unbekannten Feldern. Pfade sind dann schon geprüft (`Directory::validate`).
#[wasm_bindgen(js_name = openDirectory)]
pub fn open_directory(vault: &VaultKey, sealed: &[u8]) -> Result<String, JsError> {
    let directory = vc::Directory::open(&vault.0, sealed).map_err(js)?;
    serde_json::to_string(&directory).map_err(|_| js(vc::Error::InvalidInput))
}

/// Prüft und verschlüsselt das Verzeichnis für `PUT …/directory`.
#[wasm_bindgen(js_name = sealDirectory)]
pub fn seal_directory(vault: &VaultKey, json: &str) -> Result<Vec<u8>, JsError> {
    let directory: vc::Directory =
        serde_json::from_str(json).map_err(|_| js(vc::Error::InvalidInput))?;
    directory.seal(&vault.0).map_err(js)
}

/// Wert für `header` eines Verzeichniseintrags aus dem Anfang des verschlüsselten Blobs.
#[wasm_bindgen(js_name = headerDigest)]
pub fn header_digest(sealed: &[u8]) -> Result<String, JsError> {
    if sealed.len() < vc::HEADER_LEN {
        return Err(js(vc::Error::InvalidInput));
    }
    Ok(vc::header_digest(sealed))
}

/// BLAKE3 des Klartexts als Hex, für `blake3` im Verzeichnis.
#[wasm_bindgen(js_name = blake3Hex)]
pub fn blake3_hex(plain: &[u8]) -> String {
    blake3::hash(plain).to_hex().to_string()
}
