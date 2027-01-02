//! The facts boards follow, a disband through both machines and the
//! lifecycle's commands to the boards, carried once each and answered.

use std::time::Duration;

use keepdeck_lifecycle::domain::ids::{OpId, TeamId};
use serde_json::json;

use super::super::testing::{booted, new_board};
use super::super::TasksState;
use super::*;
use crate::forgotten::testing::Forget;

fn due(op: u64, cmd: Cmd) -> Due {
    Due { id: CommandId { op: OpId(op), index: 0 }, owner: cmd.owner(), cmd }
}

fn make_project_id(id: &str) -> ProjectId {
    ProjectId(id.into())
}

#[test]
fn the_boards_commands_are_taken_once_each_while_they_are_due() {
    let mut carrying = Carrying::default();
    let forget = due(1, Cmd::ForgetBoards { project: make_project_id("ws-a") });
    let mail = due(2, Cmd::RetainPanes { panes: vec![] });
    let ids = |taken: Vec<Due>| taken.into_iter().map(|due| due.id).collect::<Vec<_>>();
    let commands = || [(forget.id, &forget.cmd), (mail.id, &mail.cmd)].into_iter();
    assert_eq!(ids(carrying.take(commands())), [forget.id], "the boards' only");
    assert!(carrying.take(commands()).is_empty(), "taken once while it is due");
    assert!(carrying.take(std::iter::empty()).is_empty());
    assert!(carrying.0.is_empty(), "let go of once it is no longer due");
    assert_eq!(ids(carrying.take(commands())), [forget.id]);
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
    let project = make_project_id("ws-a");
    let failed = Outcome::Rejected { why: Why(json!({ "kind": "failed" })) };
    assert_eq!(forgotten(&project, Response::Replied(Forgot::Dropped)), Outcome::Applied { revision: None });
    for went in [Response::Replied(Forgot::Rejected), Response::Replied(Forgot::Closed), Response::NotSent, Response::Unanswered] {
        assert_eq!(forgotten(&project, went.clone()), failed, "{went:?}");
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
    let store = state.db().unwrap();
    store.base().with_store(|db| db.apply(&new_board("r1", "ws-a", Some("team-1")))).unwrap();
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
    let forgetting = due(1, Cmd::ForgetBoards { project: make_project_id("ws-a") });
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
async fn before_the_handshake_only_forgetting_the_project_deletes_the_board() {
    let forget = Forget::default();
    let (_machine, states) = watch::channel(At { version: 0, value: State::start(Vec::new()) });
    let state = TasksState::start(forget.gate(), states);
    state.enable().await.unwrap();
    let store = state.db().unwrap();
    store.base().with_store(|db| db.apply(&new_board("r1", "ws-a", Some("team-1")))).unwrap();
    let stored = || store.base().with_store(|db| db.load_project("ws-a")).unwrap();
    let before = stored().expect("board on disk");
    let registry = state.tasks().unwrap().registry.clone();
    let held = || registry.read("ws-a", false, |reading| reading.held.data.find("task-1").cloned());
    let task = held().await.unwrap().expect("unknown membership keeps the task");
    assert_eq!(task.team_id.as_deref(), Some("team-1"));

    // Older journals can still ask for cleanup by team. Neither command
    // constitutes an authoritative roster or a project deletion.
    let applied = Outcome::Applied { revision: None };
    let delete = Cmd::DeleteTeamTasks { project: make_project_id("ws-a"), team: TeamId("team-1".into()) };
    for cmd in [delete, Cmd::RetainTeams { teams: vec![] }] {
        assert_eq!(outcome_of(cmd, Some(registry.clone())).await, applied);
        assert_eq!(held().await.unwrap().as_ref(), Some(&task));
        assert_eq!(stored().as_ref(), Some(&before));
    }
    assert_eq!(outcome_of(Cmd::ForgetBoards { project: make_project_id("ws-a") }, Some(registry.clone())).await, applied);
    assert_eq!(stored(), None, "the project's rows are gone");
    let wrong = outcome_of(Cmd::RetainPanes { panes: vec![] }, Some(registry)).await;
    assert_eq!(wrong, Outcome::Rejected { why: Why(json!({ "kind": "wrongOwner", "command": "retainPanes" })) });
}

/// Open the board between the lifecycle's fence and the deck confirming
/// removal. The link starts with the team leaving, then forwards its absence.
#[tokio::test(flavor = "multi_thread")]
async fn disbanding_the_last_team_releases_its_work_only_after_the_deck_confirms_removal() {
    use crate::forgotten::{Gate, Source};
    use crate::lifecycle::testing::{booted as lifecycle_booted, owners_until_idle_but, test_project_id, FakeDoors};
    use crate::lifecycle::MachineForgetting;
    use keepdeck_lifecycle::domain::machine::{queries::preview, Event};
    use keepdeck_lifecycle::domain::model::{Answer as Reply, Consent, Intent};
    use keepdeck_tasks::domain::change::TaskChange;
    use keepdeck_tasks::domain::machine::{BoardRefusal, Op, Refusal};
    use keepdeck_tasks::domain::model::Actor;
    use keepdeck_tasks::infrastructure::board::{doors::Asked, hub::Channel, publisher::Published};

    #[derive(Default)]
    struct Page(tokio::sync::Notify);
    impl Channel for Page {
        fn send(&self, _: Published) {
            self.0.notify_one();
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let lifecycle = lifecycle_booted(dir.path(), Arc::new(FakeDoors)).await;
    let requester = lifecycle.requester();
    let gate = Gate::new(MachineForgetting::new(requester.clone()));
    let states = requester.machine().state();
    let state = TasksState::start(gate.clone(), states.clone());
    let page = Arc::new(Page::default());
    state.subscribe(page.clone());
    state.enable().await.unwrap();
    let store = state.db().unwrap();
    let mut board = new_board("r1", "ws-a", Some("team-r"));
    board.board.tasks[0].assignee = Some("impl-1".into());
    board.board.tasks[0].status = "in-progress".into();
    store.base().with_store(|db| db.apply(&board)).unwrap();
    let stored = || store.base().with_store(|db| db.load_project("ws-a")).unwrap().expect("the project board");
    let before = stored();
    let carrier = requester.clone();
    state.carry_lifecycle(states.clone(), Arc::new(move |id, outcome| {
        carrier.send(Event::Answered { id, outcome });
    }));

    let disband = |consent| Intent::Disband { project: test_project_id(), team: TeamId("team-r".into()), consent };
    let offer = preview(&states.borrow().value, &disband(Consent::default()));
    let intent = disband(Consent { stops: offer.stops, ..Consent::default() });
    let reply = requester.request(|ask| Event::Intent { ask, intent }).await;
    assert!(matches!(reply, Response::Replied(Reply::Accepted { .. })), "{reply:?}");

    // The person's source passes the gate. Only the board's leaving fact
    // can refuse this edit to a task still assigned to the departing team.
    let registry = &state.tasks().unwrap().registry;
    let task = registry.read("ws-a", false, |r| r.held.data.find("task-1").cloned()).await.unwrap().unwrap();
    assert_eq!(task.team_id.as_deref(), Some("team-r"));
    assert_eq!(task.assignee.as_deref(), Some("impl-1"));
    let edit = Op::Change {
        id: task.id.clone(),
        expected_assignment_v: Some(task.assignment_v),
        expected_parent: None,
        parent_assignment_v: None,
        old_parent_assignment_v: None,
        expected_blockers: None,
        changes: vec![TaskChange::Title { to: "Too late".into() }],
    };
    let answer = state.intend(&gate, &Source::from("ws-a"), Actor::User, vec![], edit, None).await;
    assert_eq!(answer, Asked::Refused { refusal: Refusal::Board(BoardRefusal::Closing) });
    assert_eq!(stored(), before);

    owners_until_idle_but(&lifecycle, &[Owner::Boards]).await;
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            page.0.notified().await;
            let saved = registry.read("ws-a", false, |r| r.held.saved > 0).await.unwrap();
            if saved {
                break;
            }
        }
    }).await.expect("the board confirmed the release");
    let after = stored();
    let [released] = after.tasks.as_slice() else { panic!("expected the original task") };
    assert_eq!(released.uid, task.uid);
    assert_eq!(released.key, task.id);
    assert_eq!(released.status, "in-progress");
    assert_eq!((released.team_id.as_ref(), released.assignee.as_ref(), released.assignment_v), (None, None, 1));
    assert_eq!(released.author_team_id.as_deref(), Some("team-r"));
    let changes = released.log.iter().filter(|line| line.field == "team").collect::<Vec<_>>();
    let [change] = changes.as_slice() else { panic!("expected one team change") };
    assert_eq!(change.author_kind.as_deref(), Some("system"));
    assert_eq!((change.was.as_deref(), change.now.as_deref()), (Some("team-r"), None));
}

/// With no store — no home to keep one in — there is no board and no row to
/// forget: a project's close waits on nothing of the boards'.
#[tokio::test]
async fn with_no_store_the_boards_commands_are_done_at_once() {
    let applied = Outcome::Applied { revision: None };
    assert_eq!(outcome_of(Cmd::ForgetBoards { project: make_project_id("ws-a") }, None).await, applied);
    assert_eq!(outcome_of(Cmd::RetainTeams { teams: vec![] }, None).await, applied);
    let wrong = outcome_of(Cmd::RetainPanes { panes: vec![] }, None).await;
    assert_eq!(wrong, Outcome::Rejected { why: Why(json!({ "kind": "wrongOwner", "command": "retainPanes" })) });
}

fn teams(names: &[&str]) -> Option<BTreeSet<String>> {
    Some(names.iter().map(|name| name.to_string()).collect())
}

/// Waits for `facts` to change, and says what it is then.
async fn next(facts: &mut watch::Receiver<ProjectFacts>) -> ProjectFacts {
    tokio::time::timeout(Duration::from_secs(5), facts.changed()).await.expect("told").expect("still followed");
    facts.borrow_and_update().clone()
}

#[tokio::test]
async fn each_followed_project_hears_each_change_of_its_own_facts_and_of_no_other_s() {
    let (states, receiver) = watch::channel(At { version: 0, value: State::start(Vec::new()) });
    let projects = LifecycleProjects::start(receiver);
    let mut a = projects.follow("ws-a");
    assert_eq!(*a.borrow(), ProjectFacts { leaving: Default::default(), teams: None, forgotten: false }, "before the handshake");

    let booted = booted();
    states.send_replace(At { version: 1, value: booted.clone() });
    assert_eq!(next(&mut a).await.teams, teams(&["team-1", "team-2"]));
    let b = projects.follow("ws-b");
    assert_eq!(b.borrow().teams, teams(&["team-x"]), "followed later, it starts on the facts now");

    let mut fewer = booted.clone();
    fewer.world.teams.remove(&TeamId("team-2".into()));
    states.send_replace(At { version: 2, value: fewer.clone() });
    assert_eq!(next(&mut a).await, ProjectFacts { leaving: Default::default(), teams: teams(&["team-1"]), forgotten: false });
    // Taken after the pass that told `ws-a`: the follower's lock.
    drop(projects.follow("ws-c"));
    assert!(!b.has_changed().unwrap(), "another project's change is not its own");

    let mut forgetting = fewer;
    forgetting.forgotten.projects.insert(ProjectId("ws-a".into()));
    states.send_replace(At { version: 3, value: forgetting });
    assert!(next(&mut a).await.forgotten);

    drop(states);
    let start = std::time::Instant::now();
    while Arc::strong_count(&projects) > 1 {
        assert!(start.elapsed() < Duration::from_secs(5), "the follower ends with the machine");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}
