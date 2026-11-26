//! The tasks as the app holds them: the store, the boards' registry over
//! it on the lifecycle's facts and gate, and the page's channel — each
//! board's own rules are its crate's to test.

use std::sync::Mutex;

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
async fn a_turn_on_refused_says_why_in_the_toggle_s_words() {
    let (_machine, states) = lifecycle();
    let first = TasksState::start(Forget::default().gate(), states.clone());
    first.enable().await.unwrap();
    let second = TasksState::start(Forget::default().gate(), states);
    assert_eq!(second.enable().await, Err("task board is owned by another KeepDeck process".to_string()));
    first.disable().await;
    second.enable().await.expect("the first let its claim go");
}
