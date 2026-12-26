//! The task board store's door in the app: the feature's base
//! (`keepdeck_tasks::infrastructure::base`) — the ONE task database, its
//! life and its backups — given the app's claim on its root and the
//! lifecycle's fence at a write. Nothing of the store's life is decided
//! here, and nothing is worded: the page words the base's codes.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use keepdeck_tasks::infrastructure::base::{Base, Claim, ClaimRefusal, ClaimStep, Claimed, Fence};
use keepdeck_lifecycle::domain::single::ORDINARY_PATIENCE;

use crate::forgotten::{Gate, Source};
use crate::fs_claim::{self, Refused, Step};

pub struct TasksStore {
    base: Base,
}

impl TasksStore {
    /// The store of the root `root`, claimed by this process's lock on it.
    pub fn new(root: impl Into<PathBuf>) -> TasksStore {
        TasksStore { base: Base::new(root, Arc::new(RootClaim)) }
    }

    pub fn base(&self) -> &Base {
        &self.base
    }
}

/// The app's exclusive lock on the root, with the ordinary patience.
struct RootClaim;

impl Claim for RootClaim {
    fn claim(&self, root: &Path) -> Result<Claimed, ClaimRefusal> {
        let refusal = match fs_claim::claim_within(root, ORDINARY_PATIENCE) {
            Ok(claimed) => return Ok(Box::new(claimed)),
            Err(refusal) => refusal,
        };
        // The claim's code in the board's own words: the step, and the
        // place it failed at with the system's error.
        Err(match refusal.refused(root) {
            Refused::Held => ClaimRefusal::Held,
            Refused::Failed { step, detail } => {
                let step = match step {
                    Step::MakeRoot => ClaimStep::MakeRoot,
                    Step::OpenLock => ClaimStep::OpenLock,
                    Step::Lock => ClaimStep::Lock,
                };
                ClaimRefusal::Failed { step, detail }
            }
        })
    }
}

/// The lifecycle's commit gate, asked at a board's write under the store's
/// lock.
pub(super) struct GateFence(pub(super) Gate);

impl Fence for GateFence {
    fn admits(&self, workspace: &str, team: Option<&str>) -> bool {
        let source = Source { workspace: workspace.to_string(), team: team.map(str::to_string), pane: None };
        self.0.admit(&source).is_ok()
    }
}

#[cfg(test)]
mod tests {
    //! The base's own life is tested in its crate against a claim like this
    //! one; here, what needs the real lock and the lifecycle's gate.

    use super::super::testing::new_board;
    use super::*;
    use keepdeck_tasks::domain::machine::Deleted;
    use keepdeck_tasks::infrastructure::base::{DeleteFault, Enabling};
    use keepdeck_tasks::infrastructure::store::{self as tasks_db, ChangeSet, StoreError};

    /// The boards open, or why not.
    fn enable(store: &TasksStore) -> Result<(), Enabling> {
        store.base().enable()
    }

    /// The refusal of a root another copy holds.
    const HELD: Enabling = Enabling::Claim { refusal: ClaimRefusal::Held };

    /// Workspace `workspace`'s board, made by a change the way any is.
    fn stored(store: &TasksStore, workspace: &str) {
        store.base().with_store(|db| db.apply(&new_board(&format!("make-{workspace}"), workspace, None))).unwrap();
    }

    fn board_of(store: &TasksStore, workspace: &str) -> Option<tasks_db::StoredBoard> {
        store.base().with_store(|db| db.load_workspace(workspace)).unwrap()
    }

    fn enabled_store() -> (tempfile::TempDir, TasksStore) {
        let dir = tempfile::tempdir().unwrap();
        let store = TasksStore::new(dir.path().join("tasks"));
        enable(&store).expect("enable");
        (dir, store)
    }

    #[test]
    fn the_lifecycle_gate_fences_a_board_s_write_for_a_forgotten_workspace_or_team_and_nothing_lands() {
        let (_dir, store) = enabled_store();
        let forget = crate::forgotten::testing::Forget::default();
        let fence = GateFence(forget.gate());
        forget.forget("team-gone");
        forget.forget("ws-gone");
        let lease = store.base().lease().unwrap();
        let write = |change: &ChangeSet| lease.write(&fence, change, 1, &Default::default());
        assert_eq!(write(&new_board("r1", "ws-gone", None)), Err(StoreError::Forgotten), "a workspace");
        assert_eq!(write(&new_board("r2", "ws-1", Some("team-gone"))), Err(StoreError::StaleTeams), "a team");
        // A release can have no target team. The writer is still fenced,
        // but the same address in the history must not fence a system write.
        let mut unassigned = new_board("r3", "ws-1", None);
        unassigned.board.tasks[0].author_team_id = Some("team-gone".into());
        let writers = ["team-gone".to_owned()].into_iter().collect();
        assert_eq!(lease.write(&fence, &unassigned, 1, &writers), Err(StoreError::StaleTeams));
        assert_eq!((board_of(&store, "ws-1"), board_of(&store, "ws-gone")), (None, None), "nothing landed");
        assert!(write(&unassigned).is_ok());
        assert!(write(&new_board("r4", "ws-2", Some("team-a"))).is_ok());
    }

    /// Boards not open yet are no reason to keep a closed workspace's board:
    /// nothing stored is nothing to delete, and no store is made for it; a
    /// board stored goes under the real lock, taken for the delete and let
    /// go, so opening the boards right after works.
    #[test]
    fn a_store_not_open_deletes_a_workspace_s_board_all_the_same() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("tasks");
        let store = TasksStore::new(&root);
        assert_eq!(store.base().delete("ws-1", 1), Ok(Deleted::Cold));
        assert!(!root.exists(), "no store is made to delete nothing from");
        enable(&store).unwrap();
        stored(&store, "ws-1");
        drop(store);
        let store = TasksStore::new(&root);
        assert!(root.join(tasks_db::db::DB_FILE).is_file());
        assert_eq!(store.base().delete("ws-1", 1), Ok(Deleted::Cold));
        enable(&store).expect("the delete let its claim go");
        assert_eq!(board_of(&store, "ws-1"), None);
    }

    /// Another copy holding the board: the delete is not raced but refused.
    #[test]
    fn a_store_not_open_does_not_delete_under_another_copys_claim() {
        let (dir, other) = enabled_store();
        stored(&other, "ws-1");
        let off = TasksStore::new(dir.path().join("tasks"));
        assert_eq!(off.base().delete("ws-1", 1), Err(DeleteFault::Claim(ClaimRefusal::Held)));
        assert!(board_of(&other, "ws-1").is_some());
    }

    #[test]
    fn enabling_opens_the_database_beside_the_files_and_is_idempotent() {
        let (dir, store) = enabled_store();
        enable(&store).expect("second enable");
        assert_eq!(store.base().status().unwrap(), tasks_db::StoreStatus::Ready);
        assert!(dir.path().join("tasks/tasks.db").is_file());
    }

    /// The claim goes with the database's last holder: a lease that outlives
    /// the store keeps it, and another copy is refused until it lets go.
    #[test]
    fn the_claim_goes_with_the_database_s_last_holder() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("tasks");
        let first = TasksStore::new(&root);
        enable(&first).unwrap();
        let held = first.base().lease().unwrap();
        drop(first);
        let second = TasksStore::new(&root);
        assert_eq!(enable(&second), Err(HELD));
        drop(held);
        enable(&second).expect("claim after the last holder let go");
    }
}
