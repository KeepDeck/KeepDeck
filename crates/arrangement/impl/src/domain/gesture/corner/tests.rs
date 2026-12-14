use keepdeck_lifecycle_api::PaneId;
use keepdeck_terminal_api::{CellFacts, Grid, StageArea};
use proptest::prelude::*;

use super::super::tests::{
    ask, assert_way, between, boundary, cells_shown, forked_under_the_second, grid, grid_of,
    holding, ids, lead_and_others, two_by_two, weights_beside, EPSILON, FIVE, WIDE,
};
use super::super::{
    picture, pressed, track, Press, PressAsk, Pressed, Track, TrackAsk, TrackRefusal, Way,
};
use super::{
    corner_equalized, corner_released, corner_track, presses, CornerAsk, CornerBy, CornerTrack,
    Toward,
};
use crate::domain::even::is_even;
use crate::domain::frame::{frame, Between, FrameAsk, StageView};
use crate::domain::machine::{update, AskId, Event, Intent, State};
use crate::domain::shape::tests::{leaf, split, tree_of, Seeded};
use crate::domain::shape::{Axis, Shape, Tree};
use crate::domain::tile::tests::{CELL, CHROME};

/// The ask of the corner of team 1 of `members`, `hidden` off the tiles,
/// where the divider between `across.0` and `across.1` meets the one
/// between `down.0` and `down.1`, at the stage of a window 1440 × 900, its
/// boundaries moving `alone` or not.
fn corner(
    members: &[u64],
    hidden: &[u64],
    across: (u64, u64),
    down: (u64, u64),
    alone: bool,
) -> CornerAsk {
    let TrackAsk {
        frame,
        area,
        between: across,
        ..
    } = ask(members, hidden, across, WIDE, alone);
    CornerAsk {
        frame,
        area,
        across,
        down: between(down.0, down.1),
        alone,
    }
}

/// The ask of the divider `at` of the team the corner `asked` is of, at its
/// area, moving as its boundaries do.
fn divider(asked: &CornerAsk, at: Between) -> TrackAsk {
    TrackAsk {
        frame: asked.frame.clone(),
        area: asked.area,
        between: at,
        alone: asked.alone,
    }
}

/// The tracks of the corner `asked` names in `state`, laid from version 1.
fn laid(state: &State, asked: &CornerAsk) -> CornerTrack {
    corner_track(state, 1, asked).expect("a corner's tracks")
}

/// The track of the divider `at` of the corner `asked` is of in `state`,
/// laid from version 1.
fn divider_track(state: &State, asked: &CornerAsk, at: Between) -> Track {
    track(state, 1, &divider(asked, at)).expect("a divider's track")
}

/// Two columns, 1 over 3 and 2 over 4, the second's lower part weighing
/// `lower` to its upper's 1: at 1 the two boundaries down stand on one
/// line, a cross; else two T's.
fn columns(lower: f64) -> State {
    let tree = split(
        Axis::Across,
        vec![
            (1.0, split(Axis::Down, vec![(1.0, leaf(1)), (1.0, leaf(3))])),
            (
                1.0,
                split(Axis::Down, vec![(1.0, leaf(2)), (lower, leaf(4))]),
            ),
        ],
    );
    holding(Shape::Custom(tree), &[1, 2, 3, 4], CELL)
}

/// Team 1 of nine in the even grid: three rows of three.
fn nine() -> (State, Vec<u64>) {
    let members: Vec<u64> = (1..=9).collect();
    (holding(Shape::Even, &members, CELL), members)
}

#[test]
fn the_corner_over_the_analyst_rides_the_tracks_of_its_two_dividers_to_the_bit() {
    // Lead and others in a window 1440 × 900: the boundary above the
    // analyst ends on the one between the lead and the stack.
    let state = lead_and_others(CELL);
    let asked = corner(&FIVE, &[], (1, 2), (4, 5), false);
    let tracks = corner_track(&state, 7, &asked).expect("a corner's tracks");
    let own = |at| track(&state, 7, &divider(&asked, at)).expect("a divider's track");
    assert_eq!(tracks.across, own(between(1, 2)));
    assert_eq!(tracks.down, own(between(4, 5)));
    assert_eq!(
        (tracks.across.axis, tracks.down.axis),
        (Axis::Across, Axis::Down)
    );
    // The plan's numbers: toward the stack, to the half px; down, toward
    // the analyst; toward the lead.
    assert_way(&tracks.across.after, [223.6, 383.6, 407.6], EPSILON);
    assert_way(&tracks.across.after, [224.0, 384.0, 408.0], 0.5);
    let below = &tracks.down.after;
    assert_eq!(
        (below.stop, below.least, below.past),
        (Some(53.5), 117.5, 141.5)
    );
    assert_way(&tracks.across.before, [496.0, 656.0, 680.0], 0.5);
    assert_eq!((tracks.rev, tracks.across.rev, tracks.down.rev), (7, 7, 7));
}

/// Each shape with corners the tests lay: its state, and its members in
/// the deck's order.
fn cornered() -> Vec<(State, Vec<u64>)> {
    let mut shapes = vec![
        (lead_and_others(CELL), FIVE.to_vec()),
        forked_under_the_second(),
        (columns(1.0), vec![1, 2, 3, 4]),
        (columns(2.0), vec![1, 2, 3, 4]),
    ];
    shapes.extend((3..=9).map(|n| {
        let members: Vec<u64> = (1..=n).collect();
        (holding(Shape::Even, &members, CELL), members)
    }));
    shapes
}

#[test]
fn without_alt_each_boundary_of_every_corner_rides_its_first_divider_s_track_to_the_bit() {
    for (state, members) in cornered() {
        let team = ask(&members, &[], (1, 2), WIDE, false).frame;
        let shown = frame(&CHROME, &team, &state.shape_of(&team.team, &team.members));
        assert!(!shown.corners.is_empty(), "{members:?}");
        for met in &shown.corners {
            let asked = CornerAsk {
                frame: team.clone(),
                area: WIDE,
                across: met.across[0],
                down: met.down[0],
                alone: false,
            };
            let tracks = laid(&state, &asked);
            assert_eq!(
                tracks.across,
                divider_track(&state, &asked, met.across[0]),
                "{met:?} of {members:?}"
            );
            assert_eq!(
                tracks.down,
                divider_track(&state, &asked, met.down[0]),
                "{met:?} of {members:?}"
            );
            // Every divider that meets there moves; asked by any of them,
            // the corner is the same.
            for (moving, arms) in [
                (&tracks.across.moving, &met.across),
                (&tracks.down.moving, &met.down),
            ] {
                assert!(arms.iter().all(|arm| moving.contains(arm)), "{met:?}");
            }
            for &across in &met.across {
                for &down in &met.down {
                    let by = CornerAsk {
                        across,
                        down,
                        ..asked.clone()
                    };
                    assert_eq!(laid(&state, &by), tracks, "{met:?} of {members:?}");
                }
            }
        }
    }
}

#[test]
fn in_two_by_two_the_cross_moves_both_dividers_across_and_alone_still_both() {
    let state = two_by_two(Shape::Even);
    let four = [1, 2, 3, 4];
    for alone in [false, true] {
        let tracks = laid(&state, &corner(&four, &[], (1, 2), (2, 3), alone));
        assert_eq!(
            tracks.across.moving,
            [between(1, 2), between(3, 4)],
            "{alone}"
        );
        assert_eq!(tracks.down.moving, [between(2, 3)], "{alone}");
        let riders: Vec<PaneId> = tracks.across.riders.iter().map(|on| on.pane).collect();
        assert_eq!(riders, ids(&four), "{alone}");
    }
    // A divider alone moves itself only: the corner's own are both of its
    // axis that meet there.
    let alone = track(&state, 1, &ask(&four, &[], (1, 2), WIDE, true));
    assert_eq!(alone.expect("a track").moving, [between(1, 2)]);
}

#[test]
fn in_the_even_nine_the_boundary_across_goes_on_to_the_third_row_and_alone_only_where_it_meets() {
    let (state, members) = nine();
    // Where the first third across meets the boundary between the first
    // two rows.
    let linked = laid(&state, &corner(&members, &[], (1, 2), (3, 4), false));
    assert_eq!(
        linked.across.moving,
        [between(1, 2), between(4, 5), between(7, 8)]
    );
    assert_eq!(linked.down.moving, [between(3, 4)]);
    let alone = laid(&state, &corner(&members, &[], (1, 2), (3, 4), true));
    assert_eq!(alone.across.moving, [between(1, 2), between(4, 5)]);
    assert_eq!(alone.down.moving, [between(3, 4)]);
    let riders: Vec<PaneId> = alone.across.riders.iter().map(|on| on.pane).collect();
    assert_eq!(riders, ids(&[1, 2, 4, 5]));
}

#[test]
fn columns_split_evenly_meet_in_a_cross_whose_two_boundaries_down_move_together() {
    let four = [1, 2, 3, 4];
    for alone in [false, true] {
        let tracks = laid(&columns(1.0), &corner(&four, &[], (3, 2), (1, 3), alone));
        assert_eq!(
            tracks.down.moving,
            [between(1, 3), between(2, 4)],
            "{alone}"
        );
        assert_eq!(tracks.across.moving, [between(3, 2)], "{alone}");
    }
    // Split unevenly, the two meet the boundary across in two T's: each
    // moves its own.
    let split = columns(2.0);
    let left = laid(&split, &corner(&four, &[], (3, 2), (1, 3), false));
    assert_eq!(left.down.moving, [between(1, 3)]);
    let right = laid(&split, &corner(&four, &[], (3, 2), (2, 4), false));
    assert_eq!(right.down.moving, [between(2, 4)]);
}

#[test]
fn a_release_past_a_least_size_minimizes_the_sides_past_each_once_in_the_deck_s_order() {
    use Toward::{After, Before};
    let side = |tracks: &CornerTrack, across, down| {
        tracks
            .past
            .iter()
            .find(|past| past.across == across && past.down == down)
            .expect("an entry")
            .side
            .clone()
    };
    let tracks = laid(
        &lead_and_others(CELL),
        &corner(&FIVE, &[], (1, 2), (4, 5), false),
    );
    // One entry for each way the two may be past, one of them at least.
    let ways: Vec<_> = tracks
        .past
        .iter()
        .map(|past| (past.across, past.down))
        .collect();
    assert_eq!(
        ways,
        [
            (Some(Before), None),
            (Some(After), None),
            (None, Some(Before)),
            (None, Some(After)),
            (Some(Before), Some(Before)),
            (Some(Before), Some(After)),
            (Some(After), Some(Before)),
            (Some(After), Some(After)),
        ]
    );
    // One past: its way's side.
    assert_eq!(side(&tracks, Some(Before), None), ids(&[1]));
    assert_eq!(side(&tracks, Some(After), None), ids(&[2, 3, 4, 5]));
    assert_eq!(side(&tracks, None, Some(Before)), ids(&[4]));
    assert_eq!(side(&tracks, None, Some(After)), ids(&[5]));
    // Both: the two sides, each member once.
    assert_eq!(side(&tracks, Some(Before), Some(Before)), ids(&[1, 4]));
    assert_eq!(side(&tracks, Some(Before), Some(After)), ids(&[1, 5]));
    assert_eq!(side(&tracks, Some(After), Some(Before)), ids(&[2, 3, 4, 5]));
    assert_eq!(side(&tracks, Some(After), Some(After)), ids(&[2, 3, 4, 5]));
    // In the deck's order, not the boundaries'.
    let cross = laid(
        &two_by_two(Shape::Even),
        &corner(&[1, 2, 3, 4], &[], (1, 2), (2, 3), false),
    );
    assert_eq!(side(&cross, Some(After), Some(Before)), ids(&[1, 2, 4]));
    assert_eq!(side(&cross, Some(After), Some(After)), ids(&[2, 3, 4]));
    assert_eq!(side(&cross, Some(Before), Some(After)), ids(&[1, 3, 4]));
    // A member off the tiles is on no side.
    let kept = laid(
        &lead_and_others(CELL),
        &corner(&FIVE, &[3], (1, 2), (4, 5), false),
    );
    assert_eq!(side(&kept, Some(After), Some(After)), ids(&[2, 4, 5]));
}

#[test]
fn no_chrome_no_cell_or_no_such_corner_is_no_track() {
    let asked = corner(&FIVE, &[], (1, 2), (4, 5), false);
    let unchromed = State {
        chrome: None,
        ..lead_and_others(CELL)
    };
    assert_eq!(
        corner_track(&unchromed, 1, &asked),
        Err(TrackRefusal::NoChrome)
    );
    let uncelled = State {
        cell: None,
        ..lead_and_others(CELL)
    };
    assert_eq!(
        corner_track(&uncelled, 1, &asked),
        Err(TrackRefusal::NoCell)
    );
    let refused = |state: &State, asked: CornerAsk| {
        assert_eq!(
            corner_track(state, 1, &asked),
            Err(TrackRefusal::NoCorner),
            "{asked:?}"
        );
    };
    let (even, members) = nine();
    // Two dividers that meet nowhere; the two axes the other way round.
    refused(&even, corner(&members, &[], (1, 2), (6, 7), false));
    refused(&even, corner(&members, &[], (3, 4), (1, 2), false));
    // One shown alone; one left on the tiles; two side by side.
    let state = lead_and_others(CELL);
    refused(
        &state,
        CornerAsk {
            frame: FrameAsk {
                view: StageView {
                    hidden: Vec::new(),
                    maximized: Some(PaneId(1)),
                },
                ..asked.frame.clone()
            },
            ..asked.clone()
        },
    );
    refused(&state, corner(&FIVE, &[2, 3, 4, 5], (1, 2), (4, 5), false));
    refused(&state, corner(&FIVE, &[3, 4, 5], (1, 2), (1, 2), false));
}

#[test]
fn a_press_rides_its_divider_s_track_or_its_corner_s_two_as_asked() {
    let state = lead_and_others(CELL);
    let divided = ask(&FIVE, &[], (1, 2), WIDE, false);
    let cornered = corner(&FIVE, &[], (1, 2), (4, 5), false);
    let own = track(&state, 4, &divided).expect("a divider's track");
    assert_eq!(
        pressed(&state, 4, &PressAsk::Divider(divided)),
        Ok(Pressed::Divider(Box::new(own)))
    );
    let tracks = corner_track(&state, 4, &cornered).expect("a corner's tracks");
    assert_eq!(
        pressed(&state, 4, &PressAsk::Corner(cornered.clone())),
        Ok(Pressed::Corner(Box::new(tracks)))
    );
    // A refusal is the kind's own.
    let unchromed = State {
        chrome: None,
        ..lead_and_others(CELL)
    };
    assert_eq!(
        pressed(&unchromed, 4, &PressAsk::Corner(cornered.clone())),
        Err(TrackRefusal::NoChrome)
    );
    let nowhere = CornerAsk {
        down: between(1, 2),
        ..cornered
    };
    assert_eq!(
        pressed(&state, 4, &PressAsk::Corner(nowhere)),
        Err(TrackRefusal::NoCorner)
    );
}

// The release and the double-click.

/// The tree of `shape` once the corner `asked` names is released with its
/// boundaries `by` from the press, laid in [`CHROME`], counted with
/// [`CELL`].
fn release(shape: &Shape, asked: &CornerAsk, by: (f64, f64)) -> Option<Tree> {
    let by = CornerBy {
        across: by.0,
        down: by.1,
    };
    corner_released(shape, &CHROME, &CELL, asked, by)
}

/// 1 over 3 at the left, 5 between, 2 over 4 at the right — 0.6, 1 and
/// 1.4 across, each column 0.7 to 1.3 down — with 5 hidden: the two
/// boundaries down meet the one across in a cross.
fn hidden_between() -> Tree {
    let column = |upper, lower| split(Axis::Down, vec![(0.7, leaf(upper)), (1.3, leaf(lower))]);
    split(
        Axis::Across,
        vec![(0.6, column(1, 3)), (1.0, leaf(5)), (1.4, column(2, 4))],
    )
}

#[test]
fn a_corner_release_moves_the_shares_of_both_boundaries_each_sum_kept_to_the_bit() {
    let shape = Shape::Custom(hidden_between());
    let asked = corner(&[1, 2, 3, 4, 5], &[5], (3, 2), (1, 3), false);
    let mut seen = 0;
    for across in [-300.0, -120.5, -7.3, 0.0, 33.3, 250.0, 410.7] {
        for down in [-230.0, -41.9, 0.0, 9.1, 77.7, 300.2] {
            let Some(tree) = release(&shape, &asked, (across, down)) else {
                assert_eq!((across, down), (0.0, 0.0), "only no travel lays nothing");
                continue;
            };
            let columns = weights_beside(&tree, 5);
            assert_eq!(columns[0] + columns[2], 2.0, "across at {across}, {down}");
            assert_eq!(columns[1], 1.0, "the hidden part's at {across}, {down}");
            assert_eq!(
                columns[0] == 0.6,
                across == 0.0,
                "the boundary across moves by its own travel: {across}, {down}"
            );
            for pane in [1, 2] {
                let rows = weights_beside(&tree, pane);
                assert_eq!(rows[0] + rows[1], 2.0, "{pane} at {across}, {down}");
                assert_eq!(
                    rows[0] == 0.7,
                    down == 0.0,
                    "the boundaries down move by their own travel: {pane} at {across}, {down}"
                );
            }
            // The two columns' boundaries down are one line, and move so.
            assert_eq!(weights_beside(&tree, 1), weights_beside(&tree, 2));
            seen += 1;
        }
    }
    assert_eq!(seen, 7 * 6 - 1);
}

#[test]
fn each_boundary_of_a_corner_stands_its_pairs_equal_by_its_own_pair() {
    // Two by two in the even grid: within 6 px across, only the boundary
    // down moves — and the other way round.
    let cross = corner(&[1, 2, 3, 4], &[], (1, 2), (2, 3), false);
    let shape = two_by_two(Shape::Even).shape_of(&cross.frame.team, &cross.frame.members);
    let moved = release(&shape, &cross, (5.9, 40.0)).expect("the boundary down moved");
    assert_eq!(weights_beside(&moved, 1), [1.0, 1.0]);
    assert_eq!(weights_beside(&moved, 3), [1.0, 1.0]);
    let rows = row_weights(&moved);
    assert!(rows[0] > rows[1] && rows[0] + rows[1] == 2.0, "{rows:?}");
    let moved = release(&shape, &cross, (40.0, -5.9)).expect("the boundary across moved");
    assert_eq!(row_weights(&moved), [1.0, 1.0]);
    let columns = weights_beside(&moved, 1);
    assert!(columns[0] > columns[1], "{columns:?}");
    // Within 6 px both ways, or no travel: nothing moves.
    for by in [(5.9, -5.9), (-3.0, 4.0), (0.0, 0.0)] {
        assert_eq!(release(&shape, &cross, by), None, "{by:?}");
    }
    // 1 and 2 over 3 and 4, each pair across 1.2 to 0.8: 818.4 and 545.6
    // px, equal 136.4 px to the left. Released 4 px short of it and 50 px
    // down, the pairs across stand equal to the bit, and the boundary down
    // goes its 50 px.
    let row = |pair: [u64; 2]| {
        split(
            Axis::Across,
            vec![(1.2, leaf(pair[0])), (0.8, leaf(pair[1]))],
        )
    };
    let uneven = Shape::Custom(split(
        Axis::Down,
        vec![(1.0, row([1, 2])), (1.0, row([3, 4]))],
    ));
    let even = release(&uneven, &cross, (-136.4 + 4.0, 50.0)).expect("a tree");
    assert_eq!(weights_beside(&even, 1), [1.0, 1.0]);
    assert_eq!(weights_beside(&even, 3), [1.0, 1.0]);
    let rows = row_weights(&even);
    assert!(rows[0] > 1.0 && rows[0] + rows[1] == 2.0, "{rows:?}");
    let near = release(&uneven, &cross, (-136.4 + 6.1, 50.0)).expect("a tree");
    assert_ne!(weights_beside(&near, 1), [1.0, 1.0]);
}

#[test]
fn a_boundary_of_a_corner_the_cursor_did_not_move_stands_as_it_stood_however_near_equal() {
    // 1 and 2 over 3 and 4, each boundary within 6 px of where its pair is
    // equal: 1.005 to 0.995 across, 3.4 px; 1.01 to 0.99 down, 4.3 px.
    let row = |pair: [u64; 2]| {
        split(
            Axis::Across,
            vec![(1.005, leaf(pair[0])), (0.995, leaf(pair[1]))],
        )
    };
    let near = Shape::Custom(split(
        Axis::Down,
        vec![(1.01, row([1, 2])), (0.99, row([3, 4]))],
    ));
    let cross = corner(&[1, 2, 3, 4], &[], (1, 2), (2, 3), false);
    // Straight across: the rows stand as they weigh, to the bit.
    let across = release(&near, &cross, (100.0, 0.0)).expect("the boundary across moved");
    assert_eq!(row_weights(&across), [1.01, 0.99]);
    assert!(weights_beside(&across, 1)[0] > 1.005, "{across:?}");
    // Straight down: the columns of both rows do.
    let down = release(&near, &cross, (0.0, 100.0)).expect("the boundary down moved");
    for pane in [1, 3] {
        assert_eq!(weights_beside(&down, pane), [1.005, 0.995], "{pane}");
    }
    assert!(row_weights(&down)[0] > 1.01, "{down:?}");
    // A px of travel is a release of it: within 6 px, it stands equal.
    let moved = release(&near, &cross, (100.0, 1.0)).expect("both moved");
    assert_eq!(row_weights(&moved), [1.0, 1.0]);
    assert_eq!(release(&near, &cross, (0.0, 0.0)), None, "no travel");
}

/// The weights of the parts of `tree`, a split of rows.
fn row_weights(tree: &Tree) -> Vec<f64> {
    let Tree::Split { parts, .. } = tree else {
        panic!("rows: {tree:?}");
    };
    parts.iter().map(|part| part.weight).collect()
}

#[test]
fn a_corner_double_clicked_evens_both_boundaries_splits_out_and_alone_only_where_it_meets() {
    // Nine, three rows of three, each row 1.5, 0.75 and 0.75 across, the
    // rows 1.4, 0.8 and 0.8 down.
    let row = |first: u64| {
        split(
            Axis::Across,
            vec![
                (1.5, leaf(first)),
                (0.75, leaf(first + 1)),
                (0.75, leaf(first + 2)),
            ],
        )
    };
    let uneven = split(
        Axis::Down,
        vec![(1.4, row(1)), (0.8, row(4)), (0.8, row(7))],
    );
    let shape = Shape::Custom(uneven);
    let members: Vec<u64> = (1..=9).collect();
    let pressed = |alone| corner(&members, &[], (1, 2), (3, 4), alone);
    let linked = corner_equalized(&shape, &CHROME, &pressed(false)).expect("a tree");
    assert!(is_even(&linked, &ids(&members)), "{linked:?}");
    let alone = corner_equalized(&shape, &CHROME, &pressed(true)).expect("a tree");
    assert_eq!(row_weights(&alone), [1.0, 1.0, 1.0]);
    assert_eq!(weights_beside(&alone, 1), [1.0, 1.0, 1.0]);
    assert_eq!(weights_beside(&alone, 4), [1.0, 1.0, 1.0]);
    assert_eq!(
        weights_beside(&alone, 7),
        [1.5, 0.75, 0.75],
        "the third row's boundary meets the corner nowhere"
    );
    // Even already, or no such corner: nothing.
    let even = Shape::Custom(linked);
    assert_eq!(corner_equalized(&even, &CHROME, &pressed(false)), None);
    assert_eq!(
        corner_equalized(&Shape::Even, &CHROME, &pressed(true)),
        None
    );
    let nowhere = corner(&members, &[], (1, 2), (6, 7), false);
    assert_eq!(corner_equalized(&shape, &CHROME, &nowhere), None);
}

// The tracks' promise, kept by the release: the machine takes it, the
// frame is laid anew at the press's area, its cells counted.

/// Team 1's state once the corner `asked` names is released with its
/// boundaries `by` from the press, as the machine takes the release.
fn released_by_the_machine(state: &State, asked: &CornerAsk, by: CornerBy) -> State {
    let next = update(
        state,
        Event::Asked {
            ask: AskId(1),
            team: asked.frame.team.clone(),
            intent: Intent::ResizeCorner {
                corner: asked.clone(),
                by,
            },
        },
    );
    next.state.unwrap_or_else(|| state.clone())
}

/// The grid the tile of `pane` holds with the corner's boundaries `by` from
/// the press, as the page reads its two `tracks`: its columns as the track
/// across counts them, its rows as the track down does — a track counting
/// the other axis as at the press — or, on neither track, the grid it
/// `held`.
fn promised(tracks: &CornerTrack, pane: PaneId, by: CornerBy, held: Grid) -> Grid {
    let on = |track: &Track, by: f64| {
        let moving = track.grids.iter().any(|tile| tile.pane == pane);
        moving.then(|| grid_of(track, pane.0, by))
    };
    let (across, down) = (on(&tracks.across, by.across), on(&tracks.down, by.down));
    match (across, down) {
        (None, None) => held,
        (across, down) => Grid {
            cols: across.or(down).map_or(held.cols, |grid| grid.cols),
            rows: down.or(across).map_or(held.rows, |grid| grid.rows),
        },
    }
}

/// Released where the cursor `d` along the ways `toward` — the part after
/// a boundary for 1, before it for −1; across, then down — stands the two
/// boundaries, every tile of the team the corner `asked` is of holds in the
/// new frame the grid its two tracks promised it there, and every other
/// tile the grid it held; and the corner pressed again shows each tile the
/// grid it holds. The state the release leaves, and the boundaries' travel.
fn assert_kept(
    state: &State,
    asked: &CornerAsk,
    d: (f64, f64),
    toward: (f64, f64),
) -> (State, CornerBy) {
    let tracks = laid(state, asked);
    let along = |track: &Track, d: f64, toward: f64| {
        let way = if toward > 0.0 {
            &track.after
        } else {
            &track.before
        };
        toward * boundary(way, d)
    };
    let by = CornerBy {
        across: along(&tracks.across, d.0, toward.0),
        down: along(&tracks.down, d.1, toward.1),
    };
    let shown = divider(asked, asked.across);
    let before = cells_shown(state, &shown);
    let next = released_by_the_machine(state, asked, by);
    let after = cells_shown(&next, &shown);
    assert_eq!(after.len(), before.len());
    for (&(pane, grid), &(was, held)) in after.iter().zip(&before) {
        assert_eq!(pane, was);
        assert_eq!(
            grid,
            promised(&tracks, pane, by, held),
            "{pane:?} released at {by:?} ({d:?} along)"
        );
    }
    let again = corner_track(&next, 2, asked).expect("the corner pressed again");
    let still = CornerBy {
        across: 0.0,
        down: 0.0,
    };
    for &(pane, grid) in &after {
        assert_eq!(
            promised(&again, pane, still, grid),
            grid,
            "{pane:?} pressed again after {by:?}"
        );
    }
    (next, by)
}

#[test]
fn released_at_both_stops_or_both_least_sizes_each_tile_holds_the_grids_the_two_tracks_showed() {
    let state = lead_and_others(CELL);
    let asked = corner(&FIVE, &[], (1, 2), (4, 5), false);
    let tracks = laid(&state, &asked);
    let shown = divider(&asked, asked.across);
    let cells = |state: &State| -> Vec<Grid> {
        cells_shown(state, &shown)
            .into_iter()
            .map(|(_, grid)| grid)
            .collect()
    };
    // Both at their stops, 10 px into the hold: the lead 130 × 52, impl-1
    // and impl-2 40 × 11, the analyst 40 × 8, the reviewer as the track down
    // counts it.
    let (stop_across, stop_down) = (
        tracks.across.after.stop.expect("a stop across"),
        tracks.down.after.stop.expect("a stop down"),
    );
    let (next, by) = assert_kept(
        &state,
        &asked,
        (stop_across + 10.0, stop_down + 10.0),
        (1.0, 1.0),
    );
    assert_eq!(
        by,
        CornerBy {
            across: stop_across,
            down: stop_down,
        }
    );
    let reviewer = grid_of(&tracks.down, 4, by.down).rows;
    assert_eq!(
        cells(&next),
        [
            grid(130, 52),
            grid(40, 11),
            grid(40, 11),
            grid(40, reviewer),
            grid(40, 8),
        ]
    );
    // Both at their least: the stack 20 columns, the analyst 4 rows.
    let past = |track: &Track| track.after.past - 10.0;
    let (next, by) = assert_kept(
        &state,
        &asked,
        (past(&tracks.across), past(&tracks.down)),
        (1.0, 1.0),
    );
    assert_eq!(
        (by.across, by.down),
        (tracks.across.after.least, tracks.down.after.least)
    );
    let grids = cells(&next);
    assert!(grids[1..].iter().all(|grid| grid.cols == 20), "{grids:?}");
    assert_eq!(grids[4], grid(20, 4));
    let again = laid(&next, &asked);
    assert!(
        again.across.after.least < EPSILON,
        "{:?}",
        again.across.after
    );
    assert!(again.down.after.least < EPSILON, "{:?}", again.down.after);
}

#[test]
fn released_on_a_split_inside_a_part_each_tile_holds_columns_across_and_rows_down() {
    // The four of two by two, the boundary across 100 px right, 5 forked
    // under 2: the cross where the boundary across meets the rows'.
    let (state, members) = forked_under_the_second();
    let cross = corner(&members, &[], (1, 2), (5, 3), false);
    let tracks = laid(&state, &cross);
    assert_eq!(tracks.across.moving, [between(1, 2), between(3, 4)]);
    assert_eq!(tracks.down.moving, [between(5, 3)]);
    let (next, by) = assert_kept(&state, &cross, (60.0, 90.0), (-1.0, 1.0));
    assert!(by.across < -6.0 && by.down > 6.0, "{by:?}");
    // Every tile moved both ways: 2 and 5 share the row's height by the
    // split between them.
    let held = cells_shown(&state, &divider(&cross, cross.across));
    let now = cells_shown(&next, &divider(&cross, cross.across));
    for ((pane, was), (_, grid)) in held.iter().zip(&now) {
        assert_ne!(was.cols, grid.cols, "{pane:?}");
        assert_ne!(was.rows, grid.rows, "{pane:?}");
    }
    // The T inside the upper row, where the boundary between 2 and 5 ends
    // on the one across.
    let t = corner(&members, &[], (1, 2), (2, 5), false);
    assert_kept(&next, &t, (30.0, 20.0), (1.0, -1.0));
}

/// Where each boundary of the corner `asked` names in `state` stands its
/// own pair's two parts equal — the travel from the press across, then
/// down — around which a release snaps.
fn equal_at(state: &State, asked: &CornerAsk) -> (f64, f64) {
    let shape = state.shape_of(&asked.frame.team, &asked.frame.members);
    let picture = picture(&CHROME, &shape, &asked.frame).expect("a picture");
    let (across, down) = presses(&picture, asked, CHROME.gap).expect("the corner's presses");
    let at = |press: &Press| {
        let (before, after) = press
            .spans(&press.divider, &asked.area)
            .expect("its pair's spans");
        (after - before) / 2.0
    };
    (at(&across), at(&down))
}

/// The cursor's travel along `way`, to an eighth of a px, short of the
/// release past its least size: anywhere (`place` 0), on the hold at its
/// stop (1), or at the least size (2), `along` the stretch.
fn travel(way: &Way, place: usize, along: f64) -> f64 {
    let reached = way.past - 24.0;
    let d = match (place, way.stop) {
        (1, Some(stop)) => stop + along * 24.0,
        (2, _) => reached + along * 24.0,
        _ => along * way.past,
    };
    (d * 8.0).ceil() / 8.0
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// Whatever the stage, the team and the corner, released wherever the
    /// cursor stands each boundary short of a release past the least size
    /// — and further than 6 px from where its own pair's two parts are
    /// equal — every tile holds in the new frame the grid the two tracks
    /// promised it there, and every other tile the grid it held; pressed
    /// again, the corner's tracks show each tile the grid it holds.
    #[test]
    fn released_anywhere_on_both_ways_each_tile_holds_the_grid_the_two_tracks_showed(
        width in 800u32..=2600,
        height in 500u32..=1500,
        shape in 0usize..9,
        pressed in 0usize..16,
        toward in (prop::sample::select(vec![-1.0, 1.0]), prop::sample::select(vec![-1.0, 1.0])),
        place in (0usize..3, 0usize..3),
        along in (0.0f64..1.0, 0.0f64..1.0),
        alone in any::<bool>(),
        scroller in any::<bool>(),
    ) {
        let cell = CellFacts {
            track: if scroller { 15.0 } else { 0.0 },
            ..CELL
        };
        // Lead and others of five, the even grid of three to nine, or the
        // four with 5 forked under 2.
        let (mut state, members) = match shape {
            0 => (lead_and_others(cell), FIVE.to_vec()),
            8 => forked_under_the_second(),
            n => {
                let members: Vec<u64> = (1..=n as u64 + 2).collect();
                (holding(Shape::Even, &members, cell), members)
            }
        };
        state.cell = Some(cell);
        let area = StageArea {
            width: f64::from(width),
            height: f64::from(height),
        };
        let team = ask(&members, &[], (1, 2), area, false).frame;
        let shown = frame(&CHROME, &team, &state.shape_of(&team.team, &team.members));
        let met = &shown.corners[pressed % shown.corners.len()];
        let asked = CornerAsk {
            frame: team,
            area,
            across: met.across[0],
            down: met.down[0],
            alone,
        };
        kept_on_the_way(&state, &asked, toward, place, along)?;
    }

    /// Whatever the person's arrangement, its members off the tiles, the
    /// stage and the corner: without ⌥ each boundary rides its own
    /// divider's track, to the bit; and released anywhere short of a
    /// release past the least size — further than 6 px from where its own
    /// pair's two parts are equal — the two tracks keep their promise.
    #[test]
    fn in_any_arrangement_a_corner_rides_its_dividers_tracks_and_keeps_their_promise(
        seed in any::<u64>(),
        n in 3u64..=10,
        width in 800u32..=2600,
        height in 500u32..=1500,
        pressed in 0usize..16,
        toward in (prop::sample::select(vec![-1.0, 1.0]), prop::sample::select(vec![-1.0, 1.0])),
        place in (0usize..3, 0usize..3),
        along in (0.0f64..1.0, 0.0f64..1.0),
        alone in any::<bool>(),
    ) {
        let mut seeded = Seeded(seed);
        let members: Vec<u64> = (1..=n).collect();
        let places = seeded.shuffled(&members);
        let tree = tree_of(&ids(&places), &mut seeded);
        let hidden: Vec<u64> = places
            .iter()
            .copied()
            .filter(|_| seeded.below(5) == 0)
            .collect();
        let state = holding(Shape::Custom(tree), &members, CELL);
        let area = StageArea {
            width: f64::from(width),
            height: f64::from(height),
        };
        let team = ask(&members, &hidden, (1, 2), area, false).frame;
        let shown = frame(&CHROME, &team, &state.shape_of(&team.team, &team.members));
        prop_assume!(!shown.corners.is_empty());
        let met = &shown.corners[pressed % shown.corners.len()];
        let asked = CornerAsk {
            frame: team,
            area,
            across: met.across[0],
            down: met.down[0],
            alone,
        };
        if !alone {
            let tracks = laid(&state, &asked);
            prop_assert_eq!(tracks.across, divider_track(&state, &asked, met.across[0]));
            prop_assert_eq!(tracks.down, divider_track(&state, &asked, met.down[0]));
        }
        kept_on_the_way(&state, &asked, toward, place, along)?;
    }
}

/// The corner `asked` names in `state` released where the cursor stands
/// each boundary — at `place` of its way `toward`, `along` it ([`travel`]),
/// short of a release past the least size — every tile holds the grid its
/// two tracks promised it there ([`assert_kept`]). A boundary within 6 px
/// of where its own pair's two parts are equal is no case: a release there
/// stands the pair equal.
fn kept_on_the_way(
    state: &State,
    asked: &CornerAsk,
    toward: (f64, f64),
    place: (usize, usize),
    along: (f64, f64),
) -> Result<(), TestCaseError> {
    let tracks = laid(state, asked);
    let way = |track: &Track, toward: f64| {
        if toward > 0.0 {
            track.after.clone()
        } else {
            track.before.clone()
        }
    };
    let (across, down) = (way(&tracks.across, toward.0), way(&tracks.down, toward.1));
    let d = (
        travel(&across, place.0, along.0),
        travel(&down, place.1, along.1),
    );
    let by = (
        toward.0 * boundary(&across, d.0),
        toward.1 * boundary(&down, d.1),
    );
    let even = equal_at(state, asked);
    prop_assume!((by.0 - even.0).abs() > 6.0 + 1e-6);
    prop_assume!((by.1 - even.1).abs() > 6.0 + 1e-6);
    assert_kept(state, asked, d, toward);
    Ok(())
}
