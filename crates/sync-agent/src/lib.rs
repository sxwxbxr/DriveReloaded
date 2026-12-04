//! Hintergrunddienst des Sync-Clients: gleicht nach lokalen Änderungen und
//! in festen Abständen ab, wartet bei Netzproblemen immer länger und lässt
//! sich pausieren. Windows- und Mac-Client binden ihn ein und zeigen nur den
//! gemeldeten [`Status`] an.

use std::path::Path;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use drivereloaded_sync_core::guard::MassDeletion;
use drivereloaded_sync_core::ignore::is_ignored;
use drivereloaded_sync_core::{Remote, RemoteError, SyncEngine, SyncError, SyncReport};
use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};

#[derive(Clone, Debug)]
pub struct AgentOptions {
    /// Wartezeit nach der letzten lokalen Änderung, damit ein Kopiervorgang
    /// nicht in vielen Einzel-Abgleichen endet.
    pub debounce: Duration,
    /// shortcut: Server-Änderungen kommen per Abfrage in diesem Takt; mit dem WebSocket-Push des Servers auf Ereignisse umstellen.
    pub poll_interval: Duration,
}

impl Default for AgentOptions {
    fn default() -> Self {
        Self {
            debounce: Duration::from_secs(2),
            poll_interval: Duration::from_secs(60),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Syncing,
    /// Alles abgeglichen; enthält, was der letzte Abgleich getan hat.
    UpToDate(SyncReport),
    /// Abgeglichen bis auf einzelne Dateien in `report.failed` (der nächste
    /// Abgleich versucht sie erneut), `report.too_large` oder `report.case_conflicts`.
    Incomplete(SyncReport),
    Paused,
    /// Server nicht erreichbar, nächster Versuch nach `retry_in`.
    Offline {
        retry_in: Duration,
    },
    /// Der Server kennt das Geräte-Token nicht (mehr); hilft nur ein neues.
    Unauthorized,
    /// Viele Löschungen zurückgehalten, wartet auf [`AgentHandle::allow_mass_deletion`].
    NeedsConfirmation(MassDeletion),
    Failed(String),
}

enum Message {
    LocalChange,
    SyncNow,
    Pause,
    Resume,
    AllowMassDeletion(MassDeletion),
    Stop,
}

/// Steuert den laufenden Dienst. Beim Verwerfen hält er an.
pub struct AgentHandle {
    messages: Sender<Message>,
    thread: Option<JoinHandle<()>>,
    _watcher: RecommendedWatcher,
}

impl AgentHandle {
    pub fn sync_now(&self) {
        let _ = self.messages.send(Message::SyncNow);
    }

    pub fn pause(&self) {
        let _ = self.messages.send(Message::Pause);
    }

    pub fn resume(&self) {
        let _ = self.messages.send(Message::Resume);
    }

    /// Der Nutzer hat die angezeigten Löschungen bestätigt. Gilt für einen
    /// Abgleich und nur bis zu `confirmed.deletions`.
    pub fn allow_mass_deletion(&self, confirmed: MassDeletion) {
        let _ = self.messages.send(Message::AllowMassDeletion(confirmed));
    }
}

impl Drop for AgentHandle {
    fn drop(&mut self) {
        let _ = self.messages.send(Message::Stop);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Startet den Dienst für den Sync-Ordner `root`. `on_status` läuft im
/// Dienst-Thread und soll nur weiterreichen (z. B. an die Oberfläche).
pub fn start<R>(
    engine: SyncEngine<R>,
    root: &Path,
    options: AgentOptions,
    on_status: impl FnMut(Status) + Send + 'static,
) -> notify::Result<AgentHandle>
where
    R: Remote + Send + 'static,
{
    let (messages, inbox) = mpsc::channel();
    let watcher_messages = messages.clone();
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<Event>| {
        if event.is_ok_and(|e| is_relevant(&e)) {
            let _ = watcher_messages.send(Message::LocalChange);
        }
    })?;
    watcher.watch(root, RecursiveMode::Recursive)?;
    let mut agent = Agent {
        engine,
        options,
        on_status,
        backoff: Backoff::default(),
    };
    let thread = std::thread::spawn(move || agent.run(&inbox));
    Ok(AgentHandle {
        messages,
        thread: Some(thread),
        _watcher: watcher,
    })
}

/// Lesezugriffe (auch die eigenen beim Prüfsummen-Bilden) und Zwischendateien
/// lösen keinen Abgleich aus, sonst stieße jeder Abgleich den nächsten an.
fn is_relevant(event: &Event) -> bool {
    !event.kind.is_access()
        && event.paths.iter().any(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| !is_ignored(name))
        })
}

struct Agent<R, F> {
    engine: SyncEngine<R>,
    options: AgentOptions,
    on_status: F,
    backoff: Backoff,
}

impl<R: Remote, F: FnMut(Status)> Agent<R, F> {
    fn run(&mut self, inbox: &mpsc::Receiver<Message>) {
        let mut next_sync = Some(Instant::now());
        let mut first_unsynced_change = None;
        loop {
            let message = match next_sync {
                Some(at) => inbox.recv_timeout(at.saturating_duration_since(Instant::now())),
                None => inbox.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            let now = Instant::now();
            next_sync = match message {
                Err(RecvTimeoutError::Timeout) => {
                    first_unsynced_change = None;
                    Some(now + self.sync_once())
                }
                Ok(Message::LocalChange) => next_sync.map(|_| {
                    let first = *first_unsynced_change.get_or_insert(now);
                    debounced(now, first, &self.options)
                }),
                Ok(Message::SyncNow | Message::Resume) => Some(now),
                Ok(Message::AllowMassDeletion(confirmed)) => {
                    self.engine.options_mut().allow_mass_deletion = Some(confirmed);
                    next_sync.map(|_| now)
                }
                Ok(Message::Pause) => {
                    (self.on_status)(Status::Paused);
                    None
                }
                Ok(Message::Stop) | Err(RecvTimeoutError::Disconnected) => return,
            };
        }
    }

    /// Ein Abgleich; gibt die Wartezeit bis zum nächsten zurück.
    fn sync_once(&mut self) -> Duration {
        (self.on_status)(Status::Syncing);
        let result = self.engine.sync();
        self.engine.options_mut().allow_mass_deletion = None;
        let (status, wait) = match result {
            Ok(report) => {
                self.backoff.reset();
                let status = match report.held_back_deletions {
                    Some(mass) => Status::NeedsConfirmation(mass),
                    None if !report.failed.is_empty()
                        || !report.too_large.is_empty()
                        || !report.case_conflicts.is_empty()
                        || report.storage_full =>
                    {
                        Status::Incomplete(report)
                    }
                    None => Status::UpToDate(report),
                };
                (status, self.options.poll_interval)
            }
            Err(SyncError::Remote(RemoteError::Unavailable(reason))) => {
                let retry_in = self.backoff.next_delay();
                tracing::warn!(%reason, ?retry_in, "Server nicht erreichbar");
                (Status::Offline { retry_in }, retry_in)
            }
            Err(SyncError::Remote(RemoteError::Unauthorized)) => {
                tracing::warn!("Server lehnt das Geräte-Token ab");
                (Status::Unauthorized, self.backoff.next_delay())
            }
            Err(error) => {
                tracing::error!(%error, "Abgleich fehlgeschlagen");
                (Status::Failed(error.to_string()), self.backoff.next_delay())
            }
        };
        (self.on_status)(status);
        wait
    }
}

/// Zeitpunkt des nächsten Abgleichs nach einer lokalen Änderung: nach der
/// Entprellzeit, aber nie später als `poll_interval` nach der ersten noch
/// nicht abgeglichenen Änderung, damit eine ständig geschriebene Datei den
/// Abgleich nicht endlos hinausschiebt.
fn debounced(now: Instant, first_change: Instant, options: &AgentOptions) -> Instant {
    (now + options.debounce).min(first_change + options.poll_interval)
}

/// Wartezeit nach Fehlern: 5 s, dann jeweils doppelt so lang, höchstens 5 min.
#[derive(Default)]
struct Backoff {
    failures: u32,
}

impl Backoff {
    const FIRST: Duration = Duration::from_secs(5);
    const MAX: Duration = Duration::from_secs(5 * 60);

    fn next_delay(&mut self) -> Duration {
        let delay = Self::FIRST
            .saturating_mul(1 << self.failures.min(16))
            .min(Self::MAX);
        self.failures += 1;
        delay
    }

    fn reset(&mut self) {
        self.failures = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_doubles_up_to_five_minutes_and_resets() {
        let mut backoff = Backoff::default();
        let delays: Vec<u64> = (0..8).map(|_| backoff.next_delay().as_secs()).collect();
        assert_eq!(delays, [5, 10, 20, 40, 80, 160, 300, 300]);
        backoff.reset();
        assert_eq!(backoff.next_delay(), Duration::from_secs(5));
    }

    #[test]
    fn constant_local_changes_cannot_postpone_the_sync_forever() {
        let options = AgentOptions {
            debounce: Duration::from_secs(2),
            poll_interval: Duration::from_secs(60),
        };
        let first = Instant::now();
        assert_eq!(
            debounced(first, first, &options),
            first + Duration::from_secs(2)
        );
        let later = first + Duration::from_secs(59);
        assert_eq!(
            debounced(later, first, &options),
            first + Duration::from_secs(60)
        );
    }

    #[test]
    fn ignores_reads_and_temp_files() {
        use notify::event::{AccessKind, CreateKind, EventKind};
        let create =
            |name: &str| Event::new(EventKind::Create(CreateKind::File)).add_path(name.into());
        assert!(is_relevant(&create("a.txt")));
        assert!(!is_relevant(&create(".drsync-123")));
        assert!(!is_relevant(
            &Event::new(EventKind::Access(AccessKind::Any)).add_path("a.txt".into())
        ));
    }
}
