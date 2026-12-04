//! Tresorschlüssel dieses Geräts: einmal mit Passphrase oder Wiederherstellungsschlüssel
//! freigeschaltet, danach im Schlüsselbund des Systems (Windows: Anmeldeinformationen, per DPAPI
//! geschützt; macOS: Schlüsselbund), nie in einer Datei.

use drivereloaded_vault_crypto::{Key, Wrapping};
use keyring::Entry;

const SERVICE: &str = "DriveReloaded Tresor";

fn entry(server_url: &str, vault: &str) -> keyring::Result<Entry> {
    Entry::new(SERVICE, &format!("{server_url}#{vault}"))
}

pub fn store(server_url: &str, vault: &str, key: &Key) -> keyring::Result<()> {
    entry(server_url, vault)?.set_secret(key.as_bytes())
}

pub fn load(server_url: &str, vault: &str) -> Option<Key> {
    let secret = entry(server_url, vault).ok()?.get_secret().ok()?;
    Key::from_bytes(&secret).ok()
}

/// Gerät abmelden: Ohne Schlüssel gleicht es den Tresor nicht mehr ab.
pub fn forget(server_url: &str, vault: &str) {
    if let Err(error) = entry(server_url, vault).and_then(|entry| entry.delete_credential()) {
        tracing::debug!(%error, "Tresorschlüssel nicht entfernt");
    }
}

/// Probiert `secret` als Passphrase und als Wiederherstellungsschlüssel gegen alle Hüllen.
/// Passkeys gehen nur im Browser.
pub fn unlock(wrappings: &[Vec<u8>], secret: &str) -> Option<Key> {
    wrappings
        .iter()
        .filter_map(|data| Wrapping::from_bytes(data).ok())
        .find_map(|wrapping| match wrapping {
            Wrapping::Passphrase { .. } => wrapping.open_with_passphrase(secret).ok(),
            Wrapping::Recovery { .. } => wrapping.open_with_recovery(secret).ok(),
            Wrapping::Passkey { .. } => None,
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unlocks_with_passphrase_or_recovery_words_only() {
        let vault = Key::random().unwrap();
        let (words, recovery) = Wrapping::for_recovery(&vault).unwrap();
        let wrappings = [
            vec![0xff, 1, 2],
            Wrapping::for_passphrase(&vault, "Velo fahren")
                .unwrap()
                .to_bytes()
                .unwrap(),
            recovery.to_bytes().unwrap(),
        ];

        let by_passphrase = unlock(&wrappings, "Velo fahren").unwrap();
        assert_eq!(by_passphrase.as_bytes(), vault.as_bytes());
        let by_words = unlock(&wrappings, &words).unwrap();
        assert_eq!(by_words.as_bytes(), vault.as_bytes());
        assert!(unlock(&wrappings, "falsch").is_none());
    }
}
