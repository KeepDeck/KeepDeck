//! The base's life on a real temporary database, with a claim that holds
//! like the app's: one at a time, counted. The real lock's own tests stay
//! beside it in the app.

use std::sync::atomic::Ordering;

use super::testing::{base, reopened, Open};
use super::*;
use crate::infrastructure::store::{BoardChange, TaskWrite};

/// The boards open, with `ws-1`'s board written.
fn written(base: &Base) {
    base.enable().unwrap();
    base.lease().unwrap().write(&Open, &board("r1", "ws-1"), 1, &BTreeSet::new()).unwrap();
}

fn board(request: &str, workspace: &str) -> ChangeSet {
    let task = TaskWrite {
        uid: "u-1".into(),
        board_pos: 0,
        team_id: Some("team-1".into()),
        assignment_v: 0,
        title: "t".into(),
        body: String::new(),
        body_v: 1,
        kind: "task".into(),
        status: "todo".into(),
        priority: "normal".into(),
        assignee: None,
        author: "lead".into(),
        author_team_id: Some("team-1".into()),
        created: 1,
        updated: 1,
        key: Some("task-1".into()),
        labels: None,
        artifacts: None,
        comments: vec![],
        log: vec![],
        briefs: vec![],
    };
    let change = BoardChange {
        board: format!("b-{workspace}"),
        workspace: workspace.into(),
        expected_rev: 0,
        next_id: 2,
        tasks: vec![task],
        removed: vec![],
        relations_put: vec![],
        relations_removed: vec![],
    };
    ChangeSet { request_id: request.into(), board: change }
}

/// A board file of `workspace`, as a build before the database wrote it.
fn files_of(base: &Base, workspace: &str) -> PathBuf {
    let dir = base.root().join("ws").join(workspace);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("board.json"), "{}").unwrap();
    dir.join("board.json")
}

#[test]
fn a_delete_goes_through_the_open_database() {
    let (_dir, base, claims) = base();
    written(&base);
    let files = files_of(&base, "ws-1");
    assert_eq!(base.delete("ws-1", 1), Ok(Deleted::Live));
    assert_eq!(base.lease().unwrap().load("ws-1", 1).unwrap(), None, "its rows gone");
    assert_eq!(base.delete("ws-1", 1), Ok(Deleted::Live), "deleted again: nothing there is nothing to delete");
    assert!(files.exists(), "an old board file is never touched");
    assert_eq!(claims.taken.load(Ordering::SeqCst), 1, "no claim of its own");
}

#[test]
fn a_live_delete_the_database_refuses_says_the_store_s_own_code() {
    let (_dir, base, _) = base();
    damaged(&base);
    base.enable().unwrap();
    let refused = base.delete("ws-1", 1);
    assert!(matches!(refused, Err(DeleteFault::Store(StoreError::Corrupt { .. }))), "{refused:?}");
}

#[test]
fn a_delete_before_the_boards_open_goes_cold_under_a_claim_it_lets_go() {
    let (_dir, base, claims) = base();
    written(&base);
    let base = reopened(base, &claims);
    let files = files_of(&base, "ws-1");
    assert_eq!(base.delete("ws-1", 1), Ok(Deleted::Cold));
    assert!(files.exists(), "an old board file is never touched");
    assert_eq!(claims.taken.load(Ordering::SeqCst), 2);
    base.enable().expect("the delete let its claim go");
    assert_eq!(base.lease().unwrap().load("ws-1", 1).unwrap(), None, "its rows gone");
}

#[test]
fn nothing_stored_is_nothing_to_delete_and_nothing_is_claimed_for_it() {
    let (_dir, base, claims) = base();
    assert_eq!(base.delete("ws-1", 1), Ok(Deleted::Cold));
    assert_eq!(claims.taken.load(Ordering::SeqCst), 0);
    assert!(!base.root().exists(), "no store is made to delete nothing from");
    // Old board files alone are nothing stored: they stay, unclaimed.
    let files = files_of(&base, "ws-1");
    assert_eq!(base.delete("ws-1", 1), Ok(Deleted::Cold));
    assert!(files.exists());
    assert_eq!(claims.taken.load(Ordering::SeqCst), 0);
}

#[test]
fn a_delete_made_for_another_file_does_nothing() {
    let (_dir, base, _) = base();
    written(&base);
    assert_eq!(base.delete("ws-1", 7), Err(DeleteFault::Stale { generation: 1 }));
    assert!(base.lease().unwrap().load("ws-1", 1).unwrap().is_some());
}

/// The app starting: its page opens the boards while the lifecycle finishes
/// a forget. The claim is held at the opening until the delete has been
/// asked for, which must wait for it rather than claim beside it.
#[test]
fn a_delete_meeting_the_boards_opening_waits_and_goes_through_them() {
    /// Refuses a second claim while the first is held, and holds the first
    /// at its taking until told.
    struct Slow {
        taking: std::sync::mpsc::Sender<()>,
        go: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
    }
    impl Claim for Slow {
        fn claim(&self, _: &Path) -> Result<Claimed, ClaimRefusal> {
            let go = lock(&self.go).take().ok_or(ClaimRefusal::Held)?;
            self.taking.send(()).unwrap();
            go.recv().unwrap();
            Ok(Box::new(()))
        }
    }
    let (_dir, earlier, _) = base();
    written(&earlier);
    let root = earlier.root().to_path_buf();
    drop(earlier);
    let (taking, taken) = std::sync::mpsc::channel();
    let (go, wait) = std::sync::mpsc::channel();
    let base = Base::new(root, Arc::new(Slow { taking, go: Mutex::new(Some(wait)) }));
    let opening = std::thread::spawn({
        let base = base.clone();
        move || base.enable()
    });
    taken.recv().unwrap();
    let deleting = std::thread::spawn({
        let base = base.clone();
        move || base.delete("ws-1", 1)
    });
    std::thread::sleep(Duration::from_millis(50));
    go.send(()).unwrap();
    assert_eq!(opening.join().unwrap(), Ok(()));
    assert_eq!(deleting.join().unwrap(), Ok(Deleted::Live));
    assert_eq!(base.lease().unwrap().load("ws-1", 1).unwrap(), None, "its rows gone");
}

#[test]
fn a_cold_delete_whose_database_will_not_open_says_the_store_s_own_code() {
    let (_dir, base, _) = base();
    std::fs::create_dir_all(base.root().join("tasks.db")).unwrap();
    let refused = base.delete("ws-1", 1);
    assert!(matches!(refused, Err(DeleteFault::Store(StoreError::Io { .. }))), "{refused:?}");
}

/// A root whose database is damaged: what a start over is made on.
fn damaged(base: &Base) {
    std::fs::create_dir_all(base.root()).unwrap();
    std::fs::write(base.root().join("tasks.db"), b"garbage that is not sqlite at all, for sure").unwrap();
}

#[test]
fn a_store_says_it_takes_writes_once_it_is_open_and_not_before() {
    let (_dir, base, _) = base();
    assert_eq!(base.facts().borrow().store, Standing::Pending, "not said yet");
    base.enable().unwrap();
    assert_eq!(base.facts().borrow().store, Standing::Ready, "a fresh database is the source at once");
}

#[test]
fn a_step_that_leaves_the_facts_as_they_were_wakes_nobody() {
    let (_dir, base, _) = base();
    damaged(&base);
    base.enable().unwrap();
    let mut follower = base.facts();
    follower.mark_unchanged();
    base.status().unwrap();
    base.status().unwrap();
    assert!(!follower.has_changed().unwrap(), "reading the status changes nothing a board follows");
    base.start_empty(5).unwrap();
    assert!(follower.has_changed().unwrap(), "a new file does");
}

#[test]
fn a_start_over_is_the_source_at_once_under_its_own_generation() {
    let (_dir, base, _) = base();
    damaged(&base);
    base.enable().unwrap();
    assert_eq!(base.facts().borrow().store, Standing::Damaged);
    base.start_empty(5).unwrap();
    let facts = base.facts().borrow().clone();
    assert_eq!((facts.store, facts.generation), (Standing::Ready, 2));
    assert!(base.lease().unwrap().write(&Open, &board("r1", "ws-1"), 2, &BTreeSet::new()).is_ok(), "written at once");
}

/// A replacement that fails once the old file went aside has raised the
/// generation: that is published in the same step, so no board that learns
/// it waits on a fact never sent.
#[test]
fn a_replacement_that_fails_after_its_file_went_aside_publishes_its_generation() {
    use diesel::connection::SimpleConnection;
    use diesel::prelude::*;
    use diesel_migrations::MigrationHarness;
    let (_dir, base, _) = base();
    damaged(&base);
    // A backup sound as a file whose next schema step cannot run: the table
    // it reads is gone.
    let backups = base.root().join(db::backup::BACKUP_DIR);
    std::fs::create_dir_all(&backups).unwrap();
    let mut conn = diesel::SqliteConnection::establish(&backups.join("tasks-7.db").to_string_lossy()).unwrap();
    for _ in 0..3 {
        conn.run_next_migration(db::db::MIGRATIONS).unwrap();
    }
    conn.batch_execute("DROP TABLE meta").unwrap();
    drop(conn);
    base.enable().unwrap();
    assert!(base.restore(7, 99).is_err(), "the step cannot run on the file put in place");
    let facts = base.facts().borrow().clone();
    assert_eq!((facts.store, facts.generation), (Standing::Damaged, 2), "the file that went in is published, unusable");
}

#[test]
fn a_file_replaced_by_a_call_that_then_panics_is_published_before_the_panic_goes_on() {
    let (_dir, base, _) = base();
    damaged(&base);
    base.enable().unwrap();
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = base.with_store(|store| -> StoreResult<()> {
            store.start_empty(5)?;
            panic!("after the new file was put in place")
        });
    }));
    assert!(caught.is_err());
    assert_eq!(base.facts().borrow().generation, 2);
}

#[test]
fn a_file_replaced_through_the_open_store_is_published_too() {
    use std::os::unix::fs::PermissionsExt;
    let (_dir, base, claims) = base();
    written(&base);
    let backup = base
        .with_store(|store| {
            let job = store.backup_due(1)?.expect("the first backup is due");
            let taken = job.take()?;
            store.backup_taken(&job);
            Ok(taken)
        })
        .unwrap();
    let base = reopened(base, &claims);
    damaged(&base);
    base.enable().unwrap();
    // A backup that passes its check but does not open for writing: set in
    // place, the store stays unusable — only its count changed.
    std::fs::set_permissions(&backup.path, std::fs::Permissions::from_mode(0o444)).unwrap();
    assert!(base.with_store(|store| store.restore_backup(backup.at, 99)).is_err());
    assert_eq!(base.facts().borrow().generation, 2, "the count never lags what is in place");
}

#[test]
fn every_call_refuses_until_the_boards_open_and_a_panic_under_the_lock_leaves_the_store_usable() {
    let (_dir, base, _) = base();
    assert_eq!(base.status().unwrap_err(), StoreError::Off);
    base.enable().unwrap();
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = base.with_store(|_| -> StoreResult<()> { panic!("mid-operation") });
    }));
    assert!(caught.is_err());
    assert!(base.status().is_ok());
    assert_eq!(base.lease().unwrap().generation(), 1, "the last step's read survives it too");
}

#[test]
fn a_change_for_a_workspace_or_team_fenced_off_is_refused_and_nothing_lands() {
    /// Forgets `0`: a workspace, with every team in it, or one team.
    struct Gone(&'static str);
    impl Fence for Gone {
        fn admits(&self, workspace: &str, team: Option<&str>) -> bool {
            ![Some(workspace), team].contains(&Some(self.0))
        }
    }
    let (_dir, base, _) = base();
    base.enable().unwrap();
    let write = |fence: &dyn Fence, change: &ChangeSet| base.lease().unwrap().write(fence, change, 1, &BTreeSet::new());
    // A board whose task is of no team: only the workspace is asked about.
    let mut teamless = board("r1", "ws-2");
    teamless.board.tasks[0].team_id = None;
    assert_eq!(write(&Gone("ws-2"), &teamless), Err(StoreError::Forgotten), "the workspace of a board it writes");
    assert_eq!(write(&Gone("team-1"), &board("r2", "ws-1")), Err(StoreError::StaleTeams), "the team of a task it writes");
    let landed = base.with_store(|store| Ok((store.load_workspace("ws-1")?, store.load_workspace("ws-2")?))).unwrap();
    assert_eq!(landed, (None, None), "nothing landed");
    teamless.board.tasks[0].uid = "u-other".into();
    assert!(write(&Gone("team-1"), &teamless).is_ok(), "an old signature does not prevent releasing an assignment");
    assert!(write(&Gone("ws-2"), &board("r3", "ws-1")).is_ok(), "another workspace forgotten fences nothing here");
}
