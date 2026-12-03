//! Schutz vor Massenlöschung: Verschwinden plötzlich viele Dateien (Platte
//! nicht eingehängt, Ordner versehentlich geleert), hält der Client an und
//! fragt nach, statt die Löschung weiterzugeben.

use crate::plan::PlannedAction;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeletionGuard {
    /// Ab so vielen Löschungen wird geprüft.
    pub min_count: usize,
    /// Anteil der bekannten Dateien in Prozent, ab dem angehalten wird.
    pub max_percent: usize,
}

impl Default for DeletionGuard {
    fn default() -> Self {
        Self {
            min_count: 20,
            max_percent: 25,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MassDeletion {
    pub deletions: usize,
    pub known_files: usize,
}

impl DeletionGuard {
    pub fn check(&self, actions: &[PlannedAction], known_files: usize) -> Result<(), MassDeletion> {
        let deletions = actions
            .iter()
            .filter(|planned| planned.action.is_deletion())
            .count();
        let too_many =
            deletions >= self.min_count && deletions * 100 > known_files * self.max_percent;
        if too_many {
            Err(MassDeletion {
                deletions,
                known_files,
            })
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::path::SyncPath;
    use crate::plan::Action;
    use crate::remote::Revision;

    fn deletions(count: usize) -> Vec<PlannedAction> {
        (0..count)
            .map(|i| PlannedAction {
                path: SyncPath::new(format!("{i}.txt")).unwrap(),
                action: Action::DeleteRemote {
                    expected: Revision("1".into()),
                },
            })
            .collect()
    }

    #[test]
    fn allows_few_deletions() {
        assert!(DeletionGuard::default().check(&deletions(19), 20).is_ok());
    }

    #[test]
    fn allows_many_deletions_in_a_large_tree() {
        assert!(
            DeletionGuard::default()
                .check(&deletions(100), 1000)
                .is_ok()
        );
    }

    #[test]
    fn stops_when_a_large_share_disappears() {
        assert_eq!(
            DeletionGuard::default().check(&deletions(30), 100),
            Err(MassDeletion {
                deletions: 30,
                known_files: 100
            })
        );
    }
}
