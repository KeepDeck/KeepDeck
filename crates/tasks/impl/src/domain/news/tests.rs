//! Every log here is written by the board's own transition;
//! only an older build's entry is made by hand.

use std::sync::Arc;

use super::super::change::{transition, Context, TaskChange};
use super::super::model::{Actor, RelationKind, TaskLogEntry, TaskStatus, USER_NAME};
use super::super::support::{apply, board, epic, held, impl1, in_status, lead, moves, relation, task};
use super::*;

use TaskStatus::{Backlog, Blocked, Cancelled, Done, InProgress, Review, Todo};

fn role(address: &str) -> LogAuthor {
    LogAuthor::Role { address: address.into(), team_id: Some("team-1".into()) }
}

/// The news of task-1, whose whole log is new.
fn news(board: &Board) -> Option<News> {
    since(board, board.find("task-1").unwrap(), 0)
}

/// What one move `actor` makes of impl-1's task in `from` is, and how loud.
fn told_of(from: TaskStatus, actor: &Actor, to: TaskStatus) -> Option<(MoveKind, Weight)> {
    let mut board = held(from, (from != Backlog).then_some("impl-1"));
    moves(&mut board, 5, actor, to);
    news(&board).map(|news| match news.what {
        What::Moved { step } => (step, news.weight),
        other => panic!("no move: {other:?}"),
    })
}

#[test]
fn a_block_is_urgent_work_accepted_or_sent_back_is_news_and_every_other_move_is_history() {
    let told = [
        told_of(InProgress, &impl1(), Blocked),
        told_of(Review, &lead(), Done),
        told_of(Review, &lead(), InProgress),
        told_of(Backlog, &lead(), Todo),
        told_of(Todo, &lead(), Backlog),
        told_of(Todo, &impl1(), InProgress),
        told_of(InProgress, &impl1(), Review),
        told_of(Review, &impl1(), InProgress),
        told_of(Blocked, &impl1(), InProgress),
        told_of(Done, &lead(), Todo),
        told_of(InProgress, &lead(), Cancelled),
    ];
    use MoveKind::{Accept, Block, Cancel, HandIn, Park, Queue, Reopen, SendBack, Start, TakeBack, Unblock};
    let steps = [
        (Block, Weight::Urgent),
        (Accept, Weight::News),
        (SendBack, Weight::News),
        (Queue, Weight::History),
        (Park, Weight::History),
        (Start, Weight::History),
        (HandIn, Weight::History),
        (TakeBack, Weight::History),
        (Unblock, Weight::History),
        (Reopen, Weight::History),
        (Cancel, Weight::History),
    ];
    assert_eq!(told, steps.map(Some));
}

#[test]
fn a_task_an_agent_put_on_the_board_is_news_by_its_author() {
    let made = Task { author: "impl-1".into(), ..task("task-1") };
    assert_eq!(created(&made), Some(News { task: "uid-task-1".into(), by: role("impl-1"), what: What::Created, weight: Weight::News }));
}

#[test]
fn nothing_the_person_did_is_news() {
    assert_eq!(created(&Task { author: USER_NAME.into(), ..task("task-1") }), None);
    for (from, to) in [(InProgress, Blocked), (Review, Done), (Review, InProgress), (Todo, Cancelled)] {
        assert_eq!(told_of(from, &Actor::User, to), None);
    }
}

#[test]
fn a_legacy_handover_is_told_once_for_the_whole_family() {
    let handed = |mut task: Task, at| {
        task.log.push(TaskLogEntry {
            at, from: "lead".into(), author_team_id: None, system: false,
            field: LogLink::Transferred.into(), was: Some("api".into()), now: Some("web".into()),
        });
        task
    };
    let under = |id: &str| relation(RelationKind::ChildOf, id, "task-1");
    let family = board(vec![handed(epic("task-1"), 5), handed(task("task-2"), 5), handed(task("task-3"), 6)], vec![under("task-2"), under("task-3")]);
    let told: Vec<News> = family.tasks().iter().filter_map(|task| since(&family, task, 0)).collect();
    let expected = |id: &str| News {
        task: id.into(), by: LogAuthor::Role { address: "lead".into(), team_id: None },
        what: What::Transferred { from: "api".into(), to: "web".into() }, weight: Weight::History,
    };
    assert_eq!(told, [expected("uid-task-1"), expected("uid-task-3")]);
}

#[test]
fn of_several_moves_the_last_is_told_read_by_its_place_in_the_whole_log() {
    let mut board = held(Todo, Some("impl-1"));
    moves(&mut board, 1, &impl1(), InProgress);
    moves(&mut board, 2, &impl1(), Review);
    moves(&mut board, 3, &lead(), InProgress);
    let sent_back = What::Moved { step: MoveKind::SendBack };
    assert_eq!(news(&board).map(|news| news.what), Some(sent_back.clone()));
    let task = board.find("task-1").unwrap();
    let last = task.log.len() - 1;
    assert_eq!(since(&board, task, last).map(|news| news.what), Some(sent_back), "one new entry");
    assert_eq!(since(&board, task, task.log.len()), None, "nothing new");
}

/// task-1 under task-2, task-2 under task-3, task-3 under task-4; every one
/// in to do.
fn line() -> Board {
    let under = |child: &str, parent: &str| relation(RelationKind::ChildOf, child, parent);
    board(
        vec![task("task-1"), task("task-2"), task("task-3"), task("task-4")],
        vec![under("task-1", "task-2"), under("task-2", "task-3"), under("task-3", "task-4")],
    )
}

/// The step each task of `board` is told to have made, its whole log new.
fn steps(board: &Board) -> Vec<(String, MoveKind)> {
    let step = |task: &Arc<Task>| match since(board, task, 0)?.what {
        What::Moved { step } => Some((task.id.clone(), step)),
        other => panic!("no move: {other:?}"),
    };
    board.tasks().iter().filter_map(step).collect()
}

/// Moves `id` as `actor` does.
fn moves_task(board: &mut Board, id: &str, at: i64, actor: &Actor, to: TaskStatus) {
    let task = Arc::clone(board.find(id).unwrap());
    transition(board, &task, &[TaskChange::Status { to }], actor, Context { roster: &[], at }).unwrap();
}

#[test]
fn work_begun_under_parents_is_told_once_of_the_task_an_agent_moved() {
    let mut board = line();
    moves(&mut board, 5, &impl1(), InProgress);
    assert!(board.tasks().iter().all(|task| task.status == InProgress), "the board raised every parent");
    assert_eq!(steps(&board), [("task-1".into(), MoveKind::Start)]);
}

#[test]
fn a_parent_raised_by_work_put_under_it_is_no_news() {
    let mut board = board(vec![in_status("task-1", InProgress), task("task-2")], vec![]);
    apply(&mut board, 5, &lead(), TaskChange::Parent { to: Some("task-2".into()) });
    assert_eq!(board.find("task-2").unwrap().status, InProgress);
    assert_eq!(steps(&board), []);
}

#[test]
fn a_parent_somebody_moved_is_told_and_so_is_a_move_of_it_after_it_was_raised() {
    let mut own = line();
    moves_task(&mut own, "task-4", 5, &lead(), InProgress);
    assert_eq!(steps(&own), [("task-4".into(), MoveKind::Start)]);
    let mut later = line();
    moves(&mut later, 5, &impl1(), InProgress);
    moves_task(&mut later, "task-3", 6, &lead(), Blocked);
    assert_eq!(steps(&later), [("task-1".into(), MoveKind::Start), ("task-3".into(), MoveKind::Block)]);
}

#[test]
fn a_parent_moved_and_then_raised_is_not_told_by_the_move_it_no_longer_stands_at() {
    let mut board = line();
    moves_task(&mut board, "task-2", 5, &lead(), Backlog);
    assert_eq!(steps(&board), [("task-2".into(), MoveKind::Park)]);
    moves(&mut board, 6, &impl1(), InProgress);
    assert_eq!(steps(&board), [("task-1".into(), MoveKind::Start)]);
}

#[test]
fn an_entry_that_is_no_move_is_no_news_and_one_that_does_not_read_hides_the_moves_before_it() {
    let mut edited = held(Todo, Some("impl-1"));
    apply(&mut edited, 1, &lead(), TaskChange::Title { to: "Renamed".into() });
    assert_eq!(news(&edited), None);
    let mut moved = held(InProgress, Some("impl-1"));
    moves(&mut moved, 1, &impl1(), Blocked);
    let mut task = Task::clone(moved.find("task-1").unwrap());
    task.log.push(TaskLogEntry { author_team_id: None, system: false, at: 2, from: "lead".into(), field: LogField::Field(TaskField::Status), was: Some("blocked".into()), now: Some("later".into()) });
    assert_eq!(news(&board(vec![task], vec![])), None);
}

#[test]
fn news_reads_on_the_page_as_its_generated_type_says() {
    let mut board = held(InProgress, Some("impl-1"));
    moves(&mut board, 5, &impl1(), Blocked);
    assert_eq!(
        serde_json::to_value(news(&board)).unwrap(),
        serde_json::json!({ "task": "uid-task-1", "by": { "kind": "role", "address": "impl-1", "teamId": "team-1" }, "what": { "kind": "moved", "step": "block" }, "weight": "urgent" })
    );
}

#[test]
fn team_handover_is_history_for_agents_and_silent_for_system_cleanup() {
    use crate::domain::transfer::assign;
    let mut work = task("task-1");
    let board = board(vec![work.clone()], vec![]);
    assign(&mut work, None, Some(&lead()), 2);
    assert_eq!(since(&board, &work, 0).unwrap().what, What::Released);
    assign(&mut work, Some("team-1".into()), Some(&lead()), 3);
    let accepted = since(&board, &work, 1).unwrap();
    assert_eq!((accepted.what, accepted.weight), (What::Accepted, Weight::History));
    assign(&mut work, Some("team-2".into()), Some(&lead()), 4);
    let transfer = since(&board, &work, 2).unwrap();
    assert_eq!(serde_json::to_value(transfer.what).unwrap(), serde_json::json!({ "kind": "reassigned", "from": "team-1", "to": "team-2" }));
    assign(&mut work, None, None, 5);
    assert_eq!(since(&board, &work, 3), None);
}

#[test]
fn a_block_reported_after_acceptance_wins_when_the_page_receives_both_together() {
    let mut work = Task { team_id: None, ..task("task-1") };
    crate::domain::transfer::assign(&mut work, Some("team-1".into()), Some(&lead()), 2);
    let mut b = board(vec![work], vec![]);
    moves(&mut b, 3, &lead(), Blocked);
    let news = since(&b, &b.tasks()[0], 0).unwrap();
    assert_eq!(news.weight, Weight::Urgent);
    assert_eq!(news.what, What::Moved { step: MoveKind::Block });
}
