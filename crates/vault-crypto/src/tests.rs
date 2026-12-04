use super::*;

#[test]
fn wrapped_key_opens_only_with_the_right_kek() {
    let vault = Key::random().unwrap();
    let kek = Key::random().unwrap();
    let wrapped = wrap(&kek, &vault).unwrap();
    assert_eq!(wrapped.len(), WRAPPED_LEN);
    assert_eq!(unwrap(&kek, &wrapped).unwrap().as_bytes(), vault.as_bytes());
    assert_eq!(
        unwrap(&Key::random().unwrap(), &wrapped).unwrap_err(),
        Error::Decrypt
    );
    assert_eq!(
        unwrap(&kek, &wrapped[1..]).unwrap_err(),
        Error::InvalidInput
    );
}

#[test]
fn passphrase_derivation_depends_on_passphrase_and_salt() {
    // Wenig Speicher, damit der Test schnell bleibt; die echten Werte prüft der nächste Test.
    let salt = [7; SALT_LEN];
    let a = argon2id("Velo fahren", &salt, 64, 1).unwrap();
    assert_eq!(
        argon2id("Velo fahren", &salt, 64, 1).unwrap().as_bytes(),
        a.as_bytes()
    );
    assert_ne!(
        argon2id("Velo fahren!", &salt, 64, 1).unwrap().as_bytes(),
        a.as_bytes()
    );
    assert_ne!(
        argon2id("Velo fahren", &[8; SALT_LEN], 64, 1)
            .unwrap()
            .as_bytes(),
        a.as_bytes()
    );
}

#[test]
fn passphrase_is_normalized_to_nfc() {
    let salt = [3; SALT_LEN];
    let nfc = kek_from_passphrase("B\u{e4}r", &salt).unwrap();
    let nfd = kek_from_passphrase("Ba\u{308}r", &salt).unwrap();
    assert_eq!(nfc.as_bytes(), nfd.as_bytes());
}

#[test]
fn vault_and_file_keys_are_not_interchangeable() {
    let vault = Key::random().unwrap();
    let sealed = encrypt_file(&vault, b"x").unwrap();
    // Der eingepackte Dateischlüssel im Kopf lässt sich nicht als Tresorschlüssel auspacken.
    assert_eq!(
        unwrap(&vault, &sealed[1..1 + WRAPPED_LEN]).unwrap_err(),
        Error::Decrypt
    );
}

#[test]
fn decryptor_rejects_chunks_after_the_last() {
    let vault = Key::random().unwrap();
    let sealed = encrypt_file(&vault, b"hallo").unwrap();
    let (header, body) = sealed.split_at(HEADER_LEN);
    let mut decryptor = FileDecryptor::new(&vault, header).unwrap();
    assert_eq!(decryptor.decrypt_chunk(body, true).unwrap(), b"hallo");
    assert_eq!(
        decryptor.decrypt_chunk(body, true).unwrap_err(),
        Error::Decrypt
    );
}

#[test]
fn passphrase_uses_the_agreed_argon2id_cost() {
    assert_eq!((ARGON2_MIB, ARGON2_PASSES), (64, 3));
}

#[test]
fn prf_output_must_be_long_enough() {
    assert!(kek_from_prf(&[1; 32]).is_ok());
    assert_eq!(kek_from_prf(&[1; 16]).unwrap_err(), Error::InvalidInput);
    assert_ne!(
        kek_from_prf(&[1; 32]).unwrap().as_bytes(),
        kek_from_prf(&[2; 32]).unwrap().as_bytes()
    );
}

#[test]
fn recovery_phrase_has_24_words_and_tolerates_case_and_spacing() {
    let (words, kek) = new_recovery_phrase().unwrap();
    assert_eq!(words.split(' ').count(), 24);
    let sloppy = format!("  {}\n", words.to_uppercase().replace(' ', "   "));
    assert_eq!(
        kek_from_recovery_phrase(&sloppy).unwrap().as_bytes(),
        kek.as_bytes()
    );
}

#[test]
fn recovery_phrase_with_a_typo_is_rejected() {
    let (words, _) = new_recovery_phrase().unwrap();
    let mut list: Vec<&str> = words.split(' ').collect();
    // Anderes gültiges Wort an erster Stelle: die Prüfsumme stimmt dann (fast sicher) nicht mehr.
    list[0] = if list[0] == "abandon" {
        "ability"
    } else {
        "abandon"
    };
    assert_eq!(
        kek_from_recovery_phrase(&list.join(" ")).unwrap_err(),
        Error::InvalidInput
    );
    assert_eq!(
        kek_from_recovery_phrase("velo auto zug").unwrap_err(),
        Error::InvalidInput
    );
}

#[test]
fn files_round_trip_at_chunk_boundaries() {
    let vault = Key::random().unwrap();
    for len in [0, 1, CHUNK_LEN - 1, CHUNK_LEN, CHUNK_LEN + 1, 2 * CHUNK_LEN] {
        let plain: Vec<u8> = (0..len).map(|i| i as u8).collect();
        let sealed = encrypt_file(&vault, &plain).unwrap();
        let chunks = len.div_ceil(CHUNK_LEN).max(1);
        assert_eq!(
            sealed.len(),
            HEADER_LEN + len + chunks * TAG_LEN,
            "Länge {len}"
        );
        assert_eq!(decrypt_file(&vault, &sealed).unwrap(), plain, "Länge {len}");
    }
}

#[test]
fn tampered_or_truncated_files_are_rejected() {
    let vault = Key::random().unwrap();
    let plain = vec![42; 2 * CHUNK_LEN + 10];
    let sealed = encrypt_file(&vault, &plain).unwrap();

    let mut flipped = sealed.clone();
    flipped[HEADER_LEN + 5] ^= 1;
    assert_eq!(decrypt_file(&vault, &flipped).unwrap_err(), Error::Decrypt);

    // Letztes Stück weg: das vorletzte war nicht als letztes verschlüsselt.
    let cut = &sealed[..HEADER_LEN + 2 * (CHUNK_LEN + TAG_LEN)];
    assert_eq!(decrypt_file(&vault, cut).unwrap_err(), Error::Decrypt);

    // Erste zwei Stücke vertauscht: die Stücknummer stimmt nicht.
    let full = CHUNK_LEN + TAG_LEN;
    let (head, body) = sealed.split_at(HEADER_LEN);
    let swapped = [
        head,
        &body[full..2 * full],
        &body[..full],
        &body[2 * full..],
    ]
    .concat();
    assert_eq!(decrypt_file(&vault, &swapped).unwrap_err(), Error::Decrypt);

    assert_eq!(
        decrypt_file(&Key::random().unwrap(), &sealed).unwrap_err(),
        Error::Decrypt
    );
}

#[test]
fn only_the_last_chunk_may_be_short() {
    let (_, mut encryptor) = FileEncryptor::new(&Key::random().unwrap()).unwrap();
    assert_eq!(
        encryptor.encrypt_chunk(&[1; 10], false).unwrap_err(),
        Error::InvalidInput
    );
    assert_eq!(
        encryptor
            .encrypt_chunk(&vec![1; CHUNK_LEN + 1], true)
            .unwrap_err(),
        Error::InvalidInput
    );
}

#[test]
fn key_debug_output_hides_the_bytes() {
    assert_eq!(
        format!("{:?}", Key::from_bytes(&[9; KEY_LEN]).unwrap()),
        "Key(…)"
    );
}
