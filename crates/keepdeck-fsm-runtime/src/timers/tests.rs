//! The runtime's timer rules, on explicit instants: no sleeping.

use std::time::{Duration, Instant};

use keepdeck_fsm::Owed;

use super::Timers;

const SECOND: Duration = Duration::from_secs(1);
const HALF: Duration = Duration::from_millis(500);

/// Timers owing `u8` events; the machines run this way owe no effect.
fn timers() -> Timers<u8> {
    Timers::default()
}

fn after(delay: Duration, event: u8) -> Owed<(), u8> {
    nothing().after(delay, event)
}

fn nothing() -> Owed<(), u8> {
    Owed::nothing()
}

#[test]
fn a_timer_counts_from_when_it_is_first_owed() {
    let start = Instant::now();
    let mut timers = timers();
    timers.owe(after(SECOND, 1), start);
    assert_eq!(timers.next(), Some(start + SECOND));
    assert_eq!(
        timers.due(start + SECOND - HALF),
        None,
        "not before its time"
    );
    assert_eq!(timers.due(start + SECOND), Some(1));
}

#[test]
fn a_timer_owed_again_goes_on_and_is_not_restarted() {
    let start = Instant::now();
    let mut timers = timers();
    timers.owe(after(SECOND, 1), start);
    timers.owe(after(SECOND, 1), start + HALF);
    assert_eq!(
        timers.next(),
        Some(start + SECOND),
        "the same timer goes on"
    );
    assert_eq!(timers.due(start + SECOND), Some(1));
}

#[test]
fn a_new_timer_counts_from_now_beside_one_that_goes_on() {
    let start = Instant::now();
    let mut timers = timers();
    timers.owe(after(SECOND, 1), start);
    timers.owe(after(SECOND, 1).after(SECOND, 2), start + HALF);
    assert_eq!(timers.due(start + SECOND), Some(1));
    assert_eq!(
        timers.due(start + SECOND),
        None,
        "the new one counts from its owing"
    );
    assert_eq!(timers.due(start + SECOND + HALF), Some(2));
}

#[test]
fn another_delay_or_another_event_is_another_timer() {
    let start = Instant::now();
    let mut timers = timers();
    timers.owe(after(SECOND, 1), start);
    timers.owe(after(2 * SECOND, 1), start + HALF);
    assert_eq!(
        timers.next(),
        Some(start + HALF + 2 * SECOND),
        "another delay: restarted"
    );
    timers.owe(after(2 * SECOND, 2), start + SECOND);
    assert_eq!(
        timers.next(),
        Some(start + 3 * SECOND),
        "another event: restarted"
    );
}

#[test]
fn a_timer_no_longer_owed_is_dropped() {
    let start = Instant::now();
    let mut timers = timers();
    timers.owe(after(SECOND, 1).after(2 * SECOND, 2), start);
    timers.owe(after(2 * SECOND, 2), start + HALF);
    assert_eq!(timers.due(start + 3 * SECOND), Some(2));
    assert_eq!(
        timers.due(start + 3 * SECOND),
        None,
        "the dropped one never comes"
    );
    timers.owe(nothing(), start + 3 * SECOND);
    assert_eq!(timers.next(), None);
}

#[test]
fn due_timers_come_soonest_first() {
    let start = Instant::now();
    let mut timers = timers();
    timers.owe(
        after(2 * SECOND, 1).after(SECOND, 2).after(3 * SECOND, 3),
        start,
    );
    let late = start + 4 * SECOND;
    assert_eq!(timers.due(late), Some(2));
    assert_eq!(timers.due(late), Some(1));
    assert_eq!(timers.due(late), Some(3));
    assert_eq!(timers.due(late), None);
}

#[test]
fn a_timer_that_fired_does_not_fire_again_while_it_stays_owed() {
    let start = Instant::now();
    let mut timers = timers();
    timers.owe(after(SECOND, 1), start);
    assert_eq!(timers.due(start + SECOND), Some(1));
    timers.owe(after(SECOND, 1), start + SECOND);
    assert_eq!(timers.next(), None, "fired, still owed: never again");
    assert_eq!(timers.due(start + 5 * SECOND), None);
    // Dropped, then owed again: a new timer.
    timers.owe(nothing(), start + 5 * SECOND);
    timers.owe(after(SECOND, 1), start + 5 * SECOND);
    assert_eq!(timers.due(start + 6 * SECOND), Some(1));
}

#[test]
fn work_to_run_is_not_taken() {
    let start = Instant::now();
    let mut timers = timers();
    timers.owe(nothing().run(()), start);
    assert_eq!(timers.next(), None);
}
