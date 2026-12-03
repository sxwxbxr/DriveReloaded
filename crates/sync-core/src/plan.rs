//! Entscheidet pro Pfad, was zu tun ist. Reine Logik ohne Ein- und Ausgabe.
//!
//! Verglichen werden drei Stände: lokal, Server und der letzte gemeinsame
//! Stand (`base`). Geändert heißt lokal: andere Prüfsumme als `base`; auf dem
//! Server: andere Revision als `base`.
//!
//! Grundsätze:
//! - Nichts wird überschrieben, was der andere Teil geändert hat. Haben beide
//!   geändert, entsteht eine Konfliktkopie.
//! - Ändern schlägt Löschen: Wurde eine Datei auf einer Seite gelöscht und auf
//!   der anderen geändert, bleibt die geänderte Fassung.

use std::collections::{BTreeMap, BTreeSet};

use crate::path::SyncPath;
use crate::remote::{RemoteFile, Revision};
use crate::scan::LocalFile;
use crate::state::{PendingRemote, SyncedFile};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Lokale Fassung hochladen. `expected` ist die Server-Revision, die
    /// überschrieben werden darf; `None` legt die Datei neu an.
    Upload { expected: Option<Revision> },
    /// Server-Fassung herunterladen. `replaces` ist die lokale Fassung, die
    /// dabei ersetzt werden darf (`None`: es darf lokal keine Datei geben).
    Download { replaces: Option<LocalFile> },
    /// Lokale Datei entfernen, weil sie auf dem Server gelöscht wurde.
    DeleteLocal { expected: LocalFile },
    /// Datei auf dem Server löschen, weil sie lokal gelöscht wurde.
    DeleteRemote { expected: Revision },
    /// Beide Seiten haben unterschiedlich geändert: Die lokale Fassung wird
    /// zur Konfliktkopie, die Server-Fassung kommt an den Pfad.
    Conflict { local: LocalFile },
    /// Beide Seiten sind schon gleich, nur den Stand festhalten.
    RecordSynced {
        local: LocalFile,
        remote: RemoteFile,
    },
    /// Beide Seiten haben gelöscht, den Pfad vergessen.
    Forget,
}

impl Action {
    pub fn is_deletion(&self) -> bool {
        matches!(self, Self::DeleteLocal { .. } | Self::DeleteRemote { .. })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedAction {
    pub path: SyncPath,
    pub action: Action,
}

/// Entscheidung für einen Pfad; `None`, wenn alles übereinstimmt.
pub fn decide(
    base: Option<&SyncedFile>,
    local: Option<&LocalFile>,
    remote: Option<&RemoteFile>,
) -> Option<Action> {
    let Some(base) = base else {
        return decide_without_base(local, remote);
    };
    let local_changed = local.is_none_or(|l| l.hash != base.hash);
    let remote_changed = remote.is_none_or(|r| r.rev != base.rev);
    match (local_changed, remote_changed) {
        (false, false) => None,
        (true, false) => Some(match local {
            Some(_) => Action::Upload {
                expected: Some(base.rev.clone()),
            },
            None => Action::DeleteRemote {
                expected: base.rev.clone(),
            },
        }),
        (false, true) => Some(match (local, remote) {
            (Some(local), None) => Action::DeleteLocal { expected: *local },
            (local, Some(_)) => Action::Download {
                replaces: local.copied(),
            },
            (None, None) => unreachable!("local_changed ist false, also gibt es die lokale Datei"),
        }),
        (true, true) => decide_both_changed(local, remote),
    }
}

fn decide_without_base(local: Option<&LocalFile>, remote: Option<&RemoteFile>) -> Option<Action> {
    match (local, remote) {
        (None, None) => None,
        (Some(_), None) => Some(Action::Upload { expected: None }),
        (None, Some(_)) => Some(Action::Download { replaces: None }),
        (Some(local), Some(remote)) => Some(same_or_conflict(local, remote)),
    }
}

fn decide_both_changed(local: Option<&LocalFile>, remote: Option<&RemoteFile>) -> Option<Action> {
    match (local, remote) {
        (None, None) => Some(Action::Forget),
        (Some(_), None) => Some(Action::Upload { expected: None }),
        (None, Some(_)) => Some(Action::Download { replaces: None }),
        (Some(local), Some(remote)) => Some(same_or_conflict(local, remote)),
    }
}

/// Ohne Prüfsumme vom Server klärt erst die Konfliktbehandlung (Download und
/// Vergleich), ob die Fassungen gleich sind.
fn same_or_conflict(local: &LocalFile, remote: &RemoteFile) -> Action {
    if remote.hash == Some(local.hash) {
        Action::RecordSynced {
            local: *local,
            remote: remote.clone(),
        }
    } else {
        Action::Conflict { local: *local }
    }
}

/// Aktueller Server-Stand: der gemeinsame Stand, überlagert von den
/// vorgemerkten Journal-Änderungen.
pub fn remote_view(
    base: &BTreeMap<SyncPath, SyncedFile>,
    pending: &PendingRemote,
) -> BTreeMap<SyncPath, RemoteFile> {
    let mut view: BTreeMap<_, _> = base
        .iter()
        .map(|(path, file)| (path.clone(), file.as_remote()))
        .collect();
    for (path, change) in pending {
        match change {
            Some(file) => view.insert(path.clone(), file.clone()),
            None => view.remove(path),
        };
    }
    view
}

/// Aktionen für alle Pfade, sortiert nach Pfad.
pub fn plan(
    base: &BTreeMap<SyncPath, SyncedFile>,
    local: &BTreeMap<SyncPath, LocalFile>,
    remote: &BTreeMap<SyncPath, RemoteFile>,
) -> Vec<PlannedAction> {
    let paths: BTreeSet<&SyncPath> = base
        .keys()
        .chain(local.keys())
        .chain(remote.keys())
        .collect();
    paths
        .into_iter()
        .filter(|path| !path.is_reserved())
        .filter_map(|path| {
            decide(base.get(path), local.get(path), remote.get(path)).map(|action| PlannedAction {
                path: path.clone(),
                action,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hash::ContentHash;

    fn path() -> SyncPath {
        SyncPath::new("a.txt").unwrap()
    }

    fn rev(raw: &str) -> Revision {
        Revision(raw.into())
    }

    fn local(content: &str) -> LocalFile {
        LocalFile {
            size: content.len() as u64,
            mtime_ns: 1,
            hash: ContentHash::of_bytes(content.as_bytes()),
        }
    }

    fn remote(content: &str, revision: &str) -> RemoteFile {
        RemoteFile {
            path: path(),
            rev: rev(revision),
            size: content.len() as u64,
            hash: Some(ContentHash::of_bytes(content.as_bytes())),
        }
    }

    fn base(content: &str, revision: &str) -> SyncedFile {
        SyncedFile {
            path: path(),
            rev: rev(revision),
            hash: ContentHash::of_bytes(content.as_bytes()),
            size: content.len() as u64,
            mtime_ns: 1,
        }
    }

    #[test]
    fn unchanged_needs_nothing() {
        assert_eq!(
            decide(
                Some(&base("x", "1")),
                Some(&local("x")),
                Some(&remote("x", "1"))
            ),
            None
        );
    }

    #[test]
    fn new_local_file_is_created_on_server() {
        assert_eq!(
            decide(None, Some(&local("x")), None),
            Some(Action::Upload { expected: None })
        );
    }

    #[test]
    fn new_remote_file_is_downloaded() {
        assert_eq!(
            decide(None, None, Some(&remote("x", "1"))),
            Some(Action::Download { replaces: None })
        );
    }

    #[test]
    fn local_edit_is_uploaded_against_base_revision() {
        assert_eq!(
            decide(
                Some(&base("x", "1")),
                Some(&local("y")),
                Some(&remote("x", "1"))
            ),
            Some(Action::Upload {
                expected: Some(rev("1"))
            })
        );
    }

    #[test]
    fn remote_edit_is_downloaded_over_unchanged_local_file() {
        assert_eq!(
            decide(
                Some(&base("x", "1")),
                Some(&local("x")),
                Some(&remote("y", "2"))
            ),
            Some(Action::Download {
                replaces: Some(local("x"))
            })
        );
    }

    #[test]
    fn local_delete_is_propagated() {
        assert_eq!(
            decide(Some(&base("x", "1")), None, Some(&remote("x", "1"))),
            Some(Action::DeleteRemote { expected: rev("1") })
        );
    }

    #[test]
    fn remote_delete_is_propagated() {
        assert_eq!(
            decide(Some(&base("x", "1")), Some(&local("x")), None),
            Some(Action::DeleteLocal {
                expected: local("x")
            })
        );
    }

    #[test]
    fn both_deleted_is_forgotten() {
        assert_eq!(
            decide(Some(&base("x", "1")), None, None),
            Some(Action::Forget)
        );
    }

    #[test]
    fn edit_wins_over_delete_on_either_side() {
        assert_eq!(
            decide(Some(&base("x", "1")), None, Some(&remote("y", "2"))),
            Some(Action::Download { replaces: None })
        );
        assert_eq!(
            decide(Some(&base("x", "1")), Some(&local("y")), None),
            Some(Action::Upload { expected: None })
        );
    }

    #[test]
    fn different_edits_on_both_sides_conflict() {
        assert_eq!(
            decide(
                Some(&base("x", "1")),
                Some(&local("y")),
                Some(&remote("z", "2"))
            ),
            Some(Action::Conflict { local: local("y") })
        );
        assert_eq!(
            decide(None, Some(&local("y")), Some(&remote("z", "2"))),
            Some(Action::Conflict { local: local("y") })
        );
    }

    #[test]
    fn unknown_server_hash_is_settled_by_the_conflict_handling() {
        let unhashed = RemoteFile {
            hash: None,
            ..remote("x", "2")
        };
        assert_eq!(
            decide(None, Some(&local("x")), Some(&unhashed)),
            Some(Action::Conflict { local: local("x") })
        );
    }

    #[test]
    fn identical_edits_on_both_sides_are_only_recorded() {
        assert_eq!(
            decide(
                Some(&base("x", "1")),
                Some(&local("y")),
                Some(&remote("y", "2"))
            ),
            Some(Action::RecordSynced {
                local: local("y"),
                remote: remote("y", "2")
            })
        );
    }

    #[test]
    fn reserved_areas_are_never_planned() {
        let library = SyncPath::new("@/Filme/a.mkv").unwrap();
        let remote_files = BTreeMap::from([(
            library.clone(),
            RemoteFile {
                path: library,
                ..remote("x", "1")
            },
        )]);

        assert!(plan(&BTreeMap::new(), &BTreeMap::new(), &remote_files).is_empty());
    }

    #[test]
    fn remote_view_applies_pending_changes() {
        let other = SyncPath::new("b.txt").unwrap();
        let base_files =
            BTreeMap::from([(path(), base("x", "1")), (other.clone(), base("b", "1"))]);
        let pending = BTreeMap::from([(path(), Some(remote("y", "2"))), (other.clone(), None)]);

        let view = remote_view(&base_files, &pending);

        assert_eq!(view.len(), 1);
        assert_eq!(view[&path()].rev, rev("2"));
    }
}
