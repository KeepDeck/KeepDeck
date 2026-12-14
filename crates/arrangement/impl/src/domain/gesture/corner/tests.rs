use keepdeck_lifecycle_api::PaneId;

use super::super::tests::{
    ask, assert_way, between, forked_under_the_second, holding, ids, lead_and_others, two_by_two,
    EPSILON, FIVE, WIDE,
};
use super::super::{pressed, track, PressAsk, Pressed, Track, TrackAsk, TrackRefusal};
use super::{corner_track, CornerAsk, CornerTrack, Toward};
use crate::domain::frame::{frame, Between, FrameAsk, StageView};
use crate::domain::machine::State;
use crate::domain::shape::tests::{leaf, split};
use crate::domain::shape::{Axis, Shape};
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
