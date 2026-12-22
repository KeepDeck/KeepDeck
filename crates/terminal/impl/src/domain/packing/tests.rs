//! The room of the shared budget, at its bounds, and who is let into it.

use std::collections::BTreeSet;

use super::*;

const EMPTY: Load = Load { slots: 0, bytes: 0 };

/// The machine, each step of it checked: the limits hold, whoever may be
/// granted now was woken, and no one is woken twice before it answers.
#[derive(Default)]
struct Rig {
    state: Packing,
    held: BTreeMap<u64, Reservation>,
    /// Those woken who did not answer yet.
    woken: BTreeSet<u64>,
}

fn sender(session: u64) -> Sender {
    Sender {
        session: SessionId(session),
        generation: 0,
    }
}

impl Rig {
    /// Every slot taken, by the sessions from 0 on, a byte each.
    fn full() -> Self {
        let mut rig = Self::default();
        for session in 0..MAX_RESERVATIONS as u64 {
            assert!(rig.ask(session, 1).0, "a free slot");
        }
        rig
    }

    /// The effects of `event`, `by` its session: whether it was granted, and
    /// the sessions woken, in order.
    fn step(&mut self, by: Option<u64>, event: Event) -> (bool, Vec<u64>) {
        if let Some(by) = by {
            self.woken.remove(&by);
        }
        let (mut granted, mut woken) = (false, Vec::new());
        for effect in tell(&mut self.state, event) {
            match effect {
                Effect::Reserved {
                    sender,
                    reservation,
                    ..
                } => {
                    assert_eq!(Some(sender.session.0), by, "granted to the one who asked");
                    self.held.insert(sender.session.0, reservation);
                    granted = true;
                }
                Effect::Wake { sender, .. } => {
                    let session = sender.session.0;
                    assert!(self.woken.insert(session), "{session} woken twice");
                    woken.push(session);
                }
                Effect::Waiting { .. } => {}
            }
        }
        let load = self.state.load();
        assert!(load.slots <= MAX_RESERVATIONS);
        assert!(load.bytes <= MAX_RESERVED_BYTES || load.slots == 1);
        let admissible = self.state.admissible();
        assert!(
            self.state
                .waiting
                .in_order()
                .take(admissible)
                .all(|wait| self.woken.contains(&wait.sender.session.0)),
            "whoever fits was woken"
        );
        (granted, woken)
    }

    fn ask_as(
        &mut self,
        session: u64,
        estimate: u64,
        kind: Kind,
        priority: Priority,
    ) -> (bool, Vec<u64>) {
        let asked = Event::Reserve {
            sender: sender(session),
            kind,
            estimate,
            priority,
        };
        self.step(Some(session), asked)
    }

    fn ask(&mut self, session: u64, estimate: u64) -> (bool, Vec<u64>) {
        self.ask_as(session, estimate, Kind::Write, Priority::Background)
    }

    /// A visible read asked for.
    fn show(&mut self, session: u64, estimate: u64) -> (bool, Vec<u64>) {
        self.ask_as(session, estimate, Kind::Read, Priority::Visible)
    }

    /// `sessions` ask for `estimate` bytes each, and all wait.
    fn wait(&mut self, sessions: impl IntoIterator<Item = u64>, estimate: u64) {
        for session in sessions {
            assert_eq!(self.ask(session, estimate), (false, vec![]), "{session} waits");
        }
    }

    fn release(&mut self, session: u64) -> Vec<u64> {
        let reservation = self.held.remove(&session).expect("held");
        self.step(None, Event::Release { reservation }).1
    }
}

const GRANTED: (bool, Vec<u64>) = (true, Vec::new());
const REFUSED: (bool, Vec<u64>) = (false, Vec::new());

#[test]
fn room_ends_at_the_last_slot_and_the_last_byte() {
    let last_slot = Load {
        slots: MAX_RESERVATIONS - 1,
        bytes: 7,
    };
    let full = last_slot.with(1).expect("the last slot is free");
    assert_eq!(
        full,
        Load {
            slots: MAX_RESERVATIONS,
            bytes: 8,
        }
    );
    assert_eq!(full.with(0), None, "no slot, however little is asked");
    let one = EMPTY.with(1).expect("an empty budget");
    assert!(one.with(MAX_RESERVED_BYTES - 1).is_some(), "the last byte");
    assert_eq!(one.with(MAX_RESERVED_BYTES), None, "one byte over");
}

#[test]
fn a_job_above_the_whole_sum_fits_alone_and_nothing_beside_it() {
    let large = MAX_RESERVED_BYTES + 1;
    let alone = EMPTY.with(large).expect("an empty budget takes any size");
    assert_eq!(alone.with(0), None, "nothing beside it");
    let one = EMPTY.with(1).expect("an empty budget");
    assert_eq!(one.with(large), None, "not beside another");
    // A sum past what is counted is no room, not a small sum.
    let most = EMPTY.with(u64::MAX).expect("an empty budget takes any size");
    assert_eq!(most.with(1), None);
    assert_eq!(one.with(u64::MAX), None);
}

#[test]
fn requests_are_granted_one_after_another_as_the_load_counts_them_in() {
    let half = MAX_RESERVED_BYTES / 2;
    for estimates in [
        vec![1; MAX_RESERVATIONS + 1],
        vec![half, half, 1],
        vec![half, half + 1],
        vec![MAX_RESERVED_BYTES + 1, 1],
        vec![1, u64::MAX],
    ] {
        let mut rig = Rig::default();
        let mut load = Some(rig.state.load());
        for (session, estimate) in estimates.iter().enumerate() {
            load = load.and_then(|load| load.with(*estimate));
            let (granted, _) = rig.ask(session as u64, *estimate);
            assert_eq!(granted, load.is_some(), "{estimates:?}, the request {session}");
            if let Some(load) = load {
                assert_eq!(rig.state.load(), load, "{estimates:?}, the request {session}");
            }
        }
        assert_eq!(load, None, "{estimates:?}: the last one waits");
    }
}

#[test]
fn everyone_who_fits_is_woken_and_an_answer_out_of_order_takes_no_place_ahead() {
    let mut rig = Rig::full();
    rig.wait([10, 11, 12], 1);
    assert_eq!(rig.release(0), [10]);
    assert_eq!(rig.release(1), [11], "the first is not woken again");
    // The last asks first: both places are of those ahead of it.
    assert_eq!(rig.ask(12, 1), REFUSED);
    // The second answers before the first, which still has its place.
    assert_eq!(rig.ask(11, 1), GRANTED);
    assert_eq!(rig.ask(12, 1), REFUSED);
    assert_eq!(rig.ask(10, 1), GRANTED);
    assert_eq!(rig.release(2), [12]);
    assert_eq!(rig.ask(12, 1), GRANTED);
}

#[test]
fn a_silent_head_keeps_its_own_place_and_no_other() {
    let mut rig = Rig::full();
    rig.wait([10, 11], 1);
    assert_eq!(rig.release(0), [10]);
    assert_eq!(rig.release(1), [11]);
    // The second goes on, asking again as it is done, while the first says
    // nothing.
    for _ in 0..3 {
        assert_eq!(rig.ask(11, 1), GRANTED);
        assert!(rig.release(11).is_empty(), "the first is not woken again");
    }
    assert_eq!(rig.ask(10, 1), GRANTED, "its place was kept");
}

#[test]
fn as_many_are_woken_as_there_are_slots_however_many_wait() {
    let mut rig = Rig::full();
    rig.wait(10..110, 1);
    for session in 0..MAX_RESERVATIONS as u64 {
        assert_eq!(rig.release(session), [10 + session]);
    }
    assert_eq!(rig.state.load(), EMPTY, "a wake reserves nothing");
    assert_eq!(rig.ask(10 + MAX_RESERVATIONS as u64, 1), REFUSED);
}

#[test]
fn an_estimate_changed_ahead_moves_who_fits_behind_it() {
    // The head asks for more than it was woken for: the one behind it, woken
    // too, no longer fits, and keeps its place until it does.
    let mut rig = Rig::default();
    assert_eq!(rig.ask(0, MAX_RESERVED_BYTES), GRANTED);
    rig.wait([10], 4);
    rig.wait([11], MAX_RESERVED_BYTES - 4);
    rig.wait([12], 1);
    assert_eq!(rig.release(0), [10, 11], "up to the last byte, and no further");
    assert_eq!(rig.ask(10, 5), GRANTED);
    assert_eq!(rig.ask(11, MAX_RESERVED_BYTES - 4), REFUSED);
    assert_eq!(rig.ask(12, 1), REFUSED, "not past the one ahead, though it fits alone");
    assert_eq!(rig.release(10), [11, 12]);
    // The head asks for less: it is granted, and the next is woken.
    let mut rig = Rig::default();
    assert_eq!(rig.ask(0, MAX_RESERVED_BYTES - 5), GRANTED);
    rig.wait([10], 10);
    rig.wait([11], 2);
    assert_eq!(rig.ask(10, 3), (true, vec![11]));
    assert_eq!(rig.ask(11, 2), GRANTED);
}

#[test]
fn a_large_job_waits_for_an_empty_budget_and_none_pass_it() {
    let large = MAX_RESERVED_BYTES + 1;
    // At the head: woken once nothing is active, alone.
    let mut rig = Rig::default();
    assert_eq!(rig.ask(0, 1), GRANTED);
    rig.wait([10], large);
    rig.wait([11], 1);
    assert_eq!(rig.release(0), [10]);
    assert_eq!(rig.ask(11, 1), REFUSED, "the empty budget is the large job's");
    assert_eq!(rig.ask(10, large), GRANTED);
    assert_eq!(rig.ask(11, 1), REFUSED);
    assert_eq!(rig.release(10), [11]);
    // Behind another that has not answered: not woken, and not granted.
    let mut rig = Rig::default();
    assert_eq!(rig.ask(0, MAX_RESERVED_BYTES), GRANTED);
    rig.wait([10], 1);
    rig.wait([11], large);
    rig.wait([12], 1);
    assert_eq!(rig.release(0), [10]);
    assert_eq!(rig.ask(11, large), REFUSED, "nothing is active, but one is ahead");
    assert_eq!(rig.ask(10, 1), GRANTED);
    assert_eq!(rig.release(10), [11]);
}

#[test]
fn a_visible_read_is_ahead_of_a_background_request_woken_before_it() {
    let mut rig = Rig::full();
    rig.wait([10], 1);
    assert_eq!(rig.release(0), [10]);
    assert_eq!(rig.show(20, 1), GRANTED, "the read takes the place");
    assert_eq!(rig.ask(10, 1), REFUSED);
    // The next slot is the next read's too, then the request's, which kept
    // its place in its class.
    rig.wait([11], 1);
    assert_eq!(rig.show(21, 1), REFUSED);
    assert_eq!(rig.release(1), [21]);
    assert_eq!(rig.ask(10, 1), REFUSED);
    assert_eq!(rig.release(2), [10]);
    assert_eq!(rig.ask(10, 1), GRANTED, "beside the read, not answered yet");
    assert_eq!(rig.show(21, 1), GRANTED);
}

/// A person comes to wait for a read that waits already, behind a write woken
/// and yet to answer: the read's one request goes ahead and takes the place.
#[test]
fn a_waiting_read_made_visible_goes_ahead_of_the_write_woken_before_it() {
    let mut rig = Rig::full();
    rig.wait([10], 1);
    let read = rig.ask_as(20, 1, Kind::Read, Priority::Background);
    assert_eq!(read, REFUSED);
    assert!(rig.state.is_waiting_kind(sender(20), Kind::Read));
    assert_eq!(rig.release(0), [10], "the write is ahead of the read");
    assert_eq!(rig.show(20, 1), GRANTED);
    assert!(!rig.state.is_waiting(sender(20)), "nothing of it waits on");
    // The write is refused, waits on and is woken again for the next place.
    assert_eq!(rig.ask(10, 1), REFUSED);
    assert!(rig.state.is_waiting_kind(sender(10), Kind::Write));
    assert_eq!(rig.release(20), [10]);
    assert_eq!(rig.ask(10, 1), GRANTED);
    assert!(rig.release(1).is_empty(), "no one is left to wake");
}

#[test]
fn a_place_given_up_goes_to_the_next_in_the_queue() {
    let mut rig = Rig::full();
    rig.wait([10, 11, 12, 13], 1);
    assert_eq!(rig.release(0), [10]);
    let withdrawn = Event::Withdraw {
        sender: sender(10),
        kind: Kind::Write,
    };
    assert_eq!(rig.step(Some(10), withdrawn), (false, vec![11]));
    // One not woken leaves: no one is woken for it.
    let gone = |session| Event::Gone {
        sender: sender(session),
    };
    assert_eq!(rig.step(Some(12), gone(12)), REFUSED);
    assert_eq!(rig.step(Some(11), gone(11)), (false, vec![13]));
    assert_eq!(rig.ask(13, 1), GRANTED);
}

/// Session 9's request of `kind` for `bytes`, in the background.
fn asked(kind: Kind, bytes: u64) -> Event {
    Event::Reserve {
        sender: sender(9),
        kind,
        estimate: bytes,
        priority: Priority::Background,
    }
}

/// `event` told to `state`: its effects.
fn tell(state: &mut Packing, event: Event) -> Vec<Effect> {
    let next = update(state, event);
    if let Some(next) = next.state {
        *state = next;
    }
    next.effects
}

/// The wake of session 9's request of `kind`.
fn wake(kind: Kind) -> Effect {
    Effect::Wake {
        sender: sender(9),
        kind,
    }
}

/// The one grant `effects` hold, session 9's: its kind and its bytes.
fn granted(effects: Vec<Effect>) -> (Kind, u64) {
    match effects[..] {
        [Effect::Reserved {
            sender: to,
            kind,
            bytes,
            ..
        }] if to == sender(9) => (kind, bytes),
        _ => panic!("one grant of session 9's, not {effects:?}"),
    }
}

/// Session 9 packs a block and writes another at once: each request has its
/// own place, its own wake and its own reservation.
#[test]
fn two_kinds_of_one_session_are_two_requests() {
    // Room for both: both are woken, and the second may answer first.
    let mut rig = Rig::default();
    assert_eq!(rig.ask(0, MAX_RESERVED_BYTES), GRANTED);
    let all = Event::Release {
        reservation: rig.held[&0],
    };
    let mut state = rig.state;
    tell(&mut state, asked(Kind::Packing, 1));
    tell(&mut state, asked(Kind::Write, 2));
    assert_eq!(tell(&mut state, all), [wake(Kind::Packing), wake(Kind::Write)]);
    assert_eq!(granted(tell(&mut state, asked(Kind::Write, 2))), (Kind::Write, 2));
    assert_eq!(granted(tell(&mut state, asked(Kind::Packing, 1))), (Kind::Packing, 1));
    assert_eq!(state.load(), Load { slots: 2, bytes: 3 });

    // One byte let go, room for the first alone: the second is refused by
    // its own size, not let in by the first's.
    let mut rig = Rig::default();
    assert_eq!(rig.ask(0, MAX_RESERVED_BYTES - 1), GRANTED);
    assert_eq!(rig.ask(1, 1), GRANTED);
    let (most, one) = (rig.held[&0], rig.held[&1]);
    let mut state = rig.state;
    tell(&mut state, asked(Kind::Packing, 1));
    tell(&mut state, asked(Kind::Write, 2));
    let one = Event::Release { reservation: one };
    assert_eq!(tell(&mut state, one), [wake(Kind::Packing)]);
    assert_eq!(tell(&mut state, asked(Kind::Write, 2)), [], "refused, and waits on");
    assert_eq!(state.used_bytes(), MAX_RESERVED_BYTES - 1);
    assert_eq!(granted(tell(&mut state, asked(Kind::Packing, 1))), (Kind::Packing, 1));
    assert_eq!(state.used_bytes(), MAX_RESERVED_BYTES);
    let most = Event::Release { reservation: most };
    assert_eq!(tell(&mut state, most), [wake(Kind::Write)]);
}

/// Session 9 gives its write up, whichever it asked for first: its packing
/// waits on, and is the only one woken and granted. Gone, it leaves none.
#[test]
fn a_kind_given_up_leaves_the_sessions_other_request_waiting() {
    for kinds in [[Kind::Packing, Kind::Write], [Kind::Write, Kind::Packing]] {
        let mut rig = Rig::default();
        assert_eq!(rig.ask(0, MAX_RESERVED_BYTES), GRANTED);
        let all = Event::Release {
            reservation: rig.held[&0],
        };
        let mut state = rig.state;
        for kind in kinds {
            tell(&mut state, asked(kind, 1));
        }
        let mut closed = state.clone();

        let withdrawn = Event::Withdraw {
            sender: sender(9),
            kind: Kind::Write,
        };
        assert_eq!(tell(&mut state, withdrawn), [], "{kinds:?}: no room yet");
        assert!(!state.is_waiting_kind(sender(9), Kind::Write), "{kinds:?}");
        assert!(state.is_waiting_kind(sender(9), Kind::Packing), "{kinds:?}");
        // There is room for both now.
        assert_eq!(tell(&mut state, all), [wake(Kind::Packing)], "{kinds:?}");
        let packing = tell(&mut state, asked(Kind::Packing, 1));
        assert_eq!(granted(packing), (Kind::Packing, 1), "{kinds:?}");
        assert_eq!(state.load(), Load { slots: 1, bytes: 1 }, "{kinds:?}");

        let gone = Event::Gone { sender: sender(9) };
        assert_eq!(tell(&mut closed, gone), [], "{kinds:?}");
        assert_eq!(tell(&mut closed, all), [], "{kinds:?}: no one is left");
    }
}
