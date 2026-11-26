//! The board machine on plain `update` and `work`.

use std::collections::{BTreeMap, BTreeSet};

use keepdeck_fsm::Work;

use super::super::change::TaskChange;
use super::super::create::NewTask;
use super::super::model::{Actor, Task, TaskPriority, TaskStatus};
use super::super::refusal::TaskRefusal;
use super::super::support::{board, impl1, lead, roster, task};
use super::super::transfer::{TeamName, TransferTeams};
use super::*;

fn facts() -> Facts {
    Facts { store: Store::Ready { writable: Writable::Writable }, generation: 1, teams: Some(BTreeSet::from(["team-1".into(), "team-2".into()])), forgotten: false }
}

fn opened() -> State {
    State::open("ws-1", 1, "run-1", facts())
}

fn loaded(board: Board) -> Read {
    Read::Board(Box::new(LoadedBoard { board, store_rev: 7, landings: BTreeMap::new(), receipt: Some("req-1".into()) }))
}

/// `state` after `event`: the state it moves to, and the effects it asks for.
fn step(state: &State, event: Event) -> (State, Vec<Effect>) {
    let next = update(state, event);
    (next.state.unwrap_or_else(|| state.clone()), next.effects)
}

/// A board ready, read from `board`.
fn ready(board: Board) -> State {
    step(&opened(), Event::Loaded { generation: 1, attempt: 0, read: loaded(board) }).0
}

fn held(state: &State) -> &Held {
    match &state.stage {
        Stage::Ready(held) => held,
        other => panic!("not ready: {other:?}"),
    }
}

fn ask(n: u64, actor: Actor, op: Op) -> Event {
    Event::Intent(Box::new(Intent { ask: AskId(n), actor, closing: false, roster: roster(), op, at: 5_000 }))
}

fn change(id: &str, changes: Vec<TaskChange>) -> Op {
    Op::Change { id: id.into(), changes }
}

fn refused(effects: &[Effect], n: u64) -> Refusal {
    match effects {
        [Effect::Reply { ask, answer: Answer::Refused { refusal } }] if *ask == AskId(n) => refusal.clone(),
        other => panic!("not one refusal to {n}: {other:?}"),
    }
}

#[test]
fn a_board_opened_is_read_under_the_generation_the_store_is_in() {
    let state = opened();
    assert_eq!(state.stage, Stage::Loading { attempt: 0 });
    assert_eq!(work(&state).into_iter().collect::<Vec<_>>(), [Work::Run(Effect::Load { generation: 1, attempt: 0 })]);
}

#[test]
fn a_forgotten_workspace_s_board_is_not_read_and_takes_nothing() {
    let state = State::open("ws-1", 1, "run-1", Facts { forgotten: true, ..facts() });
    assert_eq!(state.stage, Stage::Done { why: Ended::Forgotten });
    assert!(work(&state).into_iter().next().is_none());
    let (_, effects) = step(&state, ask(1, lead(), change("task-1", vec![])));
    assert_eq!(refused(&effects, 1), Refusal::Board(BoardRefusal::Forgotten));
}

#[test]
fn a_board_read_is_ready_as_the_store_confirmed_it() {
    let state = ready(board(vec![task("task-1")], vec![]));
    let held = held(&state);
    assert_eq!((held.rev, held.saved, held.confirmed.store_rev, held.confirmed.generation), (0, 0, 7, 1));
    assert_eq!(held.confirmed.receipt.as_deref(), Some("req-1"));
    assert_eq!(held.data, held.confirmed.board);
    assert!(work(&state).into_iter().next().is_none());
}

#[test]
fn a_board_read_is_brought_to_the_workspace_s_live_teams_and_that_is_a_change() {
    let state = ready(board(vec![task("task-1"), Task { team_id: "team-9".into(), ..task("task-2") }], vec![]));
    let pruned = held(&state);
    assert_eq!(pruned.data.tasks().len(), 1);
    assert_eq!(pruned.confirmed.board.tasks().len(), 2);
    assert_eq!(pruned.rev, 1, "the pruned board is not yet written");
    // With no fact about the teams, no team's tasks are touched.
    let blind = State::open("ws-1", 1, "run-1", Facts { teams: None, ..facts() });
    let (blind, _) = step(&blind, Event::Loaded { generation: 1, attempt: 0, read: loaded(board(vec![Task { team_id: "team-9".into(), ..task("task-1") }], vec![])) });
    assert_eq!((held(&blind).data.tasks().len(), held(&blind).rev), (1, 0));
}

#[test]
fn a_board_the_store_holds_no_row_of_is_born_empty() {
    let (state, _) = step(&opened(), Event::Loaded { generation: 1, attempt: 0, read: Read::Nothing });
    let held = held(&state);
    assert_eq!((held.data.next_id(), held.data.tasks().len(), held.confirmed.store_rev), (1, 0, 0));
}

#[test]
fn a_store_turned_off_ends_the_board_and_a_board_that_does_not_hold_together_is_unreadable() {
    let (off, _) = step(&opened(), Event::Loaded { generation: 1, attempt: 0, read: Read::Off });
    assert_eq!(off.stage, Stage::Done { why: Ended::Off });
    let (_, effects) = step(&off, ask(1, lead(), change("task-1", vec![])));
    assert_eq!(refused(&effects, 1), Refusal::Board(BoardRefusal::Closed));
    let fault = LoadFault::Inconsistent { detail: "task u has no current address".into() };
    let (unreadable, _) = step(&opened(), Event::Loaded { generation: 1, attempt: 0, read: Read::Unreadable(fault.clone()) });
    assert_eq!(unreadable.stage, Stage::Unreadable { fault: fault.clone(), attempt: 0 });
    let (_, effects) = step(&unreadable, ask(2, lead(), change("task-1", vec![])));
    assert_eq!(refused(&effects, 2), Refusal::Board(BoardRefusal::Unreadable { fault }));
}

#[test]
fn a_read_of_another_attempt_or_an_older_generation_is_passed_over() {
    assert!(update(&opened(), Event::Loaded { generation: 1, attempt: 3, read: Read::Nothing }).state.is_none());
    let newer = State { facts: Facts { generation: 2, ..facts() }, ..opened() };
    assert!(update(&newer, Event::Loaded { generation: 1, attempt: 0, read: Read::Nothing }).state.is_none());
    // The current generation's read is listed instead.
    assert_eq!(work(&newer).into_iter().collect::<Vec<_>>(), [Work::Run(Effect::Load { generation: 2, attempt: 0 })]);
    let (_, effects) = step(&opened(), ask(1, lead(), change("task-1", vec![])));
    assert_eq!(refused(&effects, 1), Refusal::Board(BoardRefusal::Loading));
}

#[test]
fn an_intent_taken_moves_the_board_on_one_revision_and_waits_for_its_write() {
    let state = ready(board(vec![task("task-1")], vec![]));
    let (next, effects) = step(&state, ask(1, lead(), change("task-1", vec![TaskChange::Priority { to: TaskPriority::High }])));
    assert!(effects.is_empty(), "the answer waits for the write");
    let held = held(&next);
    assert_eq!(held.rev, 1);
    assert_eq!(held.data.find("task-1").unwrap().priority, TaskPriority::High);
    assert_eq!(held.confirmed.board.find("task-1").unwrap().priority, TaskPriority::Normal);
    assert_eq!(held.unsaved.iter().map(|unsaved| (unsaved.rev, unsaved.ask, unsaved.at)).collect::<Vec<_>>(), [(1, AskId(1), 5_000)]);
    assert_eq!(held.waiting.iter().map(|waiter| (waiter.ask, waiter.rev)).collect::<Vec<_>>(), [(AskId(1), 1)]);
    assert_eq!(held.waiting[0].tasks[0].priority, TaskPriority::High, "the task as the intent left it");
}

#[test]
fn a_batch_is_taken_whole_or_not_at_all() {
    let state = ready(board(vec![task("task-1")], vec![]));
    let batch = vec![TaskChange::Priority { to: TaskPriority::High }, TaskChange::Status { to: TaskStatus::Done }];
    let (next, effects) = step(&state, ask(1, impl1(), change("task-1", batch)));
    assert_eq!(refused(&effects, 1), Refusal::Task(TaskRefusal::NotYoursToAssign { field: super::super::model::TaskField::Priority }));
    assert_eq!(next, state);
    let batch = vec![TaskChange::Priority { to: TaskPriority::High }, TaskChange::Status { to: TaskStatus::Done }];
    let (next, effects) = step(&state, ask(2, lead(), change("task-1", batch)));
    assert!(matches!(refused(&effects, 2), Refusal::Task(TaskRefusal::IllegalTransition { .. })), "the second change refuses the whole batch");
    assert_eq!(next, state, "the first change is not kept");
}

#[test]
fn a_batch_that_changes_nothing_answers_once_the_board_s_writes_up_to_now_have_landed() {
    let state = ready(board(vec![task("task-1")], vec![]));
    let same = || ask(2, lead(), change("task-1", vec![TaskChange::Priority { to: TaskPriority::Normal }]));
    let (next, effects) = step(&state, same());
    assert_eq!(next, state);
    assert!(matches!(&effects[..], [Effect::Reply { ask: AskId(2), answer: Answer::Applied { rev: 0, .. } }]), "nothing is owed: at once");
    let (changed, _) = step(&state, ask(1, lead(), change("task-1", vec![TaskChange::Priority { to: TaskPriority::High }])));
    let (waiting, effects) = step(&changed, ask(2, lead(), change("task-1", vec![TaskChange::Priority { to: TaskPriority::High }])));
    assert!(effects.is_empty());
    let held = held(&waiting);
    assert_eq!((held.rev, held.unsaved.len()), (1, 1), "no revision and nothing to decide again");
    assert_eq!(held.waiting.iter().map(|waiter| (waiter.ask, waiter.rev)).collect::<Vec<_>>(), [(AskId(1), 1), (AskId(2), 1)]);
}

#[test]
fn an_ask_the_board_does_not_take_is_refused_with_its_code_and_changes_nothing() {
    let state = ready(board(vec![task("task-1")], vec![]));
    let (next, effects) = step(&state, ask(1, lead(), change("task-9", vec![])));
    assert_eq!(refused(&effects, 1), Refusal::Board(BoardRefusal::UnknownTask { id: "task-9".into() }));
    assert_eq!(next, state);
    let closing = Event::Intent(Box::new(Intent { ask: AskId(2), actor: impl1(), closing: true, roster: roster(), op: change("task-1", vec![]), at: 1 }));
    assert_eq!(refused(&step(&state, closing).1, 2), Refusal::Board(BoardRefusal::Closing));
    let forgotten = State { facts: Facts { forgotten: true, ..facts() }, ..state.clone() };
    assert_eq!(refused(&step(&forgotten, ask(3, lead(), change("task-1", vec![]))).1, 3), Refusal::Board(BoardRefusal::Forgotten));
    for (store, condition) in [
        (Store::Ready { writable: Writable::Pending }, Condition::Pending),
        (Store::Ready { writable: Writable::Failed }, Condition::Failed),
        (Store::Damaged, Condition::Damaged),
        (Store::Missing, Condition::Missing),
        (Store::TooNew, Condition::TooNew),
    ] {
        let read_only = State { facts: Facts { store, ..facts() }, ..state.clone() };
        assert_eq!(refused(&step(&read_only, ask(4, lead(), change("task-1", vec![]))).1, 4), Refusal::Board(BoardRefusal::ReadOnly { condition }));
    }
}

#[test]
fn a_task_is_made_copied_and_handed_to_a_live_team_by_an_intent() {
    let state = ready(board(vec![task("task-1")], vec![]));
    let create = Op::Create { task: NewTask { team_id: "team-1".into(), title: "new".into(), ..NewTask::default() }, uid: "uid-new".into() };
    let (made, _) = step(&state, ask(1, lead(), create));
    assert_eq!(held(&made).data.find("task-2").map(|task| task.uid.as_str()), Some("uid-new"));
    let (copied, _) = step(&made, ask(2, lead(), Op::Duplicate { id: "task-1".into(), uid: "uid-copy".into() }));
    let waiter = &held(&copied).waiting[1];
    assert_eq!(waiter.tasks.iter().map(|task| task.id.as_str()).collect::<Vec<_>>(), ["task-3", "task-1"], "the copy, then its source");
    let teams = |to: &str| TransferTeams { from: TeamName { id: "team-1".into(), name: "api".into() }, to: TeamName { id: to.into(), name: "web".into() } };
    let (moved, _) = step(&copied, ask(3, lead(), Op::Transfer { id: "task-2".into(), teams: teams("team-2") }));
    assert_eq!(held(&moved).data.find("task-2").unwrap().team_id, "team-2");
    assert_eq!(refused(&step(&copied, ask(4, lead(), Op::Transfer { id: "task-2".into(), teams: teams("team-9") })).1, 4), Refusal::Board(BoardRefusal::UnknownTeam { team: "team-9".into() }));
    let blind = State { facts: Facts { teams: None, ..facts() }, ..copied.clone() };
    assert_eq!(
        refused(&step(&blind, ask(5, lead(), Op::Transfer { id: "task-2".into(), teams: teams("team-2") })).1, 5),
        Refusal::Board(BoardRefusal::UnknownTeam { team: "team-2".into() }),
        "with no fact about the teams, no team is known to be live"
    );
}

#[test]
fn a_refusal_is_spelled_as_the_page_reads_a_problem() {
    use serde_json::{json, to_value};
    assert_eq!(to_value(Refusal::Board(BoardRefusal::UnknownTask { id: "task-9".into() })).unwrap(), json!({ "kind": "unknown-task", "id": "task-9" }));
    assert_eq!(to_value(Refusal::Board(BoardRefusal::ReadOnly { condition: Condition::TooNew })).unwrap(), json!({ "kind": "read-only", "condition": "too-new" }));
    assert_eq!(to_value(Refusal::Task(TaskRefusal::SelfBlocker)).unwrap(), json!({ "kind": "self-blocker" }));
    let op: Op = serde_json::from_value(json!({ "kind": "change", "id": "task-1", "changes": [{ "kind": "claim" }] })).unwrap();
    assert_eq!(op, change("task-1", vec![TaskChange::Claim]));
}
