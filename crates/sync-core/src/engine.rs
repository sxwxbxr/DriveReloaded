//! Führt einen Abgleich aus: Journal holen, scannen, planen, ausführen.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use crate::conflict::{conflict_copy_path, utc_date};
use crate::error::{SyncError, SyncResult};
use crate::guard::{DeletionGuard, MassDeletion};
use crate::hash::ContentHash;
use crate::ignore::TEMP_PREFIX;
use crate::local_fs::checked_target;
use crate::path::SyncPath;
use crate::placeholder::Placeholders;
use crate::plan::{self, Action, FolderAction, PlannedAction};
use crate::remote::{Remote, RemoteError, RemoteFile, Revision};
use crate::scan::{self, FileStat, LocalFile};
use crate::state::{StateDb, SyncedFile};
use crate::trash;

#[derive(Clone, Debug)]
pub struct SyncOptions {
    /// Erscheint im Namen von Konfliktkopien.
    pub device_name: String,
    pub deletion_guard: DeletionGuard,
    /// Vom Nutzer bestätigte Massenlöschung. Sie gilt nur bis zur angezeigten
    /// Zahl; sind es inzwischen mehr, wird erneut gefragt.
    pub allow_mass_deletion: Option<MassDeletion>,
    /// Obergrenze für Durchläufe pro [`SyncEngine::sync`]. Ein Konflikt
    /// braucht zwei: Kopie anlegen, dann Kopie hochladen.
    pub max_passes: usize,
    /// So lange ruhen Uploads, nachdem der Server „Speicher voll“ meldete.
    pub storage_full_pause: Duration,
    /// Das lokale Dateisystem unterscheidet nicht nach Gross/Klein (Windows,
    /// macOS): Server-Pfade, die sich nur darin unterscheiden, bleiben liegen.
    pub case_insensitive: bool,
    /// Nur diese Ordner der obersten Ebene abgleichen, `None` heisst alle.
    /// Dateien direkt im Sync-Ordner gehören immer dazu.
    pub selected_folders: Option<BTreeSet<String>>,
}

impl SyncOptions {
    pub fn new(device_name: impl Into<String>) -> Self {
        Self {
            device_name: device_name.into(),
            deletion_guard: DeletionGuard::default(),
            allow_mass_deletion: None,
            max_passes: 5,
            storage_full_pause: Duration::from_secs(60 * 60),
            case_insensitive: cfg!(any(windows, target_os = "macos")),
            selected_folders: None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SyncReport {
    pub uploaded: Vec<SyncPath>,
    pub downloaded: Vec<SyncPath>,
    pub deleted_local: Vec<SyncPath>,
    pub deleted_remote: Vec<SyncPath>,
    /// Umbenannt oder verschoben, mit neuem Pfad.
    pub moved: Vec<SyncPath>,
    /// Ordner, die angelegt oder entfernt wurden.
    pub folders: Vec<SyncPath>,
    /// Konfliktkopien, die angelegt wurden.
    pub conflict_copies: Vec<SyncPath>,
    /// Aktionen, die fehlschlugen und im nächsten Abgleich erneut versucht werden.
    pub failed: Vec<(SyncPath, String)>,
    /// Zu gross für den Server; erst eine geänderte Grösse wird erneut hochgeladen.
    pub too_large: Vec<SyncPath>,
    /// Auf dem Server, aber hier nicht ablegbar, weil sich der Name nur in
    /// Gross/Klein von einem anderen unterscheidet.
    pub case_conflicts: Vec<SyncPath>,
    /// Uploads ruhen, weil der Speicher auf dem Server voll ist.
    pub storage_full: bool,
    /// Gesetzt, wenn Löschungen wegen des Schutzes zurückgehalten wurden.
    pub held_back_deletions: Option<MassDeletion>,
}

impl SyncReport {
    fn changes(&self) -> usize {
        self.uploaded.len()
            + self.downloaded.len()
            + self.deleted_local.len()
            + self.deleted_remote.len()
            + self.moved.len()
            + self.folders.len()
            + self.conflict_copies.len()
    }
}

/// Ergebnis einer einzelnen Aktion.
enum Outcome {
    Done,
    /// Lokal oder auf dem Server hat sich inzwischen etwas geändert. Der
    /// nächste Durchlauf plant neu.
    Superseded,
    /// Beide Seiten waren schon gleich, nur der Stand wurde festgehalten.
    AlreadyEqual,
    /// Der Server nimmt die Datei in dieser Grösse nicht an.
    TooLarge,
    /// Der Speicher auf dem Server ist voll; Uploads ruhen eine Weile.
    StorageFull,
}

pub struct SyncEngine<R> {
    root: PathBuf,
    trash_dir: PathBuf,
    state: StateDb,
    remote: R,
    options: SyncOptions,
    /// Gesetzt: neue und geänderte Server-Dateien nur als Platzhalter anlegen.
    placeholders: Option<Box<dyn Placeholders>>,
    /// Dateien, die der Server zu gross fand, mit ihrer damaligen Grösse.
    /// Erst eine andere Grösse versucht es erneut, statt bei jedem Abgleich
    /// gigabyteweise umsonst hochzuladen.
    too_large: HashMap<SyncPath, u64>,
    /// Bis dahin keine Uploads, weil der Server voll ist. Herunterladen
    /// und Löschen laufen weiter.
    storage_full_until: Option<Instant>,
    /// Wann der Papierkorb zuletzt aufgeräumt wurde; einmal am Tag genügt.
    trash_purged: Option<Instant>,
}

impl<R: Remote> SyncEngine<R> {
    /// `root` ist der Sync-Ordner. `trash_dir` nimmt lokal gelöschte Dateien
    /// auf und muss außerhalb von `root` liegen.
    pub fn new(
        root: PathBuf,
        trash_dir: PathBuf,
        state: StateDb,
        remote: R,
        options: SyncOptions,
    ) -> Self {
        Self {
            root,
            trash_dir,
            state,
            remote,
            options,
            placeholders: None,
            too_large: HashMap::new(),
            storage_full_until: None,
            trash_purged: None,
        }
    }

    /// Schaltet „Dateien bei Bedarf“ ein.
    pub fn use_placeholders(&mut self, placeholders: Box<dyn Placeholders>) {
        self.placeholders = Some(placeholders);
    }

    /// Stand des Server-Journals, bis zu dem alles abgeholt ist.
    pub fn cursor(&self) -> SyncResult<Option<u64>> {
        self.state.cursor()
    }

    pub fn options_mut(&mut self) -> &mut SyncOptions {
        &mut self.options
    }

    /// Gleicht ab, bis nichts mehr zu tun ist oder `max_passes` erreicht ist.
    ///
    /// Ist der Server nicht erreichbar, endet der Abgleich mit
    /// [`SyncError::Remote`]; alles bis dahin Erledigte bleibt gespeichert.
    pub fn sync(&mut self) -> SyncResult<SyncReport> {
        self.purge_trash_daily();
        let mut report = SyncReport::default();
        for _ in 0..self.options.max_passes {
            let before = report.changes();
            let planned = self.pass(&mut report)?;
            let progressed = report.changes() > before;
            if planned == 0 || !progressed {
                break;
            }
        }
        Ok(report)
    }

    fn purge_trash_daily(&mut self) {
        const DAY: Duration = Duration::from_secs(24 * 60 * 60);
        if self.trash_purged.is_some_and(|at| at.elapsed() < DAY) {
            return;
        }
        self.trash_purged = Some(Instant::now());
        if let Err(error) = trash::purge(&self.trash_dir, trash::KEEP, SystemTime::now()) {
            tracing::warn!(%error, "Papierkorb nicht aufgeräumt");
        }
    }

    /// Ein Durchlauf; gibt die Zahl der geplanten Aktionen zurück.
    fn pass(&mut self, report: &mut SyncReport) -> SyncResult<usize> {
        self.fetch_remote_changes()?;
        let mut base = self.state.synced_files()?;
        let pending = self.state.pending_remote()?;
        let mut remote = plan::remote_view(&base, &pending);
        let mut tree = scan::scan(&self.root, &base)?;
        let mut base_dirs = self.state.synced_dirs()?;
        let mut remote_dirs = self.state.remote_dirs()?;
        let mut collisions = BTreeSet::new();
        if self.options.case_insensitive {
            collisions = plan::case_collisions(
                base.keys()
                    .chain(&base_dirs)
                    .chain(tree.files.keys())
                    .chain(&tree.dirs),
                remote.keys().chain(&remote_dirs),
            );
            base.retain(|path, _| !collisions.contains(path));
            remote.retain(|path, _| !collisions.contains(path));
            tree.files.retain(|path, _| !collisions.contains(path));
            base_dirs.retain(|path| !collisions.contains(path));
            remote_dirs.retain(|path| !collisions.contains(path));
            tree.dirs.retain(|path| !collisions.contains(path));
        }
        report.case_conflicts = collisions.iter().cloned().collect();
        let mut deselected = BTreeSet::new();
        // shortcut: Verschiebt jemand lokal eine Datei in einen abgewählten Ordner, wird sie auf dem Server gelöscht (Papierkorb) statt verschoben, lokal bleibt sie; ausbauen, falls das im Alltag vorkommt.
        if let Some(selected) = self.options.selected_folders.clone() {
            self.evict(&selected, &base, &tree.files, &base_dirs, report)?;
            deselected = base
                .keys()
                .chain(remote.keys())
                .chain(tree.files.keys())
                .chain(pending.keys())
                .filter(|path| is_deselected(&selected, path, false))
                .chain(
                    base_dirs
                        .iter()
                        .chain(&remote_dirs)
                        .chain(&tree.dirs)
                        .filter(|path| is_deselected(&selected, path, true)),
                )
                .cloned()
                .collect();
            base.retain(|path, _| !deselected.contains(path));
            remote.retain(|path, _| !deselected.contains(path));
            tree.files.retain(|path, _| !deselected.contains(path));
            base_dirs.retain(|path| !deselected.contains(path));
            remote_dirs.retain(|path| !deselected.contains(path));
            tree.dirs.retain(|path| !deselected.contains(path));
        }
        let local = tree.files;
        let actions = plan::plan(&base, &local, &remote);
        let folders = plan::plan_folders(&base_dirs, &tree.dirs, &remote_dirs, &remote);

        let planned_paths: BTreeSet<&SyncPath> = actions
            .iter()
            .flat_map(|planned| [Some(&planned.path), planned.action.moved_from()])
            .flatten()
            .collect();
        // Kollisionen und abgewählte Ordner behalten ihre vorgemerkte
        // Server-Änderung für später.
        for path in pending.keys().filter(|path| {
            !planned_paths.contains(path)
                && !collisions.contains(*path)
                && !deselected.contains(*path)
        }) {
            self.state.clear_pending(path)?;
        }

        report.held_back_deletions = None;
        let allow_deletions = match self.options.deletion_guard.check(&actions, base.len()) {
            Ok(()) => true,
            Err(mass)
                if self
                    .options
                    .allow_mass_deletion
                    .is_some_and(|confirmed| mass.deletions <= confirmed.deletions) =>
            {
                true
            }
            Err(mass) => {
                tracing::warn!(
                    deletions = mass.deletions,
                    known = mass.known_files,
                    "Massenlöschung zurückgehalten"
                );
                report.held_back_deletions = Some(mass);
                false
            }
        };

        let (folder_deletions, folder_rest): (Vec<_>, Vec<_>) =
            folders.iter().partition(|(_, action)| {
                matches!(
                    action,
                    FolderAction::DeleteLocal | FolderAction::DeleteRemote
                )
            });
        // Ordner vor ihren Dateien anlegen, erst nach ihnen entfernen (tiefste zuerst).
        self.execute_folders(folder_rest, report)?;
        for planned in &actions {
            if planned.action.is_deletion() && !allow_deletions {
                continue;
            }
            match self.execute(planned, &remote, &local) {
                Ok(Outcome::Done) => record(report, planned),
                Ok(Outcome::AlreadyEqual) => {}
                Ok(Outcome::StorageFull) => report.storage_full = true,
                Ok(Outcome::TooLarge) => {
                    if !report.too_large.contains(&planned.path) {
                        report.too_large.push(planned.path.clone());
                    }
                }
                Ok(Outcome::Superseded) => {
                    tracing::debug!(path = %planned.path, "inzwischen geändert, wird neu geplant")
                }
                // Betrifft jede weitere Aktion genauso, also den Durchlauf abbrechen.
                Err(SyncError::Remote(
                    error @ (RemoteError::Unavailable(_) | RemoteError::Unauthorized),
                )) => return Err(SyncError::Remote(error)),
                Err(error) => {
                    tracing::warn!(path = %planned.path, %error, "Aktion fehlgeschlagen");
                    report
                        .failed
                        .push((planned.path.clone(), error.to_string()));
                }
            }
        }
        if allow_deletions {
            self.execute_folders(folder_deletions.into_iter().rev().collect(), report)?;
        }
        Ok(actions.len() + folders.len())
    }

    fn execute_folders(
        &mut self,
        folders: Vec<&(SyncPath, FolderAction)>,
        report: &mut SyncReport,
    ) -> SyncResult<()> {
        for (path, action) in folders {
            match self.execute_folder(path, *action) {
                Ok(true) => report.folders.push(path.clone()),
                Ok(false) => {}
                Err(SyncError::Remote(
                    error @ (RemoteError::Unavailable(_) | RemoteError::Unauthorized),
                )) => return Err(SyncError::Remote(error)),
                Err(error) => {
                    tracing::warn!(%path, %error, "Ordner-Aktion fehlgeschlagen");
                    report.failed.push((path.clone(), error.to_string()));
                }
            }
        }
        Ok(())
    }

    /// Gibt zurück, ob sich auf einer Seite etwas geändert hat.
    fn execute_folder(&mut self, path: &SyncPath, action: FolderAction) -> SyncResult<bool> {
        let changed = match action {
            FolderAction::CreateLocal => {
                let target = checked_target(&self.root, path, true)?;
                match std::fs::create_dir(&target) {
                    Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e.into()),
                    _ => {}
                }
                if !std::fs::symlink_metadata(&target)?.is_dir() {
                    return Err(io::Error::other(format!("{path} ist lokal eine Datei")).into());
                }
                self.state.record_dir(path)?;
                true
            }
            FolderAction::CreateRemote => {
                match self.remote.create_folder(path) {
                    Ok(()) | Err(RemoteError::Conflict) => {}
                    Err(e) => return Err(e.into()),
                }
                self.state.record_dir(path)?;
                true
            }
            FolderAction::Record => {
                self.state.record_dir(path)?;
                false
            }
            FolderAction::DeleteLocal => {
                let target = checked_target(&self.root, path, false)?;
                // Nur leere Ordner: Was noch darin liegt, ist neu oder wird
                // gerade abgeglichen und darf nicht verschwinden.
                match std::fs::remove_dir(&target) {
                    Ok(()) => {}
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                    Err(e) if e.kind() == io::ErrorKind::DirectoryNotEmpty => return Ok(false),
                    Err(e) => return Err(e.into()),
                }
                self.state.forget_dir(path)?;
                true
            }
            FolderAction::DeleteRemote => {
                // shortcut: Legt jemand zwischen Journal-Abruf und Löschen eine Datei hinein, landet sie im Server-Papierkorb (wiederherstellbar); schliessen erst mit if_match auf Ordner.
                match self.remote.delete_folder(path) {
                    Ok(()) | Err(RemoteError::NotFound) => {}
                    Err(e) => return Err(e.into()),
                }
                self.state.forget_dir(path)?;
                true
            }
            FolderAction::Forget => {
                self.state.forget_dir(path)?;
                false
            }
        };
        Ok(changed)
    }

    /// Räumt abgewählte Ordner lokal ab, sie bleiben auf dem Server.
    /// Geänderte und neue Dateien bleiben liegen, bis der Ordner wieder
    /// gewählt ist, und mit ihnen ihr Ordner.
    fn evict(
        &mut self,
        selected: &BTreeSet<String>,
        base: &BTreeMap<SyncPath, SyncedFile>,
        local: &BTreeMap<SyncPath, LocalFile>,
        base_dirs: &BTreeSet<SyncPath>,
        report: &mut SyncReport,
    ) -> SyncResult<()> {
        for (path, synced) in base {
            if !is_deselected(selected, path, false) {
                continue;
            }
            match self.evict_file(path, synced, local.get(path)) {
                Ok(true) => self.state.unsync(path)?,
                Ok(false) => {}
                Err(error) => {
                    tracing::warn!(%path, %error, "abgewählte Datei nicht entfernt");
                    report.failed.push((path.clone(), error.to_string()));
                }
            }
        }
        // Tiefste zuerst, damit die Eltern danach leer sind.
        for path in base_dirs
            .iter()
            .rev()
            .filter(|path| is_deselected(selected, path, true))
        {
            let removed = checked_target(&self.root, path, false).and_then(std::fs::remove_dir);
            match removed {
                Ok(()) => self.state.unsync_dir(path)?,
                Err(e) if e.kind() == io::ErrorKind::NotFound => self.state.unsync_dir(path)?,
                Err(e) if e.kind() == io::ErrorKind::DirectoryNotEmpty => {}
                Err(error) => {
                    tracing::warn!(%path, %error, "abgewählter Ordner nicht entfernt");
                    report.failed.push((path.clone(), error.to_string()));
                }
            }
        }
        Ok(())
    }

    /// Entfernt die Datei, wenn sie dem abgeglichenen Stand entspricht.
    /// Gibt zurück, ob sie nun nur noch auf dem Server liegt.
    fn evict_file(
        &self,
        path: &SyncPath,
        synced: &SyncedFile,
        scanned: Option<&LocalFile>,
    ) -> io::Result<bool> {
        let Some(scanned) = scanned else {
            return Ok(true);
        };
        if scanned.hash != synced.hash {
            return Ok(false);
        }
        let target = checked_target(&self.root, path, false)?;
        // Kurz vor dem Entfernen erneut prüfen: Der Server hat nur den alten Stand.
        match local_hash(&target, Some(synced.hash))? {
            Some(hash) if hash == synced.hash => {
                std::fs::remove_file(&target)?;
                Ok(true)
            }
            Some(_) => Ok(false),
            None => Ok(true),
        }
    }

    fn fetch_remote_changes(&mut self) -> SyncResult<()> {
        let changes = match self.remote.changes_since(self.state.cursor()?) {
            Err(RemoteError::CursorExpired) => self.remote.changes_since(None)?,
            result => result?,
        };
        self.state.store_remote_changes(&changes)
    }

    fn execute(
        &mut self,
        planned: &PlannedAction,
        remote: &BTreeMap<SyncPath, RemoteFile>,
        local: &BTreeMap<SyncPath, LocalFile>,
    ) -> SyncResult<Outcome> {
        let path = &planned.path;
        match &planned.action {
            Action::Upload { expected } => self.upload(path, &local[path], expected.as_ref()),
            Action::Download { replaces } => {
                self.download(path, replaces.map(|l| l.hash), &remote[path])
            }
            Action::DeleteLocal { expected } => self.delete_local(path, expected.hash),
            Action::DeleteRemote { expected } => self.delete_remote(path, expected),
            Action::Conflict { local } => self.resolve_conflict(path, local, remote),
            Action::RecordSynced { local, remote } => {
                self.state.record_synced(&synced_file(
                    path,
                    &remote.rev,
                    local.hash,
                    local.size,
                    local.mtime_ns,
                ))?;
                Ok(Outcome::Done)
            }
            Action::Forget => {
                self.state.forget(path)?;
                Ok(Outcome::Done)
            }
            Action::MoveRemote { from, expected } => {
                self.move_remote(from, path, expected, &local[path])
            }
            Action::MoveLocal { from, expected } => {
                self.move_local(from, path, expected, &remote[path])
            }
        }
    }

    fn move_remote(
        &mut self,
        from: &SyncPath,
        to: &SyncPath,
        expected: &Revision,
        scanned: &LocalFile,
    ) -> SyncResult<Outcome> {
        let moved = match self.remote.move_file(from, to, expected) {
            Err(RemoteError::Conflict) => return Ok(Outcome::Superseded),
            // An der API vorbei gelöscht (Samba): vergessen, dann lädt der
            // nächste Durchlauf die Datei neu hoch, statt ewig zu verschieben.
            Err(RemoteError::NotFound) => {
                self.state.forget(from)?;
                return Ok(Outcome::Superseded);
            }
            result => result?,
        };
        // Zeit aus dem Scan: Wurde die Datei inzwischen geändert, liest der
        // nächste Scan sie neu ein und lädt die Änderung hoch.
        self.state.forget(from)?;
        self.state.record_synced(&synced_file(
            to,
            &moved.rev,
            scanned.hash,
            scanned.size,
            scanned.mtime_ns,
        ))?;
        Ok(Outcome::Done)
    }

    fn move_local(
        &mut self,
        from: &SyncPath,
        to: &SyncPath,
        expected: &LocalFile,
        remote: &RemoteFile,
    ) -> SyncResult<Outcome> {
        let source = checked_target(&self.root, from, false)?;
        if local_hash(&source, Some(expected.hash))? != Some(expected.hash) {
            return Ok(Outcome::Superseded);
        }
        if is_placeholder(&source)? {
            // Die Kennung im Platzhalter nennt den alten Server-Pfad; ein
            // neuer Platzhalter kostet keinen Download.
            std::fs::remove_file(&source)?;
            self.state.forget(from)?;
            return self.download(to, None, remote);
        }
        let target = checked_target(&self.root, to, true)?;
        // Nur Gross/Klein geändert: Auf Windows und macOS ist das Ziel
        // dieselbe Datei. Sonst nie etwas überschreiben, das inzwischen da ist.
        // shortcut: Zwischen Prüfung und Umbenennen bleibt ein Zeitfenster von Millisekunden, wie beim Herunterladen.
        let case_only = from.as_str().to_lowercase() == to.as_str().to_lowercase();
        if !case_only && std::fs::symlink_metadata(&target).is_ok() {
            return Ok(Outcome::Superseded);
        }
        std::fs::rename(&source, &target)?;
        let stat = FileStat::read(&target)?;
        self.state.forget(from)?;
        self.state.record_synced(&synced_file(
            to,
            &remote.rev,
            expected.hash,
            stat.size,
            stat.mtime_ns,
        ))?;
        Ok(Outcome::Done)
    }

    fn upload(
        &mut self,
        path: &SyncPath,
        scanned: &LocalFile,
        expected: Option<&Revision>,
    ) -> SyncResult<Outcome> {
        if self.too_large.get(path) == Some(&scanned.size) {
            return Ok(Outcome::TooLarge);
        }
        if self
            .storage_full_until
            .is_some_and(|until| Instant::now() < until)
        {
            return Ok(Outcome::StorageFull);
        }
        let mut file = match File::open(path.to_local(&self.root)) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Outcome::Superseded),
            Err(e) => return Err(e.into()),
        };
        let uploaded = match self.remote.upload(path, &mut file, scanned.size, expected) {
            Err(RemoteError::Conflict) => return Ok(Outcome::Superseded),
            Err(RemoteError::TooLarge) => {
                self.too_large.insert(path.clone(), scanned.size);
                return Ok(Outcome::TooLarge);
            }
            Err(RemoteError::StorageFull) => {
                self.storage_full_until = Some(Instant::now() + self.options.storage_full_pause);
                return Ok(Outcome::StorageFull);
            }
            result => result?,
        };
        // Größe und Zeit aus dem Scan festhalten, nicht neu lesen: Hat sich
        // die Datei während des Hochladens geändert, stimmt die Zeit nicht
        // mehr, und der nächste Scan liest sie neu ein.
        let hash = uploaded.hash.unwrap_or(scanned.hash);
        self.state.record_synced(&synced_file(
            path,
            &uploaded.rev,
            hash,
            scanned.size,
            scanned.mtime_ns,
        ))?;
        Ok(Outcome::Done)
    }

    fn download(
        &mut self,
        path: &SyncPath,
        replaces: Option<ContentHash>,
        remote: &RemoteFile,
    ) -> SyncResult<Outcome> {
        let target = checked_target(&self.root, path, true)?;
        // Ohne Prüfsumme vom Server fehlt die Basis für den nächsten Vergleich,
        // dann lieber ganz herunterladen.
        if let (Some(placeholders), Some(hash)) = (&self.placeholders, remote.hash) {
            if local_hash(&target, replaces)? != replaces {
                return Ok(Outcome::Superseded);
            }
            placeholders.create(&target, remote)?;
            let stat = FileStat::read(&target)?;
            self.state.record_synced(&synced_file(
                path,
                &remote.rev,
                hash,
                stat.size,
                stat.mtime_ns,
            ))?;
            return Ok(Outcome::Done);
        }
        let Some((temp, downloaded)) = self.fetch(path, &target)? else {
            return Ok(Outcome::Superseded);
        };
        // shortcut: Zwischen dieser Prüfung und dem Umbenennen kann der Nutzer
        // die Datei noch ändern (Millisekunden). Schliessen lässt sich das erst
        // mit plattformeigenen Sperren im Windows- bzw. Mac-Client.
        if local_hash(&target, replaces)? != replaces {
            return Ok(Outcome::Superseded);
        }
        self.install(path, temp, &target, &downloaded)
    }

    /// Lädt die Server-Fassung in eine Zwischendatei neben `target`. Die
    /// zurückgegebene Fassung trägt die Prüfsumme der geschriebenen Bytes;
    /// `None`, wenn es die Datei auf dem Server nicht mehr gibt.
    fn fetch(&self, path: &SyncPath, target: &Path) -> SyncResult<Option<(TempFile, RemoteFile)>> {
        let parent = target
            .parent()
            .expect("checked_target liefert immer eine Datei in einem Ordner");
        let temp = TempFile::create(parent)?;
        let mut writer = temp.writer()?;
        let mut downloaded = match self.remote.download(path, &mut writer) {
            Err(RemoteError::NotFound) => return Ok(None),
            result => result?,
        };
        let written = writer.finish()?;
        // Nie eine Prüfsumme übernehmen, die nur der Server behauptet: Ein
        // abgeschnittener Download würde sonst als abgeglichen gelten und
        // im Zweifel als neue Fassung wieder hochgeladen.
        if downloaded.hash.is_some_and(|claimed| claimed != written) {
            return Err(SyncError::ChecksumMismatch(path.clone()));
        }
        downloaded.hash = Some(written);
        Ok(Some((temp, downloaded)))
    }

    fn install(
        &mut self,
        path: &SyncPath,
        temp: TempFile,
        target: &Path,
        downloaded: &RemoteFile,
    ) -> SyncResult<Outcome> {
        temp.persist(target)?;
        let stat = FileStat::read(target)?;
        let hash = downloaded.hash.expect("fetch setzt immer die Prüfsumme");
        self.state.record_synced(&synced_file(
            path,
            &downloaded.rev,
            hash,
            stat.size,
            stat.mtime_ns,
        ))?;
        Ok(Outcome::Done)
    }

    fn delete_local(&mut self, path: &SyncPath, expected: ContentHash) -> SyncResult<Outcome> {
        let target = checked_target(&self.root, path, false)?;
        match local_hash(&target, Some(expected))? {
            // Ein Platzhalter hat keinen lokalen Inhalt, den der Papierkorb
            // retten müsste; ihn zu kopieren würde ihn erst herunterladen.
            // Er passt immer zu `expected`, weil er ungelesen bleibt: Auf
            // bekannten Pfaden liegen nur eigene Platzhalter.
            Some(hash) if hash == expected && is_placeholder(&target)? => {
                std::fs::remove_file(&target)?;
                self.state.forget(path)?;
                Ok(Outcome::Done)
            }
            Some(hash) if hash == expected => {
                move_to_trash(&target, &path.to_local(&self.trash_dir))?;
                self.state.forget(path)?;
                Ok(Outcome::Done)
            }
            Some(_) => Ok(Outcome::Superseded),
            None => {
                self.state.forget(path)?;
                Ok(Outcome::Done)
            }
        }
    }

    fn delete_remote(&mut self, path: &SyncPath, expected: &Revision) -> SyncResult<Outcome> {
        match self.remote.delete(path, expected) {
            Ok(()) | Err(RemoteError::NotFound) => {
                self.state.forget(path)?;
                Ok(Outcome::Done)
            }
            Err(RemoteError::Conflict) => Ok(Outcome::Superseded),
            Err(e) => Err(e.into()),
        }
    }

    /// Benennt die lokale Fassung in eine Konfliktkopie um und holt die
    /// Server-Fassung an den ursprünglichen Pfad. Die Kopie wird im nächsten
    /// Durchlauf hochgeladen.
    fn resolve_conflict(
        &mut self,
        path: &SyncPath,
        local: &LocalFile,
        remote: &BTreeMap<SyncPath, RemoteFile>,
    ) -> SyncResult<Outcome> {
        let target = checked_target(&self.root, path, false)?;
        if local_hash(&target, Some(local.hash))? != Some(local.hash) {
            return Ok(Outcome::Superseded);
        }
        let Some((temp, downloaded)) = self.fetch(path, &target)? else {
            return Ok(Outcome::Superseded);
        };
        // Kennt der Server die Prüfsumme nicht (z. B. per Samba gekommen),
        // zeigt erst der Download, ob überhaupt ein Konflikt besteht.
        if downloaded.hash == Some(local.hash) {
            self.state.record_synced(&synced_file(
                path,
                &downloaded.rev,
                local.hash,
                local.size,
                local.mtime_ns,
            ))?;
            return Ok(Outcome::AlreadyEqual);
        }
        let date = utc_date(SystemTime::now());
        let copy = conflict_copy_path(path, &self.options.device_name, &date, |candidate| {
            remote.contains_key(candidate) || candidate.to_local(&self.root).exists()
        })?;
        std::fs::rename(&target, copy.to_local(&self.root))?;
        tracing::info!(%path, copy = %copy, "Konflikt, lokale Fassung als Kopie behalten");
        self.install(path, temp, &target, &downloaded)
    }
}

fn record(report: &mut SyncReport, planned: &PlannedAction) {
    let path = planned.path.clone();
    match planned.action {
        Action::Upload { .. } => report.uploaded.push(path),
        Action::Download { .. } => report.downloaded.push(path),
        Action::DeleteLocal { .. } => report.deleted_local.push(path),
        Action::DeleteRemote { .. } => report.deleted_remote.push(path),
        Action::Conflict { .. } => report.conflict_copies.push(path),
        Action::MoveRemote { .. } | Action::MoveLocal { .. } => report.moved.push(path),
        Action::RecordSynced { .. } | Action::Forget => {}
    }
}

fn synced_file(
    path: &SyncPath,
    rev: &Revision,
    hash: ContentHash,
    size: u64,
    mtime_ns: i64,
) -> SyncedFile {
    SyncedFile {
        path: path.clone(),
        rev: rev.clone(),
        hash,
        size,
        mtime_ns,
    }
}

/// Liegt in einem abgewählten Ordner der obersten Ebene (oder ist einer).
fn is_deselected(selected: &BTreeSet<String>, path: &SyncPath, is_dir: bool) -> bool {
    match path.as_str().split_once('/') {
        Some((top, _)) => !selected.contains(top),
        None => is_dir && !selected.contains(path.as_str()),
    }
}

fn is_placeholder(path: &Path) -> io::Result<bool> {
    Ok(scan::is_online_only(&std::fs::symlink_metadata(path)?))
}

/// Prüfsumme der lokalen Datei, `None` wenn es sie nicht gibt. Ein bekannter
/// Platzhalter wird nicht gelesen (das lüde ihn herunter); für ihn gilt
/// `assumed`, der zuletzt abgeglichene Stand. Ein unbekannter (etwa eines
/// anderen Anbieters) wird gelesen, damit er nie als „nichts da“ überschrieben wird.
fn local_hash(path: &Path, assumed: Option<ContentHash>) -> io::Result<Option<ContentHash>> {
    match is_placeholder(path) {
        Ok(true) if assumed.is_some() => return Ok(assumed),
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    }
    match ContentHash::of_file(path) {
        Ok(hash) => Ok(Some(hash)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Verschiebt eine Datei in den lokalen Papierkorb des Clients, ohne dort
/// Vorhandenes zu überschreiben.
fn move_to_trash(file: &Path, trash_target: &Path) -> io::Result<()> {
    let dir = trash_target
        .parent()
        .expect("Papierkorb-Pfade haben einen Ordner");
    std::fs::create_dir_all(dir)?;
    let name = trash_target
        .file_name()
        .expect("Papierkorb-Pfade haben einen Namen")
        .to_string_lossy();
    let mut destination = trash_target.to_path_buf();
    let mut counter = 1;
    while destination.exists() {
        counter += 1;
        destination = dir.join(format!("{name}.{counter}"));
    }
    std::fs::rename(file, &destination).or_else(|_| {
        // Papierkorb auf einem anderen Laufwerk: kopieren statt umbenennen.
        std::fs::copy(file, &destination)?;
        std::fs::remove_file(file)
    })?;
    // Sonst zählte die Frist ab der letzten Änderung, und eine alte Datei verschwände sofort.
    // shortcut: schreibgeschützte Dateien behalten ihre alte Zeit und gehen evtl. schon beim nächsten
    // Aufräumen; bei Bedarf die Löschzeit im Namen oder in der State-DB festhalten.
    if let Err(error) = trash::mark_deleted_now(&destination) {
        tracing::warn!(%error, "Löschzeit im Papierkorb nicht gesetzt");
    }
    Ok(())
}

/// Zwischendatei im Zielordner, die beim Verwerfen gelöscht wird. Sie liegt
/// im selben Ordner wie das Ziel, damit das Umbenennen atomar ist.
struct TempFile {
    path: PathBuf,
    persisted: bool,
}

impl TempFile {
    fn create(dir: &Path) -> io::Result<Self> {
        for attempt in 0u32.. {
            let nanos = SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .map_or(0, |d| d.subsec_nanos());
            let path = dir.join(format!(
                "{TEMP_PREFIX}{}-{nanos}-{attempt}",
                std::process::id()
            ));
            match File::options().write(true).create_new(true).open(&path) {
                Ok(_) => {
                    return Ok(Self {
                        path,
                        persisted: false,
                    });
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
        unreachable!("die Schleife endet erst mit einer neuen Datei")
    }

    fn writer(&self) -> io::Result<HashingWriter> {
        let file = File::options()
            .write(true)
            .truncate(true)
            .open(&self.path)?;
        Ok(HashingWriter {
            file,
            hasher: blake3::Hasher::new(),
        })
    }

    fn persist(mut self, target: &Path) -> io::Result<()> {
        std::fs::rename(&self.path, target)?;
        self.persisted = true;
        Ok(())
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        if !self.persisted {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// Schreibt in die Zwischendatei und bildet dabei die Prüfsumme der
/// tatsächlich geschriebenen Bytes.
struct HashingWriter {
    file: File,
    hasher: blake3::Hasher,
}

impl HashingWriter {
    /// Schreibt auf die Platte durch und gibt die Prüfsumme zurück.
    fn finish(mut self) -> io::Result<ContentHash> {
        self.file.flush()?;
        self.file.sync_all()?;
        Ok(ContentHash::from_bytes(*self.hasher.finalize().as_bytes()))
    }
}

impl Write for HashingWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let written = self.file.write(buf)?;
        self.hasher.update(&buf[..written]);
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}
