//! A board's life as the page hears it: its stage each time the page would
//! show another, each change withdrawn once, and the end last of all —
//! whatever states the publisher missed on the way.

use std::sync::Mutex;

use keepdeck_fsm_runtime::Runtime;

use super::*;
use crate::domain::machine::{update, work, BoardRefusal, CommandId, Event, Facts, Read, Refusal, Start, Store, Writable};
use crate::infrastructure::base::testing::{base, Open};
use crate::infrastructure::board::handler::Handler;
use crate::infrastructure::board::port::StorePort;
use crate::infrastructure::board::{PendingCommands, PendingReplies};

/// Keeps what it is sent, in order.
#[derive(Default)]
struct Heard(Mutex<Vec<Published>>);

impl Sink for Heard {
    fn send(&self, message: Published) {
        self.0.lock().unwrap().push(message);
    }
}

impl Heard {
    fn all(&self) -> Vec<Published> {
        self.0.lock().unwrap().clone()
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
    Notice { id, rev: id, refusal: Refusal::Board(BoardRefusal::UnknownTask { id: format!("task-{id}") }) }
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

fn delta(from: u64, to: u64, ids: &[u64]) -> Published {
    Published::Delta { ws: "ws-1".into(), life: 1, from, to, withdrawn: ids.iter().map(|&id| notice(id)).collect() }
}

const GONE: fn() -> Published = || Published::Gone { ws: "ws-1".into(), life: 1 };

#[test]
fn a_board_is_shown_anew_each_time_the_page_would_show_another_stage_and_only_then() {
    let mut sent = Sent::default();
    assert_eq!(sent.next(&at(0, opened())), [board(0, BoardStage::Loading)]);
    let failed = |detail: &str| Read::Unreadable(LoadFault::Failed { detail: detail.into() });
    let unreadable = step(&opened(), Event::Loaded { generation: 1, attempt: 0, read: failed("eio") });
    let fault = BoardStage::Unreadable { fault: LoadFault::Failed { detail: "eio".into() } };
    assert_eq!(sent.next(&at(1, unreadable.clone())), [board(1, fault.clone())]);
    let reading = step(&unreadable, Event::LoadDue { attempt: 0 });
    assert_ne!(reading.stage, unreadable.stage);
    assert_eq!(sent.next(&at(2, reading)), [], "read again: the page shows the same");
    assert_eq!(sent.next(&at(3, ready())), [board(3, BoardStage::Ready)]);
    assert_eq!(sent.next(&at(4, ready())), [], "the same stage");
    let retiring = step(&ready(), Event::Retire { generation: 1 });
    assert_eq!(sent.next(&at(5, retiring)), [board(5, BoardStage::Retiring)]);
    let forgetting = step(&ready(), Event::Forget { command: CommandId(1) });
    assert_eq!(sent.next(&at(6, forgetting)), [board(6, BoardStage::Forgetting)]);
    assert_eq!(sent.next(&at(7, done())), [], "a life over is shown no more");
}

#[test]
fn each_change_withdrawn_is_told_once_since_what_the_page_last_heard_before_the_stage() {
    let mut sent = Sent::default();
    sent.next(&at(1, ready()));
    assert_eq!(sent.next(&at(3, with_notices(ready(), &[1]))), [delta(1, 3, &[1])]);
    assert_eq!(sent.next(&at(4, with_notices(ready(), &[1]))), [], "told already");
    let retiring = with_notices(step(&ready(), Event::Retire { generation: 1 }), &[1, 2, 3]);
    assert_eq!(sent.next(&at(6, retiring)), [delta(3, 6, &[2, 3]), board(6, BoardStage::Retiring)]);
}

#[tokio::test]
async fn a_life_seen_only_at_its_end_tells_what_is_left_of_it_and_then_that_it_is_gone() {
    let (states, receiver) = watch::channel(at(1, ready()));
    states.send_replace(at(4, with_notices(done(), &[1])));
    let heard = Arc::new(Heard::default());
    publish(receiver, heard.clone()).await;
    assert_eq!(heard.all(), [delta(0, 4, &[1]), GONE()], "the change withdrawn reaches the page though only the end was seen");
    drop(states);
}

#[tokio::test]
async fn a_life_whose_machine_is_gone_without_its_end_is_gone_all_the_same() {
    let (states, receiver) = watch::channel(at(1, ready()));
    let heard = Arc::new(Heard::default());
    let publishing = tokio::spawn(publish(receiver, heard.clone()));
    tokio::task::yield_now().await;
    states.send_replace(at(2, with_notices(ready(), &[1])));
    drop(states);
    publishing.await.unwrap();
    let all = heard.all();
    assert_eq!(all.last(), Some(&GONE()));
    let told = all.iter().any(|message| matches!(message, Published::Delta { to: 2, withdrawn, .. } if *withdrawn == [notice(1)]));
    assert!(told, "its last state told before it: {all:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_running_board_is_published_until_its_life_ends_and_gone_is_the_last_word() {
    let (_dir, base, _) = base();
    base.enable().unwrap();
    base.import(&[], &[]).unwrap();
    base.activate().unwrap();
    let facts = Facts { generation: base.generation(), ..facts() };
    let replies = PendingReplies::default();
    let port = Arc::new(StorePort::new(&base, Arc::new(Open)));
    let handler = Handler::new("ws-1", port, replies.clone(), PendingCommands::default());
    let machine = Runtime::start(State::start(Start::Open, "ws-1", 1, "run-1", facts), update, work, handler);
    let heard = Arc::new(Heard::default());
    let publishing = tokio::spawn(publish(machine.state(), heard.clone()));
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
