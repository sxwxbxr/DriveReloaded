//! „Dateien bei Bedarf“ unter Windows: meldet den Sync-Ordner bei der Cloud
//! Files API an, legt Platzhalter an und lädt deren Inhalt beim ersten Öffnen.
//!
//! Der Kern bleibt zuständig für den Abgleich. Hier liegt nur, was Windows
//! für Platzhalter braucht; die Verbindung muss leben, solange der Client läuft.
#![cfg(windows)]

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use cloud_filter::error::{CResult, CloudErrorKind};
use cloud_filter::filter::{Request, SyncFilter, info, ticket};
use cloud_filter::metadata::Metadata;
use cloud_filter::placeholder_create_info::PlaceholderCreateInfo;
use cloud_filter::root::{
    Connection, HydrationType, PopulationType, SecurityId, Session, SyncRootId, SyncRootIdBuilder,
    SyncRootInfo,
};
use cloud_filter::utility::WriteAt;
use drivereloaded_sync_core::placeholder::Placeholders;
use drivereloaded_sync_core::{ContentHash, Remote, RemoteFile, SyncPath};

const PROVIDER: &str = "DriveReloaded";
/// Windows nimmt Daten nur in Vielfachen von 4 KiB an (ausser am Dateiende).
const CHUNK: u64 = 4 << 20;
/// Grenze der Cloud Files API für die Kennung eines Platzhalters.
const MAX_BLOB: usize = 4096;

/// Meldet `root` als Ordner für Dateien bei Bedarf an; erneutes Anmelden
/// aktualisiert die Anmeldung. `account` trennt Anmeldungen desselben Nutzers.
pub fn register(root: &Path, account: &str) -> io::Result<SyncRootId> {
    let id = SyncRootIdBuilder::new(PROVIDER)
        .user_security_id(SecurityId::current_user()?)
        .account_name(account)
        .build();
    // shortcut: Abmelden beim Deinstallieren oder Ordnerwechsel fehlt noch, mit dem Schalter in den Einstellungen nachziehen.
    id.register(
        SyncRootInfo::default()
            .with_display_name(PROVIDER)
            .with_icon(format!("{},0", std::env::current_exe()?.display()))
            .with_version(env!("CARGO_PKG_VERSION"))
            .with_hydration_type(HydrationType::Full)
            // Platzhalter legt der Abgleich selbst an, Windows fragt nie nach Ordnerinhalten.
            .with_population_type(PopulationType::AlwaysFull)
            .with_path(root)?,
    )?;
    Ok(id)
}

/// Die Verbindung zu Windows; solange sie lebt, lassen sich Platzhalter öffnen.
pub type Provider<R> = Connection<Filter<R>>;

/// Verbindet den angemeldeten Ordner; Inhalte kommen von `remote`, die
/// Zwischendateien beim Abruf liegen in `temp_dir`.
pub fn connect<R: Remote + Send + Sync + 'static>(
    root: &Path,
    remote: R,
    temp_dir: PathBuf,
) -> io::Result<Provider<R>> {
    fs::create_dir_all(&temp_dir)?;
    Ok(Session::new().connect(
        root,
        Filter {
            remote,
            temp_dir,
            next_fetch: AtomicU64::new(0),
        },
    )?)
}

/// Legt Platzhalter über die Cloud Files API an.
pub struct CloudPlaceholders;

impl Placeholders for CloudPlaceholders {
    fn create(&self, target: &Path, file: &RemoteFile) -> io::Result<()> {
        let hash = file
            .hash
            .ok_or_else(|| io::Error::other("Ohne Prüfsumme kein Platzhalter"))?;
        let identity = blob(hash, &file.path);
        if identity.len() > MAX_BLOB {
            return Err(io::Error::other("Pfad zu lang für einen Platzhalter"));
        }
        let (Some(parent), Some(name)) = (target.parent(), target.file_name()) else {
            return Err(io::Error::other("Ungültiges Ziel für einen Platzhalter"));
        };
        // Die bisherige Fassung liegt auf dem Server, das hat der Kern vorher geprüft.
        match fs::remove_file(target) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        PlaceholderCreateInfo::new(name)
            .metadata(Metadata::file().size(file.size))
            .blob(identity)
            .mark_in_sync()
            .create(parent)?;
        Ok(())
    }
}

/// Beantwortet die Anfragen von Windows für den Sync-Ordner.
pub struct Filter<R> {
    remote: R,
    temp_dir: PathBuf,
    /// Windows darf dieselbe Datei mehrfach gleichzeitig anfragen, daher je Abruf eine eigene Zwischendatei.
    next_fetch: AtomicU64,
}

impl<R: Remote + Send + Sync> SyncFilter for Filter<R> {
    fn fetch_data(
        &self,
        request: Request,
        ticket: ticket::FetchData,
        _info: info::FetchData,
    ) -> CResult<()> {
        let fetch = self.next_fetch.fetch_add(1, Ordering::Relaxed);
        let temp = self.temp_dir.join(format!("abruf-{fetch}.part"));
        let result = self.hydrate(&request, &ticket, &temp);
        let _ = fs::remove_file(&temp);
        result.map_err(|error| {
            tracing::warn!(path = %request.path().display(), %error, "Abruf fehlgeschlagen");
            CloudErrorKind::Unsuccessful
        })
    }

    // Löschen und Umbenennen sieht der nächste Abgleich beim Einlesen.
    fn delete(
        &self,
        _request: Request,
        ticket: ticket::Delete,
        _info: info::Delete,
    ) -> CResult<()> {
        ticket.pass().map_err(|_| CloudErrorKind::Unsuccessful)
    }

    fn rename(
        &self,
        _request: Request,
        ticket: ticket::Rename,
        _info: info::Rename,
    ) -> CResult<()> {
        ticket.pass().map_err(|_| CloudErrorKind::Unsuccessful)
    }
}

impl<R: Remote> Filter<R> {
    /// Lädt erst vollständig in eine Zwischendatei und prüft sie, damit nie
    /// ein Gemisch aus zwei Server-Fassungen im Platzhalter landet.
    fn hydrate(
        &self,
        request: &Request,
        ticket: &ticket::FetchData,
        temp: &Path,
    ) -> io::Result<()> {
        let (expected, path) = parse_blob(request.file_blob())
            .ok_or_else(|| io::Error::other("Platzhalter ohne gültige Kennung"))?;
        let total = request.file_size();
        let mut staging = Progress {
            out: File::create(temp)?,
            ticket,
            total,
            done: 0,
        };
        self.remote
            .download(&path, &mut staging)
            .map_err(io::Error::other)?;
        if ContentHash::of_file(temp)? != expected {
            return Err(io::Error::other(
                "Server-Fassung geändert, der nächste Abgleich ersetzt den Platzhalter",
            ));
        }
        let mut file = File::open(temp)?;
        let mut buf = Vec::with_capacity(CHUNK as usize);
        let mut offset = 0;
        loop {
            buf.clear();
            if (&mut file).take(CHUNK).read_to_end(&mut buf)? == 0 {
                return Ok(());
            }
            ticket.write_at(&buf, offset)?;
            offset += buf.len() as u64;
            // Zweite Hälfte des Fortschritts: Übergabe an Windows.
            let _ = ticket.report_progress(total, total / 2 + offset / 2);
        }
    }
}

/// Meldet beim Herunterladen Fortschritt (erste Hälfte), sonst bricht
/// Windows den Abruf nach 60 s ohne Lebenszeichen ab.
struct Progress<'a> {
    out: File,
    ticket: &'a ticket::FetchData,
    total: u64,
    done: u64,
}

impl Write for Progress<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let written = self.out.write(buf)?;
        self.done += written as u64;
        let _ = self
            .ticket
            .report_progress(self.total, self.done.min(self.total) / 2);
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}

/// Kennung im Platzhalter: erwartete Prüfsumme und Server-Pfad. Der Pfad
/// stimmt auch nach lokalem Umbenennen, bis der Abgleich es nachzieht.
fn blob(hash: ContentHash, path: &SyncPath) -> Vec<u8> {
    format!("{}\n{path}", hash.to_hex()).into_bytes()
}

fn parse_blob(blob: &[u8]) -> Option<(ContentHash, SyncPath)> {
    let (hash, path) = std::str::from_utf8(blob).ok()?.split_once('\n')?;
    Some((ContentHash::from_hex(hash)?, SyncPath::new(path).ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_round_trips_and_rejects_garbage() {
        let hash = ContentHash::of_bytes(b"x");
        let path = SyncPath::new("Ordner/ä b.txt").unwrap();
        assert_eq!(parse_blob(&blob(hash, &path)), Some((hash, path)));
        assert_eq!(parse_blob(b"kein-hash\na.txt"), None);
        assert_eq!(parse_blob(b""), None);
    }
}
