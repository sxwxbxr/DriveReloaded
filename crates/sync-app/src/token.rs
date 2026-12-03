//! Geräte-Token im Schlüsselbund des Systems, nie in der Einstellungsdatei.

use keyring::Entry;

const SERVICE: &str = "DriveReloaded";

pub fn store(server_url: &str, token: &str) -> keyring::Result<()> {
    Entry::new(SERVICE, server_url)?.set_password(token)
}

pub fn load(server_url: &str) -> keyring::Result<String> {
    Entry::new(SERVICE, server_url)?.get_password()
}
