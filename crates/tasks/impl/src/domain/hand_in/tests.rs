//! The review summary across moves, reassignments and historical transfers.

use super::super::board::Board;
use super::super::change::TaskChange;
use super::super::model::{Actor, RelationKind, TaskLogEntry, TaskStatus};
use super::super::support::{agent, apply, assigns, board, epic, held, impl1, lead, moves, relation, task};
use super::super::transfer::assign;
use super::*;

use TaskStatus::{Backlog, Blocked, Cancelled, Done, InProgress, Review, Todo};

fn says(board: &mut Board, at: i64, actor: &Actor) {
    apply(board, at, actor, TaskChange::Comment { body: "Done, all of it.".into() });
}

fn hand_in(board: &Board) -> Option<HandIn> {
    hand_in_of(board.find("task-1").unwrap())
}

/// The number of the comment that went with task-1's last hand-in.
fn comment(board: &Board) -> Option<u64> {
    hand_in(board).expect("handed in").comment
}

fn role(address: &str) -> LogAuthor {
    LogAuthor::Role { address: address.into(), team_id: Some("team-1".into()) }
}

/// task-1, begun by impl-1 at 10.
fn begun() -> Board {
    let mut board = held(Todo, Some("impl-1"));
    moves(&mut board, 10, &impl1(), InProgress);
    board
}

/// task-1, begun by impl-1 at 10 and handed in at 20.
fn handed_in() -> Board {
    let mut board = begun();
    moves(&mut board, 20, &impl1(), Review);
    board
}

/// What came of task-1 when `actor` moves it out of review at 30.
fn then(actor: &Actor, to: TaskStatus) -> Then {
    let mut board = handed_in();
    moves(&mut board, 30, actor, to);
    hand_in(&board).expect("handed in").then.expect("out of review")
}

#[test]
fn a_task_never_handed_in_has_none_and_one_in_review_waits_for_what_comes() {
    assert_eq!(hand_in(&begun()), None);
    assert_eq!(hand_in(&handed_in()), Some(HandIn { by: role("impl-1"), at: 20, round: 1, comment: None, then: None }));
}

#[test]
fn what_came_of_it_is_the_next_move_whatever_it_is() {
    let by = |address: &str, kind| Then { by: role(address), at: 30, kind };
    assert_eq!(then(&lead(), Done), by("lead", MoveKind::Accept));
    assert_eq!(then(&lead(), InProgress), by("lead", MoveKind::SendBack));
    assert_eq!(then(&lead(), Todo), by("lead", MoveKind::SendBack), "its holder is let go by the same call");
    assert_eq!(then(&impl1(), InProgress), by("impl-1", MoveKind::TakeBack));
    assert_eq!(then(&lead(), Cancelled), by("lead", MoveKind::Cancel));
    assert_eq!(then(&lead(), Blocked), by("lead", MoveKind::Block));
    assert_eq!(then(&lead(), Backlog), by("lead", MoveKind::Park));
    // Work begun again changes nothing of what came of the hand-in.
    let mut board = handed_in();
    moves(&mut board, 30, &lead(), Todo);
    moves(&mut board, 40, &impl1(), InProgress);
    assert_eq!(hand_in(&board).unwrap().then, Some(by("lead", MoveKind::SendBack)));
}

#[test]
fn the_person_hands_in_and_accepts_as_anyone_does() {
    let mut board = begun();
    moves(&mut board, 20, &Actor::User, Review);
    moves(&mut board, 30, &Actor::User, Done);
    let then = Some(Then { by: LogAuthor::Person, at: 30, kind: MoveKind::Accept });
    assert_eq!(hand_in(&board), Some(HandIn { by: LogAuthor::Person, at: 20, round: 1, comment: None, then }));
}

#[test]
fn its_comment_is_the_last_before_it_and_else_the_first_after_while_in_review() {
    let mut board = begun();
    says(&mut board, 12, &impl1());
    says(&mut board, 15, &impl1());
    says(&mut board, 16, &lead());
    moves(&mut board, 20, &impl1(), Review);
    says(&mut board, 25, &impl1());
    assert_eq!(comment(&board), Some(2), "the last of theirs before it");

    let mut board = handed_in();
    says(&mut board, 22, &lead());
    assert_eq!(comment(&board), None, "another's");
    says(&mut board, 25, &impl1());
    says(&mut board, 26, &impl1());
    assert_eq!(comment(&board), Some(2), "the first of theirs after it");

    let mut board = handed_in();
    moves(&mut board, 30, &lead(), InProgress);
    says(&mut board, 35, &impl1());
    assert_eq!(comment(&board), None, "said when the review was over");
}

#[test]
fn a_comment_sent_in_one_call_with_a_move_is_that_move_s() {
    // With the hand-in: its own.
    let mut board = begun();
    says(&mut board, 20, &impl1());
    moves(&mut board, 20, &impl1(), Review);
    assert_eq!(comment(&board), Some(1));
    // With the move before it: not this hand-in's.
    let mut board = held(Todo, Some("impl-1"));
    says(&mut board, 10, &impl1());
    moves(&mut board, 10, &impl1(), InProgress);
    moves(&mut board, 20, &impl1(), Review);
    assert_eq!(comment(&board), None);
    // With the move that ended the review: that one's.
    let mut board = handed_in();
    says(&mut board, 30, &impl1());
    moves(&mut board, 30, &impl1(), InProgress);
    assert_eq!(comment(&board), None);
}

#[test]
fn a_second_round_is_counted_and_never_points_at_the_first_one_s_comment() {
    let mut board = begun();
    says(&mut board, 15, &impl1());
    moves(&mut board, 20, &impl1(), Review);
    moves(&mut board, 30, &lead(), InProgress);
    moves(&mut board, 40, &impl1(), Review);
    assert_eq!(hand_in(&board), Some(HandIn { by: role("impl-1"), at: 40, round: 2, comment: None, then: None }));
    moves(&mut board, 50, &lead(), InProgress);
    says(&mut board, 55, &impl1());
    moves(&mut board, 60, &impl1(), Review);
    assert_eq!(hand_in(&board).map(|it| (it.round, it.comment)), Some((3, Some(2))));
}

#[test]
fn its_comment_may_be_its_sender_s_or_its_holder_s_at_that_moment() {
    // The lead hands in what impl-1 holds and told of.
    let mut board = begun();
    says(&mut board, 15, &impl1());
    moves(&mut board, 20, &lead(), Review);
    assert_eq!((hand_in(&board).unwrap().by, comment(&board)), (role("lead"), Some(1)));
    let mut legacy = board.tasks()[0].as_ref().clone();
    legacy.comments[0].author_team_id = None;
    for entry in &mut legacy.log {
        entry.author_team_id = None;
    }
    assert_eq!(hand_in_of(&legacy).unwrap().comment, Some(1), "before team signatures, the holder's address identified the report");
    says(&mut board, 21, &lead());
    assert_eq!(comment(&board), Some(1));
    // Given to another in review: what the new holder says is not it.
    let mut board = handed_in();
    assigns(&mut board, 22, "impl-2");
    says(&mut board, 25, &agent("impl-2", false, "team-1"));
    assert_eq!(comment(&board), None);
    says(&mut board, 26, &impl1());
    assert_eq!(comment(&board), Some(2));
}

#[test]
fn a_person_handing_in_after_a_transfer_does_not_inherit_the_previous_teams_unsigned_report() {
    let mut b = begun();
    says(&mut b, 15, &impl1());
    let mut task = b.tasks()[0].as_ref().clone();
    task.comments[0].author_team_id = None;
    assign(&mut task, Some("team-2".into()), Some(&Actor::User), 16);
    b.replace_task(std::sync::Arc::new(task));
    apply(&mut b, 17, &Actor::User, TaskChange::Assign { assignee: Some("impl-1".into()) });
    moves(&mut b, 20, &Actor::User, Review);
    assert_eq!(comment(&b), None);
}

#[test]
fn releasing_and_reassigning_a_review_preserves_the_original_holders_report() {
    let mut b = begun();
    says(&mut b, 15, &impl1());
    moves(&mut b, 20, &lead(), Review);
    let mut reviewed = Task::clone(b.find("task-1").unwrap());
    assign(&mut reviewed, None, None, 21);
    assert_eq!(hand_in_of(&reviewed), hand_in(&b));
    assign(&mut reviewed, Some("team-2".into()), Some(&Actor::User), 22);
    b.replace_task(std::sync::Arc::new(reviewed));
    says(&mut b, 23, &agent("impl-1", false, "team-2"));
    let mut reviewed = Task::clone(b.find("task-1").unwrap());
    assert_eq!(hand_in_of(&reviewed).unwrap().comment, Some(1));
    reviewed.comments[0].author_team_id = None;
    assert_eq!(hand_in_of(&reviewed).unwrap().comment, None, "neither an unknown team nor the new team's namesake");
}

#[test]
fn reopening_and_legacy_transfers_end_a_round() {
    let mut board = handed_in();
    moves(&mut board, 30, &lead(), Done);
    moves(&mut board, 40, &lead(), Todo);
    assert_eq!(hand_in(&board), None);
    moves(&mut board, 50, &impl1(), InProgress);
    moves(&mut board, 60, &impl1(), Review);
    assert_eq!(hand_in(&board).map(|it| (it.at, it.round)), Some((60, 1)), "counted anew");

    let b = handed_in();
    let mut task = Task::clone(b.find("task-1").unwrap());
    task.log.push(TaskLogEntry {
        at: 30, from: "lead".into(), author_team_id: None, system: false,
        field: LogField::Link(LogLink::Transferred), was: Some("api".into()), now: Some("web".into()),
    });
    assert_eq!(hand_in_of(&task), None, "a legacy transfer even without a status move");
}

#[test]
fn a_task_with_others_under_it_hands_in_as_any_other() {
    let mut board = board(vec![epic("task-1"), task("task-2")], vec![relation(RelationKind::ChildOf, "task-2", "task-1")]);
    moves(&mut board, 10, &lead(), InProgress);
    moves(&mut board, 20, &lead(), Review);
    assert_eq!(hand_in(&board).map(|handed| handed.at), Some(20));
}
