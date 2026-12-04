//! Hülle eines Entsperrwegs (`data` im Vertrag S11): alles, was der Client braucht, um den
//! Tresorschlüssel mit Passphrase, Passkey oder Wiederherstellungsschlüssel wieder auszupacken.
//!
//! Aufbau: Version (1) ‖ Art (1) ‖ Parameter der Art ‖ eingepackter Tresorschlüssel ([`WRAPPED_LEN`]).
//! - Passphrase: Argon2-KiB (u32 BE) ‖ Durchläufe (u32 BE) ‖ Salz ([`SALT_LEN`])
//! - Passkey: PRF-Salz ([`PRF_SALT_LEN`]) ‖ Länge Credential-ID (u16 BE) ‖ Credential-ID
//! - Wiederherstellung: nichts

use crate::*;

/// Eingabe für die WebAuthn-PRF-Erweiterung (`eval.first`); je Passkey zufällig.
pub const PRF_SALT_LEN: usize = 32;
const WRAPPING_VERSION: u8 = 1;
const KIND_PASSPHRASE: u8 = 1;
const KIND_PASSKEY: u8 = 2;
const KIND_RECOVERY: u8 = 3;
/// WebAuthn erlaubt Credential-IDs bis 1023 Byte.
const MAX_CREDENTIAL_ID: usize = 1023;
/// Obergrenzen für Parameter aus der Hülle: Sie kommt vom Server und darf den Client nicht lahmlegen.
const MAX_ARGON2_KIB: u32 = 1024 * 1024;
const MAX_ARGON2_PASSES: u32 = 10;

#[derive(Debug, PartialEq, Eq)]
pub enum Wrapping {
    Passphrase {
        kib: u32,
        passes: u32,
        salt: [u8; SALT_LEN],
        wrapped: Vec<u8>,
    },
    Passkey {
        prf_salt: [u8; PRF_SALT_LEN],
        credential_id: Vec<u8>,
        wrapped: Vec<u8>,
    },
    Recovery {
        wrapped: Vec<u8>,
    },
}

impl Wrapping {
    /// Neue Passphrase-Hülle mit den vereinbarten Argon2-Kosten.
    pub fn for_passphrase(vault: &Key, passphrase: &str) -> Result<Wrapping> {
        let salt = random_salt()?;
        let kek = argon2id(passphrase, &salt, ARGON2_MIB * 1024, ARGON2_PASSES)?;
        Ok(Wrapping::Passphrase {
            kib: ARGON2_MIB * 1024,
            passes: ARGON2_PASSES,
            salt,
            wrapped: wrap(&kek, vault)?,
        })
    }

    /// Zufälliges PRF-Salz; geht beim Registrieren bzw. Anmelden an `navigator.credentials`.
    pub fn new_prf_salt() -> Result<[u8; PRF_SALT_LEN]> {
        let mut salt = [0; PRF_SALT_LEN];
        getrandom::fill(&mut salt).map_err(|_| Error::Random)?;
        Ok(salt)
    }

    /// Passkey-Hülle aus der PRF-Ausgabe, die der Browser für `prf_salt` geliefert hat.
    pub fn for_passkey(
        vault: &Key,
        credential_id: &[u8],
        prf_salt: [u8; PRF_SALT_LEN],
        prf_output: &[u8],
    ) -> Result<Wrapping> {
        if credential_id.is_empty() || credential_id.len() > MAX_CREDENTIAL_ID {
            return Err(Error::InvalidInput);
        }
        Ok(Wrapping::Passkey {
            prf_salt,
            credential_id: credential_id.to_vec(),
            wrapped: wrap(&kek_from_prf(prf_output)?, vault)?,
        })
    }

    /// Neuer Wiederherstellungsschlüssel: die 24 Wörter für den Nutzer und die Hülle für den Server.
    pub fn for_recovery(vault: &Key) -> Result<(String, Wrapping)> {
        let (words, kek) = new_recovery_phrase()?;
        let wrapped = wrap(&kek, vault)?;
        Ok((words, Wrapping::Recovery { wrapped }))
    }

    /// Passt die Eingabe nicht zur Art der Hülle, kommt [`Error::InvalidInput`].
    pub fn open_with_passphrase(&self, passphrase: &str) -> Result<Key> {
        match self {
            Wrapping::Passphrase {
                kib,
                passes,
                salt,
                wrapped,
            } => unwrap(&argon2id(passphrase, salt, *kib, *passes)?, wrapped),
            _ => Err(Error::InvalidInput),
        }
    }

    pub fn open_with_prf(&self, prf_output: &[u8]) -> Result<Key> {
        match self {
            Wrapping::Passkey { wrapped, .. } => unwrap(&kek_from_prf(prf_output)?, wrapped),
            _ => Err(Error::InvalidInput),
        }
    }

    pub fn open_with_recovery(&self, words: &str) -> Result<Key> {
        match self {
            Wrapping::Recovery { wrapped } => unwrap(&kek_from_recovery_phrase(words)?, wrapped),
            _ => Err(Error::InvalidInput),
        }
    }

    /// Die Felder sind öffentlich; eine zu lange Credential-ID ergibt [`Error::InvalidInput`].
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut out = vec![WRAPPING_VERSION];
        let wrapped = match self {
            Wrapping::Passphrase {
                kib,
                passes,
                salt,
                wrapped,
            } => {
                out.push(KIND_PASSPHRASE);
                out.extend(kib.to_be_bytes());
                out.extend(passes.to_be_bytes());
                out.extend(salt);
                wrapped
            }
            Wrapping::Passkey {
                prf_salt,
                credential_id,
                wrapped,
            } => {
                out.push(KIND_PASSKEY);
                out.extend(prf_salt);
                if credential_id.is_empty() || credential_id.len() > MAX_CREDENTIAL_ID {
                    return Err(Error::InvalidInput);
                }
                let len = u16::try_from(credential_id.len()).map_err(|_| Error::InvalidInput)?;
                out.extend(len.to_be_bytes());
                out.extend(credential_id);
                wrapped
            }
            Wrapping::Recovery { wrapped } => {
                out.push(KIND_RECOVERY);
                wrapped
            }
        };
        out.extend(wrapped);
        Ok(out)
    }

    /// Liest eine Hülle vom Server; jede Länge und jeder Parameter wird geprüft.
    pub fn from_bytes(data: &[u8]) -> Result<Wrapping> {
        let mut r = Reader(data);
        if r.take(1)? != [WRAPPING_VERSION] {
            return Err(Error::InvalidInput);
        }
        let wrapping = match r.take(1)?[0] {
            KIND_PASSPHRASE => {
                let kib = r.u32()?;
                let passes = r.u32()?;
                if !(ARGON2_MIB * 1024..=MAX_ARGON2_KIB).contains(&kib)
                    || !(ARGON2_PASSES..=MAX_ARGON2_PASSES).contains(&passes)
                {
                    return Err(Error::InvalidInput);
                }
                let salt = r.array()?;
                Wrapping::Passphrase {
                    kib,
                    passes,
                    salt,
                    wrapped: r.take(WRAPPED_LEN)?.to_vec(),
                }
            }
            KIND_PASSKEY => {
                let prf_salt = r.array()?;
                let len = usize::from(u16::from_be_bytes(r.array()?));
                if len == 0 || len > MAX_CREDENTIAL_ID {
                    return Err(Error::InvalidInput);
                }
                Wrapping::Passkey {
                    prf_salt,
                    credential_id: r.take(len)?.to_vec(),
                    wrapped: r.take(WRAPPED_LEN)?.to_vec(),
                }
            }
            KIND_RECOVERY => Wrapping::Recovery {
                wrapped: r.take(WRAPPED_LEN)?.to_vec(),
            },
            _ => return Err(Error::InvalidInput),
        };
        if !r.0.is_empty() {
            return Err(Error::InvalidInput);
        }
        Ok(wrapping)
    }
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        if self.0.len() < n {
            return Err(Error::InvalidInput);
        }
        let (head, rest) = self.0.split_at(n);
        self.0 = rest;
        Ok(head)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        self.take(N)?.try_into().map_err(|_| Error::InvalidInput)
    }

    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_be_bytes(self.array()?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_kind_round_trips_through_bytes_and_opens() {
        let vault = Key::random().unwrap();

        let w = Wrapping::for_passphrase(&vault, "Velo fahren").unwrap();
        let w = Wrapping::from_bytes(&w.to_bytes().unwrap()).unwrap();
        assert_eq!(
            w.open_with_passphrase("Velo fahren").unwrap().as_bytes(),
            vault.as_bytes()
        );
        assert_eq!(
            w.open_with_passphrase("Velo fahren!").unwrap_err(),
            Error::Decrypt
        );

        let prf = [5; 32];
        let w = Wrapping::for_passkey(&vault, b"cred", Wrapping::new_prf_salt().unwrap(), &prf)
            .unwrap();
        let w = Wrapping::from_bytes(&w.to_bytes().unwrap()).unwrap();
        assert_eq!(w.open_with_prf(&prf).unwrap().as_bytes(), vault.as_bytes());
        assert_eq!(w.open_with_prf(&[6; 32]).unwrap_err(), Error::Decrypt);
        let Wrapping::Passkey { credential_id, .. } = &w else {
            panic!("Passkey-Hülle erwartet")
        };
        assert_eq!(credential_id, b"cred");

        let (words, w) = Wrapping::for_recovery(&vault).unwrap();
        let w = Wrapping::from_bytes(&w.to_bytes().unwrap()).unwrap();
        assert_eq!(
            w.open_with_recovery(&words).unwrap().as_bytes(),
            vault.as_bytes()
        );
    }

    #[test]
    fn wrong_kind_of_secret_is_rejected() {
        let (_, w) = Wrapping::for_recovery(&Key::random().unwrap()).unwrap();
        assert_eq!(
            w.open_with_passphrase("x").unwrap_err(),
            Error::InvalidInput
        );
        assert_eq!(w.open_with_prf(&[1; 32]).unwrap_err(), Error::InvalidInput);
    }

    #[test]
    fn malformed_or_hostile_data_is_rejected() {
        let passphrase = Wrapping::Passphrase {
            kib: ARGON2_MIB * 1024,
            passes: ARGON2_PASSES,
            salt: [1; SALT_LEN],
            wrapped: vec![0; WRAPPED_LEN],
        }
        .to_bytes()
        .unwrap();
        assert!(Wrapping::from_bytes(&passphrase).is_ok());
        for bad in [
            &passphrase[..passphrase.len() - 1],    // abgeschnitten
            &[&passphrase[..], &[0]].concat()[..],  // angehängt
            &[&[2], &passphrase[1..]].concat()[..], // unbekannte Version
            &[&passphrase[..1], &[9], &passphrase[2..]].concat()[..], // unbekannte Art
            &[],
        ] {
            assert_eq!(Wrapping::from_bytes(bad).unwrap_err(), Error::InvalidInput);
        }

        // Riesiger Speicherbedarf oder zu schwache Kosten vom Server werden nicht übernommen.
        for (kib, passes) in [(MAX_ARGON2_KIB + 1, 3), (1024, 3), (65536, 1), (65536, 11)] {
            let mut data = passphrase.clone();
            data[2..6].copy_from_slice(&u32::to_be_bytes(kib));
            data[6..10].copy_from_slice(&u32::to_be_bytes(passes));
            assert_eq!(
                Wrapping::from_bytes(&data).unwrap_err(),
                Error::InvalidInput
            );
        }

        let vault = Key::random().unwrap();
        assert_eq!(
            Wrapping::for_passkey(&vault, &[], [0; PRF_SALT_LEN], &[1; 32]).unwrap_err(),
            Error::InvalidInput
        );
        let mut long = Wrapping::Passkey {
            prf_salt: [0; PRF_SALT_LEN],
            credential_id: vec![1],
            wrapped: vec![0; WRAPPED_LEN],
        }
        .to_bytes()
        .unwrap();
        long[2 + PRF_SALT_LEN..4 + PRF_SALT_LEN].copy_from_slice(&0u16.to_be_bytes());
        assert_eq!(
            Wrapping::from_bytes(&long).unwrap_err(),
            Error::InvalidInput
        );
    }

    #[test]
    fn largest_wrapping_fits_the_4_kb_limit() {
        let w = Wrapping::Passkey {
            prf_salt: [0; PRF_SALT_LEN],
            credential_id: vec![1; MAX_CREDENTIAL_ID],
            wrapped: vec![0; WRAPPED_LEN],
        };
        assert!(w.to_bytes().unwrap().len() <= 4096);
        let too_long = Wrapping::Passkey {
            prf_salt: [0; PRF_SALT_LEN],
            credential_id: vec![1; MAX_CREDENTIAL_ID + 1],
            wrapped: vec![0; WRAPPED_LEN],
        };
        assert_eq!(too_long.to_bytes().unwrap_err(), Error::InvalidInput);
    }
}
