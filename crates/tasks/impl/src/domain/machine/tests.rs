//! The board machine on plain `update` and `work`.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use keepdeck_fsm::Work;

use super::super::change::TaskChange;
use super::super::create::NewTask;
use super::super::log::LogAuthor;
use super::super::model::{Actor, RelationKind, RelationTag, Task, TaskPriority, TaskStatus};
use super::super::refusal::TaskRefusal;
use super::super::support::{blocks, board, epic, impl1, lead, link, roster, task};
use super::super::transfer::{TeamName, TransferTeams};
use super::*;

fn facts() -> Facts {
    Facts { observed_at: 4_000, leaving: BTreeSet::new(), store: Store::Ready, generation: 1, teams: Some(BTreeSet::from(["team-1".into(), "team-2".into()])), forgotten: false }
}

fn opened() -> State {
    State::start(Start::Open,"ws-1", 1, "run-1", facts())
}

fn loaded(board: Board) -> Read {
    Read::Board(Box::new(LoadedBoard { board, id: Some("b-1".into()), store_rev: 7, landings: BTreeMap::new(), receipt: Some("req-1".into()) }))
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
        other => panic!("no board held: {other:?}"),
    }
}

fn ask(n: u64, actor: Actor, op: Op) -> Event {
    Intent { actor, closing: false, roster: roster(), op, guard: None, at: 5_000 }.asked(AskId(n))
}

fn change(id: &str, changes: Vec<TaskChange>) -> Op {
    let expected_blockers = None;
    Op::Change { parent_assignment_v: None, old_parent_assignment_v: None, expected_blockers, expected_assignment_v: Some(0), expected_parent: Some(String::new()), id: id.into(), changes }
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
    let state = State::start(Start::Open,"ws-1", 1, "run-1", Facts { forgotten: true, ..facts() });
    assert_eq!(state.stage, Stage::Done { why: Ended::Forgotten });
    assert!(work(&state).into_iter().next().is_none());
    let (_, effects) = step(&state, ask(1, lead(), change("task-1", vec![])));
    assert_eq!(refused(&effects, 1), Refusal::Board(BoardRefusal::Forgotten));
}

#[test]
fn a_board_read_is_ready_as_the_store_confirmed_it() {
    let state = ready(board(vec![task("task-1")], vec![]));
    let held = held(&state);
    assert_eq!((held.rev, held.saved, held.confirmed.store_rev), (0, 0, 7));
    assert_eq!(held.confirmed.receipt.as_deref(), Some("req-1"));
    assert_eq!(held.data, held.confirmed.board);
    assert!(work(&state).into_iter().next().is_none());
}

#[test]
fn a_board_read_is_brought_to_the_workspace_s_live_teams_and_that_is_a_change() {
    let state = ready(board(vec![task("task-1"), Task { team_id: Some("team-9".into()), ..task("task-2") }], vec![]));
    let released = held(&state);
    assert_eq!(released.data.tasks().len(), 2);
    assert_eq!(released.confirmed.board.tasks().len(), 2);
    assert_eq!(released.rev, 1, "the released board is not yet written");
    // With no fact about the teams, no team's tasks are touched.
    let blind = State::start(Start::Open,"ws-1", 1, "run-1", Facts { teams: None, ..facts() });
    let (blind, _) = step(&blind, Event::Loaded { generation: 1, attempt: 0, read: loaded(board(vec![Task { team_id: Some("team-9".into()), ..task("task-1") }], vec![])) });
    assert_eq!((held(&blind).data.tasks().len(), held(&blind).rev), (1, 0));
}

#[test]
fn a_board_the_store_holds_no_row_of_is_born_empty() {
    let (state, _) = step(&opened(), Event::Loaded { generation: 1, attempt: 0, read: Read::Nothing });
    let held = held(&state);
    assert_eq!((held.data.next_id(), held.data.tasks().len(), held.confirmed.store_rev), (1, 0, 0));
}

#[test]
fn a_board_that_does_not_hold_together_is_unreadable() {
    let fault = LoadFault::Inconsistent { detail: "task u has no current address".into() };
    let (unreadable, _) = step(&opened(), Event::Loaded { generation: 1, attempt: 0, read: Read::Unreadable(fault.clone()) });
    assert_eq!(unreadable.stage, Stage::Unreadable { fault: fault.clone(), attempt: 0, reading: false });
    let (_, effects) = step(&unreadable, ask(2, lead(), change("task-1", vec![])));
    assert_eq!(refused(&effects, 2), Refusal::Board(BoardRefusal::Unreadable { fault }));
    assert!(work(&unreadable).into_iter().next().is_none(), "the same rows read again say the same: it waits for a new file");
}

#[test]
fn a_board_its_store_could_not_read_is_read_again_after_the_pause_under_the_same_stage() {
    let failed = LoadFault::Failed { cause: ReadFailure::Busy };
    let (state, _) = step(&opened(), Event::Loaded { generation: 1, attempt: 0, read: Read::Unreadable(failed.clone()) });
    assert_eq!(work(&state).into_iter().collect::<Vec<_>>(), [Work::After(RETRY_AFTER, Event::LoadDue { attempt: 0 })]);
    let (state, _) = step(&state, Event::LoadDue { attempt: 0 });
    assert_eq!(state.stage, Stage::Unreadable { fault: failed.clone(), attempt: 1, reading: true }, "callers hear the same meanwhile");
    assert_eq!(work(&state).into_iter().collect::<Vec<_>>(), [Work::Run(Effect::Load { generation: 1, attempt: 1 })]);
    assert!(step(&state, Event::LoadDue { attempt: 0 }).0 == state, "a pause already over changes nothing");
    // It fails again: the pause again.
    let (again, _) = step(&state, Event::Loaded { generation: 1, attempt: 1, read: Read::Unreadable(failed.clone()) });
    assert_eq!(work(&again).into_iter().collect::<Vec<_>>(), [Work::After(RETRY_AFTER, Event::LoadDue { attempt: 1 })]);
    // Or it reads.
    let (read, _) = step(&state, Event::Loaded { generation: 1, attempt: 1, read: loaded(board(vec![task("task-1")], vec![])) });
    assert!(matches!(read.stage, Stage::Ready(_)));
}

#[test]
fn a_board_whose_store_is_not_ready_is_not_read_again_until_it_is() {
    let failed = LoadFault::Failed { cause: ReadFailure::Unusable };
    let (state, _) = step(&opened(), Event::Loaded { generation: 1, attempt: 0, read: Read::Unreadable(failed) });
    let (state, _) = store_facts(&state, Store::Damaged, 1);
    assert!(work(&state).into_iter().next().is_none(), "a call that cannot succeed is not repeated");
    assert!(step(&state, Event::LoadDue { attempt: 0 }).0 == state, "nor by a pause armed before");
    let (state, _) = store_facts(&state, Store::Pending, 1);
    assert!(work(&state).into_iter().next().is_none(), "nor while the store has not said");
    let (state, _) = store_facts(&state, Store::Ready, 1);
    assert_eq!(work(&state).into_iter().collect::<Vec<_>>(), [Work::After(RETRY_AFTER, Event::LoadDue { attempt: 0 })], "only once it is ready");
}

/// A board started on a store that says `store`.
fn opened_under(store: Store) -> State {
    State::start(Start::Open, "ws-1", 1, "run-1", Facts { store, ..facts() })
}

#[test]
fn a_board_is_read_only_once_its_store_has_said_it_is_ready() {
    let waiting = opened_under(Store::Pending);
    assert_eq!(waiting.stage, Stage::Loading { attempt: 0 });
    assert!(work(&waiting).into_iter().next().is_none(), "nothing read before the store has said");
    let (_, effects) = step(&waiting, ask(1, lead(), change("task-1", vec![])));
    assert_eq!(refused(&effects, 1), Refusal::Board(BoardRefusal::Loading));
    let (said, _) = store_facts(&waiting, WRITABLE, 1);
    assert_eq!(work(&said).into_iter().collect::<Vec<_>>(), [Work::Run(Effect::Load { generation: 1, attempt: 0 })], "read once it has, under the same file");
}

#[test]
fn a_board_under_a_store_not_ready_is_read_once_and_refused_never_left_waiting() {
    for store in [Store::Damaged, Store::Missing, Store::TooNew] {
        let opened = opened_under(store);
        assert_eq!(work(&opened).into_iter().collect::<Vec<_>>(), [Work::Run(Effect::Load { generation: 1, attempt: 0 })], "{store:?}: read, to be told why");
        let refused = LoadFault::Failed { cause: ReadFailure::Unusable };
        let (state, _) = step(&opened, Event::Loaded { generation: 1, attempt: 0, read: Read::Unreadable(refused) });
        assert!(work(&state).into_iter().next().is_none(), "{store:?}: and not again until a new file");
    }
}

#[test]
fn a_board_waiting_for_its_store_to_say_is_forgotten_at_once() {
    let waiting = opened_under(PENDING);
    assert!(matches!(step(&waiting, Event::Forget { command: CommandId(1) }).0.stage, Stage::Forgetting(_)));
}

#[test]
fn a_board_unreadable_on_a_new_file_the_store_has_not_said_of_waits_for_it() {
    let failed = LoadFault::Failed { cause: ReadFailure::Io { detail: "eio".into() } };
    let (state, _) = step(&opened(), Event::Loaded { generation: 1, attempt: 0, read: Read::Unreadable(failed) });
    let (state, _) = store_facts(&state, PENDING, 2);
    assert_eq!(state.stage, Stage::Loading { attempt: 1 });
    assert!(work(&state).into_iter().next().is_none(), "held until it has");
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
    assert_eq!(held.waiting[0].tasks[0].task.priority, TaskPriority::High, "the task as the intent left it");
    assert_eq!(held.waiting[0].tasks[0].changed, [super::super::model::TaskField::Priority], "and what the intent changed of it");
}

#[test]
fn an_intent_for_an_earlier_board_or_a_reused_key_cannot_change_its_replacement() {
    let state = ready(board(vec![task("task-1")], vec![]));
    let guarded = |op, life, uid: Option<&str>| {
        let guard = Some(IntentGuard { life, uid: uid.map(String::from), team_id: None });
        let intent = Intent { actor: Actor::User, closing: false, roster: roster(), op, guard, at: 5_000 };
        update(&state, intent.asked(AskId(1)))
    };
    let edit = || change("task-1", vec![TaskChange::Priority { to: TaskPriority::High }]);
    let create = || Op::Create { task: NewTask { team_id: Some("team-1".into()), title: "new".into(), ..NewTask::default() }, uid: "uid-new".into(), blocks: None };
    let uid = Some("uid-task-1");
    for next in [guarded(edit(), 1, Some("uid-old")), guarded(edit(), 1, None), guarded(edit(), 0, uid), guarded(create(), 0, None)] {
        assert!(next.state.is_none());
        assert_eq!(next.effects, [Effect::Reply { ask: AskId(1), answer: Answer::Stale }]);
    }
    assert_eq!(held(&guarded(edit(), 1, uid).state.unwrap()).data.find("task-1").unwrap().priority, TaskPriority::High);
    assert!(held(&guarded(create(), 1, None).state.unwrap()).data.find("task-2").is_some());
}

#[test]
fn a_guarded_assignment_cannot_use_the_old_roster_after_a_transfer() {
    let original = ready(board(vec![task("task-1")], vec![]));
    let moved = board(vec![Task { team_id: Some("team-2".into()), ..task("task-1") }], vec![]);
    let op = change("task-1", vec![TaskChange::Assign { assignee: Some("impl-1".into()) }]);
    let guard = serde_json::from_str(r#"{"life":1,"uid":"uid-task-1","teamId":"team-1"}"#).unwrap();
    let intent = Intent { actor: Actor::User, closing: false, roster: roster(), op, guard: Some(guard), at: 5_000 };
    let incoming = intent.asked(AskId(1));
    let refused_now = update(&ready(moved.clone()), incoming.clone());
    assert!(refused_now.state.is_none());
    assert_eq!(refused_now.effects, [Effect::Reply { ask: AskId(1), answer: Answer::Stale }]);

    let (taken, _) = step(&original, incoming);
    assert_eq!(held(&taken).data.find("task-1").unwrap().assignee.as_deref(), Some("impl-1"));
    let (conflict, _) = wrote(&taken, WriteOutcome::Conflict);
    let (after, effects) = reread(&conflict, read_back(moved.clone(), "elsewhere"));
    assert_eq!(refused(&effects, 1), Refusal::Board(BoardRefusal::UnknownTask { id: "task-1".into() }));
    assert_eq!(held(&after).data, moved);
    assert!(held(&after).unsaved.is_empty());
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
    let batch = vec![TaskChange::Comment { body: "Done with it.".into() }, TaskChange::Status { to: TaskStatus::Review }];
    let (next, effects) = step(&state, ask(3, impl1(), change("task-1", batch)));
    assert!(matches!(refused(&effects, 3), Refusal::Task(_)), "the pool's task is not handed in");
    assert_eq!(next, state, "a comment sent with a refused move is not added");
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
    assert_eq!((held.rev, held.unsaved.len()), (1, 2), "no revision, yet kept to be decided again in its turn");
    assert_eq!(held.waiting.iter().map(|waiter| (waiter.ask, waiter.rev)).collect::<Vec<_>>(), [(AskId(1), 1), (AskId(2), 1)]);
}

#[test]
fn an_ask_the_board_does_not_take_is_refused_with_its_code_and_changes_nothing() {
    let state = ready(board(vec![task("task-1")], vec![]));
    let (next, effects) = step(&state, ask(1, lead(), change("task-9", vec![])));
    assert_eq!(refused(&effects, 1), Refusal::Board(BoardRefusal::UnknownTask { id: "task-9".into() }));
    assert_eq!(next, state);
    let closing = Intent { actor: impl1(), closing: true, roster: roster(), op: change("task-1", vec![]), guard: None, at: 1 }.asked(AskId(2));
    assert_eq!(refused(&step(&state, closing).1, 2), Refusal::Board(BoardRefusal::Closing));
    let forgotten = State { facts: Facts { forgotten: true, ..facts() }, ..state.clone() };
    assert_eq!(refused(&step(&forgotten, ask(3, lead(), change("task-1", vec![]))).1, 3), Refusal::Board(BoardRefusal::Forgotten));
    for (store, condition) in [
        (Store::Pending, Condition::Pending),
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
    let create = Op::Create { task: NewTask { team_id: Some("team-1".into()), title: "new".into(), ..NewTask::default() }, uid: "uid-new".into(), blocks: None };
    let (made, _) = step(&state, ask(1, lead(), create));
    assert_eq!(held(&made).data.find("task-2").map(|task| task.uid.as_str()), Some("uid-new"));
    let (copied, _) = step(&made, ask(2, lead(), Op::Duplicate { expected_assignment_v: Some(0), id: "task-1".into(), uid: "uid-copy".into() }));
    let waiter = &held(&copied).waiting[1];
    assert_eq!(waiter.tasks.iter().map(|touched| touched.task.id.as_str()).collect::<Vec<_>>(), ["task-3", "task-1"], "the copy, then its source");
    let reassign = |to: &str| Op::ReassignTeam { id: "task-1".into(), to: Some(to.into()), expected_assignment_v: Some(0) };
    let (moved, _) = step(&copied, ask(3, Actor::User, reassign("team-2")));
    assert_eq!(held(&moved).data.find("task-1").unwrap().team_id.as_deref(), Some("team-2"));
    assert_eq!(refused(&step(&copied, ask(4, Actor::User, reassign("team-9"))).1, 4), Refusal::Board(BoardRefusal::UnknownTeam { team: "team-9".into() }));
    let blind = State { facts: Facts { teams: None, ..facts() }, ..copied.clone() };
    assert_eq!(refused(&step(&blind, ask(5, Actor::User, reassign("team-2"))).1, 5), Refusal::Board(BoardRefusal::Loading));
}

/// A new task that the task `waiting` is to wait on.
fn blocker_for(waiting: &str) -> Op {
    let new = NewTask { team_id: Some("team-1".into()), title: "first this".into(), ..NewTask::default() };
    Op::Create { task: new, uid: "uid-new".into(), blocks: Some(waiting.into()) }
}

#[test]
fn a_task_is_made_with_the_one_that_waits_on_it_or_not_at_all() {
    let state = ready(board(vec![task("task-1"), Task { team_id: Some("team-2".into()), ..task("task-2") }], vec![]));
    let (made, _) = step(&state, ask(1, lead(), blocker_for("task-1")));
    let data = &held(&made).data;
    let waiting = data.find("task-1").unwrap();
    assert_eq!(data.blockers_of(waiting).iter().map(|blocker| blocker.id.as_str()).collect::<Vec<_>>(), ["task-3"]);
    let touched = &held(&made).waiting[0].tasks;
    assert_eq!(touched.iter().map(|touched| touched.task.id.as_str()).collect::<Vec<_>>(), ["task-3", "task-1"], "the one made, then the one that waits");
    assert_eq!(flight(&made).change.tasks.len(), 2, "one write of both");
    // Each refusal is the link's own, and leaves no task behind.
    let refusal = |op: Op, actor: Actor| {
        let (after, effects) = step(&state, ask(2, actor, op));
        assert_eq!(held(&after).data, held(&state).data);
        refused(&effects, 2)
    };
    assert_eq!(refusal(blocker_for("task-9"), lead()), Refusal::Board(BoardRefusal::UnknownTask { id: "task-9".into() }));
    assert_eq!(refusal(blocker_for("task-2"), lead()), Refusal::Task(TaskRefusal::NotOnTeam));
    let (cross, _) = step(&state, ask(2, Actor::User, blocker_for("task-2")));
    assert_eq!(flight(&cross).change.tasks.len(), 2);
}

#[test]
fn the_task_that_is_to_wait_is_followed_by_its_uid_and_gone_it_takes_the_new_one_with_it() {
    let state = ready(board(vec![task("task-1")], vec![]));
    let (state, _) = step(&state, ask(1, lead(), blocker_for("task-1")));
    let (state, _) = wrote(&state, WriteOutcome::Conflict);
    // Another task stands under its key now.
    let moved = board(vec![Task { uid: "uid-other".into(), ..task("task-1") }, Task { uid: "uid-task-1".into(), ..task("task-2") }], vec![]);
    let (again, _) = reread(&state, read_back(moved, "elsewhere"));
    let data = &held(&again).data;
    let new = data.by_uid("uid-new").expect("made");
    assert_eq!(data.unblocks(new).iter().map(|task| task.uid.as_str()).collect::<Vec<_>>(), ["uid-task-1"]);
    let gone = board(vec![Task { uid: "uid-other".into(), ..task("task-1") }], vec![]);
    let (again, effects) = reread(&state, read_back(gone, "elsewhere"));
    assert_eq!(refused(&effects, 1), Refusal::Board(BoardRefusal::UnknownTask { id: "task-1".into() }));
    assert!(held(&again).data.by_uid("uid-new").is_none());
}

#[test]
fn a_create_asked_as_before_links_nothing() {
    let old = serde_json::json!({ "kind": "create", "task": { "title": "new" }, "uid": "uid-new" });
    assert!(matches!(serde_json::from_value(old).unwrap(), Op::Create { blocks: None, .. }));
}

#[test]
fn a_refusal_is_spelled_as_the_page_reads_a_problem() {
    use serde_json::{json, to_value};
    assert_eq!(to_value(Refusal::Board(BoardRefusal::UnknownTask { id: "task-9".into() })).unwrap(), json!({ "kind": "unknown-task", "id": "task-9" }));
    assert_eq!(to_value(Refusal::Board(BoardRefusal::ReadOnly { condition: Condition::TooNew })).unwrap(), json!({ "kind": "read-only", "condition": "too-new" }));
    assert_eq!(to_value(Refusal::Task(TaskRefusal::SelfBlocker)).unwrap(), json!({ "kind": "self-blocker" }));
    let op: Op = serde_json::from_value(json!({ "kind": "change", "id": "task-1", "changes": [{ "kind": "claim" }] })).unwrap();
    assert!(matches!(op, Op::Change { expected_assignment_v: None, expected_parent: None, .. }));
}

/// The ready board `task-1` with the priority set high by ask 1: a write frozen.
fn changed() -> State {
    let state = ready(board(vec![task("task-1")], vec![]));
    step(&state, ask(1, lead(), change("task-1", vec![TaskChange::Priority { to: TaskPriority::High }]))).0
}

fn flight(state: &State) -> &Flight {
    held(state).flight.as_ref().expect("a write in flight")
}

fn wrote(state: &State, outcome: WriteOutcome) -> (State, Vec<Effect>) {
    let flight = flight(state);
    step(state, Event::Wrote { id: flight.id.clone(), attempt: flight.attempt, generation: flight.generation, outcome })
}

fn answers(effects: &[Effect]) -> Vec<(AskId, u64, Option<NotSaved>)> {
    effects
        .iter()
        .map(|effect| match effect {
            Effect::Reply { ask, answer: Answer::Applied { rev, unsaved, .. } } => (*ask, *rev, unsaved.clone()),
            other => panic!("not an applied answer: {other:?}"),
        })
        .collect()
}

#[test]
fn a_taken_intent_freezes_a_write_of_the_change_from_the_confirmed_board() {
    let state = changed();
    let flight = flight(&state);
    assert_eq!((flight.id.as_str(), flight.from, flight.to, flight.attempt, flight.generation), ("run-1/ws-1/1/1", 0, 1, 0, 1));
    assert_eq!(flight.phase, Phase::Flying);
    assert_eq!(flight.change.tasks.iter().map(|write| write.task.id.as_str()).collect::<Vec<_>>(), ["task-1"]);
    assert_eq!(flight.target, held(&state).data);
    assert_eq!(
        work(&state).into_iter().collect::<Vec<_>>(),
        [Work::Run(Effect::Write {
            id: flight.id.clone(),
            attempt: 0,
            generation: 1,
            board: "b-1".into(),
            expected_rev: 7,
            writers: BTreeSet::from(["team-1".into()]),
            change: flight.change.clone()
        })],
        "to the store's board, against its revision as read"
    );
}

#[test]
fn a_board_the_store_holds_no_row_of_is_named_by_its_first_write_and_known_by_that_name_after() {
    let (state, _) = step(&opened(), Event::Loaded { generation: 1, attempt: 0, read: Read::Nothing });
    let (state, _) = step(&state, ask(1, lead(), Op::Create { task: NewTask { team_id: Some("team-1".into()), title: "first".into(), ..NewTask::default() }, uid: "uid-a".into(), blocks: None }));
    let first = flight(&state).clone();
    assert_eq!((first.board.as_str(), first.expected_rev), ("run-1/ws-1/1/1", 0), "a new board, named once");
    // Sent again after a lost outcome: the same board, the same bytes.
    let (state, _) = wrote(&state, WriteOutcome::Unknown);
    let (state, _) = step(&state, Event::Resend { id: first.id.clone(), attempt: 0 });
    assert_eq!((flight(&state).board.as_str(), flight(&state).expected_rev), ("run-1/ws-1/1/1", 0));
    let (state, _) = wrote(&state, WriteOutcome::Applied { store_rev: 1 });
    assert_eq!(held(&state).confirmed.id.as_deref(), Some("run-1/ws-1/1/1"));
    // The next write goes to the board the first one made.
    let (state, _) = step(&state, ask(2, lead(), change("task-1", vec![TaskChange::Priority { to: TaskPriority::High }])));
    let next = flight(&state);
    assert_eq!((next.id.as_str(), next.board.as_str(), next.expected_rev), ("run-1/ws-1/1/2", "run-1/ws-1/1/1", 1));
}

#[test]
fn a_write_that_landed_is_what_the_store_confirms_and_its_callers_hear_it_saved() {
    let (state, effects) = wrote(&changed(), WriteOutcome::Applied { store_rev: 8 });
    assert_eq!(answers(&effects), [(AskId(1), 1, None)]);
    let held = held(&state);
    assert_eq!((held.saved, held.rev, held.unsaved.len(), held.waiting.len()), (1, 1, 0, 0));
    assert_eq!(held.confirmed.board, held.data);
    assert_eq!((held.confirmed.store_rev, held.confirmed.receipt.as_deref()), (8, Some("run-1/ws-1/1/1")));
    assert_eq!(held.confirmed.landings["uid-task-1"], Landing { created: 8, rev: 8, comments: vec![], log: vec![8], team_changes: vec![] });
    assert!(held.flight.is_none());
    assert!(work(&state).into_iter().next().is_none(), "nothing is owed");
}

#[test]
fn what_is_taken_while_a_write_flies_goes_in_the_next_one_once_it_lands() {
    let (state, _) = step(&changed(), ask(2, lead(), change("task-1", vec![TaskChange::Comment { body: "c".into() }])));
    assert_eq!((flight(&state).id.as_str(), flight(&state).to), ("run-1/ws-1/1/1", 1), "one write at a time");
    let (state, effects) = wrote(&state, WriteOutcome::Applied { store_rev: 8 });
    assert_eq!(answers(&effects), [(AskId(1), 1, None)]);
    let next = flight(&state);
    assert_eq!((next.id.as_str(), next.from, next.to), ("run-1/ws-1/1/2", 1, 2));
    let (state, effects) = wrote(&state, WriteOutcome::Applied { store_rev: 9 });
    assert_eq!(answers(&effects), [(AskId(2), 2, None)]);
    assert_eq!(held(&state).confirmed.landings["uid-task-1"], Landing { created: 8, rev: 9, comments: vec![9], log: vec![8], team_changes: vec![] });
}

#[test]
fn a_result_of_another_write_or_attempt_changes_nothing() {
    let state = changed();
    let other = Event::Wrote { id: "run-1/ws-1/1/9".into(), attempt: 0, generation: 1, outcome: WriteOutcome::Applied { store_rev: 8 } };
    assert!(update(&state, other).state.is_none());
    let late = Event::Wrote { id: flight(&state).id.clone(), attempt: 4, generation: 1, outcome: WriteOutcome::Applied { store_rev: 8 } };
    assert!(update(&state, late).state.is_none());
    assert!(update(&state, Event::Resend { id: flight(&state).id.clone(), attempt: 0 }).state.is_none(), "it is not waiting to be sent again");
}

#[test]
fn a_refused_write_tells_its_callers_not_saved_and_why_and_is_tried_again_after_the_pause() {
    for (refusal, code) in [
        (WriteRefusal::Busy, NotSaved::Busy),
        (WriteRefusal::DiskFull, NotSaved::DiskFull),
        (WriteRefusal::Io { detail: "eio".into() }, NotSaved::Io { detail: "eio".into() }),
    ] {
        let (state, effects) = wrote(&changed(), WriteOutcome::Refused(refusal));
        assert_eq!(answers(&effects), [(AskId(1), 1, Some(code.clone()))]);
        let kept = held(&state);
        assert_eq!((kept.saved, kept.unsaved.len(), kept.waiting.len()), (0, 1, 0), "taken, held, not saved");
        assert_eq!(kept.fault, Some(Fault { write: "run-1/ws-1/1/1".into(), generation: 1, code }));
        assert_eq!(work(&state).into_iter().collect::<Vec<_>>(), [Work::After(RETRY_AFTER, Event::RetryDue { id: "run-1/ws-1/1/1".into() })]);
        let (state, effects) = step(&state, Event::RetryDue { id: "run-1/ws-1/1/1".into() });
        assert!(effects.is_empty());
        assert_eq!(held(&state).fault, None);
        let again = flight(&state);
        assert_eq!((again.id.as_str(), again.from, again.to), ("run-1/ws-1/1/2", 0, 1), "a new write, from the confirmed board to all it holds");
    }
}

#[test]
fn a_new_intent_after_a_refusal_freezes_a_new_write_and_lets_the_fault_go() {
    let (state, _) = wrote(&changed(), WriteOutcome::Refused(WriteRefusal::Busy));
    let (state, _) = step(&state, ask(2, lead(), change("task-1", vec![TaskChange::Comment { body: "c".into() }])));
    assert_eq!(held(&state).fault, None);
    assert_eq!((flight(&state).id.as_str(), flight(&state).from, flight(&state).to), ("run-1/ws-1/1/2", 0, 2));
    assert!(update(&state, Event::RetryDue { id: "run-1/ws-1/1/1".into() }).state.is_none(), "the old timer finds nothing to retry");
}

#[test]
fn a_write_refused_for_a_forgotten_workspace_is_not_tried_again() {
    let (state, effects) = wrote(&changed(), WriteOutcome::Refused(WriteRefusal::Forgotten));
    assert_eq!(answers(&effects), [(AskId(1), 1, Some(NotSaved::Forgotten))]);
    assert!(work(&state).into_iter().next().is_none());
}

#[test]
fn a_write_whose_outcome_is_lost_is_sent_again_as_it_was_and_its_callers_hear_after_three() {
    let mut state = changed();
    let frozen = flight(&state).clone();
    for attempt in 0..UNKNOWNS_TOLD {
        let (lost, effects) = wrote(&state, WriteOutcome::Unknown);
        let pause = if attempt + 1 == UNKNOWNS_TOLD { RETRY_AFTER } else { RESEND_AFTER };
        assert_eq!(work(&lost).into_iter().collect::<Vec<_>>(), [Work::After(pause, Event::Resend { id: frozen.id.clone(), attempt })]);
        if attempt + 1 == UNKNOWNS_TOLD {
            assert_eq!(answers(&effects), [(AskId(1), 1, Some(NotSaved::Unknown))], "told once, after the third");
        } else {
            assert!(effects.is_empty(), "not yet");
        }
        state = step(&lost, Event::Resend { id: frozen.id.clone(), attempt }).0;
        let again = flight(&state);
        assert_eq!((again.id.as_str(), again.attempt, again.phase), (frozen.id.as_str(), attempt + 1, Phase::Flying));
        assert_eq!((&again.change, &again.target), (&frozen.change, &frozen.target), "the same bytes");
    }
    let (state, effects) = wrote(&state, WriteOutcome::Applied { store_rev: 8 });
    assert!(effects.is_empty(), "its caller already heard");
    assert_eq!((held(&state).saved, held(&state).unknowns), (1, 0));
}

#[test]
fn a_batch_that_changed_nothing_hears_saved_once_the_write_before_it_lands() {
    let (state, effects) = step(&changed(), ask(2, lead(), change("task-1", vec![TaskChange::Priority { to: TaskPriority::High }])));
    assert!(effects.is_empty());
    let (_, effects) = wrote(&state, WriteOutcome::Applied { store_rev: 8 });
    assert_eq!(answers(&effects), [(AskId(1), 1, None), (AskId(2), 1, None)]);
}

#[test]
fn a_store_that_takes_no_write_gets_none_and_the_board_holds_its_changes() {
    let released = board(vec![task("task-1"), Task { team_id: Some("team-9".into()), ..task("task-2") }], vec![]);
    let damaged = State::start(Start::Open,"ws-1", 1, "run-1", Facts { store: Store::Damaged, ..facts() });
    let (state, _) = step(&damaged, Event::Loaded { generation: 1, attempt: 0, read: loaded(released) });
    assert_eq!((held(&state).rev, held(&state).flight.is_none()), (1, true));
    assert!(work(&state).into_iter().next().is_none());
}

#[test]
fn changes_that_cancel_out_need_no_write_and_their_callers_hear_saved_at_once() {
    let mut state = ready(board(vec![task("task-1")], vec![]));
    let Stage::Ready(board_held) = &mut state.stage else { unreachable!() };
    board_held.rev = 1;
    board_held.waiting.push(Waiter { ask: AskId(1), rev: 1, tasks: vec![], not_carried: vec![] });
    assert!(update(&state, Event::RetryDue { id: "none".into() }).state.is_none(), "an event that is not the board's settles nothing");
    let next = settle(state.clone(), Vec::new());
    assert_eq!(answers(&next.effects), [(AskId(1), 1, None)]);
    let settled = next.state.unwrap();
    assert_eq!((held(&settled).saved, held(&settled).flight.is_none()), (1, true));
}

/// The ready board `task-1`, claimed by impl-1 in ask 1: a write frozen.
fn claimed() -> State {
    let state = ready(board(vec![task("task-1")], vec![]));
    step(&state, ask(1, impl1(), change("task-1", vec![TaskChange::Claim]))).0
}

/// What the store holds after another's write: `board`, under the receipt `receipt`.
fn read_back(board: Board, receipt: &str) -> Read {
    Read::Board(Box::new(LoadedBoard { board, id: Some("b-1".into()), store_rev: 20, landings: BTreeMap::new(), receipt: Some(receipt.into()) }))
}

fn reread(state: &State, read: Read) -> (State, Vec<Effect>) {
    let owed = held(state).reread.expect("a read owed");
    step(state, Event::Reread { generation: owed.generation, attempt: owed.attempt, read })
}

#[test]
fn a_write_refused_with_a_conflict_is_held_while_the_board_s_receipt_is_read_back() {
    let (state, effects) = wrote(&claimed(), WriteOutcome::Conflict);
    assert!(effects.is_empty());
    assert_eq!(flight(&state).phase, Phase::Confirming);
    assert_eq!(held(&state).reread, Some(Rereading { generation: 1, attempt: 1, why: Why::Conflict }));
    assert_eq!(work(&state).into_iter().collect::<Vec<_>>(), [Work::Run(Effect::Reread { generation: 1, attempt: 1 })], "and the write is not sent");
}

#[test]
fn a_receipt_that_is_the_write_s_own_says_it_landed() {
    let (state, _) = wrote(&claimed(), WriteOutcome::Conflict);
    let target = flight(&state).target.clone();
    let (state, effects) = reread(&state, read_back(target.clone(), "run-1/ws-1/1/1"));
    assert_eq!(answers(&effects), [(AskId(1), 1, None)]);
    let kept = held(&state);
    assert_eq!((kept.saved, kept.unsaved.len(), kept.rounds, kept.confirmed.store_rev), (1, 0, 0, 20));
    assert_eq!(kept.confirmed.board, target);
    assert!(kept.flight.is_none() && kept.reread.is_none());
}

#[test]
fn another_s_receipt_has_every_intent_not_yet_written_decided_again_on_the_store_s_board() {
    let (state, _) = wrote(&claimed(), WriteOutcome::Conflict);
    // Someone else's write gave the task a title meanwhile.
    let theirs = board(vec![Task { title: "Renamed".into(), ..task("task-1") }], vec![]);
    let (state, effects) = reread(&state, read_back(theirs.clone(), "elsewhere"));
    assert!(effects.is_empty(), "still taken: its caller waits for the new write");
    let kept = held(&state);
    assert_eq!(kept.confirmed.board, theirs);
    let decided = kept.data.find("task-1").unwrap();
    assert_eq!((decided.title.as_str(), decided.assignee.as_deref()), ("Renamed", Some("impl-1")));
    assert_eq!(kept.waiting[0].tasks[0].task.title, "Renamed", "the caller hears the task as decided again");
    assert_eq!(kept.waiting[0].tasks[0].changed, [super::super::model::TaskField::Assignee], "and what it changed of the board it was decided again on");
    assert_eq!(kept.rounds, 1);
    let again = flight(&state);
    assert_eq!((again.id.as_str(), again.from, again.to, again.phase), ("run-1/ws-1/1/2", 0, 1, Phase::Flying), "a new write over the store's board");
}

#[test]
fn an_intent_that_no_longer_passes_is_refused_to_its_caller() {
    let (state, _) = wrote(&claimed(), WriteOutcome::Conflict);
    let held_by_another = board(vec![Task { assignee: Some("impl-2".into()), ..task("task-1") }], vec![]);
    let (state, effects) = reread(&state, read_back(held_by_another.clone(), "elsewhere"));
    assert_eq!(refused(&effects, 1), Refusal::Task(TaskRefusal::AlreadyClaimed { assignee: "impl-2".into() }));
    let kept = held(&state);
    assert_eq!((kept.unsaved.len(), kept.waiting.len()), (0, 0));
    assert_eq!(kept.data, held_by_another);
    assert!(state.notices.is_empty());
}

#[test]
fn an_intent_whose_caller_already_heard_it_taken_is_withdrawn_and_the_board_says_so() {
    let mut state = claimed();
    for attempt in 0..UNKNOWNS_TOLD {
        state = wrote(&state, WriteOutcome::Unknown).0;
        state = step(&state, Event::Resend { id: "run-1/ws-1/1/1".into(), attempt }).0;
    }
    assert!(held(&state).waiting.is_empty(), "told it is not known to be saved");
    let (state, _) = wrote(&state, WriteOutcome::Conflict);
    let held_by_another = board(vec![Task { assignee: Some("impl-2".into()), ..task("task-1") }], vec![]);
    let (state, effects) = reread(&state, read_back(held_by_another, "elsewhere"));
    assert!(effects.is_empty(), "nobody to answer");
    let refusal = Refusal::Task(TaskRefusal::AlreadyClaimed { assignee: "impl-2".into() });
    assert_eq!(state.notices, [Notice { id: 1, rev: 1, tasks: vec!["task-1".into()], by: role("impl-1"), asked: AskedAct::Edit, refusal }]);
    assert!(held(&state).unsaved.is_empty());
}

#[test]
fn the_store_s_board_read_back_is_brought_to_the_live_teams_before_deciding_again() {
    let (state, _) = wrote(&claimed(), WriteOutcome::Conflict);
    let with_gone = board(vec![task("task-1"), Task { team_id: Some("team-9".into()), ..task("task-2") }], vec![]);
    let (state, _) = reread(&state, read_back(with_gone, "elsewhere"));
    assert_eq!(held(&state).data.find("task-2").unwrap().team_id, None);
    assert_eq!(held(&state).data.find("task-1").unwrap().assignee.as_deref(), Some("impl-1"));
}

#[test]
fn three_rounds_of_another_s_receipt_are_the_brake_and_its_pause_starts_a_new_series() {
    let theirs = || read_back(board(vec![task("task-1")], vec![]), "elsewhere");
    let mut state = claimed();
    for round in 1..ROUNDS_MAX {
        state = wrote(&state, WriteOutcome::Conflict).0;
        state = reread(&state, theirs()).0;
        assert_eq!((held(&state).rounds, flight(&state).phase), (round, Phase::Flying), "decided again, and written again at once");
    }
    let (state, _) = wrote(&state, WriteOutcome::Conflict);
    let (state, effects) = reread(&state, theirs());
    assert_eq!(answers(&effects), [(AskId(1), 1, Some(NotSaved::Conflict))]);
    let braked = held(&state);
    assert_eq!((braked.rounds, braked.unsaved.len(), braked.flight.is_none()), (ROUNDS_MAX, 1, true), "decided again and held");
    assert_eq!(braked.confirmed.receipt.as_deref(), Some("elsewhere"), "the board as the store holds it");
    let fault = braked.fault.clone().expect("the brake");
    assert_eq!(fault.code, NotSaved::Conflict);
    assert_eq!(work(&state).into_iter().collect::<Vec<_>>(), [Work::After(RETRY_AFTER, Event::RetryDue { id: fault.write.clone() })]);
    let (state, _) = step(&state, Event::RetryDue { id: fault.write });
    assert_eq!((held(&state).rounds, flight(&state).phase), (0, Phase::Flying));
}

#[test]
fn at_the_brake_a_new_intent_writes_over_the_board_as_the_store_holds_it() {
    let theirs = || read_back(board(vec![task("task-1")], vec![]), "elsewhere");
    let mut state = claimed();
    for _ in 0..ROUNDS_MAX {
        state = wrote(&state, WriteOutcome::Conflict).0;
        state = reread(&state, theirs()).0;
    }
    assert!(held(&state).fault.is_some(), "braked");
    let mut op = change("task-1", vec![TaskChange::Comment { body: "c".into() }]);
    if let Op::Change { expected_assignment_v, .. } = &mut op {
        *expected_assignment_v = Some(1);
    }
    let (state, _) = step(&state, ask(2, lead(), op));
    assert_eq!(flight(&state).phase, Phase::Flying, "a new intent asks for a write at once");
    let (state, effects) = wrote(&state, WriteOutcome::Applied { store_rev: 30 });
    assert_eq!(answers(&effects), [(AskId(2), 2, None)]);
    assert_eq!((held(&state).saved, held(&state).rounds), (2, 0));
}

#[test]
fn a_write_sent_again_after_a_lost_outcome_is_never_let_go_unread_even_at_the_brake() {
    let mut state = ready(board(vec![task("task-1")], vec![]));
    let Stage::Ready(board_held) = &mut state.stage else { unreachable!() };
    board_held.rounds = ROUNDS_MAX;
    let (state, _) = step(&state, ask(1, lead(), change("task-1", vec![TaskChange::Comment { body: "once".into() }])));
    let (state, _) = wrote(&state, WriteOutcome::Unknown);
    let (state, _) = step(&state, Event::Resend { id: "run-1/ws-1/1/1".into(), attempt: 0 });
    let (state, effects) = wrote(&state, WriteOutcome::Conflict);
    assert!(effects.is_empty());
    assert_eq!(flight(&state).phase, Phase::Confirming, "it may have landed: its receipt is read");
    let target = flight(&state).target.clone();
    let (state, effects) = reread(&state, read_back(target, "run-1/ws-1/1/1"));
    assert_eq!(answers(&effects), [(AskId(1), 1, None)]);
    assert_eq!(held(&state).data.find("task-1").unwrap().comments.len(), 1, "no second comment");
    assert!(held(&state).unsaved.is_empty());
}

#[test]
fn a_write_sent_again_whose_receipt_cannot_be_read_is_held_and_read_again_after_the_pause() {
    let (state, _) = wrote(&claimed(), WriteOutcome::Unknown);
    let (state, _) = step(&state, Event::Resend { id: "run-1/ws-1/1/1".into(), attempt: 0 });
    let (state, _) = wrote(&state, WriteOutcome::Conflict);
    let fault = LoadFault::Failed { cause: ReadFailure::Io { detail: "eio".into() } };
    let (state, effects) = reread(&state, Read::Unreadable(fault.clone()));
    assert_eq!(answers(&effects), [(AskId(1), 1, Some(NotSaved::Unreadable(fault)))]);
    assert_eq!(flight(&state).phase, Phase::Confirming, "held");
    assert_eq!(work(&state).into_iter().collect::<Vec<_>>(), [Work::After(RETRY_AFTER, Event::RetryDue { id: "run-1/ws-1/1/1".into() })]);
    let (state, _) = step(&state, Event::RetryDue { id: "run-1/ws-1/1/1".into() });
    assert_eq!(work(&state).into_iter().collect::<Vec<_>>(), [Work::Run(Effect::Reread { generation: 1, attempt: 2 })], "its receipt read again");
}

#[test]
fn a_read_of_another_attempt_is_passed_over_and_one_that_fails_leaves_the_write_unknown() {
    let (state, _) = wrote(&claimed(), WriteOutcome::Conflict);
    assert!(update(&state, Event::Reread { generation: 1, attempt: 9, read: Read::Nothing }).state.is_none());
    let fault = LoadFault::Failed { cause: ReadFailure::Io { detail: "eio".into() } };
    let (failed, effects) = reread(&state, Read::Unreadable(fault.clone()));
    assert_eq!(answers(&effects), [(AskId(1), 1, Some(NotSaved::Unreadable(fault)))]);
    assert!(held(&failed).flight.is_none());
    assert_eq!(work(&failed).into_iter().count(), 1, "tried again after the pause");
}

fn store_facts(state: &State, store: Store, generation: u64) -> (State, Vec<Effect>) {
    step(state, Event::StoreFacts { store, generation })
}

const WRITABLE: Store = Store::Ready;

#[test]
fn a_replaced_file_has_every_held_board_write_all_it_holds_over_it_once_the_store_takes_writes() {
    let clean = ready(board(vec![task("task-1")], vec![]));
    // Recovered: the store has not said yet whether the new file takes writes.
    let (pending, _) = store_facts(&clean, Store::Pending, 2);
    assert_eq!(held(&pending).overlay, Some(2), "a clean board owes it too");
    assert!(work(&pending).into_iter().next().is_none(), "nothing until the store takes writes");
    let (writable, _) = store_facts(&pending, WRITABLE, 2);
    assert_eq!(work(&writable).into_iter().collect::<Vec<_>>(), [Work::Run(Effect::Reread { generation: 2, attempt: 1 })]);
    // The backup holds an older board: memory is newer, and goes over it.
    let older = board(vec![Task { title: "Older".into(), ..task("task-1") }], vec![]);
    let (overlaid, _) = reread(&writable, read_back(older.clone(), "old-request"));
    let kept = held(&overlaid);
    assert_eq!((kept.overlay, kept.confirmed.board.clone(), kept.rev), (None, older, 1));
    let write = flight(&overlaid);
    assert_eq!((write.generation, write.change.tasks[0].task.title.as_str()), (2, "Task task-1"));
}

#[test]
fn a_file_with_no_row_of_the_board_is_given_it_by_the_overlay() {
    let (state, _) = store_facts(&ready(board(vec![task("task-1")], vec![])), WRITABLE, 2);
    let (state, _) = reread(&state, Read::Nothing);
    let write = flight(&state);
    assert_eq!((write.change.next_id, write.change.tasks.len(), write.change.tasks[0].arrives), (2, 1, true));
}

#[test]
fn a_write_s_result_under_a_replaced_file_is_stale_whatever_it_says_and_the_overlay_takes_over() {
    let (state, _) = store_facts(&changed(), WRITABLE, 2);
    let old = flight(&state).clone();
    let (state, effects) = step(&state, Event::Wrote { id: old.id.clone(), attempt: 0, generation: 1, outcome: WriteOutcome::Applied { store_rev: 8 } });
    assert!(effects.is_empty(), "landed in a file the store no longer has: nobody hears saved");
    assert!(held(&state).flight.is_none());
    assert_eq!(held(&state).saved, 0);
    assert_eq!(work(&state).into_iter().collect::<Vec<_>>(), [Work::Run(Effect::Reread { generation: 2, attempt: 1 })]);
    let (state, _) = reread(&state, read_back(board(vec![task("task-1")], vec![]), "old-request"));
    let (_, effects) = wrote(&state, WriteOutcome::Applied { store_rev: 3 });
    assert_eq!(answers(&effects), [(AskId(1), 1, None)], "its caller hears saved once the overlay lands");
}

#[test]
fn a_read_under_a_replaced_file_is_stale_and_the_write_it_confirmed_goes_with_it() {
    let (state, _) = wrote(&claimed(), WriteOutcome::Conflict);
    let (state, _) = store_facts(&state, WRITABLE, 2);
    let (state, effects) = step(&state, Event::Reread { generation: 1, attempt: 1, read: read_back(board(vec![task("task-1")], vec![]), "elsewhere") });
    assert!(effects.is_empty());
    assert!(held(&state).flight.is_none());
    assert_eq!(held(&state).reread.map(|owed| (owed.generation, owed.why)), Some((2, Why::Overlay)));
}

#[test]
fn a_board_not_read_whole_is_read_again_under_a_new_file() {
    let fault = LoadFault::Inconsistent { detail: "x".into() };
    let (unreadable, _) = step(&opened(), Event::Loaded { generation: 1, attempt: 0, read: Read::Unreadable(fault) });
    let (again, _) = store_facts(&unreadable, WRITABLE, 2);
    assert_eq!(again.stage, Stage::Loading { attempt: 1 });
    assert_eq!(work(&again).into_iter().collect::<Vec<_>>(), [Work::Run(Effect::Load { generation: 2, attempt: 1 })]);
    let (loading, _) = store_facts(&opened(), WRITABLE, 2);
    assert_eq!(work(&loading).into_iter().collect::<Vec<_>>(), [Work::Run(Effect::Load { generation: 2, attempt: 0 })]);
}

#[test]
fn a_store_that_takes_writes_again_has_the_held_changes_written() {
    let released = board(vec![task("task-1"), Task { team_id: Some("team-9".into()), ..task("task-2") }], vec![]);
    let damaged = State::start(Start::Open,"ws-1", 1, "run-1", Facts { store: Store::Damaged, ..facts() });
    let (state, _) = step(&damaged, Event::Loaded { generation: 1, attempt: 0, read: loaded(released) });
    assert!(held(&state).flight.is_none());
    let (state, _) = store_facts(&state, WRITABLE, 1);
    assert_eq!((flight(&state).from, flight(&state).to), (0, 1));
}

#[test]
fn a_team_gone_releases_its_tasks_and_with_no_fact_none_is_touched() {
    let state = ready(board(vec![task("task-1"), Task { team_id: Some("team-2".into()), ..task("task-2") }], vec![]));
    let (blind, _) = step(&state, Event::WorkspaceFacts { leaving: BTreeSet::new(), observed_at: 5_000, teams: None, forgotten: false });
    assert_eq!((held(&blind).data.tasks().len(), held(&blind).rev), (2, 0));
    let (gone, _) = step(&state, Event::WorkspaceFacts { leaving: BTreeSet::new(), observed_at: 5_000, teams: Some(BTreeSet::from(["team-1".into()])), forgotten: false });
    assert_eq!((held(&gone).data.tasks().len(), held(&gone).rev), (2, 1));
    assert!(flight(&gone).change.removed.is_empty());
    assert_eq!(flight(&gone).change.tasks[0].task.team_id, None);
    let (forgotten, _) = step(&state, Event::WorkspaceFacts { leaving: BTreeSet::new(), observed_at: 5_000, teams: state.facts.teams.clone(), forgotten: true });
    assert_eq!(refused(&step(&forgotten, ask(1, lead(), change("task-1", vec![]))).1, 1), Refusal::Board(BoardRefusal::Forgotten));
}

fn forgetting(state: &State) -> &Forgetting {
    match &state.stage {
        Stage::Forgetting(forgetting) => forgetting,
        other => panic!("not forgetting: {other:?}"),
    }
}

fn forget(state: &State, command: u64) -> (State, Vec<Effect>) {
    step(state, Event::Forget { command: CommandId(command) })
}

fn commands(effects: &[Effect]) -> Vec<(CommandId, Forgot)> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            Effect::AnswerCommand { command, outcome } => Some((*command, outcome.clone())),
            _ => None,
        })
        .collect()
}

#[test]
fn an_instance_started_for_a_forget_goes_to_forgetting_and_deletes_once_its_command_comes() {
    let forgotten = Facts { forgotten: true, ..facts() };
    let state = State::start(Start::Forget, "ws-1", 1, "run-1", forgotten.clone());
    assert!(forgetting(&state).commands.is_empty());
    assert!(work(&state).into_iter().next().is_none(), "nobody to tell how the delete went yet");
    assert_eq!(refused(&step(&state, ask(1, lead(), change("task-1", vec![]))).1, 1), Refusal::Board(BoardRefusal::Forgotten));
    let (state, _) = forget(&state, 7);
    assert_eq!(forgetting(&state).commands, [CommandId(7)]);
    assert_eq!(work(&state).into_iter().collect::<Vec<_>>(), [Work::Run(Effect::Drop { generation: 1, attempt: 0 })]);
    assert_eq!(State::start(Start::Open, "ws-1", 1, "run-1", forgotten).stage, Stage::Done { why: Ended::Forgotten }, "an ordinary ask does not");
}

#[test]
fn a_forget_lets_the_write_in_the_store_land_cancels_what_waits_and_deletes_through_the_live_store() {
    let (state, effects) = forget(&changed(), 7);
    assert_eq!(answers(&effects), [(AskId(1), 1, Some(NotSaved::Forgotten))]);
    assert!(work(&state).into_iter().next().is_none(), "the write that went to the store lands first");
    assert_eq!(refused(&step(&state, ask(2, lead(), change("task-1", vec![]))).1, 2), Refusal::Board(BoardRefusal::Forgotten));
    let flight_id = forgetting(&state).flight.as_ref().unwrap().id.clone();
    let (state, _) = step(&state, Event::Wrote { id: flight_id, attempt: 0, generation: 1, outcome: WriteOutcome::Applied { store_rev: 8 } });
    assert_eq!(work(&state).into_iter().collect::<Vec<_>>(), [Work::Run(Effect::Drop { generation: 1, attempt: 0 })]);
    let (state, effects) = step(&state, Event::Dropped { generation: 1, attempt: 0, result: Ok(Deleted::Live) });
    assert!(effects.is_empty(), "not final until released");
    assert_eq!(work(&state).into_iter().collect::<Vec<_>>(), [Work::Run(Effect::Release { attempt: 0, generation: 1 })]);
    assert!(update(&state, Event::Released { attempt: 9, generation: 1 }).state.is_none(), "another attempt's answer");
    let (done, effects) = step(&state, Event::Released { attempt: 0, generation: 1 });
    assert_eq!(done.stage, Stage::Done { why: Ended::Dropped });
    assert_eq!(commands(&effects), [(CommandId(7), Forgot::Dropped)]);
}

#[test]
fn a_cold_delete_is_final_as_it_is() {
    let (state, _) = forget(&opened(), 7);
    let (done, effects) = step(&state, Event::Dropped { generation: 1, attempt: 0, result: Ok(Deleted::Cold) });
    assert_eq!(done.stage, Stage::Done { why: Ended::Dropped });
    assert_eq!(commands(&effects), [(CommandId(7), Forgot::Dropped)]);
}

#[test]
fn rows_deleted_from_a_file_since_replaced_are_deleted_again() {
    let (state, _) = forget(&opened(), 7);
    let (state, _) = store_facts(&state, WRITABLE, 2);
    let (state, _) = step(&state, Event::Dropped { generation: 1, attempt: 0, result: Ok(Deleted::Live) });
    assert_eq!(work(&state).into_iter().collect::<Vec<_>>(), [Work::Run(Effect::Drop { generation: 2, attempt: 1 })]);
    let (state, _) = step(&state, Event::Dropped { generation: 2, attempt: 1, result: Ok(Deleted::Live) });
    // Replaced again before the release: deleted again.
    let (state, effects) = step(&state, Event::Released { attempt: 1, generation: 3 });
    assert!(effects.is_empty());
    assert_eq!((forgetting(&state).attempt, forgetting(&state).deleted), (2, None));
    assert_eq!(
        work(&state).into_iter().collect::<Vec<_>>(),
        [Work::Run(Effect::Drop { generation: 3, attempt: 2 })],
        "into the file the store told of, before the fact about it comes"
    );
}

#[test]
fn a_delete_that_fails_is_told_and_ends_the_life_and_the_next_forget_goes_to_a_fresh_one() {
    let (state, _) = forget(&opened(), 7);
    let (state, _) = forget(&state, 8);
    let (state, effects) = step(&state, Event::Dropped { generation: 1, attempt: 0, result: Err(DropFault::Failed) });
    let rejected = Forgot::Rejected;
    assert_eq!(commands(&effects), [(CommandId(7), rejected.clone()), (CommandId(8), rejected)], "every forget waiting hears it");
    assert_eq!(state.stage, Stage::Done { why: Ended::Forgotten }, "nothing left open");
    assert_eq!(commands(&forget(&state, 9).1), [(CommandId(9), Forgot::Closed)], "trying again is the lifecycle's, on a fresh instance");
    assert_eq!(refused(&step(&state, ask(1, lead(), change("task-1", vec![]))).1, 1), Refusal::Board(BoardRefusal::Forgotten));
}

#[test]
fn a_forget_coming_while_the_rows_are_being_deleted_joins_the_ones_waiting() {
    let (state, _) = forget(&opened(), 8);
    let (state, _) = forget(&state, 9);
    assert_eq!(work(&state).into_iter().collect::<Vec<_>>(), [Work::Run(Effect::Drop { generation: 1, attempt: 0 })], "one delete");
    let (_, effects) = step(&state, Event::Dropped { generation: 1, attempt: 0, result: Ok(Deleted::Cold) });
    assert_eq!(commands(&effects), [(CommandId(8), Forgot::Dropped), (CommandId(9), Forgot::Dropped)]);
}

#[test]
fn a_forget_of_a_board_already_deleted_is_answered_so() {
    let (dropped, _) = step(&forget(&opened(), 7).0, Event::Dropped { generation: 1, attempt: 0, result: Ok(Deleted::Cold) });
    assert_eq!(commands(&forget(&dropped, 8).1), [(CommandId(8), Forgot::Dropped)]);
}

/// The ready board `task-1` with a comment by ask 1, its write's outcome
/// lost once and the write sent again.
fn commented_and_resent() -> State {
    let state = ready(board(vec![task("task-1")], vec![]));
    let (state, _) = step(&state, ask(1, lead(), change("task-1", vec![TaskChange::Comment { body: "once".into() }])));
    let (state, _) = wrote(&state, WriteOutcome::Unknown);
    step(&state, Event::Resend { id: "run-1/ws-1/1/1".into(), attempt: 0 }).0
}

#[test]
fn a_send_again_refused_for_a_passing_reason_stays_unknown_and_nothing_is_written_twice() {
    let (state, _) = wrote(&commented_and_resent(), WriteOutcome::Refused(WriteRefusal::Busy));
    let kept = flight(&state);
    assert_eq!((kept.id.as_str(), kept.phase, held(&state).fault.is_none()), ("run-1/ws-1/1/1", Phase::Resending, true), "the same write, not a new one");
    let (state, _) = step(&state, Event::Resend { id: "run-1/ws-1/1/1".into(), attempt: 1 });
    let (state, _) = wrote(&state, WriteOutcome::Conflict);
    let target = flight(&state).target.clone();
    let (state, effects) = reread(&state, read_back(target, "run-1/ws-1/1/1"));
    assert_eq!(answers(&effects), [(AskId(1), 1, None)]);
    assert_eq!(held(&state).data.find("task-1").unwrap().comments.len(), 1, "the comment the first send landed, once");
}

#[test]
fn a_file_replaced_while_a_write_waits_for_its_receipt_keeps_what_the_board_holds_for_the_overlay() {
    let (state, _) = wrote(&commented_and_resent(), WriteOutcome::Conflict);
    let (state, _) = reread(&state, Read::Unreadable(LoadFault::Failed { cause: ReadFailure::Io { detail: "eio".into() } }));
    let (state, _) = store_facts(&state, WRITABLE, 2);
    assert!(held(&state).flight.is_none() && held(&state).fault.is_none(), "the old file's write and refusal go");
    assert_eq!(held(&state).reread.map(|owed| owed.why), Some(Why::Overlay));
    let (state, _) = reread(&state, Read::Nothing);
    let kept = held(&state).data.find("task-1").expect("the task the board holds");
    assert_eq!(kept.comments.len(), 1);
    assert!(flight(&state).change.tasks.iter().any(|write| write.task.id == "task-1" && write.arrives), "written whole into the new file");
}

#[test]
fn an_intent_decided_again_follows_the_task_it_named_by_its_uid() {
    let state = ready(board(vec![], vec![]));
    let create = Op::Create { task: NewTask { team_id: Some("team-1".into()), title: "mine".into(), ..NewTask::default() }, uid: "uid-a".into(), blocks: None };
    let (state, _) = step(&state, ask(1, lead(), create));
    let (state, _) = step(&state, ask(2, lead(), change("task-1", vec![TaskChange::Priority { to: TaskPriority::High }])));
    let (state, _) = wrote(&state, WriteOutcome::Conflict);
    // Another write made task-1 meanwhile: another task, uid-b.
    let theirs = board(vec![Task { uid: "uid-b".into(), ..task("task-1") }], vec![]);
    let (state, _) = reread(&state, read_back(theirs, "elsewhere"));
    let data = &held(&state).data;
    assert_eq!(data.by_uid("uid-a").map(|task| (task.id.as_str(), task.priority)), Some(("task-2", TaskPriority::High)));
    assert_eq!(data.by_uid("uid-b").map(|task| task.priority), Some(TaskPriority::Normal), "the other task is not touched");
}

#[test]
fn a_change_another_s_write_already_made_is_no_change_once_decided_again() {
    let (state, _) = wrote(&changed(), WriteOutcome::Conflict);
    assert_eq!(held(&state).waiting[0].tasks[0].changed, [super::super::model::TaskField::Priority]);
    // Another's write raised the priority too.
    let theirs = board(vec![Task { priority: TaskPriority::High, ..task("task-1") }], vec![]);
    let (_, effects) = reread(&state, read_back(theirs, "elsewhere"));
    let [Effect::Reply { answer: Answer::Applied { tasks, unsaved: None, .. }, .. }] = &effects[..] else { panic!("answered saved: {effects:?}") };
    assert!(tasks[0].changed.is_empty(), "nothing left for it to change: it is heard so");
}

#[test]
fn a_batch_that_changed_nothing_is_decided_again_in_its_turn() {
    let (state, _) = step(&changed(), ask(2, lead(), change("task-1", vec![TaskChange::Priority { to: TaskPriority::High }])));
    let (state, _) = wrote(&state, WriteOutcome::Conflict);
    let (_, effects) = reread(&state, read_back(board(vec![], vec![]), "elsewhere"));
    let gone = Refusal::Board(BoardRefusal::UnknownTask { id: "task-1".into() });
    assert_eq!(refusals(&effects), [(AskId(1), gone.clone()), (AskId(2), gone)], "neither hears saved for a task that is gone");
}

fn refusals(effects: &[Effect]) -> Vec<(AskId, Refusal)> {
    effects
        .iter()
        .map(|effect| match effect {
            Effect::Reply { ask, answer: Answer::Refused { refusal } } => (*ask, refusal.clone()),
            other => panic!("not a refusal: {other:?}"),
        })
        .collect()
}

#[test]
fn a_caller_that_comes_after_the_third_lost_outcome_hears_at_once() {
    let mut state = changed();
    for attempt in 0..UNKNOWNS_TOLD {
        state = wrote(&state, WriteOutcome::Unknown).0;
        state = step(&state, Event::Resend { id: "run-1/ws-1/1/1".into(), attempt }).0;
    }
    let (state, effects) = step(&state, ask(2, lead(), change("task-1", vec![TaskChange::Priority { to: TaskPriority::High }])));
    assert_eq!(answers(&effects), [(AskId(2), 1, Some(NotSaved::Unknown))]);
    assert_eq!(store_revs(&effects), [7], "held back: where the store still stands");
    // Still decided again in its turn: the task gone since, both are withdrawn.
    let (state, _) = wrote(&state, WriteOutcome::Conflict);
    let (state, effects) = reread(&state, read_back(board(vec![], vec![]), "elsewhere"));
    assert!(effects.is_empty(), "nobody waits");
    let gone = Refusal::Board(BoardRefusal::UnknownTask { id: "task-1".into() });
    let notice = |id| Notice { id, rev: 1, tasks: vec!["task-1".into()], by: role("lead"), asked: AskedAct::Edit, refusal: gone.clone() };
    assert_eq!(state.notices, [notice(1), notice(2)]);
}

fn role(address: &str) -> LogAuthor {
    LogAuthor::Role { team_id: Some("team-1".into()), address: address.into() }
}

#[test]
fn a_change_withdrawn_names_who_asked_for_it_and_what_the_person_s_own_too() {
    let moved = change("task-1", vec![TaskChange::Status { to: TaskStatus::InProgress }, TaskChange::Comment { body: "On it.".into() }]);
    for (actor, by) in [(impl1(), role("impl-1")), (Actor::User, LogAuthor::Person)] {
        let state = ready(board(vec![task("task-1")], vec![]));
        let (mut state, _) = step(&state, ask(1, actor, moved.clone()));
        for attempt in 0..UNKNOWNS_TOLD {
            state = wrote(&state, WriteOutcome::Unknown).0;
            state = step(&state, Event::Resend { id: "run-1/ws-1/1/1".into(), attempt }).0;
        }
        let (state, _) = wrote(&state, WriteOutcome::Conflict);
        let (state, _) = reread(&state, read_back(board(vec![], vec![]), "elsewhere"));
        let told: Vec<_> = state.notices.iter().map(|notice| (notice.by.clone(), notice.asked)).collect();
        assert_eq!(told, [(by, AskedAct::Move { to: TaskStatus::InProgress })]);
    }
}

#[test]
fn what_an_intent_asked_for_is_said_in_a_word() {
    let teams = TransferTeams { from: TeamName { id: "team-1".into(), name: "api".into() }, to: TeamName { id: "team-2".into(), name: "web".into() } };
    let ops = [
        change("task-1", vec![TaskChange::Comment { body: "Seen.".into() }]),
        Op::Create { task: NewTask::default(), uid: "uid-new".into(), blocks: None },
        Op::Duplicate { expected_assignment_v: Some(0), id: "task-1".into(), uid: "uid-copy".into() },
        Op::Transfer { id: "task-1".into(), teams, agreed: None },
    ];
    assert_eq!(ops.each_ref().map(AskedAct::of), [AskedAct::Edit, AskedAct::Create, AskedAct::Duplicate, AskedAct::Transfer]);
}

#[test]
fn a_change_withdrawn_names_the_tasks_its_caller_heard_it_touched() {
    let state = ready(board(vec![task("task-1")], vec![]));
    let new = NewTask { team_id: Some("team-1".into()), title: "new".into(), blocked_by: Some(vec!["task-1".into()]), ..NewTask::default() };
    let (state, _) = step(&state, ask(1, lead(), Op::Create { task: new, uid: "uid-new".into(), blocks: None }));
    // Another's write took the next key: decided again while its caller
    // still waits, the task made is task-3.
    let (state, _) = wrote(&state, WriteOutcome::Conflict);
    let (mut state, _) = reread(&state, read_back(Board::new(3, vec![Arc::new(task("task-1")), Arc::new(task("task-2"))], vec![]), "elsewhere"));
    assert_eq!(held(&state).unsaved[0].heard, ["task-3"]);
    for attempt in 0..UNKNOWNS_TOLD {
        state = wrote(&state, WriteOutcome::Unknown).0;
        state = step(&state, Event::Resend { id: flight(&state).id.clone(), attempt }).0;
    }
    assert!(held(&state).waiting.is_empty(), "told it is not known to be saved, as task-3");
    // Then its blocker is gone: deciding it again refuses it, and the board
    // says which task the change withdrawn was.
    let (state, _) = wrote(&state, WriteOutcome::Conflict);
    let (state, _) = reread(&state, read_back(Board::new(4, vec![Arc::new(task("task-2"))], vec![]), "elsewhere"));
    assert_eq!(state.notices.iter().map(|notice| notice.tasks.clone()).collect::<Vec<_>>(), [vec!["task-3".to_string()]]);
}

#[test]
fn every_caller_behind_a_write_stuck_without_an_outcome_hears_so_and_what_it_asked_still_goes() {
    let comment = |n: u64, body: &str| ask(n, lead(), change("task-1", vec![TaskChange::Comment { body: body.into() }]));
    let mut state = changed();
    for attempt in 0..UNKNOWNS_TOLD - 1 {
        state = wrote(&state, WriteOutcome::Unknown).0;
        state = step(&state, Event::Resend { id: "run-1/ws-1/1/1".into(), attempt }).0;
    }
    let (state, effects) = step(&state, comment(2, "behind it"));
    assert!(effects.is_empty(), "waits behind the write in flight");
    let (state, effects) = wrote(&state, WriteOutcome::Unknown);
    assert_eq!(answers(&effects), [(AskId(1), 1, Some(NotSaved::Unknown)), (AskId(2), 2, Some(NotSaved::Unknown))], "the write's caller and the one behind it");
    let (state, _) = step(&state, Event::Resend { id: "run-1/ws-1/1/1".into(), attempt: UNKNOWNS_TOLD - 1 });
    let (state, effects) = step(&state, comment(3, "later still"));
    assert_eq!(answers(&effects), [(AskId(3), 3, Some(NotSaved::Unknown))], "at once");
    let (state, _) = wrote(&state, WriteOutcome::Applied { store_rev: 8 });
    assert_eq!((flight(&state).from, flight(&state).to), (1, 3), "what waited behind it goes next");
}

#[test]
fn an_epic_and_a_blocker_an_intent_named_are_followed_by_their_uids_too() {
    let made = |title: &str| NewTask { team_id: Some("team-1".into()), title: title.into(), ..NewTask::default() };
    let state = ready(board(vec![], vec![]));
    let (state, _) = step(&state, ask(1, lead(), Op::Create { task: NewTask { kind: Some("epic".into()), ..made("epic") }, uid: "uid-a".into(), blocks: None }));
    let (state, _) = step(&state, ask(2, lead(), Op::Create { task: NewTask { parent: Some("task-1".into()), ..made("child") }, uid: "uid-c".into(), blocks: None }));
    let (state, _) = step(&state, ask(3, lead(), Op::Create { task: NewTask { blocked_by: Some(vec!["task-2".into()]), ..made("after") }, uid: "uid-d".into(), blocks: None }));
    let (state, _) = wrote(&state, WriteOutcome::Conflict);
    // Other writes made task-1 and task-2 meanwhile: other tasks.
    let theirs = board(vec![Task { uid: "uid-b".into(), ..epic("task-1") }, Task { uid: "uid-x".into(), ..task("task-2") }], vec![]);
    let (state, effects) = reread(&state, read_back(theirs, "elsewhere"));
    assert!(effects.is_empty(), "nothing refused");
    let data = &held(&state).data;
    let child = data.by_uid("uid-c").expect("the child made");
    assert_eq!(data.epic_of(child).map(|epic| epic.uid.as_str()), Some("uid-a"), "under the epic it was made under");
    let after = data.by_uid("uid-d").expect("the task made");
    assert_eq!(data.blockers_of(after).iter().map(|blocker| blocker.uid.as_str()).collect::<Vec<_>>(), ["uid-c"]);
}

#[test]
fn a_transfer_asked_as_before_agrees_to_nothing() {
    let old = serde_json::json!({ "kind": "transfer", "id": "task-1", "teams": { "from": { "id": "team-1", "name": "api" }, "to": { "id": "team-2", "name": "web" } } });
    let request = serde_json::from_value(old).unwrap();
    assert!(matches!(request, Op::Transfer { agreed: None, .. }));
    let state = ready(board(vec![task("task-1")], vec![]));
    assert_eq!(refused(&step(&state, ask(1, Actor::User, request)).1, 1), Refusal::Task(TaskRefusal::TransferReplaced));
}

#[test]
fn a_task_an_intent_named_that_is_gone_since_is_not_the_one_under_its_key_now() {
    let state = ready(board(vec![task("task-1"), task("task-2"), task("task-3"), epic("task-4")], vec![blocks("task-1", "task-3")]));
    let (state, _) = step(&state, ask(1, lead(), change("task-2", vec![TaskChange::AddBlocker { id: "task-1".into() }])));
    let (state, _) = step(&state, ask(2, lead(), change("task-3", vec![TaskChange::RemoveBlocker { id: "task-1".into() }])));
    let (state, _) = step(&state, ask(3, lead(), change("task-1", vec![TaskChange::Priority { to: TaskPriority::High }])));
    let (state, _) = step(&state, ask(4, lead(), change("task-2", vec![TaskChange::Parent { to: Some("task-4".into()) }])));
    let mut replace = change("task-3", vec![TaskChange::BlockedBy { to: vec!["task-1".into()] }]);
    if let Op::Change { expected_blockers, .. } = &mut replace {
        *expected_blockers = Some(vec![]);
    }
    let (state, _) = step(&state, ask(5, lead(), replace));
    let (state, _) = wrote(&state, WriteOutcome::Conflict);
    // task-1 and the epic task-4 are gone; others stand under their keys,
    // and the one under task-1 blocks task-3.
    let theirs = board(
        vec![Task { uid: "uid-z".into(), ..task("task-1") }, task("task-2"), task("task-3"), Task { uid: "uid-w".into(), ..epic("task-4") }],
        vec![link(RelationTag::Known(RelationKind::Blocks), "uid-z", "uid-task-3")],
    );
    let (state, effects) = reread(&state, read_back(theirs, "elsewhere"));
    let refused = |refusal: TaskRefusal| Refusal::Task(refusal);
    assert_eq!(
        refusals(&effects[..4]),
        [
            (AskId(1), refused(TaskRefusal::UnknownBlocker { ids: vec!["task-1".into()] })),
            (AskId(3), Refusal::Board(BoardRefusal::UnknownTask { id: "task-1".into() })),
            (AskId(4), refused(TaskRefusal::UnknownEpic { id: "task-4".into() })),
            (AskId(5), refused(TaskRefusal::UnknownBlocker { ids: vec!["task-1".into()] })),
        ],
        "none of them the task under its key now"
    );
    assert_eq!(answers(&effects[4..]), [(AskId(2), 2, None)], "a blocker taken off that is gone is off already");
    let data = &held(&state).data;
    let blocked = data.find("task-3").expect("task-3");
    assert_eq!(data.blockers_of(blocked).iter().map(|blocker| blocker.uid.as_str()).collect::<Vec<_>>(), ["uid-z"], "the other's link stays");
}

#[test]
fn a_key_that_named_no_task_when_taken_names_none_when_decided_again() {
    let state = ready(board(vec![task("task-1"), task("task-2")], vec![blocks("task-2", "task-1")]));
    let (state, _) = step(&state, ask(1, lead(), change("task-2", vec![TaskChange::Priority { to: TaskPriority::High }])));
    // Taking off a blocker matches its key exactly: neither names one, and
    // both change nothing.
    let (state, _) = step(&state, ask(2, lead(), change("task-1", vec![TaskChange::RemoveBlocker { id: " task-2 ".into() }])));
    let (state, _) = step(&state, ask(3, lead(), change("task-1", vec![TaskChange::RemoveBlocker { id: "task-3".into() }])));
    assert_eq!(held(&state).rev, 1);
    let (state, _) = wrote(&state, WriteOutcome::Conflict);
    // Another write made task-3 meanwhile, blocking task-1.
    let theirs = board(vec![task("task-1"), task("task-2"), task("task-3")], vec![blocks("task-2", "task-1"), blocks("task-3", "task-1")]);
    let (state, effects) = reread(&state, read_back(theirs, "elsewhere"));
    assert!(effects.is_empty(), "taken, and waiting for the write");
    let data = &held(&state).data;
    let blocked = data.find("task-1").expect("task-1");
    assert_eq!(data.blockers_of(blocked).iter().map(|blocker| blocker.id.as_str()).collect::<Vec<_>>(), ["task-2", "task-3"], "neither taken off");
}

#[test]
fn every_caller_behind_a_held_write_hears_when_its_receipt_cannot_be_read() {
    let mut state = changed();
    for attempt in 0..UNKNOWNS_TOLD {
        state = wrote(&state, WriteOutcome::Unknown).0;
        state = step(&state, Event::Resend { id: "run-1/ws-1/1/1".into(), attempt }).0;
    }
    let (state, _) = wrote(&state, WriteOutcome::Conflict);
    let (state, effects) = step(&state, ask(2, lead(), change("task-1", vec![TaskChange::Comment { body: "behind it".into() }])));
    assert!(effects.is_empty(), "waits for the receipt");
    let fault = LoadFault::Failed { cause: ReadFailure::Io { detail: "eio".into() } };
    let (state, effects) = reread(&state, Read::Unreadable(fault.clone()));
    assert_eq!(answers(&effects), [(AskId(2), 2, Some(NotSaved::Unreadable(fault)))], "it waits on that receipt too");
    assert_eq!((flight(&state).phase, held(&state).unsaved.len()), (Phase::Confirming, 2), "the write held, what was asked behind it kept");
}

#[test]
fn a_read_owed_under_a_file_since_replaced_goes_and_the_overlay_reads_the_new_one() {
    let (state, _) = wrote(&commented_and_resent(), WriteOutcome::Conflict);
    let old = held(&state).reread.expect("the receipt's read");
    let (state, _) = store_facts(&state, WRITABLE, 2);
    let owed = held(&state).reread.expect("a read owed");
    assert_eq!((owed.why, owed.generation), (Why::Overlay, 2));
    // The old read's answer, though it read the new file, is passed over.
    let late = Event::Reread { generation: 2, attempt: old.attempt, read: read_back(board(vec![], vec![]), "elsewhere") };
    let (state, effects) = step(&state, late);
    assert!(effects.is_empty());
    assert_eq!(held(&state).reread, Some(owed));
}

const PENDING: Store = Store::Pending;

#[test]
fn an_ask_is_refused_by_the_board_s_stage_first_then_its_caller_closing_then_the_workspace_forgotten() {
    let ready = ready(board(vec![task("task-1")], vec![]));
    assert!(ready.met(false).is_ok());
    assert_eq!(opened().met(true).err(), Some(BoardRefusal::Loading), "its stage first");
    assert_eq!(ready.met(true).err(), Some(BoardRefusal::Closing), "then the caller closing");
    let forgotten = State { facts: Facts { forgotten: true, ..ready.facts.clone() }, ..ready.clone() };
    assert_eq!(forgotten.met(false).err(), Some(BoardRefusal::Forgotten));
    assert_eq!(forgotten.met(true).err(), Some(BoardRefusal::Closing), "the caller closing before the workspace forgotten");
    let loading = opened();
    let forgotten = State { facts: Facts { forgotten: true, ..loading.facts.clone() }, ..loading };
    assert_eq!(forgotten.met(false).err(), Some(BoardRefusal::Loading), "the stage before the workspace forgotten");
}

/// The store's revision each answer in `effects` gives.
fn store_revs(effects: &[Effect]) -> Vec<i64> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            Effect::Reply { answer: Answer::Applied { store_rev, .. }, .. } => Some(*store_rev),
            _ => None,
        })
        .collect()
}

#[test]
fn an_answer_gives_the_store_s_revision_the_write_landed_at_or_the_one_it_stands_at() {
    // The board was read at the store's revision 7.
    let (_, landed) = wrote(&changed(), WriteOutcome::Applied { store_rev: 8 });
    assert_eq!(store_revs(&landed), [8], "saved: what the next `since` starts from");
    let (_, refused) = wrote(&changed(), WriteOutcome::Refused(WriteRefusal::Busy));
    assert_eq!(store_revs(&refused), [7], "not saved: where the store still stands");
    let ready = ready(board(vec![task("task-1")], vec![]));
    let (_, at_once) = step(&ready, ask(1, lead(), change("task-1", vec![])));
    assert_eq!(store_revs(&at_once), [7], "nothing to write: where the store stands");
}

#[test]
fn a_board_is_saved_until_it_owes_and_says_what_holds_up_what_it_owes() {
    let ready = ready(board(vec![task("task-1")], vec![]));
    assert_eq!(Saving::of(held(&ready), &ready.facts), Saving::Saved);
    let flying = changed();
    assert_eq!(Saving::of(held(&flying), &flying.facts), Saving::Owed { fault: None, store: None, retrying: true }, "written, not yet landed");
    let (refused, _) = wrote(&flying, WriteOutcome::Refused(WriteRefusal::Busy));
    assert_eq!(
        Saving::of(held(&refused), &refused.facts),
        Saving::Owed { fault: Some(NotSaved::Busy), store: None, retrying: true },
        "the last write refused, and why: tried again"
    );
    // A refusal no retry helps: what it owes stays unwritten, and it says so.
    let (stuck, _) = wrote(&flying, WriteOutcome::Refused(WriteRefusal::Invalid { detail: "bad".into() }));
    assert_eq!(
        Saving::of(held(&stuck), &stuck.facts),
        Saving::Owed { fault: Some(NotSaved::Invalid { detail: "bad".into() }), store: None, retrying: false }
    );
    // Asked while the store took writes, caught by a move into a recovered file.
    let (state, _) = step(&flying, ask(2, lead(), change("task-1", vec![TaskChange::Comment { body: "next".into() }])));
    let (state, _) = store_facts(&state, PENDING, 1);
    let (state, _) = wrote(&state, WriteOutcome::Applied { store_rev: 8 });
    assert_eq!(
        Saving::of(held(&state), &state.facts),
        Saving::Owed { fault: None, store: Some(Condition::Pending), retrying: true },
        "this board's store takes no write now"
    );
    let (landed, _) = wrote(&flying, WriteOutcome::Applied { store_rev: 8 });
    assert_eq!(Saving::of(held(&landed), &landed.facts), Saving::Saved);
}

#[test]
fn a_system_release_is_owed_even_without_a_waiting_caller() {
    let released = board(vec![task("task-1"), Task { team_id: Some("team-9".into()), ..task("task-2") }], vec![]);
    let (state, _) = step(&opened_under(PENDING), Event::Loaded { generation: 1, attempt: 0, read: loaded(released) });
    assert_eq!((held(&state).rev, held(&state).saved), (1, 0), "the prune is not written: the store takes no write");
    assert!(matches!(Saving::of(held(&state), &state.facts), Saving::Owed { .. }));
}

#[test]
fn a_write_refused_for_a_file_since_replaced_learns_that_file_and_owes_it_an_overlay() {
    let (state, effects) = wrote(&changed(), WriteOutcome::Stale { generation: 2 });
    assert!(effects.is_empty(), "its caller waits for the write over the new file");
    assert_eq!((state.facts.generation, state.facts.store), (2, PENDING), "whether the new file takes writes is not known yet");
    let kept = held(&state);
    assert_eq!((kept.flight.is_none(), kept.unknowns, kept.overlay), (true, 0, Some(2)), "let go, and not a lost outcome");
    let (state, _) = store_facts(&state, WRITABLE, 2);
    assert_eq!(held(&state).reread.map(|owed| (owed.why, owed.generation)), Some((Why::Overlay, 2)));
}

#[test]
fn a_load_refused_for_a_file_since_replaced_is_made_again_under_the_file_in_place() {
    let (state, _) = step(&opened(), Event::Loaded { generation: 1, attempt: 0, read: Read::Stale { generation: 2 } });
    assert_eq!(state.facts.generation, 2);
    assert!(work(&state).into_iter().next().is_none(), "whether the new file takes writes is not known yet");
    let (state, _) = store_facts(&state, Store::Ready, 2);
    assert_eq!(work(&state).into_iter().collect::<Vec<_>>(), [Work::Run(Effect::Load { generation: 2, attempt: 0 })]);
}

#[test]
fn a_receipt_read_refused_for_a_file_since_replaced_leaves_the_write_to_the_overlay() {
    let (state, _) = wrote(&commented_and_resent(), WriteOutcome::Conflict);
    let owed = held(&state).reread.expect("the receipt's read");
    let (state, effects) = step(&state, Event::Reread { generation: 1, attempt: owed.attempt, read: Read::Stale { generation: 2 } });
    assert!(effects.is_empty());
    let held = held(&state);
    assert_eq!((held.flight.is_none(), held.reread, held.overlay), (true, None, Some(2)), "the old file's write goes; the overlay waits for the new file");
    assert_eq!(held.data.find("task-1").expect("task-1").comments.len(), 1, "what the board holds is kept for it");
}

#[test]
fn a_delete_refused_for_a_file_since_replaced_is_made_again_in_the_file_in_place() {
    let (state, _) = forget(&opened(), 7);
    let refused = Err(DropFault::Stale { generation: 2 });
    let (state, effects) = step(&state, Event::Dropped { generation: 1, attempt: 0, result: refused });
    assert!(effects.is_empty(), "the command waits for the rows to go");
    assert_eq!(work(&state).into_iter().collect::<Vec<_>>(), [Work::Run(Effect::Drop { generation: 2, attempt: 1 })]);
}

#[test]
fn each_refusal_of_a_write_is_told_by_its_code_and_tried_again_only_when_it_may_pass() {
    let cases = [
        (WriteRefusal::ReadOnly, NotSaved::ReadOnly, true),
        (WriteRefusal::Inconsistent { detail: "rows".into() }, NotSaved::Unreadable(LoadFault::Inconsistent { detail: "rows".into() }), true),
        (WriteRefusal::Invalid { detail: "bad".into() }, NotSaved::Invalid { detail: "bad".into() }, false),
    ];
    for (refusal, code, retried) in cases {
        let (state, effects) = wrote(&changed(), WriteOutcome::Refused(refusal));
        assert_eq!(answers(&effects), [(AskId(1), 1, Some(code.clone()))]);
        let owed: Vec<_> = work(&state).into_iter().collect();
        let again = [Work::After(RETRY_AFTER, Event::RetryDue { id: "run-1/ws-1/1/1".into() })];
        assert_eq!(owed == again, retried, "{code:?}");
    }
}

#[test]
fn a_send_again_refused_as_malformed_is_final_like_its_first_send_would_be() {
    let (state, _) = wrote(&changed(), WriteOutcome::Unknown);
    let (state, _) = step(&state, Event::Resend { id: "run-1/ws-1/1/1".into(), attempt: 0 });
    let (state, effects) = wrote(&state, WriteOutcome::Refused(WriteRefusal::Invalid { detail: "bad".into() }));
    assert_eq!(answers(&effects), [(AskId(1), 1, Some(NotSaved::Invalid { detail: "bad".into() }))]);
    assert!(held(&state).flight.is_none(), "the same bytes are refused the same way every time");
}

#[test]
fn a_fact_about_an_older_file_says_nothing_of_the_one_in_place() {
    let (state, _) = wrote(&changed(), WriteOutcome::Stale { generation: 2 });
    let (state, _) = store_facts(&state, Store::Damaged, 1);
    assert_eq!(state.facts.store, PENDING, "the old file's damage is not the new file's");
    let (state, _) = store_facts(&state, WRITABLE, 2);
    assert_eq!(held(&state).reread.map(|owed| owed.why), Some(Why::Overlay));
    let (late, effects) = step(&state, Event::StoreFacts { store: PENDING, generation: 1 });
    assert!(effects.is_empty());
    assert_eq!(late, state, "nor does a late word of it hold the new file back");
}

#[test]
fn a_caller_behind_a_refusal_nothing_tries_again_hears_it_at_once_and_one_behind_a_pause_waits() {
    let same = |n| ask(n, lead(), change("task-1", vec![TaskChange::Priority { to: TaskPriority::High }]));
    let (state, _) = wrote(&changed(), WriteOutcome::Refused(WriteRefusal::Invalid { detail: "bad".into() }));
    let (state, effects) = step(&state, same(2));
    assert_eq!(answers(&effects), [(AskId(2), 1, Some(NotSaved::Invalid { detail: "bad".into() }))]);
    assert_eq!(held(&state).unsaved.len(), 2, "kept for any deciding again");
    let (state, _) = wrote(&changed(), WriteOutcome::Refused(WriteRefusal::Busy));
    let (state, effects) = step(&state, same(2));
    assert!(effects.is_empty(), "the pause's end writes, and answers it");
    assert_eq!(held(&state).waiting.len(), 1);
}

#[test]
fn a_read_begun_again_goes_to_its_end_whatever_the_store_says_meanwhile() {
    let failed = LoadFault::Failed { cause: ReadFailure::Busy };
    let (state, _) = step(&opened(), Event::Loaded { generation: 1, attempt: 0, read: Read::Unreadable(failed) });
    let (state, _) = step(&state, Event::LoadDue { attempt: 0 });
    let (state, _) = store_facts(&state, Store::Damaged, 1);
    assert_eq!(work(&state).into_iter().collect::<Vec<_>>(), [Work::Run(Effect::Load { generation: 1, attempt: 1 })], "not dropped, so never begun twice");
}

#[test]
fn a_final_refusal_is_told_to_every_caller_behind_the_write_and_a_passing_one_to_its_own() {
    let behind = |state: &State| step(state, ask(2, lead(), change("task-1", vec![TaskChange::Comment { body: "c".into() }]))).0;
    let (state, effects) = wrote(&behind(&changed()), WriteOutcome::Refused(WriteRefusal::Invalid { detail: "bad".into() }));
    let invalid = Some(NotSaved::Invalid { detail: "bad".into() });
    assert_eq!(answers(&effects), [(AskId(1), 1, invalid.clone()), (AskId(2), 2, invalid)], "nothing will write after it");
    assert_eq!(held(&state).unsaved.len(), 2, "what they asked stays held");
    let (_, effects) = wrote(&behind(&changed()), WriteOutcome::Refused(WriteRefusal::Busy));
    assert_eq!(answers(&effects), [(AskId(1), 1, Some(NotSaved::Busy))], "the one behind waits for the pause");
}

#[test]
fn a_move_of_the_status_comes_after_every_other_change_of_its_batch_whatever_order_it_was_asked_in() {
    // An open task, and an epic already closed.
    let b = board(vec![task("task-1"), Task { status: TaskStatus::Done, ..epic("task-2") }], vec![]);
    let batch = |changes: Vec<TaskChange>| Op::Change { parent_assignment_v: None, old_parent_assignment_v: None, expected_blockers: None, expected_assignment_v: Some(0), expected_parent: Some(String::new()), id: "task-1".into(), changes };
    let close = TaskChange::Status { to: TaskStatus::Cancelled };
    let under = TaskChange::Parent { to: Some("task-2".into()) };
    // Asked as close-then-put-under, it is put under first: open work enters
    // no closed epic.
    let asked = intent::decide(&b, facts().teams.as_ref(), &batch(vec![close.clone(), under.clone()]), &lead(), &roster(), 1_000);
    assert_eq!(asked.err(), Some(Refusal::Task(TaskRefusal::ClosedEpic { id: "task-2".into() })));
    // Closed in a call of its own first, it goes under the closed epic.
    let closed = intent::decide(&b, facts().teams.as_ref(), &batch(vec![close]), &lead(), &roster(), 1_000).expect("closed");
    assert!(intent::decide(&closed.board, facts().teams.as_ref(), &batch(vec![under]), &lead(), &roster(), 2_000).is_ok());
}

#[test]
fn a_manager_can_send_work_to_a_team_but_cannot_direct_that_teams_roles_or_take_it_back() {
    let state = ready(board(vec![], vec![]));
    let create = |assignee| Op::Create {
        task: NewTask { title: "Boot".into(), team_id: Some("team-2".into()), assignee, ..NewTask::default() },
        uid: "work".into(), blocks: None,
    };
    let (unchanged, rejected) = step(&state, ask(1, lead(), create(Some("impl-1".into()))));
    assert_eq!(refused(&rejected, 1), Refusal::Task(TaskRefusal::NotOnTeam));
    assert_eq!(state, unchanged);
    let (made, _) = step(&state, ask(2, lead(), create(None)));
    let work = &held(&made).data.tasks()[0];
    assert_eq!(work.team_id.as_deref(), Some("team-2"));
    assert_eq!(work.author_team_id.as_deref(), Some("team-1"));
    assert_eq!(work.assignee, None);
    let (saved, _) = wrote(&made, WriteOutcome::Applied { store_rev: 8 });
    for to in [None, Some("team-1".into())] {
        let op = Op::ReassignTeam { id: "task-1".into(), to, expected_assignment_v: None };
        let (after, rejected) = step(&saved, ask(3, lead(), op));
        assert_eq!(refused(&rejected, 3), Refusal::Task(TaskRefusal::NotYoursToTransfer));
        assert_eq!(after, saved);
    }
}

#[test]
fn a_manager_plans_and_cancels_project_work_without_a_transfer() {
    use super::super::create::InitialAssignment;
    let manager = lead();
    let teams = facts().teams;
    let mut b = board(vec![], vec![]);
    let mut plan = |op| {
        b = intent::decide(&b, teams.as_ref(), &op, &manager, &roster(), 5_000).expect("plan").board;
    };
    for (title, parent) in [("Boot", None), ("Kernel", Some("task-1")), ("Loader", Some("task-1"))] {
        let task = NewTask {
            title: title.into(), assignment: Some(InitialAssignment::None),
            parent: parent.map(str::to_owned), ..NewTask::default()
        };
        plan(Op::Create { task, uid: title.into(), blocks: None });
    }
    plan(change("task-3", vec![
        TaskChange::Title { to: "Build loader".into() },
        TaskChange::Body { to: "Produce image".into() },
        TaskChange::Priority { to: TaskPriority::High },
        TaskChange::AddLabel { label: "boot".into() },
        TaskChange::AddArtifact { id: "image".into() },
        TaskChange::AddBlocker { id: "task-2".into() },
        TaskChange::Status { to: TaskStatus::Backlog },
    ]));
    plan(change("task-3", vec![TaskChange::Comment { body: "Ready to plan".into() }]));
    plan(change("task-3", vec![TaskChange::Status { to: TaskStatus::Todo }]));
    for id in ["task-3", "task-2", "task-1"] {
        plan(change(id, vec![TaskChange::Status { to: TaskStatus::Cancelled }]));
    }
    let loader = b.find("task-3").unwrap();
    assert_eq!(loader.title, "Build loader");
    assert_eq!(loader.body, "Produce image");
    assert_eq!(loader.priority, TaskPriority::High);
    assert_eq!(loader.labels, ["boot"]);
    assert_eq!(loader.artifacts, ["image"]);
    assert_eq!(loader.comments[0].author_team_id.as_deref(), Some("team-1"));
    assert_eq!(b.blockers_of(loader)[0].id, "task-2");
    for task in b.tasks() {
        assert_eq!(task.status, TaskStatus::Cancelled);
        assert_eq!((&task.team_id, &task.assignee, task.assignment_v), (&None, &None, 0));
        if task.id != "task-1" {
            assert_eq!(b.epic_of(task).unwrap().id, "task-1");
        }
    }
}

#[test]
fn a_batch_cannot_start_or_reopen_unassigned_work_after_planning_it() {
    let free = Task { team_id: None, ..task("task-1") };
    let state = ready(board(vec![free], vec![]));
    for (first, last) in [
        (TaskChange::Title { to: "New title".into() }, TaskStatus::InProgress),
        (TaskChange::Status { to: TaskStatus::Cancelled }, TaskStatus::Todo),
    ] {
        let op = change("task-1", vec![first, TaskChange::Status { to: last }]);
        let (after, effects) = step(&state, ask(1, lead(), op));
        assert!(matches!(refused(&effects, 1), Refusal::Task(TaskRefusal::TeamRequired | TaskRefusal::NotOnTeam)));
        assert_eq!(after, state);
    }
}

#[test]
fn only_the_first_manager_can_take_a_project_task() {
    let open = Task { team_id: None, status: TaskStatus::Review, ..task("task-1") };
    let state = ready(board(vec![open, task("task-2")], vec![blocks("task-1", "task-2")]));
    let take = |team: &str| Op::ReassignTeam { id: "task-1".into(), to: Some(team.into()), expected_assignment_v: None };
    assert_eq!(refused(&step(&state, ask(1, impl1(), take("team-1"))).1, 1), Refusal::Task(TaskRefusal::NotYoursToTransfer));
    assert_eq!(refused(&step(&state, ask(4, lead(), take("team-2"))).1, 4), Refusal::Task(TaskRefusal::NotYoursToTransfer));
    assert_eq!(refused(&step(&state, ask(5, Actor::User, take("team-1"))).1, 5), Refusal::Task(TaskRefusal::VersionRequired));
    let (taken, _) = step(&state, ask(2, lead(), take("team-1")));
    let other = super::super::support::agent("lead", true, "team-2");
    let (after, effects) = step(&taken, ask(3, other, take("team-2")));
    assert_eq!(refused(&effects, 3), Refusal::Task(TaskRefusal::NotYoursToTransfer));
    let stale = Op::ReassignTeam { id: "task-1".into(), to: Some("team-2".into()), expected_assignment_v: Some(0) };
    assert_eq!(refused(&step(&taken, ask(6, Actor::User, stale)).1, 6), Refusal::Task(TaskRefusal::AssignmentChanged { team_id: Some("team-1".into()), assignment_v: 1 }));
    let work = &held(&after).data;
    assert_eq!(work.relations(), held(&state).data.relations());
    assert_eq!(work.tasks()[0].status, TaskStatus::Review);
    assert_eq!(work.tasks()[0].assignee, None);
    assert_eq!(flight(&after).change.tasks.len(), 1);
}

#[test]
fn a_retried_take_cannot_overwrite_another_teams_assignment() {
    let open = Task { team_id: None, ..task("task-1") };
    let state = ready(board(vec![open.clone()], vec![]));
    let take = Op::ReassignTeam { id: open.id.clone(), to: Some("team-1".into()), expected_assignment_v: None };
    let (taken, _) = step(&state, ask(1, lead(), take));
    let (waiting, _) = wrote(&taken, WriteOutcome::Conflict);
    let theirs = board(vec![Task { team_id: Some("team-2".into()), assignment_v: 1, ..open }], vec![]);
    let (after, effects) = reread(&waiting, read_back(theirs.clone(), "other"));
    assert_eq!(refused(&effects, 1), Refusal::Task(TaskRefusal::NotYoursToTransfer));
    assert_eq!(held(&after).data, theirs);
    assert!(held(&after).unsaved.is_empty());
}

#[test]
fn assignment_follows_neither_a_reused_key_nor_a_replaced_board() {
    let work = Task { team_id: None, ..task("task-1") };
    let state = ready(board(vec![work.clone()], vec![]));
    let accept = Op::AcceptTeam { id: "task-1".into(), expected_assignment_v: 0 };
    let (taken, _) = step(&state, ask(1, lead(), accept));
    let (waiting, _) = wrote(&taken, WriteOutcome::Conflict);
    let mut read = read_back(board(vec![work], vec![]), "other");
    if let Read::Board(loaded) = &mut read {
        loaded.id = Some("different".into());
    }
    let (after, effects) = reread(&waiting, read);
    assert_eq!(refused(&effects, 1), Refusal::Board(BoardRefusal::Loading));
    assert_eq!(held(&after).data.tasks()[0].team_id, None);
}

#[test]
fn a_new_parent_cannot_be_detached_by_an_older_request() {
    use super::super::support::under;
    let family = |parent| board(vec![task("task-1"), epic("task-2"), epic("task-3")], vec![under("task-1", parent)]);
    let state = ready(family("task-2"));
    let mut op = change("task-1", vec![TaskChange::Parent { to: None }]);
    if let Op::Change { expected_parent, expected_assignment_v, .. } = &mut op {
        *expected_assignment_v = None;
        *expected_parent = Some("task-2".into());
    }
    let (state, _) = step(&state, ask(1, lead(), op));
    let (waiting, _) = wrote(&state, WriteOutcome::Conflict);
    let (after, effects) = reread(&waiting, read_back(family("task-3"), "other"));
    assert_eq!(refused(&effects, 1), Refusal::Task(TaskRefusal::ParentChanged));
    assert_eq!(held(&after).data, family("task-3"));
}

#[test]
fn duplicate_expected_keys_cannot_mask_a_new_blocker() {
    let b = board(vec![task("task-1"), task("task-2"), task("task-3")], vec![blocks("task-1", "task-3"), blocks("task-2", "task-3")]);
    let state = ready(b);
    let mut op = change("task-3", vec![TaskChange::BlockedBy { to: vec![] }]);
    if let Op::Change { expected_blockers, .. } = &mut op {
        *expected_blockers = Some(vec!["task-1".into(), "task-1".into()]);
    }
    assert_eq!(refused(&step(&state, ask(1, lead(), op)).1, 1), Refusal::Task(TaskRefusal::BlockersChanged));
}

#[test]
fn a_stale_writer_waits_for_confirmed_absence_then_checks_its_lost_receipt() {
    let state = claimed();
    let target = flight(&state).target.clone();
    let receipt = flight(&state).id.clone();
    let (lost, _) = wrote(&state, WriteOutcome::Unknown);
    let (resent, _) = step(&lost, Event::Resend { id: receipt.clone(), attempt: 0 });
    let (waiting, _) = wrote(&resent, WriteOutcome::StaleTeams);
    assert!(held(&waiting).reread.is_none());
    let event = || Event::WorkspaceFacts { teams: Some(BTreeSet::new()), leaving: BTreeSet::new(), observed_at: 6_000, forgotten: false };
    let (absent, _) = step(&waiting, event());
    let (landed, effects) = reread(&absent, read_back(target, &receipt));
    assert_eq!(answers(&effects), [(AskId(1), 1, None)]);
    let (again, _) = step(&landed, event());
    assert_eq!(flight(&again).writers, BTreeSet::new());
    let work = &held(&again).data.tasks()[0];
    assert_eq!((work.assignment_v, work.team_id.as_ref(), work.log.len()), (2, None, 3));
    assert_eq!(work.log.iter().filter(|l| l.system).count(), 2);
    let (saved, _) = wrote(&again, WriteOutcome::Applied { store_rev: 21 });
    assert!(!held(&saved).owes());
}

#[test]
fn replay_after_file_replacement_keeps_confirmed_work_of_the_other_team() {
    let second = Task { team_id: Some("team-2".into()), ..task("task-2") };
    let state = ready(board(vec![task("task-1"), second.clone()], vec![blocks("task-1", "task-2")]));
    let (state, _) = step(&state, ask(1, lead(), change("task-1", vec![TaskChange::Comment { body: "pending".into() }])));
    let (state, _) = store_facts(&state, WRITABLE, 2);
    let (state, _) = wrote(&state, WriteOutcome::Stale { generation: 2 });
    let (state, _) = step(&state, Event::WorkspaceFacts {
        teams: Some(BTreeSet::from(["team-2".into()])), leaving: BTreeSet::new(), observed_at: 7_000, forgotten: false,
    });
    let (state, effects) = reread(&state, Read::Nothing);
    assert_eq!(refused(&effects, 1), Refusal::Board(BoardRefusal::UnknownTeam { team: "team-1".into() }));
    let target = &flight(&state).target;
    assert_eq!(target.tasks().len(), 2);
    assert_eq!(target.tasks()[1].as_ref(), &second);
    assert!(target.tasks()[0].comments.is_empty());
    assert_eq!(target.tasks()[0].team_id, None);
    assert_eq!(target.relations().len(), 1);
}
