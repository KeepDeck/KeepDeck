//! The arrangement's rules on plain `update` and `work`, one test per rule.

use super::*;
use crate::domain::chrome::Padding;
use keepdeck_terminal_api::CellMetrics;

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
        strip: 58.0,
        bar: 30.0,
    }
}

/// A display's cell told apart from another by its `width`.
fn cell(width: u32) -> CellFacts {
    CellFacts {
        cell: CellMetrics { width, height: 32 },
        scale: 2.0,
        track: 0.0,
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
fn a_new_machine_holds_its_reference_and_no_chrome_nor_cell() {
    let state = State::new(REFERENCE);
    assert_eq!(state.reference, REFERENCE);
    assert_eq!(state.chrome, None);
    assert_eq!(state.cell, None);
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
fn a_cell_the_display_tells_is_taken_and_another_replaces_it() {
    let state = after(&State::new(REFERENCE), Event::Cell(cell(16)));
    assert_eq!(state.cell, Some(cell(16)));
    let state = after(&state, Event::Cell(cell(18)));
    assert_eq!(state.cell, Some(cell(18)), "the last one told");
    assert_eq!(state.reference, REFERENCE, "the reference stays");
}

#[test]
fn the_same_cell_again_changes_nothing() {
    let state = after(&State::new(REFERENCE), Event::Cell(cell(16)));
    let next = update(&state, Event::Cell(cell(16)));
    assert_eq!((next.state, next.effects), (None, vec![]));
}

#[test]
fn a_cell_is_no_message_of_the_page_s_and_moves_no_number() {
    let state = after(&fed(2, chrome(6.0)), Event::Cell(cell(16)));
    assert_eq!(state.seen, 2, "seen stays where the page's message left it");
    assert_eq!(
        Snapshot::of(&state),
        Snapshot { seen: 2 },
        "the page hears the same number"
    );
    let state = after(
        &state,
        Event::Chrome {
            n: 3,
            chrome: chrome(8.0),
        },
    );
    assert_eq!(
        (state.chrome, state.seen),
        (Some(chrome(8.0)), 3),
        "the page's next message is the next number still"
    );
}

#[test]
fn the_chrome_and_the_cell_are_taken_each_on_its_own() {
    let celled = after(&State::new(REFERENCE), Event::Cell(cell(16)));
    let both = after(
        &celled,
        Event::Chrome {
            n: 1,
            chrome: chrome(6.0),
        },
    );
    assert_eq!(both.cell, Some(cell(16)), "a chrome leaves the cell");
    assert_eq!(both.chrome, Some(chrome(6.0)));

    let both = after(&fed(1, chrome(6.0)), Event::Cell(cell(16)));
    assert_eq!(both.chrome, Some(chrome(6.0)), "a cell leaves the chrome");
    assert_eq!(both.cell, Some(cell(16)));
}

#[test]
fn no_state_needs_anything_done() {
    let celled = after(&fed(1, chrome(6.0)), Event::Cell(cell(16)));
    for state in [State::new(REFERENCE), fed(1, chrome(6.0)), celled] {
        assert_eq!(work(&state), Owed::nothing(), "{state:?}");
    }
}
