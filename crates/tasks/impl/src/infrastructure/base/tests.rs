//! The base's life on a real temporary database, with a claim that holds
//! like the app's: one at a time, counted, its letting go as slow as a test
//! asks. The real lock's own tests stay beside it in the app.

use std::sync::atomic::Ordering;

use super::testing::{base, Open};
use super::*;
use crate::infrastructure::store::{BoardChange, TaskWrite};

/// The boards on, with `ws-1`'s board written.
fn written(base: &Base) {
    base.enable().unwrap();
    base.lease().unwrap().write(&Open, &board("r1", "ws-1"), 1).unwrap();
}

fn board(request: &str, workspace: &str) -> ChangeSet {
    let task = TaskWrite {
        uid: "u-1".into(),
        board_pos: 0,
        team_id: Some("team-1".into()),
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
    let change = BoardChange {
        board: format!("b-{workspace}"),
        workspace: Some(workspace.into()),
        expected_rev: 0,
        next_id: 2,
        tasks: vec![task],
        removed: vec![],
        relations_put: vec![],
        relations_removed: vec![],
    };
    ChangeSet { request_id: request.into(), boards: vec![change] }
}

/// A board file of `workspace`, as a build before the database wrote it.
fn files_of(base: &Base, workspace: &str) -> PathBuf {
    let dir = base.root().join("ws").join(workspace);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("board.json"), "{}").unwrap();
    dir.join("board.json")
}

#[test]
fn a_lease_held_when_the_boards_go_off_keeps_the_database_open_for_its_write() {
    let (_dir, base, _) = base();
    written(&base);
    let lease = base.lease().unwrap();
    base.retire();
    assert_eq!(base.lease().err(), Some(StoreError::Off), "no new lease");
    let mut later = board("r2", "ws-1");
    later.boards[0].expected_rev = 1;
    later.boards[0].tasks[0].key = None;
    let landed = lease.write(&Open, &later, 1);
    assert!(landed.is_ok(), "the write already on its way lands: {landed:?}");
}

#[test]
fn turning_on_again_while_the_database_is_held_attaches_to_it_without_a_second_claim() {
    let (_dir, base, claims) = base();
    written(&base);
    let lease = base.lease().unwrap();
    base.retire();
    base.enable().expect("attached");
    assert_eq!(claims.taken.load(Ordering::SeqCst), 1);
    drop(lease);
    assert!(base.lease().is_ok(), "the base holds it while the boards are on");
}

#[test]
fn turning_on_after_the_last_holder_waits_for_the_database_to_close_then_claims_again() {
    let (_dir, base, claims) = base();
    written(&base);
    claims.letting_go.store(300, Ordering::SeqCst);
    let lease = base.lease().unwrap();
    base.retire();
    // The last holder lets go on another thread: the database is closing.
    let closing = std::thread::spawn(move || drop(lease));
    std::thread::sleep(Duration::from_millis(50));
    base.enable().expect("waited for it to close, never met its own claim");
    closing.join().unwrap();
    assert_eq!(claims.taken.load(Ordering::SeqCst), 2);
}

#[test]
fn a_delete_goes_through_the_live_database_whatever_the_switch_says() {
    let (_dir, base, claims) = base();
    written(&base);
    let files = files_of(&base, "ws-1");
    let lease = base.lease().unwrap();
    base.retire();
    assert_eq!(base.delete("ws-1", 1), Ok(Deleted::Live));
    assert_eq!(lease.load("ws-1", 1).unwrap(), None, "its rows gone");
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
fn a_delete_with_no_live_database_goes_cold_under_a_claim_it_lets_go() {
    let (_dir, base, claims) = base();
    written(&base);
    base.retire();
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
fn a_delete_made_for_another_file_does_nothing_live_or_cold() {
    let (_dir, base, claims) = base();
    written(&base);
    assert_eq!(base.delete("ws-1", 7), Err(DeleteFault::Stale { generation: 1 }));
    assert!(base.lease().unwrap().load("ws-1", 1).unwrap().is_some());
    base.retire();
    assert_eq!(base.delete("ws-1", 7), Err(DeleteFault::Stale { generation: 1 }), "checked before anything is claimed or opened");
    assert_eq!(claims.taken.load(Ordering::SeqCst), 1);
}

#[test]
fn a_cold_delete_whose_database_will_not_open_says_the_store_s_own_code() {
    let (_dir, base, _) = base();
    std::fs::create_dir_all(base.root().join("tasks.db")).unwrap();
    let refused = base.delete("ws-1", 1);
    assert!(matches!(refused, Err(DeleteFault::Store(StoreError::Io { .. }))), "{refused:?}");
}

#[test]
fn turning_the_boards_off_lets_the_database_close_outside_the_base_s_lock() {
    let (_dir, base, claims) = base();
    written(&base);
    claims.letting_go.store(500, Ordering::SeqCst);
    let base = Arc::new(base);
    let off = std::thread::spawn({
        let base = Arc::clone(&base);
        move || base.retire()
    });
    std::thread::sleep(Duration::from_millis(50));
    let asked = std::time::Instant::now();
    assert_eq!(base.lease().err(), Some(StoreError::Off));
    assert!(asked.elapsed() < Duration::from_millis(300), "not held behind the closing database");
    assert_eq!(off.join().unwrap(), 1);
}

/// A root whose database is damaged: what a start over is made on.
fn damaged(base: &Base) {
    std::fs::create_dir_all(base.root()).unwrap();
    std::fs::write(base.root().join("tasks.db"), b"garbage that is not sqlite at all, for sure").unwrap();
}

#[test]
fn the_generation_goes_on_across_a_reopen_and_never_back() {
    let (_dir, base, _) = base();
    damaged(&base);
    base.enable().unwrap();
    base.start_empty(5).unwrap();
    assert_eq!(base.facts().borrow().generation, 2);
    assert_eq!(base.retire(), 2);
    base.enable().unwrap();
    let lease = base.lease().unwrap();
    assert_eq!((lease.generation(), base.facts().borrow().generation), (2, 2), "opened again where it was");
    assert_eq!(lease.load("ws-1", 1).unwrap_err(), StoreError::Stale { generation: 2 });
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
    assert!(base.lease().unwrap().write(&Open, &board("r1", "ws-1"), 2).is_ok(), "written at once");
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
fn the_boards_retire_under_the_file_then_in_place() {
    let (_dir, base, _) = base();
    damaged(&base);
    base.enable().unwrap();
    base.start_empty(5).unwrap();
    assert_eq!(base.retire(), 2);
    assert_eq!(base.lease().err(), Some(StoreError::Off));
    assert_eq!(base.retire(), 2, "off already: the file the base knew");
}

/// Holds the store's lock while a write is in it, until told to let go: at
/// the first of the fence's questions about it, which are asked in the lock.
struct Holding {
    inside: std::sync::mpsc::Sender<()>,
    go: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
}

impl Fence for Holding {
    fn admits(&self, _: &str, _: Option<&str>) -> bool {
        if let Some(go) = lock(&self.go).take() {
            self.inside.send(()).unwrap();
            go.recv().unwrap();
        }
        true
    }
}

/// A replacement that has the store's lock first replaces its file, and the
/// boards retire after it under the new one.
#[test]
fn a_replacement_before_the_retiring_has_the_boards_retire_under_its_file() {
    let (_dir, base, _) = base();
    damaged(&base);
    base.enable().unwrap();
    base.start_empty(5).unwrap();
    assert_eq!(base.facts().borrow().generation, 2);
    assert_eq!(base.retire(), 2, "retired under the new file");
}

/// A replacement past its lease and the boards' retiring, both waiting for
/// the store's lock, the retiring queued first: when it has the lock first,
/// as it nearly always does, the replacement, once it has the lock, finds
/// the switch off and replaces nothing — it looks at the switch again under
/// the lock. Which one has the lock is the system's to say, so either
/// outcome is checked, and the retiring is asked to have come first at
/// least once over the rounds.
#[test]
fn a_replacement_and_a_retiring_waiting_for_the_store_together_replace_no_file_once_off() {
    let mut off_first = 0;
    for _ in 0..12 {
        let (_dir, base, _) = base();
        // Damaged: what a start over replaces.
        damaged(&base);
        base.enable().unwrap();
        let (inside, entered) = std::sync::mpsc::channel();
        let (go, wait) = std::sync::mpsc::channel::<()>();
        let base = Arc::new(base);
        let writing = std::thread::spawn({
            let base = Arc::clone(&base);
            move || {
                base.with_store(|_| {
                    inside.send(()).unwrap();
                    wait.recv().unwrap();
                    Ok(())
                })
            }
        });
        entered.recv().unwrap();
        // The retiring waits first; the replacement still takes its lease,
        // the switch going off only under the lock.
        let retiring = std::thread::spawn({
            let base = Arc::clone(&base);
            move || base.retire()
        });
        std::thread::sleep(Duration::from_millis(30));
        let replacing = std::thread::spawn({
            let base = Arc::clone(&base);
            move || base.start_empty(5)
        });
        std::thread::sleep(Duration::from_millis(30));
        go.send(()).unwrap();
        // Only its holding the lock matters, not how it went.
        let _ = writing.join().unwrap();
        let (replaced, retired) = (replacing.join().unwrap(), retiring.join().unwrap());
        let generation = base.facts().borrow().generation;
        match replaced {
            Err(StoreError::Off) => {
                off_first += 1;
                assert_eq!((retired, generation), (1, 1), "off first: no file replaced");
            }
            Ok(()) => {
                assert_eq!((retired, generation), (2, 2), "replaced first, and retired only under the new file");
            }
            other => panic!("{other:?}"),
        }
    }
    assert!(off_first > 0, "the boards went off first at least once");
}

/// The boards turned off for retiring wait for whatever holds the store's
/// lock — a replacement past its own check of the switch included.
#[test]
fn the_boards_retire_only_once_the_store_s_lock_is_free() {
    let (_dir, base, _) = base();
    written(&base);
    let (inside, entered) = std::sync::mpsc::channel();
    let (go, wait) = std::sync::mpsc::channel();
    let base = Arc::new(base);
    let writing = std::thread::spawn({
        let base = Arc::clone(&base);
        move || base.lease()?.write(&Holding { inside, go: Mutex::new(Some(wait)) }, &board("r2", "ws-1"), 1)
    });
    entered.recv().unwrap();
    let retiring = std::thread::spawn({
        let base = Arc::clone(&base);
        move || base.retire()
    });
    std::thread::sleep(Duration::from_millis(100));
    assert!(!retiring.is_finished(), "waits behind the lock");
    assert!(base.lease().is_ok(), "and leaves the switch on meanwhile");
    go.send(()).unwrap();
    let _ = writing.join().unwrap();
    assert_eq!(retiring.join().unwrap(), 1);
    assert_eq!(base.lease().err(), Some(StoreError::Off));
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
    let (_dir, base, _) = base();
    written(&base);
    let backup = base
        .with_store(|store| {
            let job = store.backup_due(1)?.expect("the first backup is due");
            let taken = job.take()?;
            store.backup_taken(&job);
            Ok(taken)
        })
        .unwrap();
    base.retire();
    damaged(&base);
    base.enable().unwrap();
    // A backup that passes its check but does not open for writing: set in
    // place, the store stays unusable — only its count changed.
    std::fs::set_permissions(&backup.path, std::fs::Permissions::from_mode(0o444)).unwrap();
    assert!(base.with_store(|store| store.restore_backup(backup.at, 99)).is_err());
    assert_eq!(base.facts().borrow().generation, 2, "the count never lags what is in place");
}

#[test]
fn every_call_refuses_while_off_and_a_panic_under_the_lock_leaves_the_store_usable() {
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
    let write = |fence: &dyn Fence, change: &ChangeSet| base.lease().unwrap().write(fence, change, 1);
    // A board whose task is of no team: only the workspace is asked about.
    let mut teamless = board("r1", "ws-2");
    teamless.boards[0].tasks[0].team_id = None;
    assert_eq!(write(&Gone("ws-2"), &teamless), Err(StoreError::Forgotten), "the workspace of a board it writes");
    assert_eq!(write(&Gone("team-1"), &board("r2", "ws-1")), Err(StoreError::Forgotten), "the team of a task it writes");
    let landed = base.with_store(|store| Ok((store.load_workspace("ws-1")?, store.load_workspace("ws-2")?))).unwrap();
    assert_eq!(landed, (None, None), "nothing landed");
    assert!(write(&Gone("ws-2"), &board("r3", "ws-1")).is_ok(), "another workspace forgotten fences nothing here");
    // A change that names its board only: the board's workspace is the
    // store's word, and fenced all the same.
    let mut later = board("r4", "ws-1");
    later.boards[0].workspace = None;
    later.boards[0].expected_rev = 1;
    later.boards[0].tasks[0].key = None;
    later.boards[0].tasks[0].team_id = None;
    assert_eq!(write(&Gone("ws-1"), &later), Err(StoreError::Forgotten));
}
