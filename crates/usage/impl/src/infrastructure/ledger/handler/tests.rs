//! The machine run with its handler on a real file, under paused time, with
//! the store or the way back from it failing.

use super::super::fixtures::*;
use super::*;
use crate::domain::ledger::{update, work, State, Write};
use keepdeck_fsm_runtime::Runtime;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

/// What becomes of a booking's write.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Fate {
    /// It lands, and its answer is lost.
    Silent,
    /// The work dies right after it landed.
    Dies,
    /// There is no room for it.
    Full,
}

/// The handler, but the first `left` bookings meet `fate`.
struct Ill {
    handler: Handler,
    fate: Fate,
    left: Arc<AtomicU32>,
}

impl Effects<Effect, Event> for Ill {
    fn run(&mut self, effect: Effect, events: &Events<Event>) {
        let Effect::Write { ticket, mark, write, count_sum } = &effect else { return self.handler.run(effect, events) };
        let books = matches!(**write, Write::Book(_));
        let left = self.left.load(Ordering::SeqCst);
        if !books || left == 0 {
            return self.handler.run(effect, events);
        }
        self.left.store(left - 1, Ordering::SeqCst);
        let (ticket, mark, write, count_sum, fate) = (*ticket, *mark, write.clone(), *count_sum, self.fate);
        let silent = Event::NoAnswer(u64::MAX);
        self.handler.spawn(events, None, Event::Failed { ticket, store: None }, move |held| {
            if fate == Fate::Full {
                return held.failed(ticket, Error::DiskFull);
            }
            let landed = held.on_store(|store| {
                let landed = store.write(mark, &write, count_sum)?;
                assert!(fate != Fate::Dies, "right after the commit");
                Ok(landed)
            });
            assert!(landed.unwrap().is_some());
            silent
        });
    }
}

struct Deck {
    machine: Runtime<State, Event>,
    left: Arc<AtomicU32>,
}

impl Deck {
    fn on(dir: &tempfile::TempDir, fate: Fate, times: u32) -> Deck {
        let left = Arc::new(AtomicU32::new(times));
        let handler = Handler::new(path_in(dir), PendingReplies::default());
        let ill = Ill { handler, fate, left: Arc::clone(&left) };
        Deck { machine: Runtime::start(State::default(), update, work, ill), left }
    }

    /// By the paused clock, which runs only while nobody works: longer than
    /// all the machine waits for, and no time at all when nothing comes.
    async fn until(&self, holds: impl Fn(&State) -> bool) {
        let mut states = self.machine.state();
        let held = tokio::time::timeout(Duration::from_secs(24 * 60 * 60), states.wait_for(|at| holds(&at.value))).await;
        held.expect("it never comes").expect("the machine runs");
    }
}

/// Each way a landed write can go unheard, up to the last try: it is booked
/// once, and not set aside as well.
#[tokio::test(start_paused = true)]
async fn a_write_that_landed_unheard_is_booked_once() {
    for fate in [Fate::Silent, Fate::Dies] {
        let dir = tempfile::tempdir().unwrap();
        let deck = Deck::on(&dir, fate, 1);
        deck.machine.send(Event::Bound { session: session(), at: MADE });
        deck.machine.send(Event::Arrived(Box::new(batch(vec![call("a", AT, 100.0), total(AT, 130.0)]))));
        deck.until(|state| state.contents().is_some_and(|contents| output(contents) > 0.0) && state.status().waiting == 0).await;
        assert_eq!(deck.left.load(Ordering::SeqCst), 0, "{fate:?}");
        let state = deck.machine.state().borrow().value.clone();
        assert_eq!((output(state.contents().unwrap()), state.status().held_back), (130.0, 0), "{fate:?}");
        assert_eq!(output(&Store::open(&path_in(&dir), 9).unwrap().load().unwrap().1), 130.0, "{fate:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_disk_without_room_is_said_and_the_batch_is_booked_once_there_is_some() {
    let dir = tempfile::tempdir().unwrap();
    let deck = Deck::on(&dir, Fate::Full, 20);
    deck.machine.send(Event::Bound { session: session(), at: MADE });
    deck.machine.send(Event::Arrived(Box::new(batch(vec![call("a", AT, 100.0)]))));
    deck.until(|state| state.status().trouble.is_some_and(|trouble| trouble.code == TroubleCode::Full)).await;
    deck.until(|state| state.contents().is_some_and(|contents| output(contents) > 0.0)).await;
    let status = deck.machine.state().borrow().value.status();
    assert_eq!((deck.left.load(Ordering::SeqCst), status.waiting, status.held_back), (0, 0, 0));
}
