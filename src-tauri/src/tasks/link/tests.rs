//! The links on hand-driven lifecycle states: the facts the boards follow —
//! the machine's own rules for them are its `queries::board_facts`, tested
//! in its crate — and the boards' commands, carried once each and answered.

use std::time::Duration;

use keepdeck_lifecycle::domain::ids::{OpId, TeamId};
use serde_json::json;

use super::super::testing::{booted, new_board};
use super::super::TasksState;
use super::*;
use crate::forgotten::testing::Forget;
use crate::forgotten::Source;

fn due(op: u64, cmd: Cmd) -> Due {
    Due { id: CommandId { op: OpId(op), index: 0 }, owner: cmd.owner(), cmd }
}

fn workspace(id: &str) -> WorkspaceId {
    WorkspaceId(id.into())
}

#[test]
fn the_boards_commands_are_taken_once_each_while_they_are_due() {
    let mut carrying = Carrying::default();
    let forget = due(1, Cmd::ForgetBoards { workspace: workspace("ws-a") });
    let mail = due(2, Cmd::RetainPanes { panes: vec![] });
    let ids = |taken: Vec<Due>| taken.into_iter().map(|due| due.id).collect::<Vec<_>>();
    assert_eq!(ids(carrying.take(vec![forget.clone(), mail.clone()])), [forget.id], "the boards' only");
    assert!(carrying.take(vec![forget.clone(), mail]).is_empty(), "taken once while it is due");
    assert!(carrying.take(vec![]).is_empty());
    assert!(carrying.0.is_empty(), "let go of once it is no longer due");
}

#[tokio::test]
async fn work_that_panics_is_answered_refused_as_failed() {
    let heard = Arc::new(Mutex::new(Vec::new()));
    let into = Arc::clone(&heard);
    let answer: Answer = Arc::new(move |id, outcome| into.lock().unwrap().push((id, outcome)));
    let id = CommandId { op: OpId(1), index: 0 };
    answered(id, async { panic!("a carrier broke") }, answer).await;
    assert_eq!(*heard.lock().unwrap(), [(id, Outcome::Rejected { why: Why(json!({ "kind": "failed" })) })]);
}

#[test]
fn a_forget_is_applied_only_once_its_rows_are_gone() {
    let ws = workspace("ws-a");
    let failed = Outcome::Rejected { why: Why(json!({ "kind": "failed" })) };
    assert_eq!(forgotten(&ws, Response::Replied(Forgot::Dropped)), Outcome::Applied { revision: None });
    for went in [Response::Replied(Forgot::Rejected { detail: "disk full".into() }), Response::Replied(Forgot::Closed), Response::NotSent, Response::Unanswered] {
        assert_eq!(forgotten(&ws, went.clone()), failed, "{went:?}");
    }
}

/// The answers a test hears, in order.
type Heard = Arc<Mutex<Vec<(CommandId, Outcome)>>>;

/// Answers heard, in order.
fn heard() -> (Heard, Answer) {
    let heard = Arc::new(Mutex::new(Vec::new()));
    let into = Arc::clone(&heard);
    (heard, Arc::new(move |id, outcome| into.lock().unwrap().push((id, outcome))))
}

/// Waits until `heard` holds an answer for `id`.
async fn answered_for(heard: &Mutex<Vec<(CommandId, Outcome)>>, id: CommandId) {
    let start = std::time::Instant::now();
    while !heard.lock().unwrap().iter().any(|(answered, _)| *answered == id) {
        assert!(start.elapsed() < Duration::from_secs(5), "{id:?} answered");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_forget_held_up_holds_up_no_other_command() {
    let forget = Forget::default();
    let (_machine, states) = watch::channel(At { version: 1, value: booted() });
    let state = TasksState::start(forget.gate(), states);
    state.enable().await.unwrap();
    let store = state.store().unwrap();
    store.apply(&forget.gate(), &Source::from("ws-a"), &new_board("r1", "ws-a", Some("team-1"))).unwrap();
    // The store's lock held: the forget waits on it.
    let (inside, entered) = std::sync::mpsc::channel();
    let (go, wait) = std::sync::mpsc::channel::<()>();
    let holding = std::thread::spawn({
        let base = store.base().clone();
        move || {
            base.with_store(|_| {
                inside.send(()).unwrap();
                wait.recv().unwrap();
                Ok(())
            })
        }
    });
    tokio::task::block_in_place(|| entered.recv()).unwrap();
    // Let go of in any case after a while: carried one after the other, the
    // second would only come after the first, and the test says so rather
    // than hang.
    let safety = go.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(2));
        let _ = safety.send(());
    });
    let registry = Some(state.tasks().unwrap().registry.clone());
    let (heard, answer) = heard();
    let forgetting = due(1, Cmd::ForgetBoards { workspace: workspace("ws-a") });
    let retaining = due(2, Cmd::RetainTeams { teams: vec![] });
    dispatch(forgetting.clone(), registry.clone(), Arc::clone(&answer));
    dispatch(retaining.clone(), registry, answer);
    answered_for(&heard, retaining.id).await;
    assert!(!heard.lock().unwrap().iter().any(|(id, _)| *id == forgetting.id), "the forget still waits on the store");
    go.send(()).unwrap();
    let _ = holding.join().unwrap();
    answered_for(&heard, forgetting.id).await;
    assert!(heard.lock().unwrap().contains(&(forgetting.id, Outcome::Applied { revision: None })));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_forget_goes_to_the_registry_and_a_team_s_tasks_are_done_at_once() {
    let forget = Forget::default();
    let (_machine, states) = watch::channel(At { version: 1, value: booted() });
    let state = TasksState::start(forget.gate(), states);
    state.enable().await.unwrap();
    let store = state.store().unwrap();
    store.apply(&forget.gate(), &Source::from("ws-a"), &new_board("r1", "ws-a", Some("team-1"))).unwrap();
    let registry = Some(state.tasks().unwrap().registry.clone());
    let applied = Outcome::Applied { revision: None };
    assert_eq!(outcome_of(Cmd::ForgetBoards { workspace: workspace("ws-a") }, registry.clone()).await, applied);
    assert!(store.with_db(|db| db.load_workspace("ws-a")).unwrap().is_none(), "its rows gone");
    let team = TeamId("team-1".into());
    assert_eq!(outcome_of(Cmd::DeleteTeamTasks { workspace: workspace("ws-a"), team: team.clone() }, registry.clone()).await, applied);
    assert_eq!(outcome_of(Cmd::RetainTeams { teams: vec![team] }, registry.clone()).await, applied);
    let wrong = outcome_of(Cmd::RetainPanes { panes: vec![] }, registry).await;
    assert_eq!(wrong, Outcome::Rejected { why: Why(json!({ "kind": "wrongOwner", "command": "retainPanes" })) });
}

/// With no store — no home to keep one in — there is no board and no row to
/// forget: a workspace's close waits on nothing of the boards'.
#[tokio::test]
async fn with_no_store_the_boards_commands_are_done_at_once() {
    let applied = Outcome::Applied { revision: None };
    assert_eq!(outcome_of(Cmd::ForgetBoards { workspace: workspace("ws-a") }, None).await, applied);
    assert_eq!(outcome_of(Cmd::RetainTeams { teams: vec![] }, None).await, applied);
    let wrong = outcome_of(Cmd::RetainPanes { panes: vec![] }, None).await;
    assert_eq!(wrong, Outcome::Rejected { why: Why(json!({ "kind": "wrongOwner", "command": "retainPanes" })) });
}

fn teams(names: &[&str]) -> Option<BTreeSet<String>> {
    Some(names.iter().map(|name| name.to_string()).collect())
}

/// Waits for `facts` to change, and says what it is then.
async fn next(facts: &mut watch::Receiver<WorkspaceFacts>) -> WorkspaceFacts {
    tokio::time::timeout(Duration::from_secs(5), facts.changed()).await.expect("told").expect("still followed");
    facts.borrow_and_update().clone()
}

#[tokio::test]
async fn each_followed_workspace_hears_each_change_of_its_own_facts_and_of_no_other_s() {
    let (states, receiver) = watch::channel(At { version: 0, value: State::start(Vec::new()) });
    let workspaces = LifecycleWorkspaces::start(receiver);
    let mut a = workspaces.follow("ws-a");
    assert_eq!(*a.borrow(), WorkspaceFacts { teams: None, forgotten: false }, "before the handshake");

    let booted = booted();
    states.send_replace(At { version: 1, value: booted.clone() });
    assert_eq!(next(&mut a).await.teams, teams(&["team-1", "team-2"]));
    let b = workspaces.follow("ws-b");
    assert_eq!(b.borrow().teams, teams(&["team-x"]), "followed later, it starts on the facts now");

    let mut fewer = booted.clone();
    fewer.world.teams.remove(&TeamId("team-2".into()));
    states.send_replace(At { version: 2, value: fewer.clone() });
    assert_eq!(next(&mut a).await, WorkspaceFacts { teams: teams(&["team-1"]), forgotten: false });
    // Taken after the pass that told `ws-a`: the follower's lock.
    drop(workspaces.follow("ws-c"));
    assert!(!b.has_changed().unwrap(), "another workspace's change is not its own");

    let mut forgetting = fewer;
    forgetting.forgotten.workspaces.insert(WorkspaceId("ws-a".into()));
    states.send_replace(At { version: 3, value: forgetting });
    assert!(next(&mut a).await.forgotten);

    drop(states);
    let start = std::time::Instant::now();
    while Arc::strong_count(&workspaces) > 1 {
        assert!(start.elapsed() < Duration::from_secs(5), "the follower ends with the machine");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}
