//! A board's port over a real temporary store: what a board writes through
//! it the next board reads, and every refusal of the store is said in the
//! machine's words.

use keepdeck_fsm_runtime::request::Response;
use keepdeck_fsm_runtime::Runtime;

use super::*;
use crate::domain::create::NewTask;
use crate::domain::machine::{update, work, Answer, AskId, Event, Facts, Intent, Op, Stage, Start, State, Store};
use crate::domain::model::Actor;
use crate::infrastructure::base::testing::{base, Open};
use crate::infrastructure::board::handler::Handler;
use crate::infrastructure::board::{PendingCommands, PendingReplies, Requester};
use crate::infrastructure::store::{BoardChange, ChangeSet, LeftBehind, TaskWrite};

/// A board's port started now, as a starter makes it: holding the store
/// while the boards are on, nothing while they are off.
fn opened(base: &Base, fence: Arc<dyn Fence>) -> StorePort {
    StorePort::new(base, base.lease().ok(), fence)
}

/// The boards on.
fn on(base: &Base) {
    base.enable().unwrap();
}

/// A board of `ws-1` in its `life`, through a port over `base`.
fn board(base: &Base, life: u64) -> Requester {
    let facts = Facts { store: Store::Ready, generation: base.generation(), teams: None, forgotten: false };
    let replies = PendingReplies::default();
    let port = Arc::new(opened(base, Arc::new(Open)));
    let handler = Handler::new("ws-1", port, replies.clone(), PendingCommands::default());
    let machine = Runtime::start(State::start(Start::Open, "ws-1", life, "run-1", facts), update, work, handler);
    Requester::new(machine, replies, AskId)
}

async fn held(board: &Requester) -> crate::domain::machine::Held {
    let mut states = board.machine().state();
    let at = states.wait_for(|at| matches!(at.value.stage, Stage::Ready(_))).await.expect("the board");
    let Stage::Ready(held) = &at.value.stage else { unreachable!("waited for it") };
    crate::domain::machine::Held::clone(held)
}

/// What a board writes through its port, as one task made: the board that
/// made it, still running.
async fn made(base: &Base) -> Requester {
    let first = board(base, 1);
    held(&first).await;
    let task = NewTask { team_id: Some("team-1".into()), title: "written".into(), ..NewTask::default() };
    let op = Op::Create { task, uid: "uid-a".into() };
    let answer = first.request(|ask| Event::Intent(Box::new(Intent { ask, actor: Actor::User, closing: false, roster: vec![], op, at: 5_000 }))).await;
    assert!(matches!(answer, Response::Replied(Answer::Applied { unsaved: None, .. })), "saved: {answer:?}");
    assert_eq!(held(&first).await.confirmed.store_rev, 1, "the store's revision the write landed at");
    first
}

/// The first write of `ws-1`'s board `b-1`: one task made.
fn first_write() -> BoardWrite {
    let task = crate::domain::model::Task {
        uid: "uid-a".into(),
        id: "task-1".into(),
        team_id: "team-1".into(),
        kind: crate::domain::model::TaskKind::Task,
        title: "t".into(),
        body: String::new(),
        body_v: 1,
        briefs: vec![],
        status: crate::domain::model::TaskStatus::Todo,
        priority: crate::domain::model::TaskPriority::Normal,
        assignee: None,
        author: "lead".into(),
        artifacts: vec![],
        labels: vec![],
        comments: vec![],
        log: vec![],
        created: 1,
        updated: 1,
    };
    let empty = crate::domain::board::Board::new(1, vec![], vec![]);
    let one = crate::domain::board::Board::new(2, vec![Arc::new(task)], vec![]);
    let change = crate::domain::diff::board_diff(&empty, &one).unwrap().unwrap();
    BoardWrite { id: "w1".into(), generation: 1, board: "b-1".into(), expected_rev: 0, change }
}

/// Fences off every write.
struct Closed;

impl Fence for Closed {
    fn admits(&self, _: &str, _: Option<&str>) -> bool {
        false
    }
}

#[test]
fn a_board_s_write_is_fenced_like_any_writer_s() {
    let (_dir, base, _) = base();
    on(&base);
    let port = opened(&base, Arc::new(Closed));
    let change = crate::domain::diff::BoardDiff { next_id: 1, tasks: vec![], removed: vec![], relations_put: vec![], relations_removed: vec![] };
    let write = BoardWrite { id: "w".into(), generation: 1, board: "b".into(), expected_rev: 0, change };
    assert_eq!(port.write("ws-1", &write), WriteOutcome::Refused(WriteRefusal::Forgotten));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_task_made_through_a_board_s_port_is_on_the_next_board_read() {
    let (_dir, base, _) = base();
    on(&base);
    made(&base).await;
    let next = held(&board(&base, 2)).await;
    assert_eq!(next.data.find("task-1").map(|task| task.title.as_str()), Some("written"));
    assert_eq!(next.confirmed.receipt.as_deref(), Some("run-1/ws-1/1/1"), "the write's own receipt");
    assert_eq!(next.confirmed.id.as_deref(), Some("run-1/ws-1/1/1"), "the board named by its first write");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_delete_through_the_port_goes_through_the_live_store_and_its_release_reads_the_file_in_place() {
    let (_dir, base, _) = base();
    on(&base);
    made(&base).await;
    let port = opened(&base, Arc::new(Open));
    assert_eq!(port.delete("ws-1", 1), Ok(Deleted::Live));
    assert_eq!(port.generation(), 1);
    assert_eq!(port.load("ws-1", 1), Read::Nothing);
    assert_eq!(port.delete("ws-1", 4), Err(DropFault::Stale { generation: 1 }), "a delete for another file does nothing");
}

#[test]
fn a_board_started_off_reads_off_and_a_read_for_another_file_is_stale() {
    let (_dir, base, _) = base();
    let off = opened(&base, Arc::new(Open));
    assert_eq!(off.load("ws-1", 1), Read::Off);
    let change = crate::domain::diff::BoardDiff { next_id: 1, tasks: vec![], removed: vec![], relations_put: vec![], relations_removed: vec![] };
    let write = BoardWrite { id: "w".into(), generation: 1, board: "b".into(), expected_rev: 0, change };
    assert_eq!(off.write("ws-1", &write), WriteOutcome::Refused(WriteRefusal::Off));
    on(&base);
    let port = opened(&base, Arc::new(Open));
    assert_eq!(port.load("ws-1", 9), Read::Stale { generation: 1 });
    assert_eq!(port.load("ws-1", 1), Read::Nothing);
}

#[test]
fn a_board_whose_rows_do_not_hold_together_is_read_as_such() {
    let (_dir, base, _) = base();
    on(&base);
    let task = TaskWrite {
        uid: "uid-a".into(),
        board_pos: 0,
        team_id: Some("team-1".into()),
        title: "t".into(),
        body: String::new(),
        body_v: 1,
        kind: "task".into(),
        status: "bogus".into(),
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
    let board = BoardChange {
        board: "b-1".into(),
        workspace: Some("ws-1".into()),
        expected_rev: 0,
        next_id: 2,
        tasks: vec![task],
        removed: vec![],
        relations_put: vec![],
        relations_removed: vec![],
    };
    base.lease().unwrap().write(&Open, &ChangeSet { request_id: "r1".into(), boards: vec![board] }, 1).unwrap();
    let port = opened(&base, Arc::new(Open));
    assert_eq!(port.load("ws-1", 1), Read::Unreadable(LoadFault::Inconsistent { detail: "task-1: status \"bogus\"".into() }));
}

#[test]
fn every_refusal_of_the_store_is_said_in_the_machine_s_words() {
    let io = || StoreError::Io { step: crate::infrastructure::store::DiskStep::Database, detail: "eio".into() };
    let writes = [
        (StoreError::Conflict { board: "b".into(), rev: 2 }, WriteOutcome::Conflict),
        (StoreError::Constraint { detail: "twice".into() }, WriteOutcome::Conflict),
        (StoreError::Stale { generation: 3 }, WriteOutcome::Stale { generation: 3 }),
        (StoreError::Busy, WriteOutcome::Refused(WriteRefusal::Busy)),
        (StoreError::DiskFull, WriteOutcome::Refused(WriteRefusal::DiskFull)),
        (io(), WriteOutcome::Refused(WriteRefusal::Io { detail: "eio".into() })),
        (StoreError::Forgotten, WriteOutcome::Refused(WriteRefusal::Forgotten)),
        (StoreError::Off, WriteOutcome::Refused(WriteRefusal::Off)),
        (StoreError::Corrupt { detail: "p".into() }, WriteOutcome::Refused(WriteRefusal::ReadOnly)),
        (StoreError::Missing { left: LeftBehind::SetAside }, WriteOutcome::Refused(WriteRefusal::ReadOnly)),
        (StoreError::SchemaTooNew { migration: "9".into() }, WriteOutcome::Refused(WriteRefusal::ReadOnly)),
        (StoreError::MigrationFailed { migration: "9".into(), detail: "d".into() }, WriteOutcome::Refused(WriteRefusal::ReadOnly)),
        (StoreError::Inconsistent { board: "b".into(), detail: "rows".into() }, WriteOutcome::Refused(WriteRefusal::Inconsistent { detail: "rows".into() })),
        (StoreError::Invalid { detail: "bad".into() }, WriteOutcome::Refused(WriteRefusal::Invalid { detail: "bad".into() })),
        (StoreError::NotReplaceable, WriteOutcome::Refused(WriteRefusal::Invalid { detail: "NotReplaceable".into() })),
        (StoreError::NoSuchBackup { at: 5 }, WriteOutcome::Refused(WriteRefusal::Invalid { detail: "NoSuchBackup { at: 5 }".into() })),
    ];
    for (error, outcome) in writes {
        assert_eq!(write_refused(error.clone()), outcome, "{error:?}");
    }
    assert_eq!(read_refused(StoreError::Stale { generation: 3 }), Read::Stale { generation: 3 });
    assert_eq!(read_refused(StoreError::Off), Read::Off);
    let rows = StoreError::Inconsistent { board: "b".into(), detail: "rows".into() };
    assert_eq!(read_refused(rows), Read::Unreadable(LoadFault::Inconsistent { detail: "rows".into() }));
    // Every other refusal of a read is the store's failing to read — read
    // again after the pause — said by its code, the world's words only as
    // data.
    let failing = [
        (StoreError::Busy, ReadFailure::Busy),
        (StoreError::DiskFull, ReadFailure::DiskFull),
        (io(), ReadFailure::Io { detail: "eio".into() }),
        (StoreError::Constraint { detail: "c".into() }, ReadFailure::Invalid { detail: "c".into() }),
        (StoreError::Conflict { board: "b".into(), rev: 2 }, ReadFailure::Refused),
        (StoreError::Corrupt { detail: "p".into() }, ReadFailure::Unusable),
        (StoreError::Missing { left: LeftBehind::Backups { count: 2 } }, ReadFailure::Unusable),
        (StoreError::SchemaTooNew { migration: "9".into() }, ReadFailure::Unusable),
        (StoreError::Invalid { detail: "bad".into() }, ReadFailure::Invalid { detail: "bad".into() }),
        (StoreError::MigrationFailed { migration: "9".into(), detail: "d".into() }, ReadFailure::Unusable),
        (StoreError::Forgotten, ReadFailure::Refused),
        (StoreError::NotReplaceable, ReadFailure::Refused),
        (StoreError::NoSuchBackup { at: 5 }, ReadFailure::Refused),
    ];
    for (error, cause) in failing {
        assert_eq!(read_refused(error.clone()), Read::Unreadable(LoadFault::Failed { cause }), "{error:?}");
    }
}

#[test]
fn a_write_lands_at_its_own_board_s_revision_sent_once_or_again() {
    assert_eq!(rev_of(&[BoardRev { board: "a".into(), rev: 1 }, BoardRev { board: "b".into(), rev: 5 }], "b"), 5);
    let (_dir, base, _) = base();
    on(&base);
    let port = opened(&base, Arc::new(Open));
    let write = first_write();
    assert_eq!(port.write("ws-1", &write), WriteOutcome::Applied { store_rev: 1 });
    assert_eq!(port.write("ws-1", &write), WriteOutcome::Applied { store_rev: 1 }, "sent again: applied before, at its revision then");
}

/// The store is let go with the last port that held it. A running board's
/// port goes with its handler and the work it ran, on their own threads, so
/// the rows are written through a port dropped here.
#[test]
fn a_board_started_off_deletes_cold() {
    let (_dir, base, _) = base();
    on(&base);
    let writer = opened(&base, Arc::new(Open));
    assert_eq!(writer.write("ws-1", &first_write()), WriteOutcome::Applied { store_rev: 1 });
    drop(writer);
    base.retire();
    let port = opened(&base, Arc::new(Open));
    assert_eq!(port.delete("ws-1", 1), Ok(Deleted::Cold), "no board holds the store any more");
    base.enable().unwrap();
    assert_eq!(opened(&base, Arc::new(Open)).load("ws-1", 1), Read::Nothing, "its rows gone");
}
