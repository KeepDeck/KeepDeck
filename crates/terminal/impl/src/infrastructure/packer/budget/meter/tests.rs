//! How the budget stands and how long: the real machine, on a clock told.

use std::time::Duration;

use keepdeck_lifecycle_api::SessionId;

use super::*;
use crate::domain::packing::{
    update, Effect, Event, Kind, Priority, Reservation, Sender, MAX_RESERVED_BYTES,
};
use crate::infrastructure::packer::budget::Budget;

/// The machine, and the meter told each of its events at the time given.
struct Rig {
    packing: Packing,
    meter: Meter,
    began: Instant,
}

impl Rig {
    fn new() -> Self {
        Self {
            packing: Packing::new(),
            meter: Meter::default(),
            began: Instant::now(),
        }
    }

    fn at(&self, ms: u64) -> Instant {
        self.began + Duration::from_millis(ms)
    }

    fn step(&mut self, ms: u64, event: Event) -> Vec<Effect> {
        let next = update(&self.packing, event);
        if let Some(state) = next.state {
            self.packing = state;
        }
        let wakes = next
            .effects
            .iter()
            .filter(|effect| matches!(effect, Effect::Wake { .. }))
            .count();
        let at = self.at(ms);
        self.meter.observe(at, &self.packing, wakes);
        next.effects
    }

    /// Session `session` asks for `estimate` bytes: its token if granted.
    fn ask(&mut self, ms: u64, session: u64, estimate: u64) -> Option<Reservation> {
        let sender = Sender {
            session: SessionId(session),
            generation: 0,
        };
        let asked = Event::Reserve {
            sender,
            kind: Kind::Write,
            estimate,
            priority: Priority::Background,
        };
        self.step(ms, asked).into_iter().find_map(|effect| match effect {
            Effect::Reserved { reservation, .. } => Some(reservation),
            _ => None,
        })
    }

    fn release(&mut self, ms: u64, reservation: Reservation) {
        self.step(ms, Event::Release { reservation });
    }
}

fn ns(ms: u64) -> u64 {
    ms * 1_000_000
}

/// The time by slots taken, `ms` of it at `taken`, for each pair.
fn by_slots(spent: &[(usize, u64)]) -> [u64; MAX_RESERVATIONS + 1] {
    let mut slots = [0; MAX_RESERVATIONS + 1];
    for (taken, ms) in spent {
        slots[*taken] = ns(*ms);
    }
    slots
}

#[test]
fn a_free_slot_is_told_from_a_barrier_of_bytes_and_of_a_large_job() {
    // A slot is free, and the head's bytes fit not beside those reserved.
    let mut rig = Rig::new();
    let most = rig.ask(0, 1, MAX_RESERVED_BYTES - 10).expect("granted");
    assert_eq!(rig.packing.standing(), Standing::Nobody);
    assert!(rig.ask(0, 2, 11).is_none());
    assert_eq!(rig.packing.standing(), Standing::Bytes);
    rig.release(0, most);
    assert_eq!(rig.packing.standing(), Standing::Woken { next: false }, "no one after it");
    // The head is a job above the whole sum: only an empty budget takes it,
    // and none beside it.
    let mut rig = Rig::new();
    let small = rig.ask(0, 1, 1).expect("granted");
    assert!(rig.ask(0, 2, MAX_RESERVED_BYTES + 1).is_none());
    assert!(rig.ask(0, 3, 1).is_none());
    assert_eq!(rig.packing.standing(), Standing::Large);
    rig.release(0, small);
    assert_eq!(rig.packing.standing(), Standing::Woken { next: false }, "none beside it");
    let large = rig.ask(0, 2, MAX_RESERVED_BYTES + 1).expect("granted alone");
    assert_eq!(rig.packing.standing(), Standing::Large, "the job active is the barrier");
    rig.release(0, large);
    assert_eq!(rig.packing.standing(), Standing::Woken { next: false });
}

#[test]
fn the_next_request_is_said_to_fit_only_when_it_is_granted_after_the_head() {
    // By slots, then by bytes: `held` grants, the head's bytes, the next's.
    let half = MAX_RESERVED_BYTES / 2;
    for (held, bytes, next, fits) in [
        (MAX_RESERVATIONS - 1, 1, 1, false),
        (MAX_RESERVATIONS - 2, 1, 1, true),
        (1, half - 1, half, true),
        (1, half, half, false),
    ] {
        let case = format!("{held} held, {bytes} then {next}");
        let mut rig = Rig::new();
        // One more slot, all the bytes left in it, makes the two wait.
        for session in 0..held as u64 {
            rig.ask(0, session, 1).expect("granted");
        }
        let left = MAX_RESERVED_BYTES - held as u64;
        let last = rig.ask(0, 10, left).expect("granted");
        assert!(rig.ask(0, 11, bytes).is_none(), "{case}");
        assert!(rig.ask(0, 12, next).is_none(), "{case}");
        rig.release(0, last);
        assert_eq!(rig.packing.standing(), Standing::Woken { next: fits }, "{case}");
        assert!(rig.ask(0, 11, bytes).is_some(), "{case}: the head");
        assert_eq!(rig.ask(0, 12, next).is_some(), fits, "{case}: the next");
    }
}

#[test]
fn each_moment_is_counted_once_however_many_wait_and_however_many_events_come() {
    let mut rig = Rig::new();
    let mut held: Vec<_> = (0..MAX_RESERVATIONS as u64)
        .map(|session| rig.ask(0, session, 1).expect("granted"))
        .collect();
    // Two wait 10 ms for a slot: 10 ms, not 20.
    assert!(rig.ask(0, 20, 1).is_none());
    assert!(rig.ask(0, 21, 1).is_none());
    // One slot goes: the head is woken, and takes the last one.
    rig.release(10, held.remove(0));
    // Another goes before it answers: the next fits beside it, and is woken.
    rig.release(13, held.remove(0));
    // The head answers, which wakes no one anew, and the next answers.
    assert!(rig.ask(20, 20, 1).is_some());
    assert!(rig.ask(21, 21, 1).is_some());
    let (first, second) = (rig.at(30), rig.at(35));
    let reading = rig.meter.read(first).expect("events came");
    let share = |entries, spent: &[(usize, u64)]| Share {
        entries,
        slots_ns: by_slots(spent),
        byte_ns: spent
            .iter()
            .map(|(taken, ms)| *taken as u128 * u128::from(ns(*ms)))
            .sum(),
    };
    let all = Totals {
        events: 14,
        wakes: 2,
        shares: [
            share(2, &[(8, 9)]),
            share(1, &[(8, 10)]),
            share(0, &[]),
            share(0, &[]),
            share(2, &[(7, 4)]),
            share(1, &[(6, 7)]),
        ],
    };
    assert_eq!(reading.all, all);
    assert_eq!(reading.step, all, "the first reading's step is all of it");
    assert_eq!((reading.began, reading.from, reading.to), (rig.began, rig.began, first));
    // The next one's step begins where that one ended.
    let next = rig.meter.read(second).expect("events came");
    assert_eq!((next.began, next.from, next.to), (rig.began, first, second));
    assert_eq!(next.step.events, 0);
    assert_eq!(next.step.shares[0], share(0, &[(8, 5)]), "the same standing, not entered anew");
    let sum: u64 = next.all.shares.iter().map(Share::ns).sum();
    assert_eq!(sum, ns(35), "the standings add up to the window");
}

#[test]
fn the_budget_s_window_begins_at_its_first_event() {
    let budget = Budget::default();
    assert!(budget.reading().is_none());
    let sender = Sender {
        session: SessionId(1),
        generation: 0,
    };
    let held = budget
        .reserve(sender, Kind::Write, 1, Priority::Background)
        .expect("granted");
    budget.release(held);
    let reading = budget.reading().expect("events came");
    assert_eq!(reading.all.events, 2);
    let sum: u64 = reading.all.shares.iter().map(Share::ns).sum();
    assert_eq!(sum, nanos(reading.began, reading.to), "all of the window, once");
}
