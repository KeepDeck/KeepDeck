//! The overload's wait: it starts with the overload, passes into overdue
//! with no progress, and starts anew with each progress. Output is no
//! progress, and a wait that passed before the last progress counts for
//! nothing.

use keepdeck_fsm::{Next, Owed};

use super::*;

/// `event` told to `state`, which takes what it moves to: the effects it
/// asks for.
fn step(state: &mut Overload, event: Event) -> Vec<Effect> {
    let Next { state: next, effects } = update(state, event);
    if let Some(next) = next {
        *state = next;
    }
    effects
}

/// What changes nothing and asks for nothing.
fn unchanged() -> Next<Overload, Effect> {
    Next {
        state: None,
        effects: Vec::new(),
    }
}

#[test]
fn an_overload_is_overdue_once_its_wait_passes_with_no_progress() {
    let mut overload = Overload::default();
    assert!(!overload.overdue());
    assert_eq!(work(&overload), Owed::nothing(), "no overload, no timer");
    assert!(step(&mut overload, Event::Over).is_empty());
    assert!(!overload.overdue(), "the wait has only begun");
    assert_eq!(
        work(&overload),
        Owed::nothing().after(OVERLOAD_WAIT, Event::Passed { wait: 0 })
    );
    // Output finds the bodies over again: no progress, the wait goes on.
    assert_eq!(update(&overload, Event::Over), unchanged());
    assert_eq!(step(&mut overload, Event::Passed { wait: 0 }), [Effect::Look]);
    assert!(overload.overdue());
    assert_eq!(work(&overload), Owed::nothing(), "no timer while overdue");
    assert_eq!(update(&overload, Event::Over), unchanged(), "still overdue");
}

#[test]
fn progress_gives_the_overload_a_wait_anew_and_the_one_before_passes_for_nothing() {
    let mut overload = Overload::default();
    step(&mut overload, Event::Over);
    step(&mut overload, Event::Passed { wait: 0 });
    assert!(overload.overdue());
    assert!(step(&mut overload, Event::Progress).is_empty());
    assert!(!overload.overdue(), "progress ends the overdue");
    assert_eq!(
        work(&overload),
        Owed::nothing().after(OVERLOAD_WAIT, Event::Passed { wait: 1 })
    );
    assert_eq!(
        update(&overload, Event::Passed { wait: 0 }),
        unchanged(),
        "the wait before the progress"
    );
    // Progress before its wait passes gives it one more.
    assert!(step(&mut overload, Event::Progress).is_empty());
    assert_eq!(update(&overload, Event::Passed { wait: 1 }), unchanged());
    assert_eq!(step(&mut overload, Event::Passed { wait: 2 }), [Effect::Look]);
    assert!(overload.overdue());
}

#[test]
fn back_within_the_allowance_the_overload_ends_and_the_next_waits_its_own() {
    let mut overload = Overload::default();
    step(&mut overload, Event::Over);
    step(&mut overload, Event::Passed { wait: 0 });
    assert!(step(&mut overload, Event::Within).is_empty());
    assert!(!overload.overdue());
    assert_eq!(work(&overload), Owed::nothing());
    assert_eq!(update(&overload, Event::Passed { wait: 0 }), unchanged());
    step(&mut overload, Event::Over);
    assert!(!overload.overdue(), "a new overload waits again");
    assert_eq!(
        work(&overload),
        Owed::nothing().after(OVERLOAD_WAIT, Event::Passed { wait: 1 })
    );
}

#[test]
fn with_no_overload_progress_a_passed_wait_or_the_window_within_change_nothing() {
    let overload = Overload::default();
    for event in [
        Event::Progress,
        Event::Within,
        Event::Passed { wait: 0 },
    ] {
        assert_eq!(update(&overload, event), unchanged(), "{event:?}");
    }
}
