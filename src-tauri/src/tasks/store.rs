//! The task board store's door in the app: the feature's base
//! (`keepdeck_tasks::infrastructure::base`) — the ONE task database, its
//! life and its backups — given the app's claim
//! on its root and the lifecycle's fence at a write, and the sentences the
//! store's toggle shows. Nothing of the store's life is decided here.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use keepdeck_tasks::infrastructure::base::{Base, Claim, ClaimRefusal, ClaimStep, Claimed, Enabling, Fence, Writer};
use keepdeck_lifecycle::domain::single::ORDINARY_PATIENCE;

use crate::forgotten::{Gate, Source};
use crate::fs_claim::{self, Refusal, Step};

/// What the store is called in the claim's sentences.
const WHAT: &str = "task board";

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

    /// Why the boards did not go on, in the toggle's words.
    pub fn enabling_words(&self, refused: Enabling) -> String {
        match refused {
            Enabling::Claim(refusal) => claim_words(self.base.root(), &refusal),
            Enabling::Closing => "the task database is still closing — try again".into(),
            Enabling::Store(error) => error.to_string(),
        }
    }
}

/// The claim's refusal in the sentences every store's toggle shows.
fn claim_words(root: &Path, refusal: &ClaimRefusal) -> String {
    match refusal {
        ClaimRefusal::Held => fs_claim::held_words(WHAT),
        ClaimRefusal::Failed { step, detail } => {
            let step = match step {
                ClaimStep::MakeRoot => Step::MakeRoot,
                ClaimStep::OpenLock => Step::OpenLock,
                ClaimStep::Lock => Step::Lock,
            };
            fs_claim::fault_words(root, WHAT, step, detail)
        }
    }
}

/// The app's exclusive lock on the root, with the ordinary patience.
struct RootClaim;

impl Claim for RootClaim {
    fn claim(&self, root: &Path) -> Result<Claimed, ClaimRefusal> {
        match fs_claim::claim_within(root, ORDINARY_PATIENCE) {
            Ok(claimed) => Ok(Box::new(claimed)),
            Err(Refusal::Held { .. }) => Err(ClaimRefusal::Held),
            Err(Refusal::Fault { step, error }) => {
                let step = match step {
                    Step::MakeRoot => ClaimStep::MakeRoot,
                    Step::OpenLock => ClaimStep::OpenLock,
                    Step::Lock => ClaimStep::Lock,
                };
                Err(ClaimRefusal::Failed { step, detail: error.to_string() })
            }
        }
    }
}

/// The lifecycle's commit gate, asked at a board's write under the store's
/// lock.
pub(super) struct GateFence(pub(super) Gate);

impl Fence for GateFence {
    fn admits(&self, writer: &Writer) -> bool {
        let source = Source { workspace: writer.workspace.clone(), team: writer.team.clone(), pane: None };
        self.0.admit(&source).is_ok()
    }
}

#[cfg(test)]
mod tests {
    //! The base's own life is tested in its crate against a claim like this
    //! one; here, what needs the real lock, the lifecycle's gate and the
    //! app's words.

    use super::super::testing::new_board;
    use super::*;
    use keepdeck_tasks::domain::machine::Deleted;
    use keepdeck_tasks::infrastructure::base::DeleteFault;
    use keepdeck_tasks::infrastructure::store::{self as tasks_db, ChangeSet, StoreError};

    /// The boards on, a refusal in the toggle's words.
    fn enable(store: &TasksStore) -> Result<(), String> {
        store.base().enable().map_err(|refused| store.enabling_words(refused))
    }

    /// The boards off, as the registry turns them off.
    fn retire(store: &TasksStore) {
        store.base().retire();
    }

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
        let write = |change: &ChangeSet| lease.write(&fence, &Writer::workspace("ws-1"), change, 1);
        assert_eq!(write(&new_board("r1", "ws-gone", None)), Err(StoreError::Forgotten), "a workspace");
        assert_eq!(write(&new_board("r2", "ws-1", Some("team-gone"))), Err(StoreError::Forgotten), "a team");
        assert_eq!((board_of(&store, "ws-1"), board_of(&store, "ws-gone")), (None, None), "nothing landed");
        assert!(write(&new_board("r3", "ws-1", Some("team-a"))).is_ok());
    }

    /// Off is no reason to keep a closed workspace's board: nothing stored
    /// is nothing to delete, and no store is made for it; a board stored
    /// goes under the real lock, taken for the delete and let go, so turning
    /// the boards on right after works.
    #[test]
    fn a_store_that_is_off_deletes_a_workspace_s_board_all_the_same() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("tasks");
        let store = TasksStore::new(&root);
        assert_eq!(store.base().delete("ws-1", 1), Ok(Deleted::Cold));
        assert!(!root.exists(), "no store is made to delete nothing from");
        enable(&store).unwrap();
        stored(&store, "ws-1");
        retire(&store);
        assert!(root.join(tasks_db::db::DB_FILE).is_file());
        assert_eq!(store.base().delete("ws-1", 1), Ok(Deleted::Cold));
        enable(&store).expect("the delete let its claim go");
        assert_eq!(board_of(&store, "ws-1"), None);
    }

    /// Another copy holding the board: the delete is not raced but refused.
    #[test]
    fn a_store_that_is_off_does_not_delete_under_another_copys_claim() {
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

    /// The claim goes with the database's last holder: a lease held past the
    /// switch keeps it, and another copy is refused until it lets go.
    #[test]
    fn the_claim_goes_with_the_database_s_last_holder() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("tasks");
        let first = TasksStore::new(&root);
        enable(&first).unwrap();
        let held = first.base().lease().unwrap();
        retire(&first);
        let second = TasksStore::new(&root);
        assert_eq!(enable(&second).unwrap_err(), "task board is owned by another KeepDeck process");
        drop(held);
        enable(&second).expect("claim after the last holder let go");
    }

    #[test]
    fn disabling_releases_the_claim_for_the_next_owner() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("tasks");
        let first = TasksStore::new(&root);
        enable(&first).unwrap();
        let second = TasksStore::new(&root);
        assert_eq!(enable(&second).unwrap_err(), "task board is owned by another KeepDeck process");
        retire(&first);
        enable(&second).expect("claim after release");
    }
}
