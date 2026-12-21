//! The overload's wait: it starts with the overload, passes into overdue
//! with no progress, and starts anew with each progress. Output is no
//! progress, and a wait that passed before the last progress counts for
//! nothing. And the hold of the output: what begins it, what ends it, and
//! what alone lets one that got nowhere begin again.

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

/// The timer of the hold's wait `number`, and no other.
fn holding(number: u64) -> Owed<Effect, Event> {
    Owed::nothing().after(HOLD_WAIT, Event::Stalled { wait: number })
}

#[test]
fn output_is_held_when_crowded_until_drained_or_hindered() {
    let mut overload = Overload::default();
    // An overload alone holds nothing: whether writing may go on is not told.
    step(&mut overload, Event::Over);
    assert!(!overload.held());
    step(&mut overload, Event::Within);
    for (number, end) in [(1, Event::Drained), (2, Event::Hindered)] {
        assert!(step(&mut overload, Event::Crowded).is_empty());
        assert!(overload.held());
        assert_eq!(work(&overload), holding(number), "a wait of its own");
        assert_eq!(update(&overload, Event::Crowded), unchanged(), "held already");
        assert!(step(&mut overload, end).is_empty());
        assert!(!overload.held(), "{end:?}");
        assert_eq!(work(&overload), Owed::nothing());
        assert_eq!(update(&overload, end), unchanged());
        assert_eq!(update(&overload, Event::Stalled { wait: number }), unchanged());
    }
}

#[test]
fn only_a_body_let_go_of_gives_the_hold_a_wait_anew() {
    let mut overload = Overload::default();
    step(&mut overload, Event::Crowded);
    // Packing is progress on the overload, and none for the hold.
    step(&mut overload, Event::Over);
    step(&mut overload, Event::Progress);
    assert_eq!(
        work(&overload),
        Owed::nothing()
            .after(OVERLOAD_WAIT, Event::Passed { wait: 2 })
            .after(HOLD_WAIT, Event::Stalled { wait: 0 })
    );
    // A body let go of is progress for both.
    assert!(step(&mut overload, Event::Released).is_empty());
    assert!(overload.held());
    assert_eq!(
        work(&overload),
        Owed::nothing()
            .after(OVERLOAD_WAIT, Event::Passed { wait: 3 })
            .after(HOLD_WAIT, Event::Stalled { wait: 4 })
    );
    assert_eq!(
        update(&overload, Event::Stalled { wait: 0 }),
        unchanged(),
        "the wait before the release"
    );
}

#[test]
fn a_hold_that_got_nowhere_is_not_begun_again_before_a_body_is_let_go_of() {
    let mut overload = Overload::default();
    step(&mut overload, Event::Crowded);
    assert!(step(&mut overload, Event::Stalled { wait: 0 }).is_empty());
    assert!(!overload.held(), "let in by the timer alone");
    assert_eq!(work(&overload), Owed::nothing());
    for event in [
        Event::Over,
        Event::Progress,
        Event::Within,
        Event::Drained,
        Event::Hindered,
        Event::Stalled { wait: 0 },
        Event::Crowded,
    ] {
        step(&mut overload, event);
        step(&mut overload, Event::Crowded);
        assert!(!overload.held(), "{event:?}");
    }
    step(&mut overload, Event::Released);
    assert!(!overload.held(), "a release holds nothing itself");
    step(&mut overload, Event::Crowded);
    assert!(overload.held());
}

#[test]
fn a_release_with_nothing_waiting_or_held_changes_nothing() {
    assert_eq!(update(&Overload::default(), Event::Released), unchanged());
}
