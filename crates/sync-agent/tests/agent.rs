//! Der Dienst mit echter Dateiüberwachung und Server-Attrappe.

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use drivereloaded_sync_agent::{AgentHandle, AgentOptions, Status, start};
use drivereloaded_sync_core::guard::MassDeletion;
use drivereloaded_sync_core::testing::FakeRemote;
use drivereloaded_sync_core::{StateDb, SyncEngine, SyncOptions, SyncPath};
use tempfile::TempDir;

const WAIT: Duration = Duration::from_secs(10);

struct Setup {
    remote: Arc<FakeRemote>,
    statuses: Receiver<Status>,
    agent: AgentHandle,
    /// Nach dem Dienst freigeben, der die state.db offen hält (sonst bleibt
    /// der Ordner unter Windows liegen).
    dir: TempDir,
}

fn setup() -> Setup {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Drive");
    std::fs::create_dir_all(&root).unwrap();
    let remote = Arc::new(FakeRemote::new());
    let state = StateDb::open(&dir.path().join("state.db")).unwrap();
    let engine = SyncEngine::new(
        root.clone(),
        dir.path().join("trash"),
        state,
        Arc::clone(&remote),
        SyncOptions::new("Test"),
    );
    let options = AgentOptions {
        debounce: Duration::from_millis(100),
        poll_interval: Duration::from_secs(3600),
        ..AgentOptions::default()
    };
    let (sender, statuses) = mpsc::channel();
    let agent = start(engine, &root, options, move |status| {
        let _ = sender.send(status);
    })
    .unwrap();
    let setup = Setup {
        dir,
        remote,
        statuses,
        agent,
    };
    setup.wait_for(|s| matches!(s, Status::UpToDate(_)));
    setup
}

impl Setup {
    fn wait_for(&self, wanted: impl Fn(&Status) -> bool) -> Status {
        loop {
            let status = self
                .statuses
                .recv_timeout(WAIT)
                .expect("Status kam nicht rechtzeitig");
            if wanted(&status) {
                return status;
            }
        }
    }

    fn write(&self, name: &str, content: &str) {
        std::fs::write(self.dir.path().join("Drive").join(name), content).unwrap();
    }
}

fn path(raw: &str) -> SyncPath {
    SyncPath::new(raw).unwrap()
}

#[test]
fn local_changes_are_uploaded_without_being_asked() {
    let setup = setup();
    setup.write("a.txt", "hallo");

    setup.wait_for(|s| matches!(s, Status::UpToDate(r) if !r.uploaded.is_empty()));

    assert_eq!(setup.remote.contents()[&path("a.txt")], b"hallo");
}

#[test]
fn pause_holds_back_until_resumed() {
    let setup = setup();
    setup.agent.pause();
    setup.wait_for(|s| *s == Status::Paused);
    setup.write("a.txt", "hallo");
    std::thread::sleep(Duration::from_millis(500));
    assert!(setup.remote.contents().is_empty());

    setup.agent.resume();

    setup.wait_for(|s| matches!(s, Status::UpToDate(r) if !r.uploaded.is_empty()));
}

#[test]
fn unreachable_server_is_reported_as_offline() {
    let setup = setup();
    setup.remote.inject_failures(1000, 1);

    setup.agent.sync_now();

    let status = setup.wait_for(|s| matches!(s, Status::Offline { .. }));
    assert_eq!(
        status,
        Status::Offline {
            retry_in: Duration::from_secs(5)
        }
    );
}

#[test]
fn single_failed_files_are_not_reported_as_up_to_date() {
    let setup = setup();
    setup.remote.put("a.txt", b"vom Server");
    setup.remote.corrupt_downloads(true);

    setup.agent.sync_now();

    let status = setup.wait_for(|s| !matches!(s, Status::Syncing));
    assert!(matches!(status, Status::Incomplete(r) if r.failed.len() == 1));
}

#[test]
fn confirming_deletions_does_not_end_a_pause() {
    let setup = setup();
    setup.agent.pause();
    setup.wait_for(|s| *s == Status::Paused);

    setup.agent.allow_mass_deletion(MassDeletion {
        deletions: 30,
        known_files: 40,
    });

    assert!(
        setup
            .statuses
            .recv_timeout(Duration::from_millis(500))
            .is_err(),
        "kein Abgleich während der Pause"
    );
}

#[test]
fn revoked_token_is_reported_instead_of_offline() {
    let setup = setup();
    setup.remote.revoke_token(true);

    setup.agent.sync_now();

    setup.wait_for(|s| *s == Status::Unauthorized);
}

#[test]
fn push_from_the_server_fetches_new_files() {
    let setup = setup();
    setup.remote.put("b.txt", b"vom Server");

    assert!(setup.agent.push_notifier().remote_changed(1));

    setup.wait_for(|s| matches!(s, Status::UpToDate(r) if !r.downloaded.is_empty()));
    let local = std::fs::read(setup.dir.path().join("Drive/b.txt")).unwrap();
    assert_eq!(local, b"vom Server");
}

#[test]
fn push_without_cursor_always_syncs() {
    let setup = setup();
    setup.remote.put("b.txt", b"vom Server");

    assert!(setup.agent.push_notifier().changed());

    setup.wait_for(|s| matches!(s, Status::UpToDate(r) if !r.downloaded.is_empty()));
}

#[test]
fn push_for_a_known_cursor_does_not_sync() {
    let setup = setup();

    assert!(setup.agent.push_notifier().remote_changed(0));

    let next = setup.statuses.recv_timeout(Duration::from_millis(500));
    assert!(next.is_err(), "unerwarteter Abgleich: {next:?}");
}

#[test]
fn push_notifier_stops_with_the_agent() {
    let setup = setup();
    let push = setup.agent.push_notifier();

    drop(setup.agent);

    assert!(!push.is_alive());
    assert!(!push.remote_changed(5));
}
