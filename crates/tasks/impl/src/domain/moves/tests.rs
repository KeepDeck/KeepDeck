//! Every move here is written by the board's own transition;
//! only an older build's entry is made by hand.

use super::super::board::Board;
use super::super::change::TaskChange;
use super::super::model::{Actor, RelationKind, TaskStatus};
use super::super::support::{agent, apply, assigns, board, held, impl1, in_status, lead, moves, relation, task};
use super::*;

use TaskStatus::{Backlog, Blocked, Done, InProgress, Review, Todo};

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
    LogAuthor::Role { address: address.into(), team_id: Some("team-1".into()) }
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
    let on_team = |address| Some(Holder { address, team_id: "team-1" });
    assert_eq!((holder_before(task, 1), holder_before(task, 0)), (on_team("impl-2"), on_team("impl-1")));
}

#[test]
fn a_legacy_handover_is_no_send_back() {
    let mut b = held(Review, Some("impl-1"));
    moves(&mut b, 5, &lead(), Todo);
    let mut moved = Task::clone(b.find("task-1").unwrap());
    for entry in &mut moved.log {
        entry.author_team_id = None;
    }
    let transfer = TaskLogEntry { field: LogLink::Transferred.into(), was: Some("api".into()), now: Some("web".into()), ..moved.log[0].clone() };
    moved.log.push(transfer);
    assert_eq!(kinds(&board(vec![moved], vec![])), [MoveKind::Transfer]);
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
        author_team_id: None,
        system: false,
        from: "impl-1".into(),
        field: TaskField::Status.into(),
        was: Some(was.into()),
        now: Some(now.into()),
    };
    let old = Task { log: vec![entry(9, "todo", "in-progress"), entry(4, "doing", "cancelled")], ..task("task-1") };
    assert_eq!(Moved::of(&old), Moved { at: 4, by: LogAuthor::Role { address: "impl-1".into(), team_id: None }, created: false });
    assert_eq!((kind_at(&old, 0), kind_at(&old, 1), kind_at(&old, 2)), (Some(MoveKind::Start), None, None));
}

/// task-1 under task-2 under task-3 under task-4, which is in `top`; task-5
/// beside task-1.
fn line(top: TaskStatus) -> Board {
    let under = |child: &str, parent: &str| relation(RelationKind::ChildOf, child, parent);
    board(
        vec![task("task-1"), task("task-2"), task("task-3"), in_status("task-4", top), in_status("task-5", InProgress)],
        vec![under("task-1", "task-2"), under("task-2", "task-3"), under("task-3", "task-4"), under("task-5", "task-2")],
    )
}

/// What raised `id` by each entry of its log.
fn causes(board: &Board, id: &str) -> Vec<Option<String>> {
    log_from(board, board.find(id).unwrap(), 0).into_iter().map(|change| change.raised_by).collect()
}

#[test]
fn a_parent_s_log_names_the_task_that_was_moved_not_the_parents_between() {
    let mut b = line(Backlog);
    moves(&mut b, 5, &impl1(), InProgress);
    for parent in ["task-2", "task-3", "task-4"] {
        assert_eq!(causes(&b, parent), [Some("task-1".into())], "{parent}");
    }
    assert_eq!(causes(&b, "task-1"), [None, None], "it was moved itself: its holder, then its status");
    // Whatever their order on the board.
    let under = |child: &str, parent: &str| relation(RelationKind::ChildOf, child, parent);
    let mut b = board(vec![task("task-3"), task("task-2"), task("task-1")], vec![under("task-1", "task-2"), under("task-2", "task-3")]);
    moves(&mut b, 5, &impl1(), InProgress);
    assert_eq!(causes(&b, "task-3"), [Some("task-1".into())]);
    // Nor a deeper one the same hand sent back, or marked as blocked, at that
    // moment.
    for to in [Todo, Blocked] {
        let mut b = board(vec![task("task-1"), task("task-2"), in_status("task-3", Review)], vec![under("task-1", "task-2"), under("task-3", "task-1")]);
        let deeper = Arc::clone(b.find("task-3").unwrap());
        let ctx = super::super::change::Context { roster: &[], at: 5 };
        super::super::change::transition(&mut b, &deeper, &[TaskChange::Status { to }], &lead(), ctx).unwrap();
        moves(&mut b, 5, &lead(), InProgress);
        assert_eq!(causes(&b, "task-2"), [Some("task-1".into())], "{to:?}");
    }
    // With another parent in progress between.
    let mut b = board(vec![task("task-1"), in_status("task-2", InProgress), task("task-3")], vec![relation(RelationKind::ChildOf, "task-1", "task-2"), relation(RelationKind::ChildOf, "task-2", "task-3")]);
    moves(&mut b, 5, &Actor::User, Done);
    assert_eq!((causes(&b, "task-2"), causes(&b, "task-3")), (vec![], vec![Some("task-1".into())]));
}

#[test]
fn a_parent_raised_by_work_put_under_it_names_that_task_and_one_since_taken_away_is_not_named() {
    let mut b = board(vec![in_status("task-1", Review), task("task-2")], vec![]);
    apply(&mut b, 5, &lead(), TaskChange::Parent { to: Some("task-2".into()) });
    assert_eq!(causes(&b, "task-2"), [Some("task-1".into())]);
    apply(&mut b, 6, &lead(), TaskChange::Parent { to: None });
    assert_eq!(causes(&b, "task-2"), [None], "who did it is still said");
}

#[test]
fn a_parent_somebody_moved_themselves_was_raised_by_no_task() {
    // task-1 is the parent; what is under it moves at another moment, or by
    // another hand, or not at all.
    let mut b = board(vec![in_status("task-1", InProgress), task("task-2")], vec![relation(RelationKind::ChildOf, "task-2", "task-1")]);
    moves(&mut b, 5, &lead(), Todo);
    moves(&mut b, 6, &lead(), InProgress);
    let started = |b: &mut Board, at: i64, by: &Actor| {
        let task = Arc::clone(b.find("task-2").unwrap());
        let ctx = super::super::change::Context { roster: &[], at };
        super::super::change::transition(b, &task, &[TaskChange::Status { to: InProgress }], by, ctx).unwrap();
    };
    let mut later = b.clone();
    started(&mut later, 7, &lead());
    assert!(causes(&later, "task-1").iter().all(Option::is_none));
    started(&mut b, 6, &Actor::User);
    assert!(causes(&b, "task-1").iter().all(Option::is_none));
    // Nor one whose work had begun: held up, and taken up again.
    let mut b = board(vec![in_status("task-1", Blocked), task("task-2")], vec![relation(RelationKind::ChildOf, "task-2", "task-1")]);
    moves(&mut b, 6, &lead(), InProgress);
    started(&mut b, 6, &lead());
    assert_eq!(causes(&b, "task-1").last(), Some(&None));
}

#[test]
fn a_legacy_holder_can_take_back_their_own_review() {
    let mut b = held(Review, Some("impl-1"));
    moves(&mut b, 2, &impl1(), InProgress);
    let mut work = b.tasks()[0].as_ref().clone();
    work.log[0].author_team_id = None;
    assert_eq!(kind_at(&work, 0), Some(MoveKind::TakeBack));
}
