//! The task board store's door in the app: the feature's base
//! (`keepdeck_tasks::infrastructure::base`) — the ONE task database, its
//! life, its backups and the board files it replaced — given the app's claim
//! on its root and the lifecycle's fence at a write, and the sentences the
//! store's toggle shows. Nothing of the store's life is decided here.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use keepdeck_tasks::infrastructure::base::{Base, Claim, ClaimRefusal, ClaimStep, Claimed, DeleteFault, Enabling, Fence, Writer};
use keepdeck_tasks::infrastructure::store::{Applied, ChangeSet, LegacyBoard, Store, StoreError};
use keepdeck_lifecycle::domain::single::ORDINARY_PATIENCE;

use crate::forgotten::{Gate, Source};
use crate::fs_claim::{self, Refusal, Step};

/// The refusal every operation gives while the store is off. Mirrors the
/// artifacts store's sentence: the word names the switch to flip.
pub const OFF_MESSAGE: &str = "task board is off — turn Tasks on first";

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

    /// Turn the boards on — on already is what was asked. A refusal says
    /// why in the toggle's words.
    pub fn enable(&self) -> Result<(), String> {
        self.base.enable().map_err(|refused| match refused {
            Enabling::Claim(refusal) => claim_words(self.base.root(), &refusal),
            Enabling::Closing => "the task database is still closing — try again".into(),
            Enabling::Store(error) => error.to_string(),
        })
    }

    pub fn disable(&self) {
        self.base.disable();
    }

    /// `op` on the open database.
    pub fn with_db<T>(&self, op: impl FnOnce(&mut Store) -> Result<T, StoreError>) -> Result<T, StoreError> {
        self.base.with_store(op)
    }

    /// A change the page writes, unless what it is for is forgotten.
    pub fn apply(&self, gate: &Gate, source: &Source, change: &ChangeSet) -> Result<Applied, StoreError> {
        let writer = Writer { workspace: source.workspace.clone(), team: source.team.clone(), pane: source.pane.clone() };
        self.base.apply(&GateFence(gate.clone()), &writer, change)
    }

    /// Drop a workspace's board — its rows and its files — the board on or
    /// off. Idempotent.
    pub fn drop_workspace(&self, workspace_id: &str) -> Result<(), String> {
        self.base.delete(workspace_id, None).map(|_| ()).map_err(|fault| match fault {
            DeleteFault::Failed { detail } => detail,
            DeleteFault::Claim(refusal) => claim_words(self.base.root(), &refusal),
            DeleteFault::Stale { generation } => format!("the task database was replaced meanwhile (now of generation {generation})"),
        })
    }

    pub fn legacy_boards(&self) -> Result<Vec<LegacyBoard>, String> {
        self.base.legacy_boards().map_err(off_words)
    }
}

/// A store refusal as the toggle says it: off names the switch.
fn off_words(error: StoreError) -> String {
    match error {
        StoreError::Off => OFF_MESSAGE.to_string(),
        StoreError::Io { detail } => detail,
        other => other.to_string(),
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

/// The lifecycle's commit gate, asked at a write under the store's lock.
struct GateFence(Gate);

impl Fence for GateFence {
    fn admits(&self, writer: &Writer) -> bool {
        let source = Source { workspace: writer.workspace.clone(), team: writer.team.clone(), pane: writer.pane.clone() };
        self.0.admit(&source).is_ok()
    }
}

#[cfg(test)]
mod tests {
    //! The base's own life is tested in its crate against a claim like this
    //! one; here, what needs the real lock and the app's words.

    use super::*;
    use keepdeck_tasks::infrastructure::store as tasks_db;

    fn enabled_store() -> (tempfile::TempDir, TasksStore) {
        let dir = tempfile::tempdir().unwrap();
        let store = TasksStore::new(dir.path().join("tasks"));
        store.enable().expect("enable");
        (dir, store)
    }

    /// A board file as an earlier build wrote it.
    fn put(dir: &tempfile::TempDir, workspace: &str, json: &str) {
        let path = dir.path().join("tasks/ws").join(workspace);
        std::fs::create_dir_all(&path).unwrap();
        std::fs::write(path.join("board.json"), json).unwrap();
    }

    fn new_board(request: &str, workspace: &str, team: Option<&str>) -> ChangeSet {
        let task = tasks_db::TaskWrite {
            uid: format!("u-{request}"),
            board_pos: 0,
            team_id: team.map(str::to_owned),
            title: "t".into(),
            body: String::new(),
            body_v: 1,
            kind: "task".into(),
            status: "todo".into(),
            priority: "normal".into(),
            assignee: None,
            author: "lead".into(),
            created: 1,
            updated: 1,
            key: Some("task-1".into()),
            labels: None,
            artifacts: None,
            comments: vec![],
            log: vec![],
            briefs: vec![],
        };
        ChangeSet {
            request_id: request.into(),
            boards: vec![tasks_db::BoardChange {
                board: format!("b-{workspace}"),
                workspace: Some(workspace.into()),
                expected_rev: 0,
                next_id: 2,
                tasks: vec![task],
                removed: vec![],
                relations_put: vec![],
                relations_removed: vec![],
            }],
        }
    }

    #[test]
    fn the_lifecycle_gate_fences_a_forgotten_writer_workspace_or_team_and_nothing_lands() {
        let (_dir, store) = enabled_store();
        store.base().import(&[], &[]).and_then(|()| store.base().activate()).unwrap();
        let forget = crate::forgotten::testing::Forget::default();
        let gate = forget.gate();
        let lead = Source { workspace: "ws-1".into(), team: Some("team-a".into()), pane: Some("pane-1".into()) };
        forget.forget("pane-9");
        forget.forget("team-gone");
        forget.forget("ws-gone");
        let gone_writer = Source { pane: Some("pane-9".into()), ..lead.clone() };
        assert_eq!(store.apply(&gate, &gone_writer, &new_board("r1", "ws-1", None)), Err(StoreError::Forgotten));
        assert_eq!(store.apply(&gate, &lead, &new_board("r2", "ws-gone", None)), Err(StoreError::Forgotten));
        assert_eq!(store.apply(&gate, &lead, &new_board("r3", "ws-1", Some("team-gone"))), Err(StoreError::Forgotten));
        assert_eq!(store.with_db(|db| db.load_all()).unwrap(), vec![], "nothing landed");
        assert!(store.apply(&gate, &lead, &new_board("r4", "ws-1", Some("team-a"))).is_ok());
    }

    #[test]
    fn every_operation_refuses_while_off_with_the_switch_named() {
        let dir = tempfile::tempdir().unwrap();
        let store = TasksStore::new(dir.path().join("tasks"));
        assert_eq!(store.legacy_boards().unwrap_err(), OFF_MESSAGE);
        assert_eq!(store.base().retire_legacy().unwrap_err(), StoreError::Off);
        assert_eq!(store.with_db(|db| db.status()).unwrap_err(), StoreError::Off);
    }

    /// Off is no reason to keep a closed workspace's board: nothing stored
    /// is nothing to drop, and no store is made for it; a board stored goes
    /// under the claim, taken for the drop and let go, so turning the board
    /// on right after works.
    #[test]
    fn a_store_that_is_off_drops_a_workspace_all_the_same() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("tasks");
        let store = TasksStore::new(&root);
        store.drop_workspace("ws-1").unwrap();
        assert!(!root.exists(), "no store is made to drop nothing from");
        store.enable().unwrap();
        put(&dir, "ws-1", "{}");
        store.disable();
        assert!(root.join(tasks_db::db::DB_FILE).is_file());
        store.drop_workspace("ws-1").unwrap();
        assert!(!root.join("ws/ws-1").exists());
        store.enable().expect("the drop let its claim go");
    }

    /// Another copy holding the board: the drop is not raced but said, and
    /// asked again.
    #[test]
    fn a_store_that_is_off_does_not_drop_under_another_copys_claim() {
        let (dir, other) = enabled_store();
        put(&dir, "ws-1", "{}");
        let off = TasksStore::new(dir.path().join("tasks"));
        assert_eq!(off.drop_workspace("ws-1").unwrap_err(), "task board is owned by another KeepDeck process", "the toggle's own words");
        assert!(dir.path().join("tasks/ws/ws-1").exists());
        drop(other);
    }

    #[test]
    fn enabling_opens_the_database_beside_the_files_and_is_idempotent() {
        let (dir, store) = enabled_store();
        store.enable().expect("second enable");
        assert!(matches!(store.with_db(|db| db.status()).unwrap(), tasks_db::StoreStatus::Ready { .. }));
        assert!(dir.path().join("tasks/tasks.db").is_file());
    }

    #[test]
    fn an_unsafe_workspace_id_is_refused_and_never_read() {
        let (_dir, store) = enabled_store();
        for bad in ["../x", "a/b", "", "."] {
            assert!(store.drop_workspace(bad).unwrap_err().contains("unsafe workspace id"), "drop {bad:?}");
        }
    }

    #[test]
    fn a_workspace_dropped_while_the_database_is_damaged_loses_its_files_all_the_same() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("tasks");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("tasks.db"), b"garbage that is not sqlite at all, for sure").unwrap();
        put(&dir, "ws-1", "{}");
        let store = TasksStore::new(&root);
        store.enable().unwrap();
        let said = store.drop_workspace("ws-1").unwrap_err();
        assert!(said.contains("kept the board of ws-1"), "{said}");
        assert!(!dir.path().join("tasks/ws/ws-1").exists());
    }

    #[test]
    fn dropping_a_workspace_removes_its_files_and_is_idempotent() {
        let (dir, store) = enabled_store();
        put(&dir, "ws-1", "{}");
        store.drop_workspace("ws-1").expect("drop");
        assert!(!dir.path().join("tasks/ws/ws-1").exists());
        store.drop_workspace("ws-1").expect("drop again");
    }

    /// The claim goes with the database's last holder: a lease held past the
    /// switch keeps it, and another copy is refused until it lets go.
    #[test]
    fn the_claim_goes_with_the_database_s_last_holder() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("tasks");
        let first = TasksStore::new(&root);
        first.enable().unwrap();
        let held = first.base().lease().unwrap();
        first.disable();
        let second = TasksStore::new(&root);
        assert_eq!(second.enable().unwrap_err(), "task board is owned by another KeepDeck process");
        drop(held);
        second.enable().expect("claim after the last holder let go");
    }

    #[test]
    fn disabling_releases_the_claim_for_the_next_owner() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("tasks");
        let first = TasksStore::new(&root);
        first.enable().unwrap();
        let second = TasksStore::new(&root);
        assert_eq!(second.enable().unwrap_err(), "task board is owned by another KeepDeck process");
        first.disable();
        second.enable().expect("claim after release");
    }
}
