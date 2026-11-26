//! A board's life as the page hears it: its stage each time the page would
//! show another, each change withdrawn once, and the end last of all —
//! whatever states the publisher missed on the way.

use std::sync::Mutex;

use keepdeck_fsm_runtime::Runtime;

use super::*;
use crate::domain::machine::{update, work, BoardRefusal, CommandId, Event, Facts, Read, Refusal, Start, Writable};
use crate::infrastructure::board::hub::Channel;
use crate::infrastructure::base::testing::{base, Open};
use crate::infrastructure::board::handler::Handler;
use crate::infrastructure::board::port::StorePort;
use crate::infrastructure::board::{PendingCommands, PendingReplies};

/// Keeps what it is sent, in order.
#[derive(Default)]
struct Heard(Mutex<Vec<Published>>);

impl Channel for Heard {
    fn send(&self, message: Published) {
        self.0.lock().unwrap().push(message);
    }
}

impl Heard {
    fn all(&self) -> Vec<Published> {
        self.0.lock().unwrap().clone()
    }

    /// A hub `self` is the page of.
    fn hub(self: &Arc<Heard>) -> Arc<Hub> {
        let hub = Arc::new(Hub::default());
        hub.subscribe(self.clone());
        hub
    }
}

fn facts() -> Facts {
    Facts { store: Store::Ready { writable: Writable::Writable }, generation: 1, teams: None, forgotten: false }
}

fn opened() -> State {
    State::start(Start::Open, "ws-1", 1, "run-1", facts())
}

/// `state` after `event`.
fn step(state: &State, event: Event) -> State {
    update(state, event).state.expect("the board moves on")
}

fn ready() -> State {
    step(&opened(), Event::Loaded { generation: 1, attempt: 0, read: Read::Nothing })
}

/// A ready board's life ended by the boards turned off.
fn done() -> State {
    let retiring = step(&ready(), Event::Retire { generation: 1 });
    step(&retiring, Event::CheckedOut { attempt: 1, generation: 1 })
}

/// The change `id` withdrawn.
fn notice(id: u64) -> Notice {
    Notice { id, rev: id, tasks: vec![format!("task-{id}")], refusal: Refusal::Board(BoardRefusal::UnknownTask { id: format!("task-{id}") }) }
}

fn with_notices(mut state: State, ids: &[u64]) -> State {
    state.notices = ids.iter().map(|&id| notice(id)).collect();
    state
}

fn at(version: u64, value: State) -> At<State> {
    At { version, value }
}

fn board(version: u64, stage: BoardStage) -> Published {
    Published::Board { ws: "ws-1".into(), life: 1, version, stage }
}

fn withdrawn(ids: &[u64]) -> Published {
    Published::Withdrawn { ws: "ws-1".into(), life: 1, notices: ids.iter().map(|&id| notice(id)).collect() }
}

const GONE: fn() -> Published = || Published::Gone { ws: "ws-1".into(), life: 1 };

/// What `sent` sends of `state` at `version`.
fn next(sent: &mut Sent, version: u64, state: State) -> Vec<Published> {
    let seen = Seen::of(&at(version, state), sent.notice);
    sent.next(seen)
}

/// Each message as a line: what it is, and the versions it names.
fn lines(messages: &[Published]) -> Vec<String> {
    messages
        .iter()
        .map(|message| match message {
            Published::Board { version, stage, .. } => {
                let stage = match stage {
                    BoardStage::Loading => "loading",
                    BoardStage::Unreadable { .. } => "unreadable",
                    BoardStage::Ready { .. } => "ready",
                    BoardStage::Retiring { .. } => "retiring",
                    BoardStage::Forgetting => "forgetting",
                };
                format!("board {version} {stage}")
            }
            Published::Delta(delta) => format!("delta {}-{}{}", delta.from, delta.to, if delta.retiring { " retiring" } else { "" }),
            Published::Withdrawn { notices, .. } => format!("withdrawn {:?}", notices.iter().map(|notice| notice.id).collect::<Vec<_>>()),
            Published::Gone { .. } => "gone".into(),
            Published::Store { store } => format!("store {store:?}"),
        })
        .collect()
}

/// Where a publisher says how far it has shown its life.
fn showing() -> Arc<watch::Sender<Showing>> {
    Arc::new(watch::Sender::new(Showing::Nothing))
}

/// Waits until `showing` says `now`.
async fn says(showing: &mut watch::Receiver<Showing>, now: Showing) {
    let said = tokio::time::timeout(std::time::Duration::from_secs(5), showing.wait_for(|showing| *showing == now)).await.is_ok_and(|said| said.is_ok());
    assert!(said, "never said {now:?}: {:?}", *showing.borrow());
}

/// A page that notes, as each message reaches it, how far the life was then
/// said shown.
struct Watching {
    showing: watch::Receiver<Showing>,
    heard: Mutex<Vec<(String, Showing)>>,
}

impl Channel for Watching {
    fn send(&self, message: Published) {
        let line = lines(&[message]).remove(0);
        self.heard.lock().unwrap().push((line, *self.showing.borrow()));
    }
}

impl Watching {
    fn of(showing: &watch::Sender<Showing>) -> Arc<Watching> {
        Arc::new(Watching { showing: showing.subscribe(), heard: Mutex::default() })
    }

    fn heard(&self) -> Vec<(String, Showing)> {
        self.heard.lock().unwrap().clone()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_life_is_said_shown_only_once_the_page_that_subscribed_was_handed_it() {
    let (states, receiver) = watch::channel(at(1, ready()));
    let shown = showing();
    let first = Watching::of(&shown);
    let hub = Arc::new(Hub::default());
    hub.subscribe(first.clone());
    let publishing = tokio::spawn(publish(receiver, Arc::clone(&hub), Arc::clone(&shown)));
    let mut showing = shown.subscribe();
    says(&mut showing, Showing::Upto { epoch: 1, version: 1 }).await;
    states.send_replace(at(2, made(&ready(), "first")));
    says(&mut showing, Showing::Upto { epoch: 1, version: 2 }).await;
    let second = Watching::of(&shown);
    hub.subscribe(second.clone());
    says(&mut showing, Showing::Upto { epoch: 2, version: 2 }).await;
    let shown_at = |epoch, version| Showing::Upto { epoch, version };
    assert_eq!(first.heard(), [("board 1 ready".to_string(), Showing::Nothing), ("delta 1-2".to_string(), shown_at(1, 1))]);
    assert_eq!(second.heard(), [("board 2 ready".to_string(), shown_at(1, 2))], "told the life over before it is said shown to it");
    drop(states);
    publishing.await.unwrap();
}

#[test]
fn a_life_settles_for_a_page_once_shown_to_it_at_a_version_or_once_its_publisher_broke() {
    let page = |epoch, version| Showing::Upto { epoch, version };
    assert!(!Showing::Nothing.settles(1, 1));
    assert!(page(1, 3).settles(1, 3) && page(1, 4).settles(1, 3) && page(2, 3).settles(1, 3));
    assert!(!page(1, 2).settles(1, 3), "an earlier state");
    assert!(!page(1, 3).settles(2, 3), "shown to a page before the one asking");
    assert!(Showing::Broke.settles(9, 9), "it will be shown nothing more");
}

/// On one thread: a page subscribing and a state coming while the publisher
/// waits are both there when it wakes.
#[tokio::test]
async fn a_page_subscribed_is_heeded_before_a_state_that_came_with_it() {
    for _ in 0..32 {
        let (states, receiver) = watch::channel(at(1, ready()));
        let first = Arc::new(Heard::default());
        let hub = first.hub();
        let publishing = tokio::spawn(publish(receiver, Arc::clone(&hub), showing()));
        heard_up_to(&first, 1).await;
        let second = Arc::new(Heard::default());
        states.send_replace(at(2, made(&ready(), "first")));
        hub.subscribe(second.clone());
        heard_up_to(&second, 1).await;
        assert_eq!(lines(&second.all()), ["board 2 ready"], "told the life over, not a change from a view it never had");
        drop(states);
        publishing.await.unwrap();
    }
}

/// Waits until `heard` holds `count` messages.
async fn heard_up_to(heard: &Heard, count: usize) {
    let start = std::time::Instant::now();
    while heard.all().len() < count {
        assert!(start.elapsed() < std::time::Duration::from_secs(5), "{:?}", lines(&heard.all()));
        tokio::task::yield_now().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_page_that_subscribes_is_told_the_life_all_over_and_carried_on_from_there() {
    let (states, receiver) = watch::channel(at(1, ready()));
    let first = Arc::new(Heard::default());
    let hub = first.hub();
    let publishing = tokio::spawn(publish(receiver, Arc::clone(&hub), showing()));
    heard_up_to(&first, 1).await;
    states.send_replace(at(2, made(&ready(), "first")));
    heard_up_to(&first, 2).await;
    let second = Arc::new(Heard::default());
    hub.subscribe(second.clone());
    heard_up_to(&second, 1).await;
    let restarted = second.all();
    let Some(Published::Board { version: 2, stage: BoardStage::Ready { board }, .. }) = restarted.first() else { panic!("{:?}", lines(&restarted)) };
    assert_eq!(board.tasks.len(), 1, "the board whole, as it stands");
    states.send_replace(at(3, made(&made(&ready(), "first"), "second")));
    heard_up_to(&second, 2).await;
    assert_eq!(lines(&second.all()), ["board 2 ready", "delta 2-3"], "carried on from the view it was given");
    assert_eq!(lines(&first.all()), ["board 1 ready", "delta 1-2"], "the old page hears no more");
    drop(states);
    publishing.await.unwrap();
}

/// On one thread with time stopped: the clock moves only once every task is
/// idle, so a pause after a change comes after the publisher has dealt with
/// it — what it did not send, it will not.
#[tokio::test(start_paused = true)]
async fn the_store_is_told_at_once_at_each_change_of_it_and_all_over_to_a_new_page() {
    let (facts, receiver) = watch::channel(BaseFacts { store: Store::Ready { writable: Writable::Pending }, generation: 1, recovering: false });
    let first = Arc::new(Heard::default());
    let hub = first.hub();
    let publishing = tokio::spawn(publish_store(receiver, Arc::clone(&hub)));
    heard_up_to(&first, 1).await;
    facts.send_replace(BaseFacts { store: Store::Ready { writable: Writable::Pending }, generation: 1, recovering: true });
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    assert_eq!(first.all().len(), 1, "a recovery opening is no change of the store's code");
    facts.send_replace(BaseFacts { store: Store::Ready { writable: Writable::Writable }, generation: 1, recovering: false });
    heard_up_to(&first, 2).await;
    assert_eq!(lines(&first.all()), ["store Ready { writable: Pending }", "store Ready { writable: Writable }"], "what is no store's code is not told");
    let second = Arc::new(Heard::default());
    hub.subscribe(second.clone());
    heard_up_to(&second, 1).await;
    assert_eq!(lines(&second.all()), ["store Ready { writable: Writable }"]);
    let json = serde_json::to_value(Published::Store { store: Store::Ready { writable: Writable::Failed } }).unwrap();
    assert_eq!(json, serde_json::json!({ "kind": "store", "store": { "kind": "ready", "writable": "failed" } }));
    drop(facts);
    publishing.await.unwrap();
}

/// `state` with a task made by the person.
fn made(state: &State, title: &str) -> State {
    let task = crate::domain::create::NewTask { team_id: "team-1".into(), title: title.into(), ..Default::default() };
    let op = crate::domain::machine::Op::Create { task, uid: format!("uid-{title}") };
    let intent = crate::domain::machine::Intent { ask: crate::domain::machine::AskId(1), actor: crate::domain::model::Actor::User, closing: false, roster: vec![], op, at: 5 };
    step(state, Event::Intent(Box::new(intent)))
}

#[test]
fn a_board_is_shown_anew_each_time_the_page_would_show_another_stage_and_only_then() {
    let mut sent = Sent::of(&opened());
    assert_eq!(lines(&next(&mut sent, 0, opened())), ["board 0 loading"]);
    let failed = |detail: &str| Read::Unreadable(LoadFault::Failed { detail: detail.into() });
    let unreadable = step(&opened(), Event::Loaded { generation: 1, attempt: 0, read: failed("eio") });
    assert_eq!(lines(&next(&mut sent, 1, unreadable.clone())), ["board 1 unreadable"]);
    let reading = step(&unreadable, Event::LoadDue { attempt: 0 });
    assert_ne!(reading.stage, unreadable.stage);
    assert!(next(&mut sent, 2, reading).is_empty(), "read again: the page shows the same");
    assert_eq!(lines(&next(&mut sent, 3, ready())), ["board 3 ready"]);
    assert!(next(&mut sent, 4, ready()).is_empty(), "the same board");
    let retiring = step(&ready(), Event::Retire { generation: 1 });
    assert_eq!(lines(&next(&mut sent, 5, retiring)), ["delta 3-5 retiring"], "a held view goes on into the turn-off");
    let forgetting = step(&ready(), Event::Forget { command: CommandId(1) });
    assert_eq!(lines(&next(&mut sent, 6, forgetting)), ["board 6 forgetting"]);
    assert!(next(&mut sent, 7, done()).is_empty(), "a life over is shown no more");
}

#[test]
fn a_held_board_is_carried_on_from_the_version_the_page_holds() {
    let mut sent = Sent::of(&opened());
    next(&mut sent, 1, ready());
    let one = made(&ready(), "first");
    let sent_one = next(&mut sent, 2, one.clone());
    let Some(Published::Delta(delta)) = sent_one.first() else { panic!("a delta: {sent_one:?}") };
    assert_eq!((delta.from, delta.to, delta.rev), (1, 2, 1));
    assert_eq!(delta.changes.born.iter().map(|view| view.head.title.as_str()).collect::<Vec<_>>(), ["first"]);
    assert!(matches!(delta.changes.saving, Some(Saving::Owed { .. })), "taken, not yet written");
    assert!(next(&mut sent, 3, one.clone()).is_empty(), "nothing new: nothing sent");
    let two = made(&one, "second");
    assert_eq!(lines(&next(&mut sent, 5, two)), ["delta 2-5"], "from the version the page holds, the states between skipped");
}

#[test]
fn each_change_withdrawn_is_told_once() {
    let mut sent = Sent::of(&opened());
    next(&mut sent, 1, ready());
    assert_eq!(next(&mut sent, 3, with_notices(ready(), &[1])), [withdrawn(&[1])]);
    assert!(next(&mut sent, 4, with_notices(ready(), &[1])).is_empty(), "told already");
    let retiring = with_notices(step(&ready(), Event::Retire { generation: 1 }), &[1, 2, 3]);
    assert_eq!(lines(&next(&mut sent, 6, retiring)), ["delta 1-6 retiring", "withdrawn [2, 3]"]);
}

#[test]
fn what_is_published_reads_on_the_page_as_its_generated_types_say() {
    let json = |message: Published| serde_json::to_value(message).unwrap();
    assert_eq!(json(board(3, BoardStage::Loading)), serde_json::json!({ "kind": "board", "ws": "ws-1", "life": 1, "version": 3, "stage": { "kind": "loading" } }));
    let fault = BoardStage::Unreadable { fault: LoadFault::Inconsistent { detail: "rows".into() } };
    assert_eq!(json(board(3, fault))["stage"], serde_json::json!({ "kind": "unreadable", "fault": { "kind": "inconsistent", "detail": "rows" } }));
    let mut sent = Sent::of(&opened());
    let ready = json(next(&mut sent, 1, ready()).remove(0));
    assert_eq!((ready["stage"]["kind"].clone(), ready["stage"]["board"]["rev"].clone()), (serde_json::json!("ready"), serde_json::json!(0)));
    let delta = json(next(&mut sent, 2, made(&self::ready(), "first")).remove(0));
    let fields: Vec<&str> = delta.as_object().unwrap().keys().map(String::as_str).collect();
    let mut expected = ["kind", "ws", "life", "from", "to", "rev", "retiring", "changed", "born", "removed", "teams", "teamsGone", "log", "details", "saving"];
    expected.sort_unstable();
    assert_eq!(fields, expected, "the delta's own fields and its changes, side by side");
    assert_eq!(delta["kind"], serde_json::json!("delta"));
    let notice = serde_json::json!({ "id": 1, "rev": 1, "tasks": ["task-1"], "refusal": { "kind": "unknown-task", "id": "task-1" } });
    assert_eq!(json(withdrawn(&[1])), serde_json::json!({ "kind": "withdrawn", "ws": "ws-1", "life": 1, "notices": [notice] }));
    assert_eq!(json(GONE()), serde_json::json!({ "kind": "gone", "ws": "ws-1", "life": 1 }));
}

#[tokio::test]
async fn a_life_seen_only_at_its_end_tells_its_changes_withdrawn_and_then_that_it_is_gone() {
    let (states, receiver) = watch::channel(at(1, ready()));
    states.send_replace(at(4, with_notices(done(), &[1])));
    let heard = Arc::new(Heard::default());
    publish(receiver, heard.hub(), showing()).await;
    assert_eq!(heard.all(), [withdrawn(&[1]), GONE()], "no board to show, and the change withdrawn told all the same");
    drop(states);
}

#[tokio::test]
async fn a_life_whose_machine_is_gone_without_its_end_is_gone_all_the_same() {
    let (states, receiver) = watch::channel(at(1, ready()));
    let heard = Arc::new(Heard::default());
    let publishing = tokio::spawn(publish(receiver, heard.hub(), showing()));
    tokio::task::yield_now().await;
    states.send_replace(at(2, with_notices(ready(), &[1])));
    drop(states);
    publishing.await.unwrap();
    let all = heard.all();
    assert_eq!(all.last(), Some(&GONE()));
    assert!(all.contains(&withdrawn(&[1])), "its last state told before it: {all:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_running_board_is_published_until_its_life_ends_and_gone_is_the_last_word() {
    let (_dir, base, _) = base();
    base.enable().unwrap();
    base.import(&[], &[]).unwrap();
    base.activate().unwrap();
    let facts = Facts { generation: base.generation(), ..facts() };
    let replies = PendingReplies::default();
    let port = Arc::new(StorePort::new(&base, base.lease().ok(), Arc::new(Open)));
    let handler = Handler::new("ws-1", port, replies.clone(), PendingCommands::default());
    let machine = Runtime::start(State::start(Start::Open, "ws-1", 1, "run-1", facts), update, work, handler);
    let heard = Arc::new(Heard::default());
    let publishing = tokio::spawn(publish(machine.state(), heard.hub(), showing()));
    let mut states = machine.state();
    states.wait_for(|at| matches!(at.value.stage, Stage::Ready(_))).await.unwrap();
    machine.send(Event::Retire { generation: base.generation() });
    publishing.await.unwrap();
    assert!(matches!(machine.state().borrow().value.stage, Stage::Done { .. }), "its life over, and the machine still held");
    let all = heard.all();
    assert_eq!(all.last(), Some(&GONE()));
    let versions: Vec<u64> = all
        .iter()
        .filter_map(|message| match message {
            Published::Board { version, .. } => Some(*version),
            _ => None,
        })
        .collect();
    assert!(versions.windows(2).all(|pair| pair[0] < pair[1]), "in the order the board moved: {all:?}");
}
