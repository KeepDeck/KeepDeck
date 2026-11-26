//! The tasks as the app holds them: the store, the boards' registry over
//! it on the lifecycle's facts and gate, and the page's channel — each
//! board's own rules are its crate's to test.

use std::sync::Mutex;

use keepdeck_tasks::domain::read::Filters;
use keepdeck_tasks::infrastructure::board::publisher::BoardStage;

use super::testing::{booted, new_board};
use super::*;
use crate::forgotten::testing::Forget;
use crate::forgotten::Source;

/// What the page is sent, in order.
#[derive(Default)]
struct Heard(Mutex<Vec<Published>>);

impl hub::Channel for Heard {
    fn send(&self, message: Published) {
        self.0.lock().unwrap().push(message);
    }
}

impl Heard {
    fn all(&self) -> Vec<Published> {
        self.0.lock().unwrap().clone()
    }
}

/// The lifecycle past its handshake, as the app's machine streams it.
fn lifecycle() -> (watch::Sender<At<Lifecycle>>, watch::Receiver<At<Lifecycle>>) {
    watch::channel(At { version: 1, value: booted() })
}

#[tokio::test(flavor = "multi_thread")]
async fn the_boards_go_on_and_off_through_their_registry_and_follow_the_lifecycle_s_teams() {
    let forget = Forget::default();
    let (_machine, states) = lifecycle();
    let state = TasksState::start(forget.gate(), states);
    let page = Arc::new(Heard::default());
    state.subscribe(page.clone());
    assert_eq!(state.open("ws-a").await, Err(Unread::Off), "off: no board is started");

    state.enable().await.unwrap();
    let store = state.store().unwrap();
    store.base().import(&[], &[]).unwrap();
    store.base().activate().unwrap();
    // Written before its board starts: a task of a team the lifecycle says
    // `ws-a` no longer holds.
    store.apply(&forget.gate(), &Source::from("ws-a"), &new_board("r1", "ws-a", Some("team-gone"))).unwrap();
    assert_eq!(state.open("ws-a").await, Ok(1));
    let registry = &state.tasks().unwrap().registry;
    let tasks = registry.read("ws-a", false, |reading| reading.held.data.tasks().len()).await;
    assert_eq!(tasks, Ok(0), "the board keeps only the teams its workspace holds");
    let heard = page.all();
    assert!(heard.iter().any(|message| matches!(message, Published::Store { .. })), "the store's standing told: {heard:?}");
    let shown = heard.iter().any(|message| matches!(message, Published::Board { ws, life: 1, stage: BoardStage::Ready { .. }, .. } if ws == "ws-a"));
    assert!(shown, "the board shown before it is said open: {heard:?}");

    state.disable().await;
    assert_eq!(state.open("ws-a").await, Err(Unread::Off), "every board retired and let go, none starts");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_caller_the_gate_refuses_is_heard_closing_and_a_read_gives_the_store_s_revision() {
    use keepdeck_tasks::domain::create::NewTask;
    use keepdeck_tasks::domain::machine::{BoardRefusal, Refusal};
    let forget = Forget::default();
    let (_machine, states) = lifecycle();
    let state = TasksState::start(forget.gate(), states);
    let gate = forget.gate();
    let make = |title: &str| Op::Create { task: NewTask { team_id: "team-1".into(), title: title.into(), ..NewTask::default() }, uid: format!("uid-{title}") };
    let lead = Source { workspace: "ws-a".into(), team: Some("team-1".into()), pane: Some("pane-1".into()) };
    assert_eq!(state.intend(&gate, &lead, Actor::User, vec![], make("a")).await, Asked::Off);
    state.enable().await.unwrap();
    let store = state.store().unwrap();
    store.base().import(&[], &[]).unwrap();
    store.base().activate().unwrap();

    let Asked::Applied { store_rev, unsaved: None, .. } = state.intend(&gate, &lead, Actor::User, vec![], make("a")).await else { panic!("saved") };
    let list = AgentRead::List { filters: Filters::default() };
    let read = state.agent_read(&gate, &lead, &Actor::User, "team-1", &list).await.unwrap();
    assert_eq!((read.life, read.rev), (1, Some(store_rev)));
    assert!(matches!(read.answer, AgentAnswer::List { tasks } if tasks.len() == 1));

    // The pane is being closed: what it asks and reads is refused so.
    forget.forget("pane-9");
    let closed = Source { pane: Some("pane-9".into()), ..lead.clone() };
    let closing = Refusal::Board(BoardRefusal::Closing);
    assert_eq!(state.intend(&gate, &closed, Actor::User, vec![], make("b")).await, Asked::Refused { refusal: closing });
    assert_eq!(state.agent_read(&gate, &closed, &Actor::User, "team-1", &list).await, Err(NotRead::Board(Unread::Refused(BoardRefusal::Closing))));
    let search = TaskSearch { query: "a".into(), filters: Filters::default(), limit: 5 };
    let found = state.search_tasks(&gate, &closed, &Actor::User, "team-1", &search).await;
    assert_eq!(found, Err(NotRead::Board(Unread::Refused(BoardRefusal::Closing))));
}

/// Both machines running: a workspace closed by the lifecycle has its board
/// forgotten through the registry, and the lifecycle hears it and finishes
/// — while the app carries the boards' commands, and only then.
#[tokio::test(flavor = "multi_thread")]
async fn a_closed_workspace_s_board_is_forgotten_through_the_registry_while_the_app_carries_the_boards() {
    use crate::lifecycle::testing::{booted as lifecycle_booted, owners_until_idle_but, FakeDoors};
    use keepdeck_lifecycle::domain::command::Outcome;
    use keepdeck_lifecycle::domain::machine::Event;
    use keepdeck_lifecycle::domain::model::{Answer as Reply, Consent, Intent};
    use keepdeck_tasks::domain::create::NewTask;
    let dir = tempfile::tempdir().unwrap();
    let lifecycle = lifecycle_booted(dir.path(), Arc::new(FakeDoors)).await;
    let gate = Gate::new(crate::lifecycle::MachineForgetting::new(lifecycle.requester()));
    let states = lifecycle.requester().machine().state();
    let state = TasksState::start(gate.clone(), states.clone());
    state.enable().await.unwrap();
    let store = state.store().unwrap();
    store.base().import(&[], &[]).unwrap();
    store.base().activate().unwrap();
    let make = Op::Create { task: NewTask { team_id: "team-r".into(), title: "a".into(), ..NewTask::default() }, uid: "uid-a".into() };
    let source = Source { workspace: "ws-a".into(), team: Some("team-r".into()), pane: None };
    assert!(matches!(state.intend(&gate, &source, Actor::User, vec![], make).await, Asked::Applied { unsaved: None, .. }));

    let carried = Arc::new(Mutex::new(Vec::new()));
    let (into, requester) = (Arc::clone(&carried), lifecycle.requester());
    state.carry_lifecycle(
        states.clone(),
        &[Owner::Boards],
        Arc::new(move |id, outcome: Outcome| {
            into.lock().unwrap().push(outcome.clone());
            requester.send(Event::Answered { id, outcome });
        }),
    );
    let idle = Arc::new(Mutex::new(Vec::new()));
    let into = Arc::clone(&idle);
    state.carry_lifecycle(states, &[], Arc::new(move |_, outcome| into.lock().unwrap().push(outcome)));

    // Closed as its dialog would: the agents it stops agreed to.
    let asked = Intent::CloseWorkspace { workspace: crate::lifecycle::testing::ws(), consent: Consent::default() };
    let offer = keepdeck_lifecycle::domain::machine::queries::preview(&lifecycle.requester().machine().state().borrow().value, &asked);
    let close = Intent::CloseWorkspace { workspace: crate::lifecycle::testing::ws(), consent: Consent { stops: offer.stops, ..Consent::default() } };
    let response = lifecycle.requester().request(|ask| Event::Intent { ask, intent: close }).await;
    assert!(matches!(response, keepdeck_fsm_runtime::request::Response::Replied(Reply::Accepted { .. })), "{response:?}");
    // Every other owner answers; the boards' commands are the link's.
    owners_until_idle_but(&lifecycle, &[Owner::Boards]).await;
    assert!(store.with_db(|db| db.load_workspace("ws-a")).unwrap().is_none(), "its board's rows gone");
    assert!(carried.lock().unwrap().contains(&Outcome::Applied { revision: None }), "the forget answered applied");
    assert!(idle.lock().unwrap().is_empty(), "nothing carried while the boards are not named");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_turn_on_refused_says_why_in_the_toggle_s_words() {
    let (_machine, states) = lifecycle();
    let first = TasksState::start(Forget::default().gate(), states.clone());
    first.enable().await.unwrap();
    let second = TasksState::start(Forget::default().gate(), states);
    assert_eq!(second.enable().await, Err("task board is owned by another KeepDeck process".to_string()));
    first.disable().await;
    second.enable().await.expect("the first let its claim go");
}
