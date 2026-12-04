//! Abgleich-Szenarien mit zwei Rechnern und einer Server-Attrappe.

mod support;

use std::sync::Arc;

use drivereloaded_sync_core::testing::FakeRemote;
use drivereloaded_sync_core::{RemoteError, SyncError};
use support::{Client, path};

fn setup() -> (Arc<FakeRemote>, Client, Client) {
    let remote = Arc::new(FakeRemote::new());
    let laptop = Client::new("Laptop", &remote);
    let desktop = Client::new("PC", &remote);
    (remote, laptop, desktop)
}

#[test]
fn new_files_reach_the_other_computer() {
    let (remote, mut laptop, mut desktop) = setup();
    laptop.write("Ordner/Bericht.docx", b"Entwurf");

    let report = laptop.sync().unwrap();
    assert_eq!(report.uploaded, vec![path("Ordner/Bericht.docx")]);
    desktop.sync().unwrap();

    assert_eq!(
        desktop.read("Ordner/Bericht.docx").as_deref(),
        Some(&b"Entwurf"[..])
    );
    assert_eq!(remote.contents(), laptop.contents());
}

#[test]
fn edits_flow_both_ways() {
    let (_, mut laptop, mut desktop) = setup();
    laptop.write("a.txt", b"1");
    laptop.sync().unwrap();
    desktop.sync().unwrap();

    desktop.write("a.txt", b"2");
    desktop.sync().unwrap();
    laptop.sync().unwrap();
    assert_eq!(laptop.read("a.txt").as_deref(), Some(&b"2"[..]));

    laptop.write("a.txt", b"3");
    laptop.sync().unwrap();
    desktop.sync().unwrap();
    assert_eq!(desktop.read("a.txt").as_deref(), Some(&b"3"[..]));
}

#[test]
fn edits_made_in_the_web_interface_are_downloaded() {
    let (remote, mut laptop, _) = setup();
    remote.put("Web.txt", b"im Browser angelegt");

    laptop.sync().unwrap();

    assert_eq!(
        laptop.read("Web.txt").as_deref(),
        Some(&b"im Browser angelegt"[..])
    );
}

#[test]
fn conflicting_edits_keep_both_versions() {
    let (remote, mut laptop, mut desktop) = setup();
    laptop.write("a.txt", b"Basis");
    laptop.sync().unwrap();
    desktop.sync().unwrap();

    laptop.write("a.txt", b"vom Laptop");
    desktop.write("a.txt", b"vom PC");
    laptop.sync().unwrap();
    let report = desktop.sync().unwrap();
    laptop.sync().unwrap();

    assert_eq!(report.conflict_copies, vec![path("a.txt")]);
    let files = remote.contents();
    assert_eq!(files.len(), 2);
    assert_eq!(files[&path("a.txt")], b"vom Laptop");
    let copy = files
        .keys()
        .find(|p| p.as_str().starts_with("a (Konflikt PC "))
        .expect("Konfliktkopie fehlt");
    assert_eq!(files[copy], b"vom PC");
    assert_eq!(laptop.contents(), files);
    assert_eq!(desktop.contents(), files);
}

#[test]
fn deletions_propagate_and_land_in_the_local_trash() {
    let (remote, mut laptop, mut desktop) = setup();
    laptop.write("weg.txt", b"x");
    laptop.sync().unwrap();
    desktop.sync().unwrap();

    laptop.remove("weg.txt");
    assert_eq!(laptop.sync().unwrap().deleted_remote, vec![path("weg.txt")]);
    assert_eq!(desktop.sync().unwrap().deleted_local, vec![path("weg.txt")]);

    assert!(remote.contents().is_empty());
    assert!(desktop.read("weg.txt").is_none());
    assert_eq!(std::fs::read(desktop.trash.join("weg.txt")).unwrap(), b"x");
}

#[test]
fn an_edit_wins_over_a_deletion() {
    let (remote, mut laptop, mut desktop) = setup();
    laptop.write("a.txt", b"1");
    laptop.sync().unwrap();
    desktop.sync().unwrap();

    laptop.remove("a.txt");
    desktop.write("a.txt", b"bearbeitet");
    desktop.sync().unwrap();
    laptop.sync().unwrap();

    assert_eq!(remote.contents()[&path("a.txt")], b"bearbeitet");
    assert_eq!(laptop.read("a.txt").as_deref(), Some(&b"bearbeitet"[..]));
}

#[test]
fn mass_deletion_is_held_back_until_confirmed() {
    let (remote, mut laptop, _) = setup();
    for i in 0..40 {
        laptop.write(&format!("{i}.txt"), b"x");
    }
    laptop.sync().unwrap();
    for i in 0..30 {
        laptop.remove(&format!("{i}.txt"));
    }

    let report = laptop.sync().unwrap();
    let held_back = report.held_back_deletions.unwrap();
    assert_eq!(held_back.deletions, 30);
    assert_eq!(remote.contents().len(), 40);

    laptop.engine.options_mut().allow_mass_deletion = Some(held_back);
    laptop.sync().unwrap();
    assert_eq!(remote.contents().len(), 10);
}

#[test]
fn confirmation_covers_only_the_shown_number_of_deletions() {
    let (remote, mut laptop, _) = setup();
    for i in 0..40 {
        laptop.write(&format!("{i}.txt"), b"x");
    }
    laptop.sync().unwrap();
    for i in 0..30 {
        laptop.remove(&format!("{i}.txt"));
    }
    let held_back = laptop.sync().unwrap().held_back_deletions.unwrap();

    // Nach der Anzeige verschwinden weitere Dateien.
    laptop.remove("30.txt");
    laptop.engine.options_mut().allow_mass_deletion = Some(held_back);
    let report = laptop.sync().unwrap();

    assert_eq!(report.held_back_deletions.map(|m| m.deletions), Some(31));
    assert_eq!(remote.contents().len(), 40);
}

#[test]
fn sync_resumes_after_network_failure() {
    let (remote, mut laptop, mut desktop) = setup();
    for i in 0..10 {
        laptop.write(&format!("{i}.txt"), format!("{i}").as_bytes());
    }
    remote.inject_failures(300, 7);
    for _ in 0..50 {
        if laptop.sync().is_ok() && desktop.sync().is_ok() {
            break;
        }
    }
    remote.stop_failures();
    laptop.sync().unwrap();
    desktop.sync().unwrap();

    assert_eq!(remote.contents().len(), 10);
    assert_eq!(laptop.contents(), remote.contents());
    assert_eq!(desktop.contents(), remote.contents());
}

#[test]
fn unreachable_server_is_reported_as_error() {
    let (remote, mut laptop, _) = setup();
    remote.inject_failures(1000, 1);

    let error = laptop.sync().unwrap_err();

    assert!(matches!(
        error,
        SyncError::Remote(RemoteError::Unavailable(_))
    ));
}

#[cfg(unix)]
#[test]
fn downloads_never_follow_symlinked_folders_out_of_the_root() {
    let (remote, mut laptop, _) = setup();
    let outside = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(outside.path(), laptop.root.join("link")).unwrap();
    remote.put("link/neu.txt", b"vom Server");

    let report = laptop.sync().unwrap();

    // Der Ordner `link` und die Datei darin scheitern beide.
    assert_eq!(report.failed.len(), 2);
    assert!(!outside.path().join("neu.txt").exists());
}

#[test]
fn a_corrupted_download_is_rejected_and_never_uploaded() {
    let (remote, mut laptop, _) = setup();
    remote.put("a.txt", b"vollstaendiger Inhalt");
    remote.corrupt_downloads(true);

    let report = laptop.sync().unwrap();

    assert_eq!(report.failed.len(), 1);
    assert!(report.uploaded.is_empty());
    assert!(
        laptop.read("a.txt").is_none(),
        "kaputte Datei darf nicht im Sync-Ordner landen"
    );
    assert_eq!(remote.contents()[&path("a.txt")], b"vollstaendiger Inhalt");

    remote.corrupt_downloads(false);
    laptop.sync().unwrap();
    assert_eq!(
        laptop.read("a.txt").as_deref(),
        Some(&b"vollstaendiger Inhalt"[..])
    );
}

#[test]
fn files_without_server_hash_are_compared_after_download() {
    let (remote, mut laptop, _) = setup();
    remote.put("gleich.txt", b"gleich");
    remote.put("anders.txt", b"Server");
    remote.hide_hashes(true);
    laptop.write("gleich.txt", b"gleich");
    laptop.write("anders.txt", b"lokal");

    let report = laptop.sync().unwrap();

    assert_eq!(report.conflict_copies, vec![path("anders.txt")]);
    assert_eq!(laptop.read("anders.txt").as_deref(), Some(&b"Server"[..]));
    assert_eq!(
        remote.contents().len(),
        3,
        "nur die Konfliktkopie kommt dazu"
    );
}

#[test]
fn a_full_listing_keeps_synced_files_the_server_has_not_hashed() {
    let (remote, mut laptop, _) = setup();
    remote.put("samba.txt", b"x");
    laptop.sync().unwrap();
    remote.hide_hashes(true);
    remote.expire_cursor();

    let report = laptop.sync().unwrap();

    assert!(report.deleted_local.is_empty());
    assert_eq!(laptop.read("samba.txt").as_deref(), Some(&b"x"[..]));
}

/// Steht für den Plattform-Client: schreibt den Inhalt sofort, zählt aber,
/// dass der Kern einen Platzhalter statt eines Downloads verlangt hat.
struct CountingPlaceholders {
    remote: Arc<FakeRemote>,
    created: Arc<std::sync::Mutex<Vec<drivereloaded_sync_core::SyncPath>>>,
}

impl drivereloaded_sync_core::placeholder::Placeholders for CountingPlaceholders {
    fn create(
        &self,
        target: &std::path::Path,
        file: &drivereloaded_sync_core::RemoteFile,
    ) -> std::io::Result<()> {
        self.created.lock().unwrap().push(file.path.clone());
        std::fs::write(target, &self.remote.contents()[&file.path])
    }
}

#[test]
fn placeholder_mode_creates_placeholders_instead_of_downloading() {
    let (remote, mut laptop, mut desktop) = setup();
    laptop.write("Ordner/a.txt", b"vom Laptop");
    laptop.sync().unwrap();
    let created = Arc::new(std::sync::Mutex::new(Vec::new()));
    desktop
        .engine
        .use_placeholders(Box::new(CountingPlaceholders {
            remote: Arc::clone(&remote),
            created: Arc::clone(&created),
        }));

    let report = desktop.sync().unwrap();

    assert_eq!(report.downloaded, vec![path("Ordner/a.txt")]);
    assert_eq!(*created.lock().unwrap(), vec![path("Ordner/a.txt")]);
    let again = desktop.sync().unwrap();
    assert!(again.uploaded.is_empty() && again.downloaded.is_empty());
}

#[test]
fn too_large_files_are_reported_and_not_retried_until_they_change() {
    let (remote, mut laptop, _) = setup();
    remote.max_upload(Some(4));
    laptop.write("gross.bin", b"12345");

    let report = laptop.sync().unwrap();
    assert_eq!(report.too_large, vec![path("gross.bin")]);
    assert!(report.failed.is_empty());

    // Auch wenn der Server es jetzt annähme: unverändert wird nicht neu hochgeladen.
    remote.max_upload(None);
    assert_eq!(laptop.sync().unwrap().too_large, vec![path("gross.bin")]);
    assert!(remote.contents().is_empty());

    laptop.write("gross.bin", b"123456");
    let report = laptop.sync().unwrap();
    assert_eq!(report.uploaded, vec![path("gross.bin")]);
    assert!(report.too_large.is_empty());
}

#[test]
fn full_server_pauses_uploads_but_not_downloads() {
    let (remote, mut laptop, _) = setup();
    remote.storage_full(true);
    remote.put("vom-Server.txt", b"neu");
    laptop.write("a.txt", b"1");

    let report = laptop.sync().unwrap();
    assert!(report.storage_full);
    assert!(report.failed.is_empty());
    assert_eq!(report.downloaded, vec![path("vom-Server.txt")]);

    // Während der Pause wird nicht neu versucht, auch wenn wieder Platz ist.
    remote.storage_full(false);
    assert!(laptop.sync().unwrap().storage_full);
    assert!(!remote.contents().contains_key(&path("a.txt")));
}

#[test]
fn uploads_resume_after_the_pause_once_there_is_space() {
    let (remote, mut laptop, _) = setup();
    laptop.engine.options_mut().storage_full_pause = std::time::Duration::ZERO;
    remote.storage_full(true);
    laptop.write("a.txt", b"1");
    assert!(laptop.sync().unwrap().storage_full);

    remote.storage_full(false);
    let report = laptop.sync().unwrap();
    assert!(!report.storage_full);
    assert_eq!(report.uploaded, vec![path("a.txt")]);
}

#[test]
fn local_rename_moves_on_the_server_instead_of_uploading() {
    let (remote, mut laptop, mut desktop) = setup();
    laptop.write("Ordner/alt.txt", b"Inhalt");
    laptop.sync().unwrap();
    desktop.sync().unwrap();

    std::fs::create_dir_all(laptop.root.join("Neu")).unwrap();
    std::fs::rename(
        laptop.root.join("Ordner/alt.txt"),
        laptop.root.join("Neu/neu.txt"),
    )
    .unwrap();
    let report = laptop.sync().unwrap();

    assert_eq!(report.moved, vec![path("Neu/neu.txt")]);
    assert!(report.uploaded.is_empty() && report.deleted_remote.is_empty());
    assert_eq!(remote.contents(), laptop.contents());

    let report = desktop.sync().unwrap();
    assert_eq!(report.moved, vec![path("Neu/neu.txt")]);
    assert!(report.downloaded.is_empty());
    assert_eq!(desktop.contents(), laptop.contents());
}

#[test]
fn renaming_a_big_folder_is_not_held_back_as_mass_deletion() {
    let (remote, mut laptop, _) = setup();
    for i in 0..40 {
        laptop.write(&format!("Alt/{i}.txt"), format!("{i}").as_bytes());
    }
    laptop.sync().unwrap();

    std::fs::rename(laptop.root.join("Alt"), laptop.root.join("Neu")).unwrap();
    let report = laptop.sync().unwrap();

    assert_eq!(report.held_back_deletions, None);
    assert_eq!(report.moved.len(), 40);
    assert_eq!(remote.contents(), laptop.contents());
}

#[test]
fn server_rename_is_followed_locally_without_download() {
    let (remote, mut laptop, _) = setup();
    remote.put("bericht.txt", b"Inhalt");
    laptop.sync().unwrap();

    remote.rename("bericht.txt", "Archiv/Bericht.txt");
    let report = laptop.sync().unwrap();

    assert_eq!(report.moved, vec![path("Archiv/Bericht.txt")]);
    assert!(report.downloaded.is_empty() && report.deleted_local.is_empty());
    assert_eq!(remote.contents(), laptop.contents());
}

#[test]
fn case_only_rename_on_the_server_is_followed() {
    let (remote, mut laptop, _) = setup();
    remote.put("bericht.txt", b"Inhalt");
    laptop.sync().unwrap();

    remote.rename("bericht.txt", "Bericht.txt");
    let report = laptop.sync().unwrap();

    assert_eq!(report.moved, vec![path("Bericht.txt")]);
    assert_eq!(remote.contents(), laptop.contents());
}

#[test]
fn renamed_file_edited_meanwhile_on_the_server_keeps_both() {
    let (remote, mut laptop, _) = setup();
    laptop.write("alt.txt", b"Basis");
    laptop.sync().unwrap();

    remote.put("alt.txt", b"im Browser bearbeitet");
    std::fs::rename(laptop.root.join("alt.txt"), laptop.root.join("neu.txt")).unwrap();
    laptop.sync().unwrap();

    assert_eq!(remote.contents(), laptop.contents());
    assert_eq!(
        laptop.read("alt.txt").as_deref(),
        Some(&b"im Browser bearbeitet"[..])
    );
    assert_eq!(laptop.read("neu.txt").as_deref(), Some(&b"Basis"[..]));
}

#[test]
fn rename_of_a_file_deleted_behind_the_api_uploads_it_again() {
    let (remote, mut laptop, _) = setup();
    laptop.write("alt.txt", b"Inhalt");
    laptop.sync().unwrap();

    remote.remove_unjournaled("alt.txt");
    std::fs::rename(laptop.root.join("alt.txt"), laptop.root.join("neu.txt")).unwrap();
    // Der erste Abgleich merkt, dass es nichts zu verschieben gibt, der nächste lädt hoch.
    laptop.sync().unwrap();
    laptop.sync().unwrap();

    assert_eq!(remote.contents(), laptop.contents());
}

#[test]
fn empty_folders_reach_the_other_side() {
    let (remote, mut laptop, mut desktop) = setup();
    std::fs::create_dir_all(laptop.root.join("Leer/Tief")).unwrap();
    remote.mkdir("Vom Web");

    laptop.sync().unwrap();
    desktop.sync().unwrap();

    for folder in ["Leer", "Leer/Tief", "Vom Web"] {
        assert!(
            remote.folders().contains(&path(folder)),
            "{folder} fehlt auf dem Server"
        );
        assert!(
            laptop.root.join(folder).is_dir(),
            "{folder} fehlt auf dem Laptop"
        );
        assert!(
            desktop.root.join(folder).is_dir(),
            "{folder} fehlt auf dem PC"
        );
    }
}

#[test]
fn deleted_folders_disappear_on_the_other_side() {
    let (remote, mut laptop, mut desktop) = setup();
    laptop.write("Weg/a.txt", b"a");
    std::fs::create_dir_all(laptop.root.join("Leer")).unwrap();
    laptop.sync().unwrap();
    desktop.sync().unwrap();

    std::fs::remove_dir_all(laptop.root.join("Weg")).unwrap();
    std::fs::remove_dir(laptop.root.join("Leer")).unwrap();
    laptop.sync().unwrap();
    desktop.sync().unwrap();

    assert!(remote.folders().is_empty());
    assert!(!desktop.root.join("Weg").exists());
    assert!(!desktop.root.join("Leer").exists());
    assert!(desktop.contents().is_empty());
}

#[test]
fn renamed_folders_leave_no_empty_husk_behind() {
    let (remote, mut laptop, mut desktop) = setup();
    laptop.write("Alt/Unter/a.txt", b"a");
    laptop.sync().unwrap();
    desktop.sync().unwrap();

    std::fs::rename(laptop.root.join("Alt"), laptop.root.join("Neu")).unwrap();
    laptop.sync().unwrap();
    assert_eq!(remote.folders(), [path("Neu"), path("Neu/Unter")].into());

    remote.rename_folder("Neu", "Wieder");
    let report = desktop.sync().unwrap();
    desktop.sync().unwrap();

    assert!(report.downloaded.is_empty());
    assert!(!desktop.root.join("Alt").exists());
    assert!(!desktop.root.join("Neu").exists());
    assert_eq!(
        desktop.read("Wieder/Unter/a.txt").as_deref(),
        Some(&b"a"[..])
    );
}

#[test]
fn a_folder_deleted_on_the_server_keeps_new_local_files() {
    let (remote, mut laptop, _) = setup();
    remote.mkdir("Ordner");
    laptop.sync().unwrap();

    laptop.write("Ordner/neu.txt", b"noch nicht hochgeladen");
    remote.rename_folder("Ordner", "Anders");
    laptop.sync().unwrap();

    assert_eq!(
        laptop.read("Ordner/neu.txt").as_deref(),
        Some(&b"noch nicht hochgeladen"[..])
    );
    assert_eq!(remote.contents(), laptop.contents());
}

#[test]
fn names_differing_only_in_case_are_left_on_the_server() {
    let (remote, mut laptop, _) = setup();
    laptop.engine.options_mut().case_insensitive = true;
    remote.put("foto/y.txt", b"y");
    laptop.sync().unwrap();

    remote.put("Foto/x.txt", b"x");
    remote.put("A.txt", b"gross");
    remote.put("a.txt", b"klein");
    let report = laptop.sync().unwrap();

    assert_eq!(
        report.case_conflicts,
        vec![path("Foto"), path("Foto/x.txt"), path("a.txt")]
    );
    assert_eq!(laptop.read("foto/y.txt").as_deref(), Some(&b"y"[..]));
    assert_eq!(laptop.read("A.txt").as_deref(), Some(&b"gross"[..]));
    assert!(!laptop.root.join("Foto").exists() || cfg!(any(windows, target_os = "macos")));
    assert_eq!(remote.contents().len(), 4, "auf dem Server bleibt alles");
    assert!(report.deleted_remote.is_empty() && report.moved.is_empty());
}

#[test]
fn case_only_rename_on_the_computer_is_moved_on_the_server() {
    let (remote, mut laptop, _) = setup();
    laptop.write("bericht.txt", b"Inhalt");
    laptop.sync().unwrap();

    std::fs::rename(
        laptop.root.join("bericht.txt"),
        laptop.root.join("Bericht.txt"),
    )
    .unwrap();
    let report = laptop.sync().unwrap();

    assert_eq!(report.moved, vec![path("Bericht.txt")]);
    assert_eq!(
        remote.contents().keys().collect::<Vec<_>>(),
        vec![&path("Bericht.txt")]
    );
}

fn select(client: &mut Client, folders: &[&str]) {
    client.engine.options_mut().selected_folders =
        Some(folders.iter().map(|f| f.to_string()).collect());
}

#[test]
fn only_selected_folders_come_down() {
    let (remote, mut laptop, _) = setup();
    select(&mut laptop, &["Arbeit"]);
    remote.put("Arbeit/a.txt", b"a");
    remote.put("Filme/gross.mkv", b"film");
    remote.mkdir("Filme/Leer");
    remote.put("oben.txt", b"oben");

    laptop.sync().unwrap();

    assert_eq!(
        laptop.contents().keys().collect::<Vec<_>>(),
        vec![&path("Arbeit/a.txt"), &path("oben.txt")]
    );
    assert!(!laptop.root.join("Filme").exists());
    assert_eq!(remote.contents().len(), 3, "auf dem Server bleibt alles");
}

#[test]
fn deselecting_a_folder_frees_the_space_but_keeps_unsaved_edits() {
    let (remote, mut laptop, _) = setup();
    laptop.write("Fotos/2024/a.jpg", b"a");
    laptop.write("Fotos/b.jpg", b"b");
    laptop.write("Arbeit/c.txt", b"c");
    laptop.sync().unwrap();
    laptop.write("Fotos/b.jpg", b"noch nicht hochgeladen");

    select(&mut laptop, &["Arbeit"]);
    let report = laptop.sync().unwrap();

    assert!(report.deleted_remote.is_empty() && report.failed.is_empty());
    assert!(!laptop.root.join("Fotos/2024").exists());
    assert_eq!(
        laptop.read("Fotos/b.jpg").as_deref(),
        Some(&b"noch nicht hochgeladen"[..])
    );
    assert_eq!(remote.contents()[&path("Fotos/b.jpg")], b"b");
    assert_eq!(remote.contents().len(), 3);
}

#[test]
fn selecting_a_folder_again_brings_back_the_newest_state() {
    let (remote, mut laptop, _) = setup();
    laptop.write("Fotos/a.jpg", b"alt");
    laptop.sync().unwrap();
    select(&mut laptop, &[]);
    laptop.sync().unwrap();
    assert!(!laptop.root.join("Fotos").exists());

    remote.put("Fotos/a.jpg", b"neu");
    remote.put("Fotos/c.jpg", b"c");
    laptop.sync().unwrap();
    assert!(!laptop.root.join("Fotos").exists());

    laptop.engine.options_mut().selected_folders = None;
    laptop.sync().unwrap();
    assert_eq!(remote.contents(), laptop.contents());
    assert_eq!(laptop.read("Fotos/a.jpg").as_deref(), Some(&b"neu"[..]));
}

/// Wie nach einem Upload, dessen Antwort verloren ging: Der Server hat
/// den neuen Stand schon, der Client kennt nur die alte rev.
#[test]
fn an_upload_whose_answer_was_lost_leaves_no_conflict_copy() {
    let (remote, mut laptop, _) = setup();
    laptop.write("a.txt", b"alt");
    laptop.sync().unwrap();
    laptop.write("a.txt", b"neu");
    remote.put("a.txt", b"neu");

    let report = laptop.sync().unwrap();

    assert!(report.conflict_copies.is_empty(), "{report:?}");
    assert!(report.uploaded.is_empty() && report.downloaded.is_empty());
    assert_eq!(remote.contents(), laptop.contents());
}
