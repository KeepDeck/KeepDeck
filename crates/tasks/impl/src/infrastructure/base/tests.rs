//! The base's life on a real temporary database, with a claim that holds
//! like the app's: one at a time, counted, its letting go as slow as a test
//! asks. The real lock's own tests stay beside it in the app.

use std::sync::atomic::Ordering;

use super::testing::{base, Open};
use super::*;
use crate::infrastructure::store::{BoardChange, TaskWrite};

/// The boards on, moved in, with `ws-1`'s board written.
fn written(base: &Base) {
    base.enable().unwrap();
    base.import(&[], &[]).unwrap();
    base.activate().unwrap();
    base.apply(&Open, &Writer::workspace("ws-1"), &board("r1", "ws-1")).unwrap();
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

fn files_of(base: &Base, workspace: &str) -> PathBuf {
    let dir = base.root().join("ws").join(workspace);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("board.json"), "{}").unwrap();
    dir
}

#[test]
fn a_lease_held_when_the_boards_go_off_keeps_the_database_open_for_its_write() {
    let (_dir, base, _) = base();
    written(&base);
    let lease = base.lease().unwrap();
    base.retire().unwrap();
    assert_eq!(base.lease().err(), Some(StoreError::Off), "no new lease");
    let mut later = board("r2", "ws-1");
    later.boards[0].expected_rev = 1;
    later.boards[0].tasks[0].key = None;
    let landed = lease.write(&Open, &Writer::workspace("ws-1"), &later, 1);
    assert!(landed.is_ok(), "the write already on its way lands: {landed:?}");
}

#[test]
fn turning_on_again_while_the_database_is_held_attaches_to_it_without_a_second_claim() {
    let (_dir, base, claims) = base();
    written(&base);
    let lease = base.lease().unwrap();
    base.retire().unwrap();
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
    base.retire().unwrap();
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
    base.retire().unwrap();
    assert_eq!(base.delete("ws-1", Some(1)), Ok(Deleted::Live));
    assert_eq!(lease.load("ws-1", 1).unwrap(), None, "its rows gone");
    assert!(!files.exists(), "its files gone");
    assert_eq!(claims.taken.load(Ordering::SeqCst), 1, "no claim of its own");
}

#[test]
fn a_delete_with_no_live_database_goes_cold_under_a_claim_it_lets_go() {
    let (_dir, base, claims) = base();
    written(&base);
    base.retire().unwrap();
    let files = files_of(&base, "ws-1");
    assert_eq!(base.delete("ws-1", Some(1)), Ok(Deleted::Cold));
    assert!(!files.exists());
    assert_eq!(claims.taken.load(Ordering::SeqCst), 2);
    base.enable().expect("the delete let its claim go");
    assert_eq!(base.lease().unwrap().load("ws-1", 1).unwrap(), None, "its rows gone");
}

#[test]
fn nothing_stored_is_nothing_to_delete_and_nothing_is_claimed_for_it() {
    let (_dir, base, claims) = base();
    assert_eq!(base.delete("ws-1", None), Ok(Deleted::Cold));
    assert_eq!(claims.taken.load(Ordering::SeqCst), 0);
    assert!(!base.root().exists(), "no store is made to delete nothing from");
    assert!(matches!(base.delete("../x", None), Err(DeleteFault::Failed { .. })), "an unsafe workspace id is refused");
}

#[test]
fn a_delete_made_for_another_file_does_nothing_live_or_cold() {
    let (_dir, base, claims) = base();
    written(&base);
    let files = files_of(&base, "ws-1");
    assert_eq!(base.delete("ws-1", Some(7)), Err(DeleteFault::Stale { generation: 1 }));
    assert!(files.exists());
    assert!(base.lease().unwrap().load("ws-1", 1).unwrap().is_some());
    base.retire().unwrap();
    assert_eq!(base.delete("ws-1", Some(7)), Err(DeleteFault::Stale { generation: 1 }), "checked before anything is claimed or opened");
    assert!(files.exists());
    assert_eq!(claims.taken.load(Ordering::SeqCst), 1);
}

/// The workspace's files made so they will not go.
fn stuck(files: &Path) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(files, std::fs::Permissions::from_mode(0o555)).unwrap();
}

fn unstuck(files: &Path) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(files, std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn a_delete_refused_has_left_the_rows_live_or_cold() {
    let (_dir, base, _) = base();
    written(&base);
    let files = files_of(&base, "ws-1");
    stuck(&files);
    assert!(matches!(base.delete("ws-1", Some(1)), Err(DeleteFault::Failed { .. })));
    assert!(base.lease().unwrap().load("ws-1", 1).unwrap().is_some(), "live: the board is still there");
    base.retire().unwrap();
    assert!(matches!(base.delete("ws-1", Some(1)), Err(DeleteFault::Failed { .. })));
    unstuck(&files);
    base.enable().unwrap();
    assert!(base.lease().unwrap().load("ws-1", 1).unwrap().is_some(), "cold: the board is still there");
}

#[test]
fn a_cold_delete_takes_the_files_even_when_the_database_will_not_open() {
    let (_dir, base, _) = base();
    std::fs::create_dir_all(base.root().join("tasks.db")).unwrap();
    let files = files_of(&base, "ws-1");
    assert!(matches!(base.delete("ws-1", None), Err(DeleteFault::Failed { .. })));
    assert!(!files.exists());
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
    assert_eq!(off.join().unwrap(), Ok(1));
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
    // The recovery the start over opened closes with its move.
    base.import(&[], &[]).unwrap();
    base.activate().unwrap();
    assert_eq!(base.retire(), Ok(2));
    base.enable().unwrap();
    let lease = base.lease().unwrap();
    assert_eq!((lease.generation(), base.facts().borrow().generation), (2, 2), "opened again where it was");
    assert_eq!(lease.load("ws-1", 1).unwrap_err(), StoreError::Stale { generation: 2 });
}

#[test]
fn every_step_that_changes_what_a_board_follows_publishes_it() {
    let (_dir, base, _) = base();
    let standing = |base: &Base| base.facts().borrow().clone();
    let pending = Standing::Ready { writable: Writable::Pending };
    base.enable().unwrap();
    assert_eq!(standing(&base).store, pending, "not moved in yet");
    base.import(&[], &[]).unwrap();
    base.discard().unwrap();
    assert_eq!(standing(&base).store, pending, "an import thrown away says nothing of the move");
    base.move_failed().unwrap();
    assert_eq!(standing(&base).store, Standing::Ready { writable: Writable::Failed }, "the move failed");
    base.import(&[], &[]).unwrap();
    assert_eq!(standing(&base).store, pending, "moving again");
    base.activate().unwrap();
    assert_eq!(standing(&base).store, Standing::Ready { writable: Writable::Writable });
}

#[test]
fn a_step_that_leaves_the_facts_as_they_were_wakes_nobody() {
    let (_dir, base, _) = base();
    base.enable().unwrap();
    let mut follower = base.facts();
    follower.mark_unchanged();
    base.status().unwrap();
    base.status().unwrap();
    assert!(!follower.has_changed().unwrap(), "reading the status changes nothing a board follows");
    base.import(&[], &[]).unwrap();
    base.activate().unwrap();
    assert!(follower.has_changed().unwrap(), "the move done does");
}

#[test]
fn a_start_over_opens_a_recovery_its_move_closes() {
    let (_dir, base, _) = base();
    damaged(&base);
    base.enable().unwrap();
    assert_eq!(base.facts().borrow().store, Standing::Damaged);
    base.start_empty(5).unwrap();
    let facts = base.facts().borrow().clone();
    assert_eq!((facts.store, facts.generation, facts.recovering), (Standing::Ready { writable: Writable::Pending }, 2, true));
    base.import(&[], &[]).unwrap();
    assert!(base.facts().borrow().recovering, "open until the move is done");
    base.activate().unwrap();
    let facts = base.facts().borrow().clone();
    assert_eq!((facts.store, facts.recovering), (Standing::Ready { writable: Writable::Writable }, false));
}

#[test]
fn the_boards_retire_only_with_no_recovery_open_and_under_the_file_then_in_place() {
    let (_dir, base, _) = base();
    damaged(&base);
    base.enable().unwrap();
    base.start_empty(5).unwrap();
    assert_eq!(base.retire(), Err(Recovering));
    assert!(base.lease().is_ok(), "left on: its move needs them");
    base.import(&[], &[]).unwrap();
    base.activate().unwrap();
    assert_eq!(base.retire(), Ok(2));
    assert_eq!(base.lease().err(), Some(StoreError::Off));
    assert_eq!(base.retire(), Ok(2), "off already: the file the base knew");
}

/// Holds the store's lock while a write is in it, until told to let go: at
/// the first of the fence's questions about it, which are asked in the lock.
struct Holding {
    inside: std::sync::mpsc::Sender<()>,
    go: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
}

impl Fence for Holding {
    fn admits(&self, _: &Writer) -> bool {
        if let Some(go) = lock(&self.go).take() {
            self.inside.send(()).unwrap();
            go.recv().unwrap();
        }
        true
    }
}

/// A replacement that has the store's lock first replaces its file, and the
/// boards retire after it under the new one — or wait for the recovery it
/// opened to close.
#[test]
fn a_replacement_before_the_retiring_has_the_boards_retire_under_its_file() {
    let (_dir, base, _) = base();
    damaged(&base);
    base.enable().unwrap();
    base.start_empty(5).unwrap();
    assert_eq!(base.facts().borrow().generation, 2);
    assert_eq!(base.retire(), Err(Recovering), "its recovery still open");
    base.import(&[], &[]).unwrap();
    base.activate().unwrap();
    assert_eq!(base.retire(), Ok(2), "retired under the new file");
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
                assert_eq!((retired, generation), (Ok(1), 1), "off first: no file replaced");
            }
            Ok(()) => {
                assert_eq!(generation, 2, "replaced first");
                assert!(matches!(retired, Ok(2) | Err(Recovering)), "and retired only under the new file: {retired:?}");
            }
            other => panic!("{other:?}"),
        }
    }
    assert!(off_first > 0, "the boards went off first at least once");
}

/// The boards turned off for retiring wait for whatever holds the store's
/// lock — a replacement past its own check of the switch included, which
/// says whether it opened a recovery only once it lets the lock go.
#[test]
fn the_boards_retire_only_once_the_store_s_lock_is_free() {
    let (_dir, base, _) = base();
    written(&base);
    let (inside, entered) = std::sync::mpsc::channel();
    let (go, wait) = std::sync::mpsc::channel();
    let base = Arc::new(base);
    let writing = std::thread::spawn({
        let base = Arc::clone(&base);
        move || base.apply(&Holding { inside, go: Mutex::new(Some(wait)) }, &Writer::workspace("ws-1"), &board("r2", "ws-1"))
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
    assert_eq!(retiring.join().unwrap(), Ok(1));
    assert_eq!(base.lease().err(), Some(StoreError::Off));
}

#[test]
fn a_recovery_closes_when_its_move_fails_and_not_when_a_cut_short_import_is_thrown_away() {
    let (_dir, base, _) = base();
    damaged(&base);
    base.enable().unwrap();
    base.start_empty(5).unwrap();
    // A move cut short starts over: its import thrown away, the recovery
    // stays open for the move that goes on.
    base.import(&[], &[]).unwrap();
    base.discard().unwrap();
    let facts = base.facts().borrow().clone();
    assert_eq!((facts.store, facts.recovering), (Standing::Ready { writable: Writable::Pending }, true));
    // The move ends without the boards moving in: the recovery closes.
    base.move_failed().unwrap();
    let facts = base.facts().borrow().clone();
    assert_eq!((facts.store, facts.recovering), (Standing::Ready { writable: Writable::Failed }, false));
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
    base.retire().unwrap();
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
    assert_eq!(base.legacy_boards().unwrap_err(), StoreError::Off);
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
fn a_change_for_a_writer_workspace_or_team_fenced_off_is_refused_and_nothing_lands() {
    struct Gone(&'static str);
    impl Fence for Gone {
        fn admits(&self, writer: &Writer) -> bool {
            ![Some(writer.workspace.as_str()), writer.team.as_deref(), writer.pane.as_deref()].contains(&Some(self.0))
        }
    }
    let (_dir, base, _) = base();
    base.enable().unwrap();
    base.import(&[], &[]).unwrap();
    base.activate().unwrap();
    let lead = Writer { workspace: "ws-1".into(), team: Some("team-a".into()), pane: Some("pane-1".into()) };
    assert_eq!(base.apply(&Gone("pane-1"), &lead, &board("r1", "ws-1")), Err(StoreError::Forgotten));
    assert_eq!(base.apply(&Gone("ws-2"), &lead, &board("r2", "ws-2")), Err(StoreError::Forgotten));
    assert_eq!(base.apply(&Gone("team-1"), &lead, &board("r3", "ws-1")), Err(StoreError::Forgotten));
    let landed = base.with_store(|store| Ok((store.load_workspace("ws-1")?, store.load_workspace("ws-2")?))).unwrap();
    assert_eq!(landed, (None, None), "nothing landed");
    assert!(base.lease().unwrap().write(&Open, &Writer::workspace("ws-1"), &board("r4", "ws-1"), 1).is_ok());
    // A change that names its board only: the board's workspace is the
    // store's word, and fenced all the same.
    let mut later = board("r5", "ws-1");
    later.boards[0].workspace = None;
    later.boards[0].expected_rev = 1;
    later.boards[0].tasks[0].key = None;
    assert_eq!(base.apply(&Gone("ws-1"), &Writer::workspace("ws-2"), &later), Err(StoreError::Forgotten));
}

#[test]
fn the_move_reads_every_board_file_at_once_and_retiring_keeps_each_first_copy() {
    let (_dir, base, _) = base();
    base.enable().unwrap();
    assert_eq!(base.legacy_boards().unwrap(), vec![]);
    std::fs::create_dir_all(base.root().join("ws/ws-2")).unwrap();
    std::fs::write(base.root().join("ws/ws-2/board.json"), "two").unwrap();
    let one = files_of(&base, "ws-1");
    std::fs::write(one.join("board.json"), "one").unwrap();
    std::fs::create_dir_all(base.root().join("ws/.hidden")).unwrap();
    std::fs::write(base.root().join("ws/.hidden/board.json"), "x").unwrap();
    let boards = base.legacy_boards().unwrap();
    assert_eq!(boards.iter().map(|b| (b.workspace.as_str(), b.json.as_str())).collect::<Vec<_>>(), [("ws-1", "one"), ("ws-2", "two")]);
    assert_eq!(boards[0].checksum, files::checksum("one"));
    base.retire_legacy().unwrap();
    assert_eq!(std::fs::read_to_string(one.join("board.pre-db.json")).unwrap(), "one");
    assert!(!one.join("board.json").exists());
    assert_eq!(base.legacy_boards().unwrap(), vec![]);
}
