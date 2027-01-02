//! The tasks as the app holds them: the store, the boards' registry over
//! it on the lifecycle's facts and gate, and the page's channel — each
//! board's own rules are its crate's to test.

use std::sync::Mutex;

use keepdeck_lifecycle::domain::command::Owner;
use keepdeck_roles::domain::roster::Seat;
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
    assert_eq!(state.open("ws-a").await, Err(Unread::Off), "not open yet: no board is started");

    state.enable().await.unwrap();
    let store = state.db().unwrap();
    // Written before its board starts: a task of a team the lifecycle says
    // `ws-a` no longer holds.
    store.base().with_store(|db| db.apply(&new_board("r1", "ws-a", Some("team-gone")))).unwrap();
    assert_eq!(state.open("ws-a").await, Ok(1));
    let registry = &state.tasks().unwrap().registry;
    let task = registry.read("ws-a", false, |reading| reading.held.data.find("task-1").cloned()).await.unwrap().expect("project task");
    assert_eq!((task.team_id.as_ref(), task.assignment_v), (None, 1), "the first roster releases the missing team's task");
    let heard = page.all();
    assert!(heard.iter().any(|message| matches!(message, Published::Store { .. })), "the store's standing told: {heard:?}");
    let shown = heard.iter().any(|message| matches!(message, Published::Board { project, life: 1, stage: BoardStage::Ready { .. }, .. } if project == "ws-a"));
    assert!(shown, "the board shown before it is said open: {heard:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_caller_the_gate_refuses_is_heard_closing_and_a_read_gives_the_store_s_revision() {
    use keepdeck_tasks::domain::create::NewTask;
    use keepdeck_tasks::domain::machine::{BoardRefusal, Refusal};
    let forget = Forget::default();
    let (_machine, states) = lifecycle();
    let state = TasksState::start(forget.gate(), states);
    let gate = forget.gate();
    let make = |title: &str| Op::Create { task: NewTask { team_id: Some("team-1".into()), title: title.into(), ..NewTask::default() }, uid: format!("uid-{title}"), blocks: None };
    let lead = Source { project: "ws-a".into(), team: Some("team-1".into()), pane: Some("pane-1".into()) };
    let agent = Actor::Agent { role: "lead".into(), team_id: "team-1".into(), manages_board: true };
    assert_eq!(state.intend(&gate, &lead, Actor::User, vec![], make("a"), None).await, Asked::Off);
    state.enable().await.unwrap();

    let Asked::Applied { store_rev, unsaved: None, .. } = state.intend(&gate, &lead, Actor::User, vec![], make("a"), None).await else { panic!("saved") };
    let list = AgentRead::List { filters: Filters::default(), scope: None };
    let read = state.agent_read(&gate, &lead, &agent, &[], &list).await.unwrap();
    assert_eq!((read.life, read.rev), (1, Some(store_rev)));
    assert!(matches!(read.answer, AgentAnswer::List { tasks, .. } if tasks.len() == 1));

    // The pane is being closed: what it asks and reads is refused so.
    forget.forget("pane-9");
    let closed = Source { pane: Some("pane-9".into()), ..lead.clone() };
    let closing = Refusal::Board(BoardRefusal::Closing);
    assert_eq!(state.intend(&gate, &closed, Actor::User, vec![], make("b"), None).await, Asked::Refused { refusal: closing });
    assert_eq!(state.agent_read(&gate, &closed, &agent, &[], &list).await, Err(NotRead::Board(Unread::Refused(BoardRefusal::Closing))));
    let search = TaskSearch { query: "a".into(), filters: Filters::default(), limit: 5 };
    let found = state.search_tasks(&gate, &closed, &agent, &[], &search).await;
    assert_eq!(found, Err(NotRead::Board(Unread::Refused(BoardRefusal::Closing))));
}

/// Both machines running: a project closed by the lifecycle has its board
/// forgotten through the registry, and the lifecycle hears it and finishes.
#[tokio::test(flavor = "multi_thread")]
async fn a_closed_project_s_board_is_forgotten_through_the_registry() {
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
    let store = state.db().unwrap();
    let make = Op::Create { task: NewTask { team_id: Some("team-r".into()), title: "a".into(), ..NewTask::default() }, uid: "uid-a".into(), blocks: None };
    let source = Source { project: "ws-a".into(), team: Some("team-r".into()), pane: None };
    assert!(matches!(state.intend(&gate, &source, Actor::User, vec![], make, None).await, Asked::Applied { unsaved: None, .. }));

    let carried = Arc::new(Mutex::new(Vec::new()));
    let (into, requester) = (Arc::clone(&carried), lifecycle.requester());
    state.carry_lifecycle(
        states,
        Arc::new(move |id, outcome: Outcome| {
            into.lock().unwrap().push(outcome.clone());
            requester.send(Event::Answered { id, outcome });
        }),
    );

    // Closed as its dialog would: the agents it stops agreed to.
    let asked = Intent::CloseProject { project: crate::lifecycle::testing::test_project_id(), consent: Consent::default() };
    let offer = keepdeck_lifecycle::domain::machine::queries::preview(&lifecycle.requester().machine().state().borrow().value, &asked);
    let close = Intent::CloseProject { project: crate::lifecycle::testing::test_project_id(), consent: Consent { stops: offer.stops, ..Consent::default() } };
    let response = lifecycle.requester().request(|ask| Event::Intent { ask, intent: close }).await;
    assert!(matches!(response, keepdeck_fsm_runtime::request::Response::Replied(Reply::Accepted { .. })), "{response:?}");
    // Every other owner answers; the boards' commands are the link's.
    owners_until_idle_but(&lifecycle, &[Owner::Boards]).await;
    assert!(store.base().with_store(|db| db.load_project("ws-a")).unwrap().is_none(), "its board's rows gone");
    assert!(carried.lock().unwrap().contains(&Outcome::Applied { revision: None }), "the forget answered applied");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_turn_on_refused_says_why_by_its_code() {
    use keepdeck_tasks::infrastructure::base::{ClaimRefusal, Enabling};
    let (_machine, states) = lifecycle();
    let first = TasksState::start(Forget::default().gate(), states.clone());
    first.enable().await.unwrap();
    let second = TasksState::start(Forget::default().gate(), states);
    assert_eq!(second.enable().await, Err(Enabling::Claim { refusal: ClaimRefusal::Held }));
    drop(first);
    second.enable().await.expect("the first let its claim go");
}

/// The board is told whether an agent runs it by the role catalog, read off
/// the agent's seat as the catalog stands — the role on the place, not the
/// one its address spells, and nothing for a role the catalog lost — and
/// is told its address exactly as the deck holds it.
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_runs_its_board_as_far_as_the_role_on_its_seat_grants() {
    let folder = crate::paths::keepdeck_home().expect("a test home").join("roles");
    std::fs::create_dir_all(&folder).unwrap();
    let file = |id: &str, json: &str| std::fs::write(folder.join(format!("{id}.json")), json).unwrap();
    file("chief", r#"{"label":"Chief","summary":"runs it","charter":["You RUN it."],"standing":"leads","grants":["manageBoard"]}"#);
    file("boss", r#"{"label":"Boss","summary":"heads it","charter":["You HEAD it."],"standing":"leads"}"#);
    file("docs", r#"{"label":"Docs","summary":"writes","charter":["You WRITE."],"grants":["manageBoard"]}"#);
    let roles = RolesState::start();
    let beside = |address: &str, role: &str| Seat { address: address.into(), role_id: Some(role.into()) };
    let runs = |seat: Seat| {
        let roles = &roles;
        async move {
            match (Asker::Agent { seat: seat.clone(), team_id: "team-1".into() }).actor(roles).await {
                Actor::Agent { role, team_id, manages_board } => {
                    assert_eq!((role.as_str(), team_id.as_str()), (seat.address.as_str(), "team-1"), "the address as the deck holds it");
                    manages_board
                }
                Actor::User => panic!("an agent is never the person"),
            }
        }
    };
    assert!(runs(Seat::at("lead")).await, "the built-in lead");
    assert!(runs(Seat::at("peer-2")).await, "the built-in peer");
    assert!(!runs(Seat::at("impl-1")).await, "a working role");
    assert!(runs(beside("lead", "chief")).await, "a head of one's own that grants it");
    assert!(!runs(beside("lead", "boss")).await, "a head of one's own that grants nothing");
    assert!(runs(Seat::at(" Docs-3 ")).await, "a working role of one's own that grants it, typed loosely");
    assert!(!runs(beside("lead", "gone")).await, "a head whose role the catalog lost");
    assert_eq!(Asker::User.actor(&roles).await, Actor::User);
}
