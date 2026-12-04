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

fn sample_file(path: &str, blob: &[u8]) -> DirectoryFile {
    DirectoryFile {
        path: path.into(),
        blob: "b".repeat(16),
        size: 3,
        modified: 1_733_300_000_000,
        blake3: "00".repeat(32),
        header: header_digest(blob),
        other: Default::default(),
    }
}

#[test]
fn directory_round_trips_and_keeps_unknown_fields() {
    let vault = Key::random().unwrap();
    let blob = encrypt_file(&vault, b"abc").unwrap();
    let raw = serde_json::json!({
        "version": 1,
        "folders": ["Steuern", "Leer"],
        "files": [{"path": "Steuern/2025.pdf", "blob": "b".repeat(16), "size": 3,
                   "modified": 1, "blake3": "00", "header": header_digest(&blob), "neu": true}],
        "spaeter": {"x": 1}
    });
    let sealed = encrypt_file(&vault, raw.to_string().as_bytes()).unwrap();

    let directory = Directory::open(&vault, &sealed).unwrap();
    assert_eq!(directory.folders, ["Steuern", "Leer"]);
    assert_eq!(directory.files[0].path, "Steuern/2025.pdf");

    let again = Directory::open(&vault, &directory.seal(&vault).unwrap()).unwrap();
    assert_eq!(again, directory);
    let plain = decrypt_file(&vault, &again.seal(&vault).unwrap()).unwrap();
    let back: serde_json::Value = serde_json::from_slice(&plain).unwrap();
    assert_eq!(back["spaeter"]["x"], 1);
    assert_eq!(back["files"][0]["neu"], true);
}

#[test]
fn directory_opens_only_with_its_key_and_version() {
    let vault = Key::random().unwrap();
    let sealed = Directory::default().seal(&vault).unwrap();
    assert_eq!(
        Directory::open(&Key::random().unwrap(), &sealed).unwrap_err(),
        Error::Decrypt
    );
    let newer = encrypt_file(&vault, br#"{"version":2,"files":[]}"#).unwrap();
    assert_eq!(
        Directory::open(&vault, &newer).unwrap_err(),
        Error::InvalidInput
    );
}

#[test]
fn swapped_blob_fails_the_header_check() {
    let vault = Key::random().unwrap();
    let ours = encrypt_file(&vault, b"meins").unwrap();
    let other = encrypt_file(&vault, b"fremd").unwrap();
    let file = sample_file("a.txt", &ours);

    // Beide Blobs entschlüsseln mit dem Tresorschlüssel; nur der Kopf verrät den Tausch.
    assert!(decrypt_file(&vault, &other).is_ok());
    assert_eq!(Directory::check_header(&file, &ours), Ok(()));
    assert_eq!(Directory::check_header(&file, &other), Err(Error::Decrypt));
    assert_eq!(
        Directory::check_header(&file, &ours[..HEADER_LEN - 1]),
        Err(Error::Decrypt)
    );
}

#[test]
fn oversized_directory_is_refused() {
    let vault = Key::random().unwrap();
    // ~17 MB JSON, verschlüsselt etwas mehr.
    let directory = Directory {
        files: (0..17 * 1024)
            .map(|i| sample_file(&format!("{i:0>1000}"), b""))
            .collect(),
        ..Directory::default()
    };
    assert_eq!(directory.seal(&vault).unwrap_err(), Error::InvalidInput);
}

#[test]
fn directory_with_unsafe_paths_or_blob_ids_is_refused() {
    let vault = Key::random().unwrap();
    let open = |folders: &[&str], files: &[(&str, &str)]| {
        let files: Vec<_> = files
            .iter()
            .map(|(path, blob)| {
                serde_json::json!({"path": path, "blob": blob, "size": 0, "modified": 0,
                                   "blake3": "", "header": ""})
            })
            .collect();
        let raw = serde_json::json!({"version": 1, "folders": folders, "files": files});
        Directory::open(
            &vault,
            &encrypt_file(&vault, raw.to_string().as_bytes()).unwrap(),
        )
    };
    let blob = "a".repeat(16);
    assert!(open(&["A", "A/B"], &[("A/b.txt", &blob)]).is_ok());
    for bad in [
        "../x", "a/../x", "./x", "a//b", "/x", "x/", "", "a\\b", "a\0b", "..",
    ] {
        assert_eq!(
            open(&[], &[(bad, &blob)]).unwrap_err(),
            Error::InvalidInput,
            "{bad:?}"
        );
        assert_eq!(
            open(&[bad], &[]).unwrap_err(),
            Error::InvalidInput,
            "{bad:?}"
        );
    }
    assert!(open(&[], &[("a", &blob), ("a", &blob)]).is_err());
    assert!(open(&["a"], &[("a", &blob)]).is_err());
    assert!(open(&[], &[("a", &blob), ("a/b", &blob)]).is_err());
    assert!(open(&["a/b"], &[("a", &blob)]).is_err());
    for bad_blob in ["kurz", "../../../../etc/pass", &"a".repeat(65)] {
        assert!(open(&[], &[("a", bad_blob)]).is_err(), "{bad_blob:?}");
    }

    let mut unsafe_dir = Directory::default();
    unsafe_dir.folders.push("../raus".into());
    assert_eq!(unsafe_dir.seal(&vault).unwrap_err(), Error::InvalidInput);
}
