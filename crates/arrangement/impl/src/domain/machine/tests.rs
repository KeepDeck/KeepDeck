//! The arrangement's rules on plain `update` and `work`, one test per rule.

use super::*;
use crate::domain::chrome::Padding;

const REFERENCE: Reference = Reference {
    width: 800.0,
    height: 500.0,
};

/// A chrome told apart from another by its `gap`.
fn chrome(gap: f64) -> Chrome {
    Chrome {
        gap,
        padding: Padding {
            top: 0.0,
            right: 6.0,
            bottom: 6.0,
            left: 6.0,
        },
        header: 28.0,
        border: 1.0,
        tray_row: 30.0,
        dock: 341.0,
    }
}

/// The state `event` leaves `state` in.
fn after(state: &State, event: Event) -> State {
    let next = update(state, event);
    assert_eq!(next.effects, [], "the machine asks for nothing");
    next.state.unwrap_or_else(|| state.clone())
}

/// The machine, having taken `chrome` in the message numbered `n`.
fn fed(n: u64, chrome: Chrome) -> State {
    after(&State::new(REFERENCE), Event::Chrome { n, chrome })
}

#[test]
fn a_new_machine_holds_its_reference_and_no_chrome() {
    let state = State::new(REFERENCE);
    assert_eq!(state.reference, REFERENCE);
    assert_eq!(state.chrome, None);
    assert_eq!(state.seen, 0);
}

#[test]
fn a_chrome_is_taken_with_its_number() {
    let state = fed(1, chrome(6.0));
    assert_eq!(state.chrome, Some(chrome(6.0)));
    assert_eq!(state.seen, 1);
    assert_eq!(
        Snapshot::of(&state),
        Snapshot { seen: 1 },
        "the page hears it"
    );
    assert_eq!(state.reference, REFERENCE, "the reference stays");
}

#[test]
fn a_higher_number_replaces_the_chrome() {
    let state = after(
        &fed(1, chrome(6.0)),
        Event::Chrome {
            n: 3,
            chrome: chrome(8.0),
        },
    );
    assert_eq!(state.chrome, Some(chrome(8.0)));
    assert_eq!(state.seen, 3);
}

#[test]
fn a_lower_or_equal_number_changes_nothing() {
    let state = fed(2, chrome(6.0));
    for n in [1, 2] {
        let next = update(
            &state,
            Event::Chrome {
                n,
                chrome: chrome(8.0),
            },
        );
        assert_eq!(
            (next.state, next.effects),
            (None, vec![]),
            "message {n} after 2"
        );
    }
}

#[test]
fn no_state_needs_anything_done() {
    for state in [State::new(REFERENCE), fed(1, chrome(6.0))] {
        assert_eq!(work(&state), Owed::nothing(), "{state:?}");
    }
}
