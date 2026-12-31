//! The arrangement's rules on plain `update` and `work`, one test per rule.
//! A test that changes one team's row looks at the others too: they stay.

use std::collections::BTreeMap;

use super::*;
use crate::domain::chrome::Padding;
use crate::domain::frame::{changed, lay, Between, FrameAsk, StageView};
use crate::domain::gesture::corner::{CornerAsk, CornerBy};
use crate::domain::gesture::tests::{holding, lead_and_others, team as team_1, FIVE, WIDE};
use crate::domain::lead::lead_others;
use crate::domain::offers::{Offer, Offers};
use crate::domain::shape::tests::{focused, leaf, split};
use crate::domain::shape::{Axis, Change, Kept, Tree};
use crate::domain::tile::tests::{CELL, CHROME};
use crate::domain::zones::tests::{ask as zones_ask, LEAST_STAGE};
use crate::domain::zones::{zones, Lands};
use keepdeck_fsm::Work;
use keepdeck_terminal_api::{CellMetrics, StageArea};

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

/// The state `event` leaves `state` in, and what it asks for.
fn stepped(state: &State, event: Event) -> (State, Vec<Effect>) {
    let next = update(state, event);
    (next.state.unwrap_or_else(|| state.clone()), next.effects)
}

/// The machine, having taken `chrome` in the message numbered `n`.
fn fed(n: u64, chrome: Chrome) -> State {
    after(&State::new(REFERENCE), Event::Chrome { n, chrome })
}

const A: &str = "team-a";
const B: &str = "team-b";
const C: &str = "team-c";

fn team(name: &str) -> TeamId {
    TeamId(name.into())
}

fn panes(ids: &[u64]) -> Vec<PaneId> {
    ids.iter().copied().map(PaneId).collect()
}

/// The members `ids`, in this order, the first the lead.
fn members(ids: &[u64]) -> Vec<Member> {
    ids.iter()
        .enumerate()
        .map(|(at, &id)| Member {
            pane: PaneId(id),
            lead: at == 0,
        })
        .collect()
}

fn roster(name: &str, ids: &[u64]) -> Roster {
    Roster {
        team: team(name),
        members: members(ids),
    }
}

/// The deck as it `loaded`, of `rosters`, in the message numbered `n`.
fn deck(n: u64, loaded: Load, rosters: &[Roster]) -> Event {
    Event::Deck {
        n,
        loaded,
        rosters: rosters.to_vec(),
    }
}

/// The arrangement the person made of `lead` and `others`: the lead on the
/// left at 3 to 2, the others in a column on the right, each weighing 1.
fn lead_and(lead: u64, others: &[u64]) -> Tree {
    let column = others.iter().map(|&id| (1.0, leaf(id))).collect();
    split(
        Axis::Across,
        vec![(3.0, leaf(lead)), (2.0, split(Axis::Down, column))],
    )
}

fn custom(tree: Tree) -> Row {
    Row {
        shape: Shape::Custom(tree),
        undo: None,
    }
}

fn arrivals(pairs: &[(u64, u64)]) -> BTreeMap<PaneId, PaneId> {
    pairs
        .iter()
        .map(|&(pane, after)| (PaneId(pane), PaneId(after)))
        .collect()
}

fn loaded(read: Read) -> Event {
    Event::Loaded { attempt: 0, read }
}

/// The machine with the file read — there was none — nothing written.
fn read() -> State {
    after(&State::new(REFERENCE), loaded(Read::Missing))
}

/// The machine read, its deck loaded whole: team A — lead 1, then 2 and 3,
/// the lead on the left of a column — and team B — lead 5, then 6 and 7,
/// the same way — whose fork 8 is arriving after 6. Everything written.
fn world() -> State {
    State {
        seen: 1,
        deck: Some(Load::Loaded),
        rosters: BTreeMap::from([
            (team(A), members(&[1, 2, 3])),
            (team(B), members(&[5, 6, 7])),
        ]),
        rows: BTreeMap::from([
            (team(A), custom(lead_and(1, &[2, 3]))),
            (team(B), custom(lead_and(5, &[6, 7]))),
        ]),
        arrivals: BTreeMap::from([(team(B), arrivals(&[(8, 6)]))]),
        rev: 4,
        saved: 4,
        ..read()
    }
}

/// Every team but `changed` stands in `after` as in `before`: its members,
/// its row and its arrivals.
fn others_stay(before: &State, after: &State, changed: &str) {
    for other in [A, B, C].into_iter().filter(|other| *other != changed) {
        let other = team(other);
        assert_eq!(
            before.rosters.get(&other),
            after.rosters.get(&other),
            "{other:?}'s members"
        );
        assert_eq!(
            before.rows.get(&other),
            after.rows.get(&other),
            "{other:?}'s row"
        );
        assert_eq!(
            before.arrivals.get(&other),
            after.arrivals.get(&other),
            "{other:?}'s arrivals"
        );
    }
}

/// The write `state` owes, if any.
fn save_owed(state: &State) -> Option<Effect> {
    work(state).into_iter().find_map(|owed| match owed {
        Work::Run(effect @ Effect::Save { .. }) => Some(effect),
        Work::Run(_) | Work::After(..) => None,
    })
}

fn arrival(ask: u64, arrival: Arrival) -> Effect {
    Effect::Arrival {
        ask: AskId(ask),
        arrival,
    }
}

fn not_saved(unsaved: Unsaved) -> Arrival {
    Arrival::NotSaved { unsaved }
}

fn arrived(ask: u64, name: &str, pane: u64, source: u64) -> Event {
    Event::Arrived {
        ask: AskId(ask),
        team: team(name),
        pane: PaneId(pane),
        after: Some(PaneId(source)),
    }
}

// The chrome, the cell and the numbers.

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
    assert_eq!(Snapshot::of(&state, 0).seen, 1, "the page hears it");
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
            "chrome {n} after 2"
        );
        let next = update(&state, deck(n, Load::Loaded, &[roster(A, &[1, 2])]));
        assert_eq!(
            (next.state, next.effects),
            (None, vec![]),
            "deck {n} after 2"
        );
        let next = update(
            &state,
            Event::Roster {
                n,
                roster: roster(A, &[1, 2]),
            },
        );
        assert_eq!(
            (next.state, next.effects),
            (None, vec![]),
            "roster {n} after 2"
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
        Snapshot::of(&state, 0).seen,
        2,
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

// The members and the shapes.

#[test]
fn a_deck_reconciles_each_team_and_is_a_revision_only_when_a_shape_changes() {
    // No arrival: a deck loaded whole forgets B's, an orphan.
    let before = State {
        arrivals: BTreeMap::new(),
        ..world()
    };
    // 3 left A: its column closes up.
    let state = after(
        &before,
        deck(
            2,
            Load::Loaded,
            &[roster(A, &[1, 2]), roster(B, &[5, 6, 7])],
        ),
    );
    assert_eq!(state.seen, 2);
    assert_eq!(state.deck, Some(Load::Loaded));
    assert_eq!(state.rosters[&team(A)], members(&[1, 2]));
    assert_eq!(
        state.rows[&team(A)],
        custom(split(Axis::Across, vec![(3.0, leaf(1)), (2.0, leaf(2))]))
    );
    assert_eq!(
        state.rev,
        before.rev + 1,
        "a revision for the shape changed"
    );
    others_stay(&before, &state, A);

    // The same deck again: nothing kept changes.
    let again = after(
        &state,
        deck(
            3,
            Load::Loaded,
            &[roster(A, &[1, 2]), roster(B, &[5, 6, 7])],
        ),
    );
    assert_eq!(again.seen, 3);
    assert_eq!(again.rows, state.rows);
    assert_eq!(again.rev, state.rev, "no revision: nothing kept changed");
}

#[test]
fn a_roster_reconciles_its_team_and_is_a_revision_only_when_its_shape_changes() {
    let before = world();
    let state = after(
        &before,
        Event::Roster {
            n: 2,
            roster: roster(A, &[1, 2, 3, 4]),
        },
    );
    assert_eq!(state.seen, 2);
    assert_eq!(state.rosters[&team(A)], members(&[1, 2, 3, 4]));
    assert_eq!(
        state.rows[&team(A)],
        custom(lead_and(1, &[2, 3, 4])),
        "4 after the newest, 3"
    );
    assert_eq!(state.rev, before.rev + 1);
    others_stay(&before, &state, A);

    let again = after(
        &state,
        Event::Roster {
            n: 3,
            roster: roster(A, &[1, 2, 3, 4]),
        },
    );
    assert_eq!(again.seen, 3);
    assert_eq!(
        (again.rows, again.rev),
        (state.rows, state.rev),
        "nothing changed"
    );
}

#[test]
fn a_team_in_the_even_grid_has_no_row_and_its_members_change_none() {
    let before = State {
        rows: BTreeMap::from([(team(B), custom(lead_and(5, &[6, 7])))]),
        ..world()
    };
    let state = after(
        &before,
        Event::Roster {
            n: 2,
            roster: roster(A, &[1, 2, 3, 4]),
        },
    );
    assert_eq!(state.rows.get(&team(A)), None);
    assert_eq!(state.rev, before.rev, "nothing kept changed");
    others_stay(&before, &state, A);
}

#[test]
fn a_shape_back_to_the_even_grid_leaves_no_row() {
    let before = world();
    // Two equal halves of 1 and 2: the even grid of two.
    let state = after(
        &State {
            rows: BTreeMap::from([
                (
                    team(A),
                    custom(split(
                        Axis::Across,
                        vec![
                            (1.0, leaf(1)),
                            (1.0, split(Axis::Down, vec![(1.0, leaf(2)), (1.0, leaf(3))])),
                        ],
                    )),
                ),
                (team(B), before.rows[&team(B)].clone()),
            ]),
            ..before.clone()
        },
        Event::Roster {
            n: 2,
            roster: roster(A, &[1, 2]),
        },
    );
    assert_eq!(state.rows.get(&team(A)), None);
    assert_eq!(state.rev, before.rev + 1);
    others_stay(&before, &state, A);
}

#[test]
fn a_team_gone_takes_its_row_and_its_members() {
    let before = world();
    let state = after(
        &before,
        Event::Roster {
            n: 2,
            roster: roster(A, &[]),
        },
    );
    assert_eq!(state.rosters.get(&team(A)), None);
    assert_eq!(state.rows.get(&team(A)), None);
    assert_eq!(state.rev, before.rev + 1);
    others_stay(&before, &state, A);
}

#[test]
fn a_team_of_no_member_on_a_deck_is_gone_as_a_roster_of_none_tells() {
    let before = world();
    let deck = after(
        &before,
        deck(2, Load::Loaded, &[roster(A, &[]), roster(B, &[5, 6, 7])]),
    );
    let gone = after(
        &before,
        Event::Roster {
            n: 2,
            roster: roster(A, &[]),
        },
    );
    assert_eq!(deck.rosters.get(&team(A)), None);
    assert_eq!(deck.rows.get(&team(A)), None);
    assert_eq!(
        Snapshot::of(&deck, 0).teams,
        Snapshot::of(&gone, 0).teams,
        "the page hears the team gone either way"
    );
}

#[test]
fn a_fork_stands_after_its_source_and_its_arrival_goes_in_one_revision() {
    let before = world();
    let state = after(
        &before,
        Event::Roster {
            n: 2,
            roster: roster(B, &[5, 6, 7, 8]),
        },
    );
    assert_eq!(
        state.rows[&team(B)],
        custom(lead_and(5, &[6, 8, 7])),
        "8 right after its source, 6"
    );
    assert_eq!(state.arrivals.get(&team(B)), None, "its arrival gone");
    assert_eq!(state.rev, before.rev + 1, "one revision for both");
    others_stay(&before, &state, B);
}

#[test]
fn an_arrival_goes_once_its_fork_is_on_the_deck_whatever_the_shape() {
    let before = State {
        rows: BTreeMap::from([(team(A), custom(lead_and(1, &[2, 3])))]),
        ..world()
    };
    let state = after(
        &before,
        Event::Roster {
            n: 2,
            roster: roster(B, &[5, 6, 7, 8]),
        },
    );
    assert_eq!(state.rows.get(&team(B)), None, "B stays the even grid");
    assert_eq!(state.arrivals.get(&team(B)), None, "its arrival gone");
    assert_eq!(state.rev, before.rev + 1);
    others_stay(&before, &state, B);
}

#[test]
fn a_deck_loaded_otherwise_forgets_no_row_and_no_arrival() {
    let before = world();
    for loaded in [
        Load::Quarantined,
        Load::Newer,
        Load::ReadFailed,
        Load::QuarantineFailed,
    ] {
        let state = after(&before, deck(2, loaded, &[roster(A, &[1, 2, 3])]));
        assert_eq!(state.deck, Some(loaded));
        assert_eq!(state.rows, before.rows, "{loaded:?}: B's row stays");
        assert_eq!(
            state.arrivals, before.arrivals,
            "{loaded:?}: B's arrival stays"
        );
        assert_eq!(state.rev, before.rev, "{loaded:?}");
    }
}

#[test]
fn a_deck_loaded_whole_forgets_what_it_lacks_a_pane_gone_to_another_team_too() {
    let before = State {
        arrivals: BTreeMap::from([
            // B's fork never landed.
            (team(B), arrivals(&[(8, 6)])),
            // C's fork 4 is A's member now.
            (team(C), arrivals(&[(4, 9)])),
        ]),
        ..world()
    };
    let state = after(
        &before,
        deck(
            2,
            Load::Loaded,
            &[roster(A, &[1, 2, 3, 4]), roster(C, &[9, 10])],
        ),
    );
    assert_eq!(state.rows.get(&team(B)), None, "B is not on the deck");
    assert!(state.rows.contains_key(&team(A)), "A is");
    assert_eq!(
        state.arrivals,
        BTreeMap::new(),
        "no arrival's team holds its pane"
    );
    assert_eq!(state.rev, before.rev + 1, "one revision");
}

#[test]
fn a_deck_loaded_whole_before_the_file_is_read_forgets_nothing_yet() {
    let unread = State {
        store: Store::Reading { attempt: 0 },
        ..world()
    };
    let state = after(&unread, deck(2, Load::Loaded, &[roster(A, &[1, 2, 3])]));
    assert_eq!(state.rows, unread.rows);
    assert_eq!(state.arrivals, unread.arrivals);
}

// The arrivals, and their answers.

#[test]
fn a_new_arrival_waits_for_its_revision_to_be_written() {
    let before = world();
    let (state, effects) = stepped(&before, arrived(1, A, 4, 2));
    assert_eq!(effects, [], "no answer yet");
    assert_eq!(state.arrivals[&team(A)], arrivals(&[(4, 2)]));
    assert_eq!(state.rev, before.rev + 1);
    assert_eq!(
        state.waiting,
        [Waiter {
            ask: AskId(1),
            rev: state.rev
        }]
    );
    others_stay(&before, &state, A);
    assert_eq!(
        save_owed(&state),
        Some(Effect::Save {
            rev: state.rev,
            attempt: state.attempt,
            doc: doc_of(&state)
        })
    );
    assert_eq!(
        doc_of(&state).arrivals[&team(A)],
        arrivals(&[(4, 2)]),
        "the arrival is written"
    );

    let (written, effects) = stepped(
        &state,
        Event::Saved {
            rev: state.rev,
            attempt: state.attempt,
        },
    );
    assert_eq!(effects, [arrival(1, Arrival::Saved)]);
    assert_eq!(written.saved, state.rev);
    assert_eq!(written.waiting, []);
    assert_eq!(save_owed(&written), None);
}

#[test]
fn an_older_revision_written_answers_only_those_it_covers() {
    let first = stepped(&world(), arrived(1, A, 4, 2)).0;
    let second = stepped(&first, arrived(2, A, 9, 3)).0;
    let (state, effects) = stepped(
        &second,
        Event::Saved {
            rev: first.rev,
            attempt: first.attempt,
        },
    );
    assert_eq!(effects, [arrival(1, Arrival::Saved)]);
    assert_eq!(
        state.waiting,
        [Waiter {
            ask: AskId(2),
            rev: second.rev
        }]
    );
}

#[test]
fn a_failed_write_tells_those_waiting_it_is_retried_and_keeps_the_arrival_owed() {
    let state = stepped(&world(), arrived(1, A, 4, 2)).0;
    for fault in [SaveFault::Failed, SaveFault::Unknown] {
        let (failed, effects) = stepped(
            &state,
            Event::SaveFailed {
                rev: state.rev,
                attempt: state.attempt,
                fault,
            },
        );
        assert_eq!(
            effects,
            [arrival(1, not_saved(Unsaved::Retrying { fault }))]
        );
        assert_eq!(failed.waiting, []);
        assert_eq!(failed.write, Write::Failed(fault));
        assert_eq!(failed.arrivals, state.arrivals, "the arrival stays, owed");
        assert_eq!(
            work(&failed).into_iter().collect::<Vec<_>>(),
            [Work::After(
                STORE_RETRY,
                Event::Retry {
                    attempt: state.attempt
                }
            )],
            "the pause, and no write"
        );
    }
}

#[test]
fn an_arrival_while_the_write_waits_to_be_retried_is_told_at_once() {
    let state = stepped(&world(), arrived(1, A, 4, 2)).0;
    let failed = stepped(
        &state,
        Event::SaveFailed {
            rev: state.rev,
            attempt: state.attempt,
            fault: SaveFault::Failed,
        },
    )
    .0;
    let (next, effects) = stepped(&failed, arrived(2, A, 9, 3));
    assert_eq!(
        effects,
        [arrival(
            2,
            not_saved(Unsaved::Retrying {
                fault: SaveFault::Failed
            })
        )]
    );
    assert_eq!(
        next.arrivals[&team(A)],
        arrivals(&[(4, 2), (9, 3)]),
        "kept, owed"
    );
    assert_eq!(next.rev, failed.rev + 1);
    assert_eq!(next.waiting, []);
}

#[test]
fn with_nothing_written_this_run_an_arrival_is_told_off_and_kept_in_memory() {
    let before = State {
        store: Store::QuarantineFailed,
        ..world()
    };
    let (state, effects) = stepped(&before, arrived(1, A, 4, 2));
    assert_eq!(effects, [arrival(1, not_saved(Unsaved::Off))]);
    assert_eq!(state.arrivals[&team(A)], arrivals(&[(4, 2)]));
    assert_eq!(state.waiting, []);
    assert_eq!(save_owed(&state), None);
    others_stay(&before, &state, A);
}

#[test]
fn the_same_arrival_once_written_is_saved_at_once_with_no_write() {
    let before = world();
    let (state, effects) = stepped(&before, arrived(1, B, 8, 6));
    assert_eq!(effects, [arrival(1, Arrival::Saved)]);
    assert_eq!(state, before, "nothing changes");
    assert_eq!(save_owed(&state), None);
}

#[test]
fn an_arrival_naming_no_source_keeps_nothing_and_is_answered_as_any() {
    let before = world();
    let (state, effects) = stepped(
        &before,
        Event::Arrived {
            ask: AskId(1),
            team: team(A),
            pane: PaneId(4),
            after: None,
        },
    );
    assert_eq!(effects, [arrival(1, Arrival::Saved)], "all is written");
    assert_eq!(state, before, "nothing kept, no revision");
}

#[test]
fn the_same_arrival_not_yet_written_waits_for_the_revision_now() {
    let state = stepped(&world(), arrived(1, A, 4, 2)).0;
    let (again, effects) = stepped(&state, arrived(2, A, 4, 2));
    assert_eq!(effects, []);
    assert_eq!(again.rev, state.rev, "no revision for the same value");
    assert_eq!(
        again.waiting,
        [
            Waiter {
                ask: AskId(1),
                rev: state.rev
            },
            Waiter {
                ask: AskId(2),
                rev: state.rev
            }
        ]
    );
}

#[test]
fn the_same_arrival_with_nothing_to_wait_for_is_told_its_code_at_once() {
    let off = State {
        store: Store::QuarantineFailed,
        ..world()
    };
    let failed = State {
        write: Write::Failed(SaveFault::Unknown),
        rev: 5,
        ..world()
    };
    for (state, unsaved) in [
        (off, Unsaved::Off),
        (
            failed,
            Unsaved::Retrying {
                fault: SaveFault::Unknown,
            },
        ),
    ] {
        let (next, effects) = stepped(&state, arrived(1, B, 8, 6));
        assert_eq!(effects, [arrival(1, not_saved(unsaved))]);
        assert_eq!(next, state, "the same value: nothing changes");
    }
}

#[test]
fn an_arrival_of_a_member_on_the_deck_is_not_kept() {
    let before = world();
    let (state, effects) = stepped(&before, arrived(1, A, 3, 2));
    assert_eq!(effects, [arrival(1, Arrival::Saved)], "answered as written");
    assert_eq!(state, before, "nothing to stand");
}

#[test]
fn those_waiting_when_nothing_is_written_any_more_are_told_off() {
    let waiting = State {
        store: Store::Quarantining { attempt: 0 },
        waiting: vec![Waiter {
            ask: AskId(1),
            rev: 5,
        }],
        rev: 5,
        ..world()
    };
    let (state, effects) = stepped(&waiting, Event::Quarantined { ok: false });
    assert_eq!(effects, [arrival(1, not_saved(Unsaved::Off))]);
    assert_eq!(state.waiting, []);
    assert_eq!(state.store, Store::QuarantineFailed);
}

// Reading the file: nothing written before.

#[test]
fn a_new_machine_reads_the_file_and_writes_nothing() {
    let state = State::new(REFERENCE);
    assert_eq!(state.store, Store::Reading { attempt: 0 });
    assert_eq!(
        work(&state),
        Owed::nothing().run(Effect::Load { attempt: 0 })
    );
}

#[test]
fn an_arrival_before_the_file_is_read_is_told_off_and_written_once_with_the_file() {
    let fresh = after(
        &State::new(REFERENCE),
        deck(1, Load::Loaded, &[roster(A, &[1, 2, 3])]),
    );
    let (heard, effects) = stepped(&fresh, arrived(1, A, 4, 2));
    assert_eq!(effects, [arrival(1, not_saved(Unsaved::Off))]);
    assert_eq!(
        heard.arrivals[&team(A)],
        arrivals(&[(4, 2)]),
        "kept in memory"
    );
    assert_eq!(
        work(&heard),
        Owed::nothing().run(Effect::Load { attempt: 0 }),
        "no write before the read"
    );

    let file = Doc {
        teams: BTreeMap::from([(team(A), Shape::Custom(lead_and(1, &[2, 3])))]),
        arrivals: BTreeMap::new(),
    };
    let state = after(&heard, loaded(Read::Stored(file)));
    assert_eq!(state.store, Store::Ready);
    let writes: Vec<_> = work(&state).into_iter().collect();
    let doc = Doc {
        teams: BTreeMap::from([(team(A), Shape::Custom(lead_and(1, &[2, 3])))]),
        arrivals: BTreeMap::from([(team(A), arrivals(&[(4, 2)]))]),
    };
    assert_eq!(
        writes,
        [Work::Run(Effect::Save {
            rev: state.rev,
            attempt: state.attempt,
            doc
        })],
        "one write: every row read, and the arrival"
    );
}

#[test]
fn what_the_file_keeps_is_reconciled_with_the_members_known() {
    let known = after(
        &State::new(REFERENCE),
        deck(
            1,
            Load::Loaded,
            &[roster(A, &[1, 2, 3, 4]), roster(B, &[5, 6])],
        ),
    );
    let file = Doc {
        teams: BTreeMap::from([
            (team(A), Shape::Custom(lead_and(1, &[2, 3]))),
            (team(B), Shape::Unreadable(Kept("{\"v\":7}".into()))),
            (team(C), Shape::Custom(lead_and(9, &[10, 11]))),
        ]),
        arrivals: BTreeMap::from([
            (team(A), arrivals(&[(4, 2)])),
            (team(C), arrivals(&[(12, 10)])),
        ]),
    };
    let state = after(&known, loaded(Read::Stored(file.clone())));
    assert_eq!(
        state.rows[&team(A)],
        custom(lead_and(1, &[2, 4, 3])),
        "4 after its source"
    );
    assert_eq!(
        state.rows[&team(B)].shape,
        file.teams[&team(B)],
        "kept as it was"
    );
    assert_eq!(
        state.rows.get(&team(C)),
        None,
        "the deck loaded whole lacks C"
    );
    assert_eq!(state.arrivals, BTreeMap::new(), "4 stood; C's is an orphan");
    assert_eq!(state.saved, known.rev);
    assert_eq!(
        state.rev,
        known.rev + 1,
        "written once, as it differs from the file"
    );
}

#[test]
fn a_file_read_with_a_deck_not_loaded_whole_forgets_nothing() {
    let file = Doc {
        teams: BTreeMap::from([(team(C), Shape::Custom(lead_and(9, &[10, 11])))]),
        arrivals: BTreeMap::from([(team(C), arrivals(&[(12, 10)]))]),
    };
    let before = after(
        &State::new(REFERENCE),
        deck(1, Load::Quarantined, &[roster(A, &[1, 2])]),
    );
    let state = after(&before, loaded(Read::Stored(file.clone())));
    assert_eq!(doc_of(&state), file);
    assert_eq!(state.rev, state.saved, "nothing to write");
}

#[test]
fn an_arrival_heard_since_the_deck_s_handshake_is_no_orphan_of_it() {
    let shook = after(
        &State::new(REFERENCE),
        deck(1, Load::Loaded, &[roster(A, &[1, 2, 3])]),
    );
    let heard = stepped(&shook, arrived(1, A, 4, 2)).0;
    let file = Doc {
        teams: BTreeMap::new(),
        arrivals: BTreeMap::from([(team(A), arrivals(&[(4, 3), (7, 1)]))]),
    };
    let state = after(&heard, loaded(Read::Stored(file)));
    assert_eq!(
        state.arrivals,
        BTreeMap::from([(team(A), arrivals(&[(4, 2)]))]),
        "the one heard over the file's; the file's 7 an orphan"
    );
}

#[test]
fn a_file_that_matches_what_is_known_is_not_written() {
    let known = after(
        &State::new(REFERENCE),
        deck(1, Load::Loaded, &[roster(A, &[1, 2, 3])]),
    );
    let file = Doc {
        teams: BTreeMap::from([(team(A), Shape::Custom(lead_and(1, &[2, 3])))]),
        arrivals: BTreeMap::new(),
    };
    let state = after(&known, loaded(Read::Stored(file)));
    assert_eq!(state.store, Store::Ready);
    assert_eq!(state.rev, state.saved);
    assert_eq!(work(&state), Owed::nothing());
}

#[test]
fn a_file_keeping_what_was_heard_meanwhile_is_not_written_again() {
    let heard = stepped(&State::new(REFERENCE), arrived(1, A, 4, 2)).0;
    assert_eq!(heard.rev, 1);
    let file = Doc {
        teams: BTreeMap::new(),
        arrivals: BTreeMap::from([(team(A), arrivals(&[(4, 2)]))]),
    };
    let state = after(&heard, loaded(Read::Stored(file)));
    assert_eq!((state.rev, state.saved), (1, 1), "what is read is written");
    assert_eq!(work(&state), Owed::nothing());
}

#[test]
fn no_file_is_an_empty_one() {
    let state = after(&State::new(REFERENCE), loaded(Read::Missing));
    assert_eq!(state.store, Store::Ready);
    assert_eq!(work(&state), Owed::nothing(), "nothing to write");
    assert!(Snapshot::of(&state, 0).read);
}

#[test]
fn an_unreadable_file_is_moved_aside_and_the_shapes_start_anew() {
    let heard = stepped(&State::new(REFERENCE), arrived(1, A, 4, 2)).0;
    let state = after(&heard, loaded(Read::Unreadable));
    assert_eq!(state.store, Store::Quarantining { attempt: 0 });
    assert_eq!(
        work(&state),
        Owed::nothing().run(Effect::Quarantine),
        "no write"
    );
    assert!(!Snapshot::of(&state, 0).read);

    let aside = after(&state, Event::Quarantined { ok: true });
    assert_eq!(aside.store, Store::Ready);
    assert_eq!(
        save_owed(&aside),
        Some(Effect::Save {
            rev: aside.rev,
            attempt: aside.attempt,
            doc: Doc {
                teams: BTreeMap::new(),
                arrivals: BTreeMap::from([(team(A), arrivals(&[(4, 2)]))]),
            }
        }),
        "what was heard, written anew"
    );

    let stuck = after(&state, Event::Quarantined { ok: false });
    assert_eq!(
        Snapshot::of(&stuck, 0).storage,
        Some(StorageIssue::QuarantineFailed)
    );
    assert_eq!(work(&stuck), Owed::nothing(), "nothing written this run");
}

#[test]
fn a_newer_file_is_left_as_it_is_and_nothing_is_written() {
    let heard = stepped(&State::new(REFERENCE), arrived(1, A, 4, 2)).0;
    let state = after(&heard, loaded(Read::Newer));
    assert_eq!(state.arrivals, heard.arrivals);
    assert_eq!(work(&state), Owed::nothing());
    let snapshot = Snapshot::of(&state, 0);
    assert!(snapshot.read);
    assert_eq!(snapshot.storage, Some(StorageIssue::Newer));
}

#[test]
fn a_read_failure_keeps_the_stage_open_but_refuses_edits_until_the_file_is_loaded() {
    let before = after(
        &State::new(REFERENCE),
        deck(1, Load::Loaded, &[roster(C, &[9, 10, 11])]),
    );
    let failed = after(&before, loaded(Read::Failed));
    let snapshot = Snapshot::of(&failed, 0);
    assert!(snapshot.read);
    assert_eq!(snapshot.storage, Some(StorageIssue::RetryingRead));
    assert_eq!(snapshot.teams[0].offers.lead_others, no(Refusal::NotRead));
    assert_eq!(
        work(&failed),
        Owed::nothing().after(STORE_RETRY, Event::RetryRead { attempt: 0 })
    );
    let retry = after(&failed, Event::RetryRead { attempt: 0 });
    assert_eq!(
        work(&retry),
        Owed::nothing().run(Effect::Load { attempt: 1 })
    );
    assert!(
        update(&retry, loaded(Read::Missing)).state.is_none(),
        "late first read"
    );
    let next = update(&retry, ask(C, FOCUS_TEAM_LEAD));
    assert_eq!(next.effects, [refusal(Refusal::NotRead)]);
    let heard = stepped(&retry, arrived(2, C, 12, 10)).0;
    let heard = stepped(&heard, arrived(3, C, 13, 10)).0;
    let heard = stepped(&heard, arrived(4, C, 14, 11)).0;
    let joined = after(
        &heard,
        Event::Roster {
            n: 2,
            roster: roster(C, &[9, 10, 11, 12, 13]),
        },
    );
    let remaining = after(
        &joined,
        Event::Roster {
            n: 3,
            roster: roster(C, &[9, 10, 11, 12]),
        },
    );
    let old = Doc {
        teams: BTreeMap::from([(team(C), Shape::Custom(lead_and(9, &[10, 11])))]),
        arrivals: BTreeMap::new(),
    };
    let restored = after(
        &remaining,
        Event::Loaded {
            attempt: 1,
            read: Read::Stored(old),
        },
    );
    let snapshot = Snapshot::of(&restored, 20);
    assert_eq!(snapshot.storage, None);
    assert_eq!(snapshot.teams[0].offers.even, Offer::Open);
    assert_eq!(snapshot.teams[0].places, panes(&[9, 10, 12, 11]));
    assert_eq!(restored.rows[&team(C)], custom(lead_and(9, &[10, 12, 11])));
    assert_eq!(
        restored.arrivals,
        BTreeMap::from([(team(C), arrivals(&[(14, 11)]))]),
        "12 has its place, 13 left, and 14 is still to land"
    );
    assert_eq!(
        save_owed(&restored),
        Some(Effect::Save {
            rev: restored.rev,
            attempt: 0,
            doc: doc_of(&restored),
        })
    );
}

#[test]
fn the_file_is_read_once() {
    let state = read();
    for event in [loaded(Read::Unreadable), Event::Quarantined { ok: false }] {
        let next = update(&state, event);
        assert_eq!((next.state, next.effects), (None, vec![]));
    }
}

// Writing.

#[test]
fn a_revision_not_written_is_written_while_this_run_writes() {
    let state = State { rev: 5, ..world() };
    assert_eq!(
        work(&state),
        Owed::nothing().run(Effect::Save {
            rev: 5,
            attempt: state.attempt,
            doc: doc_of(&state)
        })
    );
    let off = State {
        store: Store::QuarantineFailed,
        ..state
    };
    assert_eq!(work(&off), Owed::nothing());
}

#[test]
fn after_a_pause_a_failed_write_is_tried_again_in_a_new_attempt() {
    let failed = State {
        rev: 5,
        write: Write::Failed(SaveFault::Failed),
        ..world()
    };
    let retried = after(
        &failed,
        Event::Retry {
            attempt: failed.attempt,
        },
    );
    assert_eq!(retried.attempt, failed.attempt + 1);
    assert_eq!(
        Snapshot::of(&failed, 0).storage,
        Some(StorageIssue::RetryingWrite)
    );
    assert_eq!(
        Snapshot::of(&retried, 0).storage,
        Some(StorageIssue::RetryingWrite)
    );
    let saved = after(
        &retried,
        Event::Saved {
            rev: retried.rev,
            attempt: retried.attempt,
        },
    );
    assert_eq!(Snapshot::of(&saved, 0).storage, None);
    assert_eq!(
        save_owed(&retried),
        Some(Effect::Save {
            rev: 5,
            attempt: failed.attempt + 1,
            doc: doc_of(&failed)
        })
    );
}

#[test]
fn another_attempt_s_outcome_changes_nothing() {
    let state = State {
        rev: 5,
        attempt: 2,
        ..world()
    };
    let failed = State {
        write: Write::Failed(SaveFault::Failed),
        ..state.clone()
    };
    for (state, event) in [
        (&failed, Event::Retry { attempt: 1 }),
        (&state, Event::Retry { attempt: 2 }),
        (&state, Event::Saved { rev: 5, attempt: 1 }),
        (
            &state,
            Event::SaveFailed {
                rev: 5,
                attempt: 1,
                fault: SaveFault::Failed,
            },
        ),
    ] {
        let next = update(state, event.clone());
        assert_eq!((next.state, next.effects), (None, vec![]), "{event:?}");
    }
}

#[test]
fn a_late_write_of_a_revision_older_than_one_written_changes_nothing() {
    let state = State {
        rev: 6,
        saved: 5,
        waiting: vec![Waiter {
            ask: AskId(1),
            rev: 6,
        }],
        ..world()
    };
    for rev in [4, 5] {
        let next = update(
            &state,
            Event::Saved {
                rev,
                attempt: state.attempt,
            },
        );
        assert_eq!((next.state, next.effects), (None, vec![]), "rev {rev}");
    }
}

#[test]
fn a_failed_write_of_a_revision_written_already_changes_nothing() {
    let state = State {
        rev: 6,
        saved: 5,
        waiting: vec![Waiter {
            ask: AskId(1),
            rev: 6,
        }],
        ..world()
    };
    for rev in [4, 5] {
        let next = update(
            &state,
            Event::SaveFailed {
                rev,
                attempt: state.attempt,
                fault: SaveFault::Unknown,
            },
        );
        assert_eq!((next.state, next.effects), (None, vec![]), "rev {rev}");
    }
}

// Undo.

#[test]
fn undo_with_no_step_is_refused() {
    let before = world();
    for name in [A, C] {
        let next = update(
            &before,
            Event::Asked {
                ask: AskId(1),
                team: team(name),
                intent: Intent::Undo,
            },
        );
        assert_eq!(next.state, None, "{name}");
        assert_eq!(
            next.effects,
            [Effect::Answer {
                ask: AskId(1),
                outcome: Outcome::Refused {
                    refusal: Refusal::NothingToUndo
                }
            }],
            "{name}"
        );
    }
}

fn undo(name: &str) -> Event {
    Event::Asked {
        ask: AskId(1),
        team: team(name),
        intent: Intent::Undo,
    }
}

fn undone(unhide: &[u64]) -> Effect {
    Effect::Answer {
        ask: AskId(1),
        outcome: Outcome::Undone {
            unhide: panes(unhide),
        },
    }
}

/// The step of a shape `before` lead + others around `lead`.
fn led_from(before: Shape, lead: u64) -> Step {
    Step::Shape {
        before,
        by: Change::LeadOthers { lead: PaneId(lead) },
    }
}

#[test]
fn undo_takes_the_shape_back_reconciled_with_the_members_now() {
    let mut before = world();
    // Before the step: 1 over a row of 2 and 3 — and of 4, who left since.
    let row = split(
        Axis::Across,
        vec![(1.0, leaf(2)), (1.0, leaf(4)), (2.0, leaf(3))],
    );
    let was = split(Axis::Down, vec![(1.0, leaf(1)), (1.0, row)]);
    before.rows.insert(
        team(A),
        Row {
            shape: Shape::Custom(lead_and(1, &[2, 3])),
            undo: Some(led_from(Shape::Custom(was), 1)),
        },
    );
    let (state, effects) = stepped(&before, undo(A));
    assert_eq!(effects, [undone(&[])]);
    let row = split(Axis::Across, vec![(1.0, leaf(2)), (2.0, leaf(3))]);
    assert_eq!(
        state.rows[&team(A)],
        custom(split(Axis::Down, vec![(1.0, leaf(1)), (1.0, row)])),
        "the step taken, once"
    );
    assert_eq!(state.rev, before.rev + 1);
    others_stay(&before, &state, A);
}

#[test]
fn undo_back_to_the_even_grid_leaves_no_row() {
    let mut before = world();
    before.rows.insert(
        team(A),
        Row {
            shape: Shape::Custom(lead_and(1, &[2, 3])),
            undo: Some(led_from(Shape::Even, 1)),
        },
    );
    let (state, effects) = stepped(&before, undo(A));
    assert_eq!(effects, [undone(&[])]);
    assert_eq!(state.rows.get(&team(A)), None);
    assert_eq!(state.rev, before.rev + 1);
}

#[test]
fn undo_of_a_gesture_that_minimised_shows_its_members_still_on_the_team() {
    let mut before = world();
    before.rows.insert(
        team(A),
        Row {
            shape: Shape::Custom(lead_and(1, &[2, 3])),
            undo: Some(Step::Minimized(panes(&[3, 9]))),
        },
    );
    let (state, effects) = stepped(&before, undo(A));
    assert_eq!(
        state.rows[&team(A)].undo,
        before.rows[&team(A)].undo,
        "frame not written yet"
    );
    assert_eq!(
        effects,
        [visibility(1, Visibility::Show, &[3])],
        "9 is no member"
    );
    // Its frame failed: the next Undo can prepare the same write again.
    let retry = Event::Asked {
        ask: AskId(2),
        team: team(A),
        intent: Intent::Undo,
    };
    let (state, _) = stepped(&state, retry);
    let stale = update(&state, written(A, 1, &[3]));
    assert_eq!(stale.state, None);
    let (state, effects) = stepped(&state, written(A, 2, &[3]));
    assert_eq!(effects, [undone(&[3])]);
    let replay = update(&state, written(A, 2, &[3]));
    assert_eq!(replay.state, None);
    assert_eq!(replay.effects, effects);
    assert_eq!(
        state.rows[&team(A)],
        custom(lead_and(1, &[2, 3])),
        "the shape stays"
    );
    assert_eq!(state.rev, before.rev, "nothing kept changed");
}

#[test]
fn roster_changes_drop_shape_steps_that_have_no_effect_and_prune_minimized_steps() {
    let mut before = world();
    before.rows.insert(
        team(A),
        Row {
            shape: Shape::Custom(lead_and(1, &[2, 3])),
            undo: Some(led_from(Shape::Custom(lead_and(1, &[3, 2])), 1)),
        },
    );
    // 3 leaves: the shape and its step close up alike.
    let state = after(
        &before,
        Event::Roster {
            n: 2,
            roster: roster(A, &[1, 2]),
        },
    );
    let two = split(Axis::Across, vec![(3.0, leaf(1)), (2.0, leaf(2))]);
    assert_eq!(state.rows[&team(A)], custom(two));

    // The members a gesture minimised: those still on the team; none left,
    // no step.
    before.rows.get_mut(&team(A)).expect("A's row").undo = Some(Step::Minimized(panes(&[2, 3])));
    let state = after(
        &before,
        Event::Roster {
            n: 2,
            roster: roster(A, &[1, 3, 4]),
        },
    );
    assert_eq!(
        state.rows[&team(A)].undo,
        Some(Step::Minimized(panes(&[3])))
    );
    let state = after(
        &state,
        Event::Roster {
            n: 3,
            roster: roster(A, &[1, 4]),
        },
    );
    assert_eq!(state.rows[&team(A)].undo, None);
}

// The shape the person chooses.

fn ask(name: &str, intent: Intent) -> Event {
    Event::Asked {
        ask: AskId(1),
        team: team(name),
        intent,
    }
}

fn answer(outcome: Outcome) -> Effect {
    Effect::Answer {
        ask: AskId(1),
        outcome,
    }
}

fn visibility(attempt: u64, change: Visibility, ids: &[u64]) -> Effect {
    answer(Outcome::Visibility(VisibilityCommand {
        attempt,
        change,
        panes: panes(ids),
    }))
}

fn written(name: &str, attempt: u64, ids: &[u64]) -> Event {
    ask(
        name,
        Intent::VisibilityWritten {
            attempt,
            panes: panes(ids),
        },
    )
}

fn refusal(refusal: Refusal) -> Effect {
    answer(Outcome::Refused { refusal })
}

/// [`world`] with team C — lead 9, then 10 and 11 — in the even grid.
fn with_c() -> State {
    let mut state = world();
    state.rosters.insert(team(C), members(&[9, 10, 11]));
    state
}

/// Lead + others around 9: 9 at the left, 10 over 11 at the right.
fn c_led() -> Shape {
    Shape::Custom(split(
        Axis::Across,
        vec![
            (0.6, focused(9)),
            (
                0.4,
                split(Axis::Down, vec![(1.0, leaf(10)), (1.0, leaf(11))]),
            ),
        ],
    ))
}

#[test]
fn the_even_grid_chosen_for_an_arrangement_lays_it_and_keeps_the_arrangement_as_its_step() {
    let before = world();
    let (state, effects) = stepped(&before, ask(A, Intent::EvenGrid));
    assert_eq!(
        effects,
        [answer(Outcome::Applied {
            step: UndoKind::EvenGrid
        })]
    );
    assert_eq!(
        state.rows[&team(A)],
        Row {
            shape: Shape::Even,
            undo: Some(Step::Shape {
                before: Shape::Custom(lead_and(1, &[2, 3])),
                by: Change::EvenGrid,
            }),
        }
    );
    assert_eq!(
        state.rev,
        before.rev + 1,
        "the arrangement is gone from the file"
    );
    assert!(
        !doc_of(&state).teams.contains_key(&team(A)),
        "the even grid is no row of the file"
    );
    others_stay(&before, &state, A);
}

#[test]
fn the_even_grid_chosen_for_the_even_grid_or_an_unreadable_row_is_refused_and_changes_nothing() {
    // A holds a step already: the refusal keeps it.
    let mut before = after_asked(&with_c(), ask(A, Intent::EvenGrid));
    before.rows.insert(
        team(B),
        Row {
            shape: Shape::Unreadable(Kept("{}".into())),
            undo: None,
        },
    );
    for name in [A, B, C] {
        let next = update(&before, ask(name, Intent::EvenGrid));
        assert_eq!(next.state, None, "{name}");
        assert_eq!(next.effects, [refusal(Refusal::AlreadyEven)], "{name}");
    }
}

/// The state `event` leaves `state` in, whatever it answers.
fn after_asked(state: &State, event: Event) -> State {
    stepped(state, event).0
}

const FOCUS_TEAM_LEAD: Intent = Intent::LeadOthers { selected: None };

#[test]
fn lead_others_chosen_for_the_even_grid_lays_the_lead_at_the_left_and_keeps_the_even_grid_as_its_step(
) {
    let before = with_c();
    let (state, effects) = stepped(&before, ask(C, FOCUS_TEAM_LEAD));
    assert_eq!(
        effects,
        [answer(Outcome::Applied {
            step: UndoKind::LeadOthers { lead: PaneId(9) }
        })]
    );
    assert_eq!(
        state.rows[&team(C)],
        Row {
            shape: c_led(),
            undo: Some(led_from(Shape::Even, 9)),
        }
    );
    assert_eq!(state.rev, before.rev + 1);
    assert_eq!(
        doc_of(&state).teams.get(&team(C)),
        Some(&c_led()),
        "written"
    );
    others_stay(&before, &state, C);
}

#[test]
fn focus_lays_the_selected_member_first_and_keeps_the_grid_for_undo() {
    let intent = serde_json::from_str(r#"{"kind":"leadOthers","selected":"pane-11"}"#).unwrap();
    let (state, effects) = stepped(&with_c(), ask(C, intent));
    assert_eq!(
        effects,
        [answer(Outcome::Applied {
            step: UndoKind::LeadOthers { lead: PaneId(11) }
        })]
    );
    assert_eq!(
        state.rows[&team(C)].shape,
        Shape::Custom(lead_others(PaneId(11), &panes(&[9, 10, 11])))
    );
    assert_eq!(state.rows[&team(C)].undo, Some(led_from(Shape::Even, 11)));
}

#[test]
fn focus_refuses_a_pane_outside_the_team_without_moving_the_layout() {
    let intent = Intent::LeadOthers {
        selected: Some(PaneId(1)),
    };
    let next = update(&with_c(), ask(C, intent));
    assert_eq!(next.state, None);
    assert_eq!(next.effects, [refusal(Refusal::PairGone)]);
}

#[test]
fn lead_others_chosen_for_an_arrangement_keeps_the_arrangement_as_its_step() {
    let before = world();
    let (state, effects) = stepped(&before, ask(A, FOCUS_TEAM_LEAD));
    assert_eq!(
        effects,
        [answer(Outcome::Applied {
            step: UndoKind::LeadOthers { lead: PaneId(1) }
        })]
    );
    assert_eq!(
        state.rows[&team(A)],
        Row {
            shape: Shape::Custom(lead_others(PaneId(1), &panes(&[1, 2, 3]))),
            undo: Some(led_from(Shape::Custom(lead_and(1, &[2, 3])), 1)),
        }
    );
    others_stay(&before, &state, A);
}

#[test]
fn a_shape_chosen_that_is_the_team_s_already_is_unchanged_its_step_and_revision_kept() {
    for state in [with_c(), chromed()] {
        let focus = Intent::LeadOthers {
            selected: Some(PaneId(10)),
        };
        let chosen = after_asked(&state, ask(C, focus.clone()));
        let waiting = after(&chosen, arrived(1, C, 12, 9));
        let ids = [9, 10, 11, 12, 13, 14, 15, 16];
        let first = waiting.shape_of(&team(C), &panes(&ids));
        let state = after(
            &waiting,
            Event::Roster {
                n: 2,
                roster: roster(C, &ids),
            },
        );
        assert!(!state.arrivals.contains_key(&team(C)));
        assert_eq!(state.rows[&team(C)].shape, first);
        let places = panes(&[10, 9, 12, 13, 14, 15, 16, 11]);
        assert_eq!(first, Shape::Custom(lead_others(PaneId(10), &places)));
        let next = update(&state, ask(C, focus));
        assert_eq!(next.state, None, "the layout, Undo and revision stay");
        assert_eq!(
            next.effects,
            [answer(Outcome::Unchanged {
                lead: Some(PaneId(10))
            })]
        );
    }
}

#[test]
fn lead_others_for_too_few_or_no_lead_is_refused_and_changes_nothing() {
    let mut leaderless = members(&[9, 10, 11]);
    leaderless[0].lead = false;
    for (members, code) in [
        (members(&[9]), Refusal::TooFew { least: 2 }),
        (leaderless, Refusal::NoLead),
    ] {
        let mut before = world();
        before.rosters.insert(team(C), members);
        let next = update(&before, ask(C, FOCUS_TEAM_LEAD));
        assert_eq!(next.state, None, "{code:?}");
        assert_eq!(next.effects, [refusal(code)]);
    }
}

#[test]
fn an_intent_asked_before_the_shapes_file_is_read_is_refused_and_the_file_s_row_stands() {
    // The chrome held: a gesture would lay a tree.
    let unread = State {
        chrome: Some(chrome(6.0)),
        ..after(
            &State::new(REFERENCE),
            deck(1, Load::Loaded, &[roster(C, &[9, 10, 11])]),
        )
    };
    let quarantining = State {
        store: Store::Quarantining { attempt: 0 },
        ..unread.clone()
    };
    let divider = || divider(C, &[9, 10, 11], &[], (9, 10), false);
    for before in [&unread, &quarantining] {
        for intent in [
            Intent::EvenGrid,
            FOCUS_TEAM_LEAD,
            Intent::Undo,
            resize(divider(), 98.2),
            Intent::Equalize { track: divider() },
            resize_corner(nine_ten_eleven(), 98.2, 40.0),
            Intent::EqualizeCorner {
                corner: nine_ten_eleven(),
            },
            Intent::GestureMinimized {
                panes: panes(&[10]),
            },
        ] {
            let next = update(before, ask(C, intent.clone()));
            assert_eq!(next.state, None, "{:?} {intent:?}", before.store);
            assert_eq!(
                next.effects,
                [refusal(Refusal::NotRead)],
                "{:?} {intent:?}",
                before.store
            );
        }
    }
    // Nothing chosen stands over the row the file keeps, so the file's is
    // the team's once read.
    let kept = Shape::Custom(lead_and(9, &[10, 11]));
    let file = Doc {
        teams: BTreeMap::from([(team(C), kept.clone())]),
        arrivals: BTreeMap::new(),
    };
    let read = after(&unread, loaded(Read::Stored(file)));
    assert_eq!(
        read.rows[&team(C)],
        Row {
            shape: kept,
            undo: None
        }
    );
}

#[test]
fn undo_takes_back_what_was_chosen_once_and_then_there_is_nothing_to_undo() {
    let before = with_c();

    // The even grid chosen for A, taken back: its arrangement again.
    let chosen = after_asked(&before, ask(A, Intent::EvenGrid));
    let (state, effects) = stepped(&chosen, undo(A));
    assert_eq!(effects, [undone(&[])]);
    assert_eq!(state.rows[&team(A)], custom(lead_and(1, &[2, 3])));
    assert_eq!(state.rev, before.rev + 2, "written away and back");
    others_stay(&before, &state, A);
    let again = update(&state, undo(A));
    assert_eq!(again.state, None);
    assert_eq!(again.effects, [refusal(Refusal::NothingToUndo)]);

    // Lead + others chosen for C, taken back: the even grid, no row.
    let chosen = after_asked(&before, ask(C, FOCUS_TEAM_LEAD));
    let (state, effects) = stepped(&chosen, undo(C));
    assert_eq!(effects, [undone(&[])]);
    assert_eq!(state.rows.get(&team(C)), None);
    others_stay(&before, &state, C);
    let again = update(&state, undo(C));
    assert_eq!(again.state, None);
    assert_eq!(again.effects, [refusal(Refusal::NothingToUndo)]);
}

#[test]
fn the_members_told_after_a_choice_keep_its_step_reconciled_and_undo_open() {
    let led = after_asked(&with_c(), ask(C, FOCUS_TEAM_LEAD));
    for (n, ids) in [(2, &[9, 10, 11, 12][..]), (3, &[9, 11]), (4, &[9])] {
        let state = after(
            &led,
            Event::Roster {
                n,
                roster: roster(C, ids),
            },
        );
        assert_eq!(
            state.rows[&team(C)].undo,
            Some(led_from(Shape::Even, 9)),
            "{ids:?}"
        );
        let heard = Snapshot::of(&state, 0);
        let c = heard
            .teams
            .iter()
            .find(|shape| shape.team == team(C))
            .expect("C is heard");
        assert_eq!(c.offers.undo, Offer::Open, "{ids:?}");
        let (undone_state, effects) = stepped(&state, undo(C));
        assert_eq!(effects, [undone(&[])], "{ids:?}");
        assert_eq!(
            undone_state.rows.get(&team(C)),
            None,
            "the even grid of the members now: {ids:?}"
        );
    }

    // The even grid chosen for A, then 3 leaves: the arrangement before it
    // closes up as the shape would.
    let even = after_asked(&world(), ask(A, Intent::EvenGrid));
    let state = after(
        &even,
        Event::Roster {
            n: 2,
            roster: roster(A, &[1, 2]),
        },
    );
    let two = Shape::Custom(split(Axis::Across, vec![(3.0, leaf(1)), (2.0, leaf(2))]));
    assert_eq!(
        state.rows[&team(A)].undo,
        Some(Step::Shape {
            before: two.clone(),
            by: Change::EvenGrid,
        })
    );
    let (state, _) = stepped(&state, undo(A));
    assert_eq!(state.rows[&team(A)].shape, two);
}

#[test]
fn a_step_raises_no_revision_and_is_never_written() {
    let before = with_c();
    for (name, intent) in [(A, Intent::EvenGrid), (C, FOCUS_TEAM_LEAD)] {
        let state = after_asked(&before, ask(name, intent));
        let mut stepless = state.clone();
        stepless.rows.get_mut(&team(name)).expect("a row").undo = None;
        assert_eq!(doc_of(&state), doc_of(&stepless), "{name}");
        assert_eq!(
            state.rev,
            before.rev + 1,
            "one revision, the shape's: {name}"
        );
        assert_eq!(
            save_owed(&state),
            Some(Effect::Save {
                rev: state.rev,
                attempt: state.attempt,
                doc: doc_of(&stepless),
            }),
            "{name}"
        );
    }
}

// A divider's gesture.

/// The stage's area the gestures below are made at: 988 px across the
/// padding, two tiles of 491 px side by side.
const AREA: StageArea = StageArea {
    width: 1000.0,
    height: 600.0,
};

/// The ask of the divider between `at.0` and `at.1` of team `name` of the
/// members `ids`, `hidden` off the tiles, moving `alone` or with the
/// boundaries linked to it, at [`AREA`].
fn divider(name: &str, ids: &[u64], hidden: &[u64], at: (u64, u64), alone: bool) -> TrackAsk {
    TrackAsk {
        frame: FrameAsk {
            team: team(name),
            members: panes(ids),
            view: StageView {
                hidden: panes(hidden),
                maximized: None,
            },
        },
        area: AREA,
        between: Between {
            before: PaneId(at.0),
            after: PaneId(at.1),
        },
        alone,
    }
}

fn resize(track: TrackAsk, by: f64) -> Intent {
    Intent::Resize { track, by }
}

/// The divider between 9 and 10 of team C, every member on a tile.
fn nine_ten() -> TrackAsk {
    divider(C, &[9, 10, 11], &[], (9, 10), false)
}

/// Team C's 11, every member on a tile, moved by its header and released
/// on 9's `how`, at [`AREA`].
fn eleven_onto_nine(how: How) -> Intent {
    Intent::Move {
        zones: ZonesAsk {
            frame: nine_ten().frame,
            area: AREA,
            source: PaneId(11),
        },
        target: PaneId(9),
        how,
    }
}

/// [`with_c`], the page's chrome and the display's cell held.
fn chromed() -> State {
    State {
        chrome: Some(chrome(6.0)),
        cell: Some(cell(16)),
        ..with_c()
    }
}

/// Team C's even grid as the tree its first gesture fixes: 9 and 10 side
/// by side, weighing `nine` and `ten`, over 11.
fn c_fixed(nine: f64, ten: f64) -> Tree {
    split(
        Axis::Down,
        vec![
            (
                1.0,
                split(Axis::Across, vec![(nine, leaf(9)), (ten, leaf(10))]),
            ),
            (1.0, leaf(11)),
        ],
    )
}

/// The weights of 9 and 10 in team C's arrangement, `shape`.
fn nine_and_ten(shape: &Shape) -> (f64, f64) {
    let Shape::Custom(Tree::Split { parts, .. }) = shape else {
        panic!("an arrangement: {shape:?}");
    };
    let Tree::Split { parts: row, .. } = &parts[0].tree else {
        panic!("9 and 10 side by side: {shape:?}");
    };
    (row[0].weight, row[1].weight)
}

fn resized() -> Effect {
    answer(Outcome::Applied {
        step: UndoKind::Resized,
    })
}

#[test]
fn a_divider_released_on_the_even_grid_fixes_it_moves_two_shares_and_undo_takes_it_back() {
    let before = chromed();
    // 98.2 px of the pair's 982: a tenth of their weight, 0.2.
    let (state, effects) = stepped(&before, ask(C, resize(nine_ten(), 98.2)));
    assert_eq!(effects, [resized()]);
    let row = &state.rows[&team(C)];
    let (nine, ten) = nine_and_ten(&row.shape);
    assert_eq!(nine + ten, 2.0, "the pair's sum");
    assert!((nine - 1.2).abs() < 1e-12, "{nine}");
    assert_eq!(row.shape, Shape::Custom(c_fixed(nine, ten)));
    assert_eq!(
        row.undo,
        Some(Step::Shape {
            before: Shape::Even,
            by: Change::Resized,
        })
    );
    assert_eq!(state.rev, before.rev + 1, "written");
    others_stay(&before, &state, C);
    let (state, effects) = stepped(&state, undo(C));
    assert_eq!(effects, [undone(&[])]);
    assert_eq!(state.rows.get(&team(C)), None, "the even grid again");
}

#[test]
fn a_divider_resize_loses_its_undo_when_one_of_the_two_panes_leaves() {
    let before = after(
        &chromed(),
        Event::Roster {
            n: 2,
            roster: roster(C, &[9, 10]),
        },
    );
    let track = divider(C, &[9, 10], &[], (9, 10), false);
    let (state, effects) = stepped(&before, ask(C, resize(track, 98.2)));
    assert_eq!(effects, [resized()]);

    let state = after(
        &state,
        Event::Roster {
            n: 3,
            roster: roster(C, &[9]),
        },
    );
    let snapshot = Snapshot::of(&state, 0);
    let c = snapshot
        .teams
        .iter()
        .find(|shape| shape.team == team(C))
        .expect("C is heard");
    assert_eq!(c.undo, None);
    assert_eq!(c.offers.undo, no(Refusal::NothingToUndo));
    assert_eq!(
        update(&state, undo(C)).effects,
        [refusal(Refusal::NothingToUndo)]
    );
}

#[test]
fn a_focus_resize_survives_other_departures_until_its_divider_leaves() {
    let ids = [1, 2, 3, 4, 5, 6, 7, 8, 9];
    let tell = |n, ids: &[u64]| Event::Roster {
        n,
        roster: roster(C, ids),
    };
    let team_of_nine = after(&chromed(), tell(2, &ids));
    let chosen = after_asked(&team_of_nine, ask(C, FOCUS_TEAM_LEAD));
    let track = divider(C, &ids, &[], (2, 3), true);
    let (adjusted, effects) = stepped(&chosen, ask(C, resize(track, 48.0)));
    assert_eq!(effects, [resized()]);

    let first = after(&adjusted, tell(3, &[1, 2, 3, 5, 6, 7, 8, 9]));
    let Shape::Custom(manual) = &adjusted.rows[&team(C)].shape else {
        panic!("resized Focus")
    };
    assert_eq!(
        first.rows[&team(C)].shape,
        Shape::Custom(manual.keep(&|pane| pane != PaneId(4)).unwrap())
    );
    assert!(first.rows[&team(C)].undo.is_some());

    let remaining = [1, 2, 5, 6, 7, 8, 9];
    let expected = Shape::Custom(lead_others(PaneId(1), &panes(&remaining)));
    assert_eq!(first.shape_of(&team(C), &panes(&remaining)), expected);
    let last = after(&first, tell(4, &remaining));
    assert_eq!(
        last.rows[&team(C)],
        Row {
            shape: expected,
            undo: None
        }
    );
}

#[test]
fn a_divider_released_on_the_even_grid_within_6_px_of_where_it_stands_changes_nothing() {
    // A member hidden too: the tree the picture is fixed as holds it after
    // 10, and is no even grid of the three — yet nothing moved.
    for hidden in [&[][..], &[11]] {
        let track = divider(C, &[9, 10, 11], hidden, (9, 10), false);
        for by in [5.9, -5.9] {
            let next = update(&chromed(), ask(C, resize(track.clone(), by)));
            assert_eq!(next.state, None, "{hidden:?} {by}");
            assert_eq!(next.effects, [answer(Outcome::Unchanged { lead: None })]);
        }
    }
}

#[test]
fn an_arrangement_a_release_stands_even_is_the_even_grid_its_row_off_the_file() {
    let mut before = chromed();
    let moved = Shape::Custom(c_fixed(1.2, 0.8));
    before.rows.insert(
        team(C),
        Row {
            shape: moved.clone(),
            undo: None,
        },
    );
    // 9 spans 589.2 px, 10 392.8: they are equal 98.2 px to the left.
    let (state, effects) = stepped(&before, ask(C, resize(nine_ten(), -98.2 + 4.0)));
    assert_eq!(effects, [resized()]);
    assert_eq!(
        state.rows[&team(C)],
        Row {
            shape: Shape::Even,
            undo: Some(Step::Shape {
                before: moved,
                by: Change::Resized,
            }),
        }
    );
    assert!(!doc_of(&state).teams.contains_key(&team(C)), "off the file");
    assert_eq!(state.rev, before.rev + 1);
    others_stay(&before, &state, C);
}

#[test]
fn a_row_this_build_cannot_read_is_released_as_the_even_grid_it_lays() {
    let mut before = chromed();
    let kept = Shape::Unreadable(Kept("{}".into()));
    before.rows.insert(
        team(C),
        Row {
            shape: kept.clone(),
            undo: None,
        },
    );
    let next = update(&before, ask(C, resize(nine_ten(), 5.0)));
    assert_eq!(next.state, None, "within 6 px: the row stands");
    assert_eq!(next.effects, [answer(Outcome::Unchanged { lead: None })]);
    let (state, effects) = stepped(&before, ask(C, resize(nine_ten(), 98.2)));
    assert_eq!(effects, [resized()]);
    let row = &state.rows[&team(C)];
    let (nine, ten) = nine_and_ten(&row.shape);
    assert_eq!(row.shape, Shape::Custom(c_fixed(nine, ten)));
    assert_eq!(
        row.undo,
        Some(Step::Shape {
            before: kept.clone(),
            by: Change::Resized,
        })
    );
    let (state, _) = stepped(&state, undo(C));
    assert_eq!(
        state.rows[&team(C)],
        Row {
            shape: kept,
            undo: None
        }
    );
}

#[test]
fn a_double_click_evens_its_split_out_with_its_hidden_parts() {
    let mut before = chromed();
    let uneven = split(
        Axis::Across,
        vec![(3.0, leaf(9)), (2.0, leaf(10)), (1.0, leaf(11))],
    );
    before.rows.insert(team(C), custom(uneven.clone()));
    let track = divider(C, &[9, 10, 11], &[10], (9, 11), false);
    let (state, effects) = stepped(&before, ask(C, Intent::Equalize { track }));
    assert_eq!(effects, [resized()]);
    let even = split(
        Axis::Across,
        vec![(2.0, leaf(9)), (2.0, leaf(10)), (2.0, leaf(11))],
    );
    assert_eq!(
        state.rows[&team(C)],
        Row {
            shape: Shape::Custom(even),
            undo: Some(Step::Shape {
                before: Shape::Custom(uneven),
                by: Change::Resized,
            }),
        }
    );
    others_stay(&before, &state, C);
}

#[test]
fn a_double_click_evens_out_the_splits_linked_to_it_and_alone_only_its_own() {
    let mut before = chromed();
    before.rosters.insert(team(C), members(&[9, 10, 11, 12]));
    let row = |pair: [u64; 2]| {
        split(
            Axis::Across,
            vec![(1.2, leaf(pair[0])), (0.8, leaf(pair[1]))],
        )
    };
    let rows = split(Axis::Down, vec![(1.0, row([9, 10])), (1.0, row([11, 12]))]);
    before.rows.insert(team(C), custom(rows));
    let pressed = |alone| Intent::Equalize {
        track: divider(C, &[9, 10, 11, 12], &[], (9, 10), alone),
    };
    let (state, effects) = stepped(&before, ask(C, pressed(true)));
    assert_eq!(effects, [resized()]);
    let even = split(Axis::Across, vec![(1.0, leaf(9)), (1.0, leaf(10))]);
    assert_eq!(
        state.rows[&team(C)].shape,
        Shape::Custom(split(Axis::Down, vec![(1.0, even), (1.0, row([11, 12]))]))
    );
    let (state, effects) = stepped(&before, ask(C, pressed(false)));
    assert_eq!(effects, [resized()]);
    assert_eq!(state.rows[&team(C)].shape, Shape::Even, "both rows even");
}

#[test]
fn a_double_click_on_a_split_even_already_changes_nothing() {
    let before = chromed();
    // C in the even grid; the column of A's arrangement, 2 over 3, even.
    let column = divider(A, &[1, 2, 3], &[], (2, 3), false);
    for (name, track) in [(C, nine_ten()), (A, column)] {
        let next = update(&before, ask(name, Intent::Equalize { track }));
        assert_eq!(next.state, None, "{name}");
        assert_eq!(
            next.effects,
            [answer(Outcome::Unchanged { lead: None })],
            "{name}"
        );
    }
}

// A corner's gesture.

/// The ask of the corner of team `name` of the members `ids`, every one on
/// a tile, where the divider between `across.0` and `across.1` meets the one
/// between `down.0` and `down.1`, its boundaries moving with those linked to
/// them, at [`AREA`].
fn corner(name: &str, ids: &[u64], across: (u64, u64), down: (u64, u64)) -> CornerAsk {
    let TrackAsk {
        frame,
        area,
        between,
        alone,
    } = divider(name, ids, &[], across, false);
    CornerAsk {
        frame,
        area,
        across: between,
        down: Between {
            before: PaneId(down.0),
            after: PaneId(down.1),
        },
        alone,
    }
}

fn resize_corner(corner: CornerAsk, across: f64, down: f64) -> Intent {
    Intent::ResizeCorner {
        corner,
        by: CornerBy { across, down },
    }
}

/// The corner of team C where the divider between 9 and 10 ends on the
/// one between the rows, 10 over 11.
fn nine_ten_eleven() -> CornerAsk {
    corner(C, &[9, 10, 11], (9, 10), (10, 11))
}

/// [`chromed`] with team C of four in the even grid: 9 and 10 over 11 and
/// 12 — and its corner, a cross.
fn c_of_four() -> (State, CornerAsk) {
    let mut state = chromed();
    state.rosters.insert(team(C), members(&[9, 10, 11, 12]));
    (state, corner(C, &[9, 10, 11, 12], (9, 10), (10, 11)))
}

/// The weights of team C's rows in its arrangement, `shape`, and of the
/// two side by side in each.
fn c_rows(shape: &Shape) -> (Vec<f64>, Vec<Vec<f64>>) {
    let Shape::Custom(Tree::Split { parts, .. }) = shape else {
        panic!("an arrangement: {shape:?}");
    };
    let across = |tree: &Tree| match tree {
        Tree::Split { parts, .. } => parts.iter().map(|part| part.weight).collect(),
        Tree::Leaf { .. } => panic!("a row of two: {shape:?}"),
    };
    (
        parts.iter().map(|part| part.weight).collect(),
        parts.iter().map(|part| across(&part.tree)).collect(),
    )
}

#[test]
fn a_corner_released_on_the_even_grid_moves_both_boundaries_in_one_step_undo_takes_both_back() {
    let (before, cross) = c_of_four();
    // 98.2 px of the pairs' 982 across, a tenth of their weight; 29.4 of
    // the rows' 588 down, a twentieth of theirs.
    let (state, effects) = stepped(&before, ask(C, resize_corner(cross, 98.2, 29.4)));
    assert_eq!(effects, [resized()]);
    let row = &state.rows[&team(C)];
    let (rows, sides) = c_rows(&row.shape);
    assert_eq!(rows[0] + rows[1], 2.0, "the rows' sum");
    assert!((rows[0] - 1.1).abs() < 1e-12, "{rows:?}");
    for pair in &sides {
        assert_eq!(pair[0] + pair[1], 2.0, "the pair's sum");
        assert!((pair[0] - 1.2).abs() < 1e-12, "{sides:?}");
    }
    assert_eq!(
        row.undo,
        Some(Step::Shape {
            before: Shape::Even,
            by: Change::Resized,
        })
    );
    assert_eq!(state.rev, before.rev + 1, "written once");
    others_stay(&before, &state, C);
    let (state, effects) = stepped(&state, undo(C));
    assert_eq!(effects, [undone(&[])]);
    assert_eq!(state.rows.get(&team(C)), None, "the even grid again");
}

#[test]
fn a_corner_released_within_6_px_of_where_it_stands_moves_only_its_other_boundary() {
    let (before, cross) = c_of_four();
    for (across, down) in [(5.9, -5.9), (-5.9, 5.9), (0.0, 0.0)] {
        let next = update(&before, ask(C, resize_corner(cross.clone(), across, down)));
        assert_eq!(next.state, None, "{across}, {down}");
        assert_eq!(next.effects, [answer(Outcome::Unchanged { lead: None })]);
    }
    // Within 6 px across, 29.4 px down: the boundaries across stand, even.
    let (state, effects) = stepped(&before, ask(C, resize_corner(cross.clone(), 5.9, 29.4)));
    assert_eq!(effects, [resized()]);
    let (rows, sides) = c_rows(&state.rows[&team(C)].shape);
    assert!((rows[0] - 1.1).abs() < 1e-12, "{rows:?}");
    assert_eq!(sides, [[1.0, 1.0], [1.0, 1.0]]);
    // And the other way round.
    let (state, _) = stepped(&before, ask(C, resize_corner(cross, 98.2, -5.9)));
    let (rows, sides) = c_rows(&state.rows[&team(C)].shape);
    assert_eq!(rows, [1.0, 1.0]);
    assert!((sides[0][0] - 1.2).abs() < 1e-12, "{sides:?}");
}

#[test]
fn an_arrangement_a_corner_release_stands_even_is_the_even_grid_its_row_off_the_file() {
    let (mut before, cross) = c_of_four();
    let row = |pair: [u64; 2]| {
        split(
            Axis::Across,
            vec![(1.2, leaf(pair[0])), (0.8, leaf(pair[1]))],
        )
    };
    let uneven = split(Axis::Down, vec![(1.1, row([9, 10])), (0.9, row([11, 12]))]);
    before.rows.insert(team(C), custom(uneven.clone()));
    // The pairs are equal 98.2 px to the left of where they stand, the
    // rows 29.4 px up: released within 6 px of both, both are even.
    let (state, effects) = stepped(
        &before,
        ask(C, resize_corner(cross, -98.2 + 4.0, -29.4 + 3.0)),
    );
    assert_eq!(effects, [resized()]);
    assert_eq!(
        state.rows[&team(C)],
        Row {
            shape: Shape::Even,
            undo: Some(Step::Shape {
                before: Shape::Custom(uneven),
                by: Change::Resized,
            }),
        }
    );
    assert!(!doc_of(&state).teams.contains_key(&team(C)), "off the file");
    others_stay(&before, &state, C);
}

#[test]
fn a_corner_double_clicked_evens_both_boundaries_splits_out_in_one_step() {
    let (mut before, cross) = c_of_four();
    let row = |pair: [u64; 2]| {
        split(
            Axis::Across,
            vec![(1.2, leaf(pair[0])), (0.8, leaf(pair[1]))],
        )
    };
    let uneven = split(Axis::Down, vec![(1.3, row([9, 10])), (0.7, row([11, 12]))]);
    before.rows.insert(team(C), custom(uneven.clone()));
    let equalize = || Intent::EqualizeCorner {
        corner: cross.clone(),
    };
    let (state, effects) = stepped(&before, ask(C, equalize()));
    assert_eq!(effects, [resized()]);
    assert_eq!(
        state.rows[&team(C)],
        Row {
            shape: Shape::Even,
            undo: Some(Step::Shape {
                before: Shape::Custom(uneven),
                by: Change::Resized,
            }),
        }
    );
    others_stay(&before, &state, C);
    // Even already: nothing.
    let next = update(&state, ask(C, equalize()));
    assert_eq!(next.state, None);
    assert_eq!(next.effects, [answer(Outcome::Unchanged { lead: None })]);
}

#[test]
fn a_side_minimised_by_a_gesture_is_the_step_of_the_members_on_the_team_the_shape_kept() {
    let before = world();
    let minimized = Intent::GestureMinimized {
        panes: panes(&[3, 9, 2]),
    };
    let (state, effects) = stepped(&before, ask(A, minimized));
    assert_eq!(effects, [visibility(1, Visibility::Hide, &[3, 2])]);
    assert_eq!(state.rows, before.rows);
    let (state, effects) = stepped(&state, written(A, 1, &[2, 9]));
    assert_eq!(
        effects,
        [answer(Outcome::Applied {
            step: UndoKind::Minimized { panes: panes(&[2]) }
        })]
    );
    assert_eq!(
        state.rows[&team(A)].undo,
        Some(Step::Minimized(panes(&[2])))
    );
    assert_eq!(
        doc_of(&state),
        doc_of(&before),
        "the step is not on the file"
    );
    assert_eq!(state.rev, before.rev, "nothing to write");
    others_stay(&before, &state, A);
    // The deck write landed and the host took its fact, but the reply was lost.
    let replay = update(&state, written(A, 1, &[2, 9]));
    assert_eq!(replay.state, None);
    assert_eq!(replay.effects, effects);
    let changed_fact = update(&state, written(A, 1, &[3]));
    assert_eq!(changed_fact.state, None);
    assert_eq!(
        changed_fact.effects,
        [answer(Outcome::Unchanged { lead: None })]
    );
    let (state, effects) = stepped(&state, undo(A));
    assert_eq!(effects, [visibility(1, Visibility::Show, &[2])]);
    let (state, _) = stepped(&state, written(A, 1, &[2]));
    assert_eq!(state.rows[&team(A)], custom(lead_and(1, &[2, 3])));

    // A team in the even grid holds the step with no row on the file.
    let before = with_c();
    let minimized = Intent::GestureMinimized {
        panes: panes(&[10]),
    };
    let state = after_asked(&before, ask(C, minimized));
    let state = after_asked(&state, written(C, 1, &[10]));
    assert_eq!(
        state.rows[&team(C)],
        Row {
            shape: Shape::Even,
            undo: Some(Step::Minimized(panes(&[10]))),
        }
    );
    assert_eq!(doc_of(&state), doc_of(&before));
    assert_eq!(state.rev, before.rev);
}

#[test]
fn a_late_visibility_fact_cannot_advertise_a_superseded_step() {
    let gesture = Intent::GestureMinimized { panes: panes(&[2]) };
    let pending = after_asked(&world(), ask(A, gesture));
    let fact = || written(A, 1, &[2]);
    let accepted = after_asked(&pending, fact());
    for event in [
        deck(2, Load::Loaded, &[roster(A, &[1, 2, 3])]),
        Event::Roster {
            n: 2,
            roster: roster(A, &[1, 3]),
        },
        ask(A, Intent::EvenGrid),
        Event::Asked {
            ask: AskId(2),
            team: team(A),
            intent: Intent::Undo,
        },
    ] {
        let newer = after_asked(&accepted, event);
        let late = update(&newer, fact());
        assert_eq!(late.state, None);
        assert_eq!(late.effects, [answer(Outcome::Unchanged { lead: None })]);
    }
}

#[test]
fn a_gesture_that_minimised_no_member_of_the_team_changes_nothing() {
    for gone in [&[9][..], &[]] {
        let minimized = Intent::GestureMinimized { panes: panes(gone) };
        let next = update(&world(), ask(A, minimized));
        assert_eq!(next.state, None, "{gone:?}");
        assert_eq!(
            next.effects,
            [answer(Outcome::Unchanged { lead: None })],
            "{gone:?}"
        );
    }

    // The target turned out to be the last visible pane when the deck write landed.
    let resized = after_asked(&chromed(), ask(C, resize(nine_ten(), 98.2)));
    let gesture = ask(
        C,
        Intent::GestureMinimized {
            panes: panes(&[10]),
        },
    );
    let pending = after_asked(&resized, gesture);
    let unchanged = after_asked(&pending, written(C, 1, &[]));
    assert_eq!(unchanged.rows, resized.rows);
    let undone = after_asked(&unchanged, undo(C));
    assert!(
        !undone.rows.contains_key(&team(C)),
        "the earlier resize still goes back to even"
    );

    // A newer shape operation can finish even if the visibility reply never came.
    let newer = after_asked(&pending, undo(C));
    assert!(!newer.rows.contains_key(&team(C)));
    assert_eq!(update(&newer, written(C, 1, &[10])).state, None);

    // A reply from the old page after its replacement's deck handshake.
    let reloaded = after_asked(&pending, deck(20, Load::Loaded, &[roster(C, &[9, 10, 11])]));
    assert_eq!(update(&reloaded, written(C, 1, &[10])).state, None);
}

#[test]
fn a_gesture_before_the_shapes_file_is_read_is_refused_and_changes_nothing() {
    // Each would change C here once read: its arrangement uneven.
    let uneven = custom(c_fixed(1.2, 0.8));
    let read = State {
        rows: BTreeMap::from([(team(C), uneven.clone())]),
        ..chromed()
    };
    for intent in [
        resize(nine_ten(), 50.0),
        Intent::Equalize { track: nine_ten() },
        resize_corner(nine_ten_eleven(), 50.0, 40.0),
        Intent::EqualizeCorner {
            corner: nine_ten_eleven(),
        },
        Intent::GestureMinimized {
            panes: panes(&[10]),
        },
        eleven_onto_nine(How::Swap),
    ] {
        let (taken, _) = stepped(&read, ask(C, intent.clone()));
        assert!(
            taken.rows[&team(C)] != uneven || taken.visibility.contains_key(&team(C)),
            "taken once read: {intent:?}"
        );
        for store in [
            Store::Reading { attempt: 0 },
            Store::Quarantining { attempt: 0 },
        ] {
            let unread = State {
                store,
                ..read.clone()
            };
            let next = update(&unread, ask(C, intent.clone()));
            assert_eq!(next.state, None, "{store:?} {intent:?}");
            assert_eq!(next.effects, [refusal(Refusal::NotRead)]);
        }
    }
}

#[test]
fn a_gesture_asked_with_no_chrome_held_changes_nothing() {
    let before = State {
        rows: BTreeMap::from([(team(C), custom(c_fixed(1.2, 0.8)))]),
        ..with_c()
    };
    for intent in [
        resize(nine_ten(), 50.0),
        Intent::Equalize { track: nine_ten() },
        resize_corner(nine_ten_eleven(), 50.0, 40.0),
        Intent::EqualizeCorner {
            corner: nine_ten_eleven(),
        },
        eleven_onto_nine(How::Swap),
    ] {
        let next = update(&before, ask(C, intent));
        assert_eq!(next.state, None);
        assert_eq!(next.effects, [answer(Outcome::Unchanged { lead: None })]);
    }
    // A release with no cell held: no way to tell where its tracks reach,
    // nor what a half moved beside another holds.
    let uncelled = State {
        chrome: Some(chrome(6.0)),
        ..before
    };
    for intent in [
        resize(nine_ten(), 50.0),
        resize_corner(nine_ten_eleven(), 50.0, 40.0),
        eleven_onto_nine(How::Swap),
        eleven_onto_nine(How::Right),
    ] {
        let next = update(&uncelled, ask(C, intent));
        assert_eq!(next.state, None);
        assert_eq!(next.effects, [answer(Outcome::Unchanged { lead: None })]);
    }
}

// A tile moved by its header.

/// The move of `source` of team 1 of [`FIVE`], `hidden` off the tiles, at
/// the stage of a window 1440 × 900, released on `target`'s `how`.
fn move_of(hidden: &[u64], source: u64, target: u64, how: How) -> Intent {
    Intent::Move {
        zones: zones_ask(&FIVE, hidden, source, WIDE),
        target: PaneId(target),
        how,
    }
}

/// `intent` asked of team 1.
fn of_one(intent: Intent) -> Event {
    Event::Asked {
        ask: AskId(1),
        team: team_1(),
        intent,
    }
}

/// Team 1 as lead + others lays it, `lead` at the left, 3 to 2, `stack`
/// at its right, each part weighing 1.
fn led(lead: u64, stack: Vec<Tree>) -> Shape {
    Shape::Custom(split(
        Axis::Across,
        vec![
            (0.6, focused(lead)),
            (
                0.4,
                split(
                    Axis::Down,
                    stack.into_iter().map(|row| (1.0, row)).collect(),
                ),
            ),
        ],
    ))
}

#[test]
fn a_tile_moved_beside_another_lays_the_tree_of_its_zone_its_step_the_shape_before_and_the_tile() {
    let before = lead_and_others(CELL);
    let laid = before.rows[&team_1()].shape.clone();
    // Figure 8: the analyst beside impl-2, on its right — the stack closes
    // up, and impl-2's row is the two's.
    let (state, effects) = stepped(&before, of_one(move_of(&[], 5, 3, How::Right)));
    assert_eq!(
        effects,
        [answer(Outcome::Applied {
            step: UndoKind::Moved { pane: PaneId(5) }
        })]
    );
    assert_eq!(
        state.rows[&team_1()],
        Row {
            shape: led(
                1,
                vec![
                    leaf(2),
                    split(Axis::Across, vec![(1.0, leaf(3)), (1.0, leaf(5))]),
                    leaf(4),
                ]
            ),
            undo: Some(Step::Shape {
                before: laid.clone(),
                by: Change::Moved { pane: PaneId(5) },
            }),
        }
    );
    assert_eq!(state.rev, before.rev + 1, "written");
    // Undo takes it back in one step.
    let (state, effects) = stepped(&state, of_one(Intent::Undo));
    assert_eq!(effects, [undone(&[])]);
    assert_eq!(
        state.rows[&team_1()],
        Row {
            shape: laid,
            undo: None
        }
    );
}

#[test]
fn a_tile_swapped_with_another_trades_their_places_its_step_the_shape_before_and_the_tile() {
    let before = lead_and_others(CELL);
    let laid = before.rows[&team_1()].shape.clone();
    // impl-2 onto the lead: each takes the other's place, the shares stay.
    let (state, effects) = stepped(&before, of_one(move_of(&[], 3, 1, How::Swap)));
    assert_eq!(
        effects,
        [answer(Outcome::Applied {
            step: UndoKind::Swapped { pane: PaneId(3) }
        })]
    );
    assert_eq!(
        state.rows[&team_1()],
        Row {
            shape: led(3, vec![leaf(2), leaf(1), leaf(4), leaf(5)]),
            undo: Some(Step::Shape {
                before: laid.clone(),
                by: Change::Swapped { pane: PaneId(3) },
            }),
        }
    );
    let (state, effects) = stepped(&state, of_one(Intent::Undo));
    assert_eq!(effects, [undone(&[])]);
    assert_eq!(state.rows[&team_1()].shape, laid);
}

#[test]
fn a_tile_moved_on_the_even_grid_fixes_it_and_undo_takes_the_even_grid_back() {
    let before = holding(Shape::Even, &FIVE, CELL);
    let (state, effects) = stepped(&before, of_one(move_of(&[], 5, 3, How::Right)));
    assert_eq!(
        effects,
        [answer(Outcome::Applied {
            step: UndoKind::Moved { pane: PaneId(5) }
        })]
    );
    let row = &state.rows[&team_1()];
    assert!(matches!(row.shape, Shape::Custom(_)), "{row:?}");
    assert_eq!(
        row.undo,
        Some(Step::Shape {
            before: Shape::Even,
            by: Change::Moved { pane: PaneId(5) },
        })
    );
    let (state, effects) = stepped(&state, of_one(Intent::Undo));
    assert_eq!(effects, [undone(&[])]);
    assert_eq!(state.rows.get(&team_1()), None, "the even grid again");
}

#[test]
fn a_move_is_laid_again_on_the_shape_as_it_stands_a_half_under_the_least_size_refused_as_no_room() {
    let asked = zones_ask(&FIVE, &[], 5, WIDE);
    // At the press, impl-2's row of the stack, 0.4 of the box, halves into
    // two of 33 columns.
    let pressed = zones(&lead_and_others(CELL), &asked).expect("zones");
    let lands = &pressed
        .targets
        .iter()
        .find(|target| target.pane == PaneId(3))
        .and_then(|target| target.zones.iter().find(|zone| zone.how == How::Right))
        .expect("impl-2's right strip")
        .lands;
    assert!(matches!(lands, Lands::Moves { .. }), "{lands:?}");
    // Before the release is written the stack is narrowed to 0.2 of the
    // box: each half would hold 16 columns.
    let narrowed = Shape::Custom(split(
        Axis::Across,
        vec![
            (0.8, leaf(1)),
            (
                0.2,
                split(Axis::Down, (2..=5).map(|id| (1.0, leaf(id))).collect()),
            ),
        ],
    ));
    let before = holding(narrowed, &FIVE, CELL);
    let next = update(&before, of_one(move_of(&[], 5, 3, How::Right)));
    assert_eq!(next.state, None, "nothing changed");
    assert_eq!(next.effects, [refusal(Refusal::NoRoom)]);
}

#[test]
fn a_move_whose_pair_is_no_longer_two_members_on_two_tiles_is_refused_as_gone() {
    let lead_others = lead_and_others(CELL).rows[&team_1()].shape.clone();
    // On the even grid too: the page's frame of the press lays every member
    // it names on a tile, the one gone since as well.
    for shape in [lead_others, Shape::Even] {
        for (members, hidden, why) in [
            (&[1, 2, 4, 5][..], &[][..], "the target left the team"),
            (&[1, 2, 3, 4][..], &[][..], "the source left the team"),
            (&FIVE[..], &[3][..], "the target in the tray"),
        ] {
            let before = holding(shape.clone(), members, CELL);
            let next = update(&before, of_one(move_of(hidden, 5, 3, How::Swap)));
            assert_eq!(next.state, None, "{why} of {shape:?}");
            assert_eq!(
                next.effects,
                [refusal(Refusal::PairGone)],
                "{why} of {shape:?}"
            );
        }
    }
}

#[test]
fn a_tile_released_beside_where_it_stands_already_changes_nothing() {
    let before = lead_and_others(CELL);
    // The analyst under the reviewer: it stands there.
    let next = update(&before, of_one(move_of(&[], 5, 4, How::Below)));
    assert_eq!(next.state, None);
    assert_eq!(next.effects, [answer(Outcome::Unchanged { lead: None })]);
}

#[test]
fn a_tile_moved_where_the_even_grid_stands_it_lays_the_even_grid_its_row_off_the_file() {
    // Two stacked: the second moved to the right of the first stands them
    // side by side, half each, in the deck's order — the even grid.
    let stacked = Shape::Custom(split(Axis::Down, vec![(1.0, leaf(1)), (1.0, leaf(2))]));
    let before = holding(stacked.clone(), &[1, 2], CELL);
    let intent = Intent::Move {
        zones: zones_ask(&[1, 2], &[], 2, WIDE),
        target: PaneId(1),
        how: How::Right,
    };
    let (state, effects) = stepped(&before, of_one(intent));
    assert_eq!(
        effects,
        [answer(Outcome::Applied {
            step: UndoKind::Moved { pane: PaneId(2) }
        })]
    );
    assert_eq!(
        state.rows[&team_1()],
        Row {
            shape: Shape::Even,
            undo: Some(Step::Shape {
                before: stacked,
                by: Change::Moved { pane: PaneId(2) },
            }),
        }
    );
    assert!(
        !doc_of(&state).teams.contains_key(&team_1()),
        "off the file"
    );
}

/// A release on each zone the stage is given is answered as the zone says
/// it lands — moves, stays, no room — and one that moves lays anew exactly
/// the tiles the zone names: the preview and the write are one rule.
#[test]
fn the_machine_answers_each_release_as_its_zone_lands() {
    let seven: Vec<u64> = (1..=7).collect();
    let cases = [
        (lead_and_others(CELL), zones_ask(&FIVE, &[], 5, WIDE)),
        (
            lead_and_others(CELL),
            zones_ask(&FIVE, &[4], 1, LEAST_STAGE),
        ),
        (
            holding(Shape::Even, &seven, CELL),
            zones_ask(&seven, &[2], 7, LEAST_STAGE),
        ),
        // 1 in the tray: 2 | 3 over 4. 3 left of 4 lays the even grid of
        // the four, which the machine writes as the even grid — the one
        // the team holds already, or, from a tree of its own, one that
        // shows the three as they stand.
        (
            holding(Shape::Even, &[1, 2, 3, 4], CELL),
            zones_ask(&[1, 2, 3, 4], &[1], 3, WIDE),
        ),
        (
            holding(
                Shape::Custom(split(
                    Axis::Down,
                    vec![
                        (
                            1.0,
                            split(
                                Axis::Across,
                                vec![(1.0, leaf(1)), (1.0, leaf(2)), (1.0, leaf(3))],
                            ),
                        ),
                        (1.0, leaf(4)),
                    ],
                )),
                &[1, 2, 3, 4],
                CELL,
            ),
            zones_ask(&[1, 2, 3, 4], &[1], 3, WIDE),
        ),
    ];
    let mut seen = [false; 3];
    for (state, asked) in cases {
        let frame_of = |state: &State| {
            let shape = state.shape_of(&team_1(), &asked.frame.members);
            lay(&CHROME, &asked.frame.members, &asked.frame.view, &shape)
        };
        let pressed = zones(&state, &asked).expect("zones");
        for target in &pressed.targets {
            for zone in &target.zones {
                let intent = Intent::Move {
                    zones: asked.clone(),
                    target: target.pane,
                    how: zone.how,
                };
                let (after, effects) = stepped(&state, of_one(intent));
                let pane = asked.source;
                let step = match zone.how {
                    How::Swap => UndoKind::Swapped { pane },
                    How::Left | How::Right | How::Above | How::Below => UndoKind::Moved { pane },
                };
                let at = format!("{:?} {:?}", target.pane, zone.how);
                match &zone.lands {
                    Lands::Moves { tiles } => {
                        seen[0] = true;
                        assert_eq!(effects, [answer(Outcome::Applied { step })], "{at}");
                        let mut named: Vec<PaneId> = tiles.iter().map(|tile| tile.pane).collect();
                        let mut anew = changed(&frame_of(&state), &frame_of(&after));
                        named.sort();
                        anew.sort();
                        assert_eq!(anew, named, "{at}");
                    }
                    Lands::Stays => {
                        seen[1] = true;
                        assert_eq!(effects, [answer(Outcome::Unchanged { lead: None })], "{at}");
                    }
                    Lands::NoRoom => {
                        seen[2] = true;
                        assert_eq!(effects, [refusal(Refusal::NoRoom)], "{at}");
                    }
                }
            }
        }
    }
    assert_eq!(
        seen, [true; 3],
        "a release that moves, one that stays and one with no room"
    );
}

#[test]
fn the_page_s_intents_read_as_it_sends_them() {
    let read = |json: &str| serde_json::from_str::<Intent>(json).expect(json);
    assert_eq!(read(r#"{"kind":"undo"}"#), Intent::Undo);
    assert_eq!(read(r#"{"kind":"evenGrid"}"#), Intent::EvenGrid);
    assert_eq!(read(r#"{"kind":"leadOthers"}"#), FOCUS_TEAM_LEAD);
    let track = r#"{"frame":{"team":"team-c","members":["pane-9","pane-10","pane-11"],"view":{"hidden":[],"maximized":null}},"area":{"width":1000,"height":600},"between":{"before":"pane-9","after":"pane-10"},"alone":false}"#;
    assert_eq!(
        read(&format!(
            r#"{{"kind":"resize","track":{track},"by":-12.5}}"#
        )),
        resize(nine_ten(), -12.5)
    );
    assert_eq!(
        read(&format!(r#"{{"kind":"equalize","track":{track}}}"#)),
        Intent::Equalize { track: nine_ten() }
    );
    assert_eq!(
        read(r#"{"kind":"gestureMinimized","panes":["pane-10","pane-11"]}"#),
        Intent::GestureMinimized {
            panes: panes(&[10, 11])
        }
    );
    let corner = r#"{"frame":{"team":"team-c","members":["pane-9","pane-10","pane-11"],"view":{"hidden":[],"maximized":null}},"area":{"width":1000,"height":600},"across":{"before":"pane-9","after":"pane-10"},"down":{"before":"pane-10","after":"pane-11"},"alone":false}"#;
    assert_eq!(
        read(&format!(
            r#"{{"kind":"resizeCorner","corner":{corner},"by":{{"across":-12.5,"down":40}}}}"#
        )),
        resize_corner(nine_ten_eleven(), -12.5, 40.0)
    );
    assert_eq!(
        read(&format!(r#"{{"kind":"equalizeCorner","corner":{corner}}}"#)),
        Intent::EqualizeCorner {
            corner: nine_ten_eleven()
        }
    );
    let zones = r#"{"frame":{"team":"team-c","members":["pane-9","pane-10","pane-11"],"view":{"hidden":[],"maximized":null}},"area":{"width":1000,"height":600},"source":"pane-11"}"#;
    for (how, said) in [
        (How::Swap, "swap"),
        (How::Left, "left"),
        (How::Right, "right"),
        (How::Above, "above"),
        (How::Below, "below"),
    ] {
        assert_eq!(
            read(&format!(
                r#"{{"kind":"move","zones":{zones},"target":"pane-9","how":"{said}"}}"#
            )),
            eleven_onto_nine(how)
        );
    }
}

// What a door reads.

#[test]
fn a_door_reads_a_team_s_shape_as_the_machine_would_write_it() {
    let state = State {
        chrome: Some(chrome(6.0)),
        cell: Some(cell(16)),
        ..world()
    };
    for ids in [
        &[5, 6, 7, 8][..],
        &[5, 6, 7, 8, 9],
        &[5, 7, 9],
        &[5, 6, 7],
        &[5],
    ] {
        let written = after(
            &state,
            Event::Roster {
                n: 2,
                roster: roster(B, ids),
            },
        );
        let read = state.shape_of(&team(B), &panes(ids));
        let shape = written
            .rows
            .get(&team(B))
            .map_or(Shape::Even, |row| row.shape.clone());
        assert_eq!(read, shape, "{ids:?}");
    }
    assert_eq!(
        state.shape_of(&team(C), &panes(&[1, 2])),
        Shape::Even,
        "no row"
    );
}

#[test]
fn a_door_reads_the_lead_the_machine_holds() {
    // The lead of A is 1; another team's 2 would lead if a door said so.
    let state = world();
    let stood = state.shape_of(&team(A), &panes(&[1, 2, 3, 4]));
    assert_eq!(stood, Shape::Custom(lead_and(1, &[2, 3, 4])));
    let led = State {
        rosters: BTreeMap::from([(
            team(A),
            vec![
                Member {
                    pane: PaneId(1),
                    lead: false,
                },
                Member {
                    pane: PaneId(2),
                    lead: false,
                },
                Member {
                    pane: PaneId(3),
                    lead: true,
                },
            ],
        )]),
        ..state
    };
    assert_ne!(
        led.shape_of(&team(A), &panes(&[1, 2, 3, 4])),
        stood,
        "the lead in the newest's group: its tile is halved instead"
    );
}

// What the page hears.

#[test]
fn retrying_a_read_only_publishes_changes_to_the_temporary_stage() {
    let fresh = State::new(REFERENCE);
    let failed = after(&fresh, loaded(Read::Failed));
    let retry = after(&failed, Event::RetryRead { attempt: 0 });
    let failed_again = after(
        &retry,
        Event::Loaded {
            attempt: 1,
            read: Read::Failed,
        },
    );
    assert!(Snapshot::changed(&failed, 1, Some(&fresh)).is_some());
    assert!(
        Snapshot::changed(&retry, 2, None).is_some(),
        "a new subscription"
    );
    assert!(Snapshot::changed(&retry, 2, Some(&failed)).is_none());
    assert!(Snapshot::changed(&failed_again, 3, Some(&retry)).is_none());

    // A watch may coalesce a retry with a real change.
    let chrome = after(
        &retry,
        Event::Chrome {
            n: 1,
            chrome: chrome(7.0),
        },
    );
    assert_eq!(
        Snapshot::changed(&chrome, 3, Some(&failed)).unwrap().seen,
        1
    );
    let cell = after(&retry, Event::Cell(cell(9)));
    assert!(Snapshot::changed(&cell, 3, Some(&failed)).is_some());
    let restored = after(
        &retry,
        Event::Loaded {
            attempt: 1,
            read: Read::Missing,
        },
    );
    assert_eq!(
        Snapshot::changed(&restored, 3, Some(&failed))
            .unwrap()
            .version,
        3
    );
}

#[test]
fn the_page_hears_whether_the_file_is_read_and_each_team_s_places() {
    assert!(!Snapshot::of(&State::new(REFERENCE), 0).read);
    let state = State {
        rosters: BTreeMap::from([
            (team(A), members(&[1, 2, 3])),
            (team(B), members(&[7, 5, 6])),
            (team(C), members(&[9, 10])),
        ]),
        rows: BTreeMap::from([
            (team(A), custom(lead_and(1, &[3, 2]))),
            (
                team(B),
                Row {
                    shape: Shape::Unreadable(Kept("{}".into())),
                    undo: None,
                },
            ),
        ]),
        ..world()
    };
    assert_eq!(
        Snapshot::of(&state, 0),
        Snapshot {
            version: 0,
            storage: None,
            seen: 1,
            read: true,
            teams: vec![
                TeamShape {
                    team: team(A),
                    custom: true,
                    places: panes(&[1, 3, 2]),
                    lead: Some(PaneId(1)),
                    offers: offered(Offer::Open, Offer::Open, no(Refusal::NothingToUndo)),
                    undo: None,
                },
                TeamShape {
                    team: team(B),
                    custom: false,
                    places: panes(&[7, 5, 6]),
                    lead: Some(PaneId(7)),
                    offers: offered(
                        no(Refusal::AlreadyEven),
                        Offer::Open,
                        no(Refusal::NothingToUndo)
                    ),
                    undo: None,
                },
                TeamShape {
                    team: team(C),
                    custom: false,
                    places: panes(&[9, 10]),
                    lead: Some(PaneId(9)),
                    offers: offered(
                        no(Refusal::AlreadyEven),
                        Offer::Open,
                        no(Refusal::NothingToUndo)
                    ),
                    undo: None,
                },
            ],
        }
    );
}

#[test]
fn the_page_hears_every_item_refused_until_the_shapes_file_is_read() {
    let unread = after(
        &State::new(REFERENCE),
        deck(1, Load::Loaded, &[roster(C, &[9, 10, 11])]),
    );
    let heard = Snapshot::of(&unread, 0);
    assert!(!heard.read);
    assert_eq!(
        heard.teams[0].offers,
        offered(
            no(Refusal::NotRead),
            no(Refusal::NotRead),
            no(Refusal::NotRead)
        )
    );
}

#[test]
fn the_page_hears_each_team_s_lead_its_offers_and_what_its_undo_takes_back() {
    let mut leaderless = members(&[11, 12]);
    leaderless[0].lead = false;
    let state = State {
        rosters: BTreeMap::from([
            (team(A), members(&[1, 2, 3])),
            (team(B), members(&[5, 6, 7])),
            (team(C), members(&[9, 10])),
            (team("team-d"), leaderless),
        ]),
        rows: BTreeMap::from([
            (
                team(A),
                Row {
                    shape: Shape::Even,
                    undo: Some(Step::Shape {
                        before: Shape::Custom(lead_and(1, &[2, 3])),
                        by: Change::EvenGrid,
                    }),
                },
            ),
            (
                team(B),
                Row {
                    shape: Shape::Custom(lead_and(5, &[6, 7])),
                    undo: Some(Step::Minimized(panes(&[6]))),
                },
            ),
            (
                team(C),
                Row {
                    shape: Shape::Custom(lead_others(PaneId(9), &panes(&[9, 10]))),
                    undo: Some(led_from(Shape::Even, 9)),
                },
            ),
        ]),
        ..world()
    };
    let heard: Vec<(Option<PaneId>, Offers, Option<UndoKind>)> = Snapshot::of(&state, 0)
        .teams
        .into_iter()
        .map(|shape| (shape.lead, shape.offers, shape.undo))
        .collect();
    assert_eq!(
        heard,
        [
            (
                Some(PaneId(1)),
                offered(no(Refusal::AlreadyEven), Offer::Open, Offer::Open),
                Some(UndoKind::EvenGrid),
            ),
            (
                Some(PaneId(5)),
                offered(Offer::Open, Offer::Open, Offer::Open),
                Some(UndoKind::Minimized { panes: panes(&[6]) }),
            ),
            (
                Some(PaneId(9)),
                offered(Offer::Open, Offer::Open, Offer::Open),
                Some(UndoKind::LeadOthers { lead: PaneId(9) }),
            ),
            (
                None,
                offered(
                    no(Refusal::AlreadyEven),
                    no(Refusal::NoLead),
                    no(Refusal::NothingToUndo)
                ),
                None,
            ),
        ]
    );
}

/// The shape's items of a team's ⋯: the even grid, lead + others, Undo.
fn offered(even: Offer, lead_others: Offer, undo: Offer) -> Offers {
    Offers {
        even,
        lead_others,
        undo,
    }
}

fn no(refusal: Refusal) -> Offer {
    Offer::Refused { refusal }
}
