//! Every move here is written by the board's own transition or handover;
//! only an older build's entry is made by hand.

use std::sync::Arc;

use super::super::board::Board;
use super::super::change::{transition, Context, TaskChange};
use super::super::model::{Actor, TaskStatus};
use super::super::support::{agent, board, impl1, lead, roster, task};
use super::super::transfer::{transfer_task, TeamName, TransferTeams};
use super::*;

use TaskStatus::{Backlog, Blocked, InProgress, Review, Todo};

/// A board of task-1 alone, in `status`, held by `assignee`.
fn held(status: TaskStatus, assignee: Option<&str>) -> Board {
    board(vec![Task { status, assignee: assignee.map(str::to_owned), ..task("task-1") }], vec![])
}

fn apply(board: &mut Board, at: i64, actor: &Actor, change: TaskChange) {
    let roster = roster();
    let task = Arc::clone(board.find("task-1").unwrap());
    transition(board, &task, &change, actor, Context { roster: &roster, at }).expect("changed");
}

fn moves(board: &mut Board, at: i64, actor: &Actor, to: TaskStatus) {
    apply(board, at, actor, TaskChange::Status { to });
}

fn assigns(board: &mut Board, at: i64, assignee: &str) {
    apply(board, at, &lead(), TaskChange::Assign { assignee: Some(assignee.into()) });
}

fn hands_over(board: &mut Board, at: i64) {
    let teams = TransferTeams { from: TeamName { id: "team-1".into(), name: "api".into() }, to: TeamName { id: "team-2".into(), name: "web".into() } };
    let task = Arc::clone(board.find("task-1").unwrap());
    transfer_task(board, &task, &teams, &lead(), at).expect("handed over");
}

/// The kind of each move in task-1's log, oldest first.
fn kinds(board: &Board) -> Vec<MoveKind> {
    let task = board.find("task-1").unwrap();
    (0..task.log.len()).filter_map(|index| kind_at(task, index)).collect()
}

/// The kind of the one move `actor` makes of a task in `from` held by
/// `assignee`.
fn kind(from: TaskStatus, assignee: Option<&str>, actor: &Actor, to: TaskStatus) -> MoveKind {
    let mut board = held(from, assignee);
    moves(&mut board, 5, actor, to);
    kinds(&board)[0]
}

fn last(board: &Board) -> Moved {
    Moved::of(board.find("task-1").unwrap())
}

fn role(address: &str) -> LogAuthor {
    LogAuthor::Role { address: address.into() }
}

#[test]
fn a_walk_through_the_ladder_is_read_step_by_step() {
    let mut board = held(Backlog, None);
    moves(&mut board, 1, &lead(), Todo);
    // Taken from the pool: the holder is written by the same call.
    moves(&mut board, 2, &impl1(), InProgress);
    moves(&mut board, 3, &impl1(), Blocked);
    moves(&mut board, 4, &impl1(), InProgress);
    moves(&mut board, 5, &impl1(), Review);
    moves(&mut board, 6, &lead(), TaskStatus::Done);
    moves(&mut board, 7, &lead(), Backlog);
    use MoveKind::{Accept, Block, HandIn, Queue, Reopen, Start, Unblock};
    assert_eq!(kinds(&board), [Queue, Start, Block, Unblock, HandIn, Accept, Reopen]);
}

#[test]
fn work_leaves_review_taken_back_by_its_holder_and_sent_back_by_anyone_else() {
    assert_eq!(kind(Review, Some("impl-1"), &impl1(), InProgress), MoveKind::TakeBack);
    assert_eq!(kind(Review, Some("impl-1"), &lead(), InProgress), MoveKind::SendBack);
    assert_eq!(kind(Review, Some("impl-1"), &Actor::User, InProgress), MoveKind::SendBack);
    assert_eq!(kind(Review, None, &lead(), InProgress), MoveKind::SendBack, "held by nobody");
    // Back to the queue it loses its holder, by the entry before the move.
    assert_eq!(kind(Review, Some("impl-1"), &lead(), Todo), MoveKind::SendBack);
    assert_eq!(kind(Review, Some("lead"), &lead(), Todo), MoveKind::TakeBack);
}

#[test]
fn the_holder_is_the_one_before_the_call_that_moved_it() {
    // Assigned and moved in one call: lead takes over what impl-1 handed in.
    let mut board = held(Review, Some("impl-1"));
    assigns(&mut board, 5, "lead");
    moves(&mut board, 5, &lead(), InProgress);
    assert_eq!(kinds(&board), [MoveKind::SendBack]);
    // The same in two calls: it was lead's own by then.
    let mut board = held(Review, Some("impl-1"));
    assigns(&mut board, 5, "lead");
    moves(&mut board, 6, &lead(), InProgress);
    assert_eq!(kinds(&board), [MoveKind::TakeBack]);
}

#[test]
fn a_task_reassigned_in_review_is_its_new_holder_s_and_a_later_holder_changes_nothing() {
    let mut board = held(Review, Some("impl-1"));
    assigns(&mut board, 5, "impl-2");
    moves(&mut board, 6, &agent("impl-2", false, "team-1"), InProgress);
    assigns(&mut board, 7, "impl-1");
    assert_eq!(kinds(&board), [MoveKind::TakeBack]);
    let task = board.find("task-1").unwrap();
    assert_eq!((holder_before(task, 1), holder_before(task, 0)), (Some("impl-2"), Some("impl-1")));
}

#[test]
fn a_handover_is_no_send_back_and_is_the_last_move_only_if_it_moved_it() {
    let mut board = held(InProgress, Some("impl-1"));
    moves(&mut board, 5, &impl1(), Review);
    hands_over(&mut board, 6);
    assert_eq!(kinds(&board), [MoveKind::HandIn, MoveKind::Transfer]);
    assert_eq!(last(&board), Moved { at: 6, by: role("lead"), created: false });
    let mut board = held(Backlog, None);
    moves(&mut board, 5, &Actor::User, Todo);
    hands_over(&mut board, 6);
    assert_eq!(kinds(&board), [MoveKind::Queue]);
    assert_eq!(last(&board), Moved { at: 5, by: LogAuthor::Person, created: false });
}

#[test]
fn a_task_never_moved_has_its_making_and_no_other_change_is_a_move() {
    let made = Moved { at: 1_000, by: role("lead"), created: true };
    let mut board = held(Todo, None);
    assert_eq!(last(&board), made);
    apply(&mut board, 2_000, &impl1(), TaskChange::Comment { body: "mine?".into() });
    apply(&mut board, 3_000, &lead(), TaskChange::Title { to: "Renamed".into() });
    assert_eq!(last(&board), made);
    moves(&mut board, 4_000, &impl1(), InProgress);
    apply(&mut board, 5_000, &lead(), TaskChange::Title { to: "Again".into() });
    assert_eq!(last(&board), Moved { at: 4_000, by: role("impl-1"), created: false });
}

#[test]
fn an_older_build_s_move_is_the_last_one_with_no_kind_and_its_place_outweighs_its_time() {
    let entry = |at: i64, was: &str, now: &str| TaskLogEntry {
        at,
        from: "impl-1".into(),
        field: TaskField::Status.into(),
        was: Some(was.into()),
        now: Some(now.into()),
    };
    let old = Task { log: vec![entry(9, "todo", "in-progress"), entry(4, "doing", "cancelled")], ..task("task-1") };
    assert_eq!(Moved::of(&old), Moved { at: 4, by: role("impl-1"), created: false });
    assert_eq!((kind_at(&old, 0), kind_at(&old, 1), kind_at(&old, 2)), (Some(MoveKind::Start), None, None));
}
