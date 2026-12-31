use keepdeck_lifecycle_api::{PaneId, TeamId};
use keepdeck_terminal_api::{cells_of, CellFacts, CellMetrics, Grid, StageArea};
use proptest::prelude::*;

use super::{
    equalized, holds, pair_in, path, picture, press, released, split_between, track, Equal,
    InnerDivider, InnerEdge, Piece, Press, Rider, TileEdge, Track, TrackAsk, TrackRefusal, Way,
};
use crate::domain::chrome::Reference;
use crate::domain::even::is_even;
use crate::domain::frame::{frame, framed, Between, Edge, Frame, FrameAsk, StageView};
use crate::domain::lead::lead_others;
use crate::domain::machine::{update, AskId, Event, Intent, Member, Roster, Row, State, Store};
use crate::domain::shape::tests::{leaf, split};
use crate::domain::shape::{Axis, Kept, Shape, Tree};
use crate::domain::tile::tests::{CELL, CHROME};

/// Far below a pixel, far above f64's noise on a stage of a few thousand.
pub(crate) const EPSILON: f64 = 1e-9;

/// The stage of a window 1440 × 900: the window less the strip's column and
/// the deck's bar of [`CHROME`].
pub(crate) const WIDE: StageArea = StageArea {
    width: 1382.0,
    height: 870.0,
};

/// The team lead and others is laid for: the lead 1, then impl-1 2, impl-2
/// 3, the reviewer 4 and the analyst 5, in the deck's order.
pub(crate) const FIVE: [u64; 5] = [1, 2, 3, 4, 5];

/// The least window the app is made.
const REFERENCE: Reference = Reference {
    width: 800.0,
    height: 500.0,
};

pub(crate) fn ids(panes: &[u64]) -> Vec<PaneId> {
    panes.iter().copied().map(PaneId).collect()
}

pub(super) fn between(before: u64, after: u64) -> Between {
    Between {
        before: PaneId(before),
        after: PaneId(after),
    }
}

pub(crate) fn team() -> TeamId {
    TeamId("team-1".into())
}

/// The arrangement holding [`CHROME`], `cell` and the teams' shapes read,
/// with team 1 of `members`, 1 its lead, in `shape`.
pub(crate) fn holding(shape: Shape, members: &[u64], cell: CellFacts) -> State {
    let roster: Vec<Member> = members
        .iter()
        .map(|&id| Member {
            pane: PaneId(id),
            lead: id == 1,
        })
        .collect();
    let mut state = State {
        cell: Some(cell),
        chrome: Some(CHROME),
        store: Store::Read { writable: true },
        ..State::new(REFERENCE)
    };
    state.rosters.insert(team(), roster);
    state.rows.insert(team(), Row { shape, undo: None });
    state
}

/// Team 1 of [`FIVE`] arranged lead and others: the lead at the left, 3 to
/// 2, the four others stacked at its right.
pub(crate) fn lead_and_others(cell: CellFacts) -> State {
    let members: Vec<Member> = FIVE
        .iter()
        .map(|&id| Member {
            pane: PaneId(id),
            lead: id == 1,
        })
        .collect();
    let shape = Shape::Custom(lead_others(PaneId(1), &members));
    holding(shape, &FIVE, cell)
}

/// The ask for the divider between `before` and `after` of team 1 of
/// `members`, `hidden` off the tiles, at `area`, moving `alone` or not.
pub(super) fn ask(
    members: &[u64],
    hidden: &[u64],
    at: (u64, u64),
    area: StageArea,
    alone: bool,
) -> TrackAsk {
    TrackAsk {
        frame: FrameAsk {
            team: team(),
            members: ids(members),
            view: StageView {
                hidden: ids(hidden),
                maximized: None,
            },
        },
        area,
        between: between(at.0, at.1),
        alone,
    }
}

/// The track of the divider between `before` and `after` of team 1 of
/// [`FIVE`], every member on a tile, at the stage of a window 1440 × 900.
fn five(state: &State, at: (u64, u64)) -> Track {
    track(state, 7, &ask(&FIVE, &[], at, WIDE, false)).expect("a track")
}

/// The grid `pane`'s tile holds with the boundary `by` from the press, as
/// the page reads the track: the last of its grids from at most `by`.
pub(super) fn grid_of(track: &Track, pane: u64, by: f64) -> Grid {
    let tile = track
        .grids
        .iter()
        .find(|tile| tile.pane == PaneId(pane))
        .expect("a moving tile");
    tile.grids
        .iter()
        .rev()
        .find(|step| step.from <= by)
        .expect("a grid from the way's end on")
        .grid
}

/// Where the boundary stands with the cursor `d` along `way`, as the page
/// reads the track: on the last piece from at most `d`, never past the
/// least size.
pub(super) fn boundary(way: &Way, d: f64) -> f64 {
    let piece = way
        .pieces
        .iter()
        .rev()
        .find(|piece| piece.from <= d)
        .expect("a piece from the press on");
    (piece.at + piece.rate * (d - piece.from)).min(way.least)
}

pub(crate) fn grid(cols: u16, rows: u16) -> Grid {
    Grid { cols, rows }
}

fn near(got: f64, want: f64, within: f64) -> bool {
    (got - want).abs() <= within
}

/// The stop, the least size and the release past it of `way`, each within
/// `within` of `want`.
pub(super) fn assert_way(way: &Way, want: [f64; 3], within: f64) {
    let stop = way.stop.expect("a stop");
    assert!(
        near(stop, want[0], within)
            && near(way.least, want[1], within)
            && near(way.past, want[2], within),
        "{way:?} against {want:?}"
    );
}

#[test]
fn the_boundary_to_the_stack_stops_at_40_columns_and_goes_no_further_than_20() {
    let track = five(&lead_and_others(CELL), (1, 2));
    // Each of the four's holes is 543.6 px: 320 hold 40 columns, 160 hold 20.
    assert_way(&track.after, [223.6, 383.6, 407.6], EPSILON);
    // The plan's numbers, to the half px.
    assert_way(&track.after, [224.0, 384.0, 408.0], 0.5);
    assert_eq!(track.after.side, ids(&[2, 3, 4, 5]));
    assert_eq!(track.after.holders, ids(&[2, 3, 4, 5]));
    // Toward the lead, whose hole is 816.4 px.
    assert_way(&track.before, [496.0, 656.0, 680.0], 0.5);
    assert_eq!(track.before.side, ids(&[1]));
    assert_eq!(track.before.holders, ids(&[1]));
    assert_eq!(track.axis, Axis::Across);
    assert_eq!(track.moving, [between(1, 2)]);
    let rider = |pane, edge| Rider {
        pane: PaneId(pane),
        edge,
    };
    assert_eq!(
        track.riders,
        [
            rider(1, TileEdge::Right),
            rider(2, TileEdge::Left),
            rider(3, TileEdge::Left),
            rider(4, TileEdge::Left),
            rider(5, TileEdge::Left),
        ]
    );
    assert_eq!(track.rev, 7);
}

#[test]
fn the_track_s_line_is_the_pressed_divider_s_in_the_frame_the_stage_shows() {
    let state = lead_and_others(CELL);
    let track = five(&state, (1, 2));
    let shown = frame(
        &CHROME,
        &ask(&FIVE, &[], (1, 2), WIDE, false).frame,
        &state.shape_of(&team(), &ids(&FIVE)),
    );
    let pressed = shown.dividers[0];
    assert_eq!(pressed.between, between(1, 2));
    assert_eq!(track.line, shown.across[pressed.line as usize]);
}

#[test]
fn with_the_old_scroller_s_track_beside_the_grid_the_stops_come_sooner() {
    let legacy = CellFacts {
        track: 15.0,
        ..CELL
    };
    let track = five(&lead_and_others(legacy), (1, 2));
    assert_way(&track.after, [208.6, 368.6, 392.6], EPSILON);
    assert_way(&track.after, [209.0, 369.0, 393.0], 0.5);
}

#[test]
fn the_boundary_above_the_analyst_stops_at_8_rows_and_goes_no_further_than_4() {
    let track = five(&lead_and_others(CELL), (4, 5));
    // The analyst's hole is 181.5 px tall: 128 hold 8 rows, 64 hold 4.
    let after = &track.after;
    assert_eq!(
        (after.stop, after.least, after.past),
        (Some(53.5), 117.5, 141.5)
    );
    assert_eq!(after.side, ids(&[5]));
    assert_eq!(track.axis, Axis::Down);
    let rider = |pane, edge| Rider {
        pane: PaneId(pane),
        edge,
    };
    assert_eq!(
        track.riders,
        [rider(4, TileEdge::Bottom), rider(5, TileEdge::Top)]
    );
    assert_eq!(track.before.side, ids(&[4]));
}

#[test]
fn at_the_stop_the_lead_holds_130_by_52_and_the_others_40_by_11() {
    let track = five(&lead_and_others(CELL), (1, 2));
    let stop = track.after.stop.expect("a stop");
    // The boundary stands at the stop while the cursor travels the hold.
    for d in [stop, stop + 10.0, stop + 24.0] {
        assert_eq!(boundary(&track.after, d), stop);
    }
    assert_eq!(grid_of(&track, 1, stop), grid(130, 52));
    for pane in [2, 3, 4, 5] {
        assert_eq!(grid_of(&track, pane, stop), grid(40, 11), "{pane}");
    }
}

#[test]
fn at_the_least_the_analyst_holds_67_by_4_and_the_reviewer_67_by_18() {
    let track = five(&lead_and_others(CELL), (4, 5));
    let least = track.after.least;
    assert_eq!(grid_of(&track, 5, least), grid(67, 4));
    assert_eq!(grid_of(&track, 4, least), grid(67, 18));
    // At the stop, the analyst's 8 rows.
    assert_eq!(grid_of(&track, 5, 53.5), grid(67, 8));
    assert_eq!(grid_of(&track, 5, 0.0), grid(67, 11));
}

#[test]
fn each_moving_tile_holds_the_cells_of_its_hole_wherever_the_boundary_stands() {
    let state = lead_and_others(CELL);
    let track = five(&state, (1, 2));
    let shown = frame(
        &CHROME,
        &ask(&FIVE, &[], (1, 2), WIDE, false).frame,
        &state.shape_of(&team(), &ids(&FIVE)),
    );
    let (lo, hi) = (-track.before.least, track.after.least);
    assert!(
        lo > -1382.0 && hi < 1382.0,
        "a way within the stage: {lo} to {hi}"
    );
    let mut by = lo + 0.011;
    let mut seen = 0;
    while by <= hi {
        for tile in &shown.tiles {
            let width = tile.hole.width_of * WIDE.width + tile.hole.width_px;
            let height = tile.hole.height_of * WIDE.height + tile.hole.height_px;
            let grows = if tile.pane == PaneId(1) { by } else { -by };
            let counted = cells_of(width + grows, height, &CELL).grid;
            assert_eq!(grid_of(&track, tile.pane.0, by), counted, "{by}");
        }
        by += 0.37;
        seen += 1;
    }
    assert!(seen > 2000, "the whole way is walked: {seen}");
}

#[test]
fn a_stop_nearer_than_24_px_to_the_press_is_skipped() {
    // Two side by side over 1364 px: the second's hole 330 px, 10 short of
    // the stop's 320 — then 350, 30 from it.
    let side_by_side = |second: f64| {
        let tree = split(
            Axis::Across,
            vec![(1364.0 - second, leaf(1)), (second, leaf(2))],
        );
        holding(Shape::Custom(tree), &[1, 2], CELL)
    };
    let near = track(
        &side_by_side(332.0),
        1,
        &ask(&[1, 2], &[], (1, 2), WIDE, false),
    );
    let near = near.expect("a track");
    assert_eq!(near.after.stop, None);
    assert_eq!(near.after.pieces.len(), 1, "with the cursor all the way");
    assert!((near.after.least - 170.0).abs() < 1e-6, "{:?}", near.after);
    let clear = track(
        &side_by_side(352.0),
        1,
        &ask(&[1, 2], &[], (1, 2), WIDE, false),
    );
    let clear = clear.expect("a track");
    assert!(near_some(clear.after.stop, 30.0), "{:?}", clear.after);
}

fn near_some(got: Option<f64>, want: f64) -> bool {
    got.is_some_and(|got| near(got, want, 1e-6))
}

#[test]
fn a_stop_nearer_than_24_px_to_the_least_size_is_skipped() {
    // A cell of 1 CSS px across: 40 columns are 20 px from 20.
    let fine = CellFacts {
        cell: CellMetrics {
            width: 2,
            height: 4,
        },
        ..CELL
    };
    let track = five(&lead_and_others(fine), (1, 2));
    assert_eq!(track.after.stop, None);
    assert!(
        near(track.after.least, 543.6 - 20.0, 1e-6),
        "{:?}",
        track.after
    );
    // One of 1.5 px: 30 px apart, and the stop stands.
    let wider = CellFacts {
        cell: CellMetrics {
            width: 3,
            height: 4,
        },
        ..CELL
    };
    let track = five(&lead_and_others(wider), (1, 2));
    assert!(
        near_some(track.after.stop, 543.6 - 60.0),
        "{:?}",
        track.after
    );
}

#[test]
fn a_stop_24_px_from_the_press_or_the_least_size_stands_and_one_nearer_is_skipped() {
    // Two in the even grid: the second's hole half the stage less 11 px.
    let stop = |width: f64, cell: CellFacts| {
        let state = holding(Shape::Even, &[1, 2], cell);
        let area = StageArea {
            width,
            height: 600.0,
        };
        let asked = ask(&[1, 2], &[], (1, 2), area, false);
        track(&state, 1, &asked).expect("a track").after.stop
    };
    // 344 px: 320 hold 40 columns 24 px on; 343.95 px, 23.95.
    assert_eq!(stop(710.0, CELL), Some(24.0));
    assert_eq!(stop(709.9, CELL), None);
    // A cell of 1.2 CSS px across: 40 columns 24 px from 20; of 1.195, 23.9.
    let cell = |scale| CellFacts {
        cell: CellMetrics {
            width: 3,
            height: 32,
        },
        scale,
        ..CELL
    };
    assert_eq!(stop(710.0, cell(2.5)), Some(296.0));
    assert_eq!(stop(710.0, cell(2.51)), None);
}

#[test]
fn a_catch_up_the_least_size_cuts_short_leaves_the_way_whole() {
    // 40 columns of 1.5 px stand 30 px from 20: the boundary catches up for
    // 24 px of the cursor, then meets the least size halfway through the
    // rest — and stands there.
    let wider = CellFacts {
        cell: CellMetrics {
            width: 3,
            height: 4,
        },
        ..CELL
    };
    let track = five(&lead_and_others(wider), (1, 2));
    let way = &track.after;
    let stop = way.stop.expect("a stop");
    assert!(near(way.least - stop, 30.0, 1e-6), "{way:?}");
    // Free, held, catching up: the piece after the catch is never walked.
    assert_eq!(way.pieces.len(), 3, "{way:?}");
    let reached = stop + 24.0 + 30.0 / 2.0;
    assert!(near(way.past, reached + 24.0, 1e-6), "{way:?}");
    assert!(near(boundary(way, reached), way.least, 1e-6));
    assert_whole_and_onward(way);
}

#[test]
fn the_way_is_whole_and_never_goes_back() {
    let state = lead_and_others(CELL);
    for at in [(1, 2), (4, 5), (2, 3)] {
        let track = five(&state, at);
        for way in [&track.before, &track.after] {
            assert_whole_and_onward(way);
            let stop = way.stop.expect("a stop");
            // Held for 24 px, caught up 24 px later, at twice the pace.
            assert_eq!(boundary(way, stop + 24.0), stop);
            assert!(near(boundary(way, stop + 36.0), stop + 24.0, 1e-9));
            assert!(near(boundary(way, stop + 48.0), stop + 48.0, 1e-9));
            assert!(near(boundary(way, way.least + 1.0), way.least, 1e-9));
        }
    }
}

/// Each piece of `way` starts where the one before it got to, and the
/// boundary never goes back as the cursor goes on, up to the least size.
fn assert_whole_and_onward(way: &Way) {
    for pair in way.pieces.windows(2) {
        let (before, piece) = (pair[0], pair[1]);
        let got_to = before.at + before.rate * (piece.from - before.from);
        assert!(near(got_to, piece.at, 1e-9), "{way:?}");
    }
    assert!(
        (0.0..10_000.0).contains(&way.past),
        "a release past a stage's width: {way:?}"
    );
    let mut last = 0.0;
    let mut d = 0.0;
    while d <= way.past + 50.0 {
        let at = boundary(way, d);
        assert!(at >= last - 1e-12, "back at {d}: {way:?}");
        last = at;
        d += 0.25;
    }
    assert_eq!(last, way.least);
}

#[test]
fn a_side_at_its_least_at_the_press_does_not_go_that_way() {
    // The second's hole 138 px: 17 columns, under the least 20.
    let tree = split(
        Axis::Across,
        vec![(1364.0 - 140.0, leaf(1)), (140.0, leaf(2))],
    );
    let state = holding(Shape::Custom(tree), &[1, 2], CELL);
    let track = track(&state, 1, &ask(&[1, 2], &[], (1, 2), WIDE, false)).expect("a track");
    let way = &track.after;
    assert_eq!((way.stop, way.least, way.past), (None, 0.0, 24.0));
    assert_eq!(way.holders, ids(&[2]));
    assert_eq!(boundary(way, 100.0), 0.0);
    // The tile stands at its grid the whole way that does not go.
    assert_eq!(grid_of(&track, 2, 0.0).cols, 17);
}

#[test]
fn on_the_even_grid_the_track_is_of_the_picture_a_member_off_the_tiles_kept_beside_its_place() {
    // Five in the even grid, 5 minimised: 1 2 over 3 4 on the tiles, each
    // hole 680 px across — 520 px from 20 columns either way.
    let state = holding(Shape::Even, &FIVE, CELL);
    let asked = ask(&FIVE, &[5], (1, 2), WIDE, false);
    let track = track(&state, 1, &asked).expect("a track");
    assert_eq!(track.moving, [between(1, 2), between(3, 4)]);
    assert!(near(track.before.least, 520.0, 1e-9), "{:?}", track.before);
    assert!(near(track.after.least, 520.0, 1e-9), "{:?}", track.after);
    // Released, the picture's tree: 1 2 over 3 4, both rows moved, and 5
    // after 4 in its row, weighing as it does.
    let tree = release(&Shape::Even, &asked, -100.0).expect("a tree");
    let Tree::Split { axis, parts } = &tree else {
        panic!("rows: {tree:?}");
    };
    assert_eq!((*axis, parts.len()), (Axis::Down, 2), "{tree:?}");
    let (above, below) = (weights_beside(&tree, 1), weights_beside(&tree, 3));
    assert_eq!(above.len(), 2, "{tree:?}");
    assert_eq!(below, [above[0], above[1], 1.0], "{tree:?}");
    assert!(above[0] < above[1], "{tree:?}");
    assert_eq!(tree.places(), ids(&FIVE));
}

/// Four in the even grid: 1 2 over 3 4.
pub(super) fn two_by_two(shape: Shape) -> State {
    holding(shape, &[1, 2, 3, 4], CELL)
}

#[test]
fn in_two_by_two_the_boundary_below_moves_too_and_alone_it_stays() {
    let state = two_by_two(Shape::Even);
    let rider = |pane, edge| Rider {
        pane: PaneId(pane),
        edge,
    };
    let linked = track(&state, 1, &ask(&[1, 2, 3, 4], &[], (1, 2), WIDE, false));
    let linked = linked.expect("a track");
    assert_eq!(linked.moving, [between(1, 2), between(3, 4)]);
    assert_eq!(
        linked.riders,
        [
            rider(1, TileEdge::Right),
            rider(2, TileEdge::Left),
            rider(3, TileEdge::Right),
            rider(4, TileEdge::Left),
        ]
    );
    assert_eq!(linked.after.side, ids(&[2, 4]));
    assert_eq!(linked.before.side, ids(&[1, 3]));
    // Pressed below, the one above moves with it.
    let below = track(&state, 1, &ask(&[1, 2, 3, 4], &[], (3, 4), WIDE, false));
    assert_eq!(
        below.expect("a track").moving,
        [between(3, 4), between(1, 2)]
    );
    let alone = track(&state, 1, &ask(&[1, 2, 3, 4], &[], (1, 2), WIDE, true));
    let alone = alone.expect("a track");
    assert_eq!(alone.moving, [between(1, 2)]);
    assert_eq!(
        alone.riders,
        [rider(1, TileEdge::Right), rider(2, TileEdge::Left)]
    );
    assert_eq!(alone.after.side, ids(&[2]));
    assert_eq!(alone.grids.len(), 2);
    // A row this build cannot read lays as the even grid, and tracks as it.
    let unreadable = two_by_two(Shape::Unreadable(Kept("{}".into())));
    let kept = track(
        &unreadable,
        1,
        &ask(&[1, 2, 3, 4], &[], (1, 2), WIDE, false),
    );
    assert_eq!(kept, Ok(linked));
}

#[test]
fn boundaries_1_px_apart_are_one_line_and_1_5_px_apart_are_two() {
    // A box 1024 px across the gap: the row below's boundary 1 px, then
    // 1.5 px, right of the one above's, halfway.
    let area = StageArea {
        width: 1042.0,
        height: 870.0,
    };
    let rows = |below: f64| {
        let tree = split(
            Axis::Down,
            vec![
                (
                    1.0,
                    split(Axis::Across, vec![(1.0, leaf(1)), (1.0, leaf(2))]),
                ),
                (
                    1.0,
                    split(
                        Axis::Across,
                        vec![(below, leaf(3)), (1024.0 - below, leaf(4))],
                    ),
                ),
            ],
        );
        two_by_two(Shape::Custom(tree))
    };
    let moving = |state: &State| {
        track(state, 1, &ask(&[1, 2, 3, 4], &[], (1, 2), area, false))
            .expect("a track")
            .moving
    };
    assert_eq!(moving(&rows(513.0)), [between(1, 2), between(3, 4)]);
    assert_eq!(moving(&rows(513.5)), [between(1, 2)]);
}

#[test]
fn boundaries_on_one_line_with_a_tile_between_them_are_two() {
    // 1 2 over 5 over 3 4: the boundaries of the first row and the last
    // stand on one line, the whole width of 5 between them.
    let tree = split(
        Axis::Down,
        vec![
            (
                1.0,
                split(Axis::Across, vec![(1.0, leaf(1)), (1.0, leaf(2))]),
            ),
            (1.0, leaf(5)),
            (
                1.0,
                split(Axis::Across, vec![(1.0, leaf(3)), (1.0, leaf(4))]),
            ),
        ],
    );
    let state = holding(Shape::Custom(tree), &[1, 2, 3, 4, 5], CELL);
    let track = track(&state, 1, &ask(&[1, 2, 3, 4, 5], &[], (1, 2), WIDE, false));
    assert_eq!(track.expect("a track").moving, [between(1, 2)]);
}

#[test]
fn the_tiles_the_least_size_is_met_within_half_a_px_of_hold_it() {
    // Under the boundary between 1 and the rest, 2 over 3 of nearly one
    // weight: each shrinks by its share, and meets the least size a little
    // apart from the other — 0.2 px, then 1.9.
    let holders = |second: f64| {
        let tree = split(
            Axis::Down,
            vec![
                (1.0, leaf(1)),
                (
                    1.0,
                    split(Axis::Down, vec![(1.0, leaf(2)), (second, leaf(3))]),
                ),
            ],
        );
        let state = holding(Shape::Custom(tree), &[1, 2, 3], CELL);
        let track = track(&state, 1, &ask(&[1, 2, 3], &[], (1, 2), WIDE, false));
        track.expect("a track").after.holders
    };
    assert_eq!(holders(1.001), ids(&[2, 3]));
    assert_eq!(holders(1.01), ids(&[2]));
}

#[test]
fn the_side_is_its_members_shown_in_the_deck_s_order() {
    // The stack holds 4 above 2 above 3; 3 hidden.
    let tree = split(
        Axis::Across,
        vec![
            (3.0, leaf(1)),
            (
                2.0,
                split(
                    Axis::Down,
                    vec![(1.0, leaf(4)), (1.0, leaf(2)), (1.0, leaf(3))],
                ),
            ),
        ],
    );
    let state = holding(Shape::Custom(tree.clone()), &[1, 2, 3, 4], CELL);
    let all = track(&state, 1, &ask(&[1, 2, 3, 4], &[], (1, 4), WIDE, false));
    assert_eq!(all.expect("a track").after.side, ids(&[2, 3, 4]));
    let shown = track(&state, 1, &ask(&[1, 2, 3, 4], &[3], (1, 4), WIDE, false));
    assert_eq!(shown.expect("a track").after.side, ids(&[2, 4]));
}

#[test]
fn a_tile_of_a_split_along_the_way_shrinks_by_its_share() {
    // 2 and 3 side by side, 1 to 3, right of 1: pressed between 1 and 2,
    // the two share the shrinking — 3 three times as fast as 2.
    let tree: Tree = split(
        Axis::Across,
        vec![
            (1.0, leaf(1)),
            (
                2.0,
                split(Axis::Across, vec![(1.0, leaf(2)), (3.0, leaf(3))]),
            ),
        ],
    );
    let state = holding(Shape::Custom(tree), &[1, 2, 3], CELL);
    let asked = ask(&[1, 2, 3], &[], (1, 2), WIDE, false);
    let track = track(&state, 1, &asked).expect("a track");
    assert_eq!(track.after.side, ids(&[2, 3]));
    // 2 rides the line; the line between 2 and 3 goes three quarters of
    // the boundary's way, 3 at the box's end standing.
    let riders: Vec<PaneId> = track.riders.iter().map(|rider| rider.pane).collect();
    assert_eq!(riders, ids(&[1, 2]));
    let inner = |pane, edge| InnerEdge {
        pane: PaneId(pane),
        edge,
        share: 0.75,
    };
    assert_eq!(
        track.inner,
        [inner(2, TileEdge::Right), inner(3, TileEdge::Left)]
    );
    // The divider on that line goes as far as its edges.
    assert_eq!(
        track.inner_dividers,
        [InnerDivider {
            between: between(2, 3),
            share: 0.75,
        }]
    );
    assert_eq!(track.grids.len(), 3);
    // 2 is the narrower: it meets its least size first, and holds it —
    // shrinking a quarter of the boundary's travel, 3 three quarters.
    let shown = frame(
        &CHROME,
        &asked.frame,
        &state.shape_of(&team(), &ids(&[1, 2, 3])),
    );
    let width = |pane: usize| {
        let hole = shown.tiles[pane - 1].hole;
        hole.width_of * WIDE.width + hole.width_px
    };
    let least = track.after.least;
    assert!(near(least, (width(2) - 160.0) * 4.0, 1e-6), "{least}");
    assert_eq!(track.after.holders, ids(&[2]));
    assert_eq!(grid_of(&track, 2, least).cols, 20);
    let three = cells_of(width(3) - 0.75 * least, 600.0, &CELL).grid.cols;
    assert_eq!(grid_of(&track, 3, least).cols, three);
}

#[test]
fn no_chrome_no_cell_or_no_such_divider_is_no_track() {
    let asked = ask(&FIVE, &[], (1, 2), WIDE, false);
    let unchromed = State {
        chrome: None,
        ..lead_and_others(CELL)
    };
    assert_eq!(track(&unchromed, 1, &asked), Err(TrackRefusal::NoChrome));
    let uncelled = State {
        cell: None,
        ..lead_and_others(CELL)
    };
    assert_eq!(track(&uncelled, 1, &asked), Err(TrackRefusal::NoCell));
    let state = lead_and_others(CELL);
    // Not neighbours; a divider of the other way round; one shown alone.
    for asked in [
        ask(&FIVE, &[], (1, 3), WIDE, false),
        ask(&FIVE, &[], (2, 1), WIDE, false),
        TrackAsk {
            frame: FrameAsk {
                view: StageView {
                    hidden: Vec::new(),
                    maximized: Some(PaneId(1)),
                },
                ..asked.frame.clone()
            },
            ..asked.clone()
        },
        ask(&FIVE, &[2, 3, 4, 5], (1, 2), WIDE, false),
    ] {
        assert_eq!(
            track(&state, 1, &asked),
            Err(TrackRefusal::NoDivider),
            "{asked:?}"
        );
    }
}

// The release and the double-click.

/// The weights of the parts of `tree`'s split that holds `pane` among its
/// parts' leaves, in their order.
pub(super) fn weights_beside(tree: &Tree, pane: u64) -> Vec<f64> {
    let Tree::Split { parts, .. } = tree else {
        panic!("no split holds {pane}: {tree:?}");
    };
    if parts.iter().any(|part| part.tree == leaf(pane)) {
        return parts.iter().map(|part| part.weight).collect();
    }
    let part = parts
        .iter()
        .find(|part| part.tree.places().contains(&PaneId(pane)))
        .unwrap_or_else(|| panic!("no part holds {pane}: {tree:?}"));
    weights_beside(&part.tree, pane)
}

/// The tree of `shape` once the divider `ask` names is released `by` px
/// from the press, laid in [`CHROME`], counted with [`CELL`].
fn release(shape: &Shape, ask: &TrackAsk, by: f64) -> Option<Tree> {
    released(shape, &CHROME, &CELL, ask, by)
}

/// 1 and 2 side by side, 3 to 2, with 3 hidden between them weighing 1.
fn hidden_between() -> Tree {
    split(
        Axis::Across,
        vec![(3.0, leaf(1)), (1.0, leaf(3)), (2.0, leaf(2))],
    )
}

#[test]
fn two_members_stand_apart_in_one_split_and_side_by_side_only_in_neighbouring_parts() {
    // 1, then 3 over 4, then 2, across.
    let mut tree = split(
        Axis::Across,
        vec![
            (1.0, leaf(1)),
            (1.0, split(Axis::Down, vec![(1.0, leaf(3)), (1.0, leaf(4))])),
            (1.0, leaf(2)),
        ],
    );
    let beside = |tree: &Tree, at: (u64, u64)| {
        pair_in(tree, between(at.0, at.1)).map(|(parts, j)| (parts.len(), j))
    };
    assert_eq!(beside(&tree, (1, 3)), Some((3, 0)));
    assert_eq!(beside(&tree, (3, 4)), Some((2, 0)));
    assert_eq!(beside(&tree, (1, 2)), None, "the stack stands between");
    assert_eq!(beside(&tree, (4, 3)), None, "the other way round");
    let (parts, i, k) = split_between(&mut tree, between(1, 2)).expect("apart across");
    assert_eq!((parts.len(), i, k), (3, 0, 2));
    assert!(
        split_between(&mut tree, between(2, 1)).is_none(),
        "the other way round"
    );
    let (parts, _, k) = split_between(&mut tree, between(3, 4)).expect("apart down");
    parts[k].weight = 5.0;
    assert_eq!(weights_beside(&tree, 3), [1.0, 5.0]);
    assert_eq!(weights_beside(&tree, 1), [1.0, 1.0, 1.0]);
}

#[test]
fn a_release_moves_weight_between_the_two_its_sum_kept_to_the_bit_a_hidden_part_s_untouched() {
    // 1370 px across the padding, 1364 across the gap: 818.4 and 545.6 px.
    let shape = Shape::Custom(hidden_between());
    let asked = ask(&[1, 2, 3], &[3], (1, 2), WIDE, false);
    let even: f64 = (545.6 - 818.4) / 2.0;
    let mut by: f64 = -800.0;
    let mut seen = 0;
    while by < 540.0 {
        if (by - even).abs() > 6.0 && by != 0.0 {
            let tree = release(&shape, &asked, by).expect("a tree");
            let weights = weights_beside(&tree, 1);
            assert_eq!(weights[0] + weights[2], 5.0, "the pair's sum at {by}");
            assert_eq!(weights[1], 1.0, "the hidden part's at {by}");
            let share = weights[0] / 5.0;
            assert!(
                near(share, (818.4 + by) / 1364.0, 1e-12),
                "{by}: {weights:?}"
            );
            seen += 1;
        }
        by += 0.37;
    }
    assert!(seen > 3000, "the whole way is released: {seen}");
    // 0.6 to 1.4, 409.2 and 954.8 px: weights a share added to one and
    // taken from the other would often leave a bit off their sum.
    let (first, second) = (0.6, 1.4);
    let pair = Shape::Custom(split(
        Axis::Across,
        vec![(first, leaf(1)), (second, leaf(2))],
    ));
    let asked = ask(&[1, 2], &[], (1, 2), WIDE, false);
    let mut by: f64 = -400.0;
    while by < 950.0 {
        if (by - 272.8).abs() > 6.0 && by != 0.0 {
            let tree = release(&pair, &asked, by).expect("a tree");
            let weights = weights_beside(&tree, 1);
            assert_eq!(weights[0] + weights[1], first + second, "{by}");
        }
        by += 0.37;
    }
}

#[test]
fn a_release_down_lays_the_pair_s_px_in_the_box_less_the_tray_s_row() {
    // 1 over 2 over 3, each weighing 1, 3 hidden: the tray stands under the
    // box, 870 − 30 px tall — 828 px across the padding and the gap, 414
    // for each of 1 and 2.
    let shape = Shape::Custom(split(
        Axis::Down,
        vec![(1.0, leaf(1)), (1.0, leaf(2)), (1.0, leaf(3))],
    ));
    let asked = ask(&[1, 2, 3], &[3], (1, 2), WIDE, false);
    let tree = release(&shape, &asked, 100.0).expect("a tree");
    let weights = weights_beside(&tree, 1);
    assert_eq!(weights[2], 1.0, "the hidden part's");
    assert!(
        near(weights[0] / (weights[0] + weights[1]), 514.0 / 828.0, 1e-12),
        "{weights:?}"
    );
}

#[test]
fn a_release_within_6_px_of_where_the_two_are_equal_stands_them_equal() {
    // Five in the even grid: 1 2 3 over 4 5, every weight 1 as its tree.
    let asked = ask(&FIVE, &[], (1, 2), WIDE, false);
    let moved = release(&Shape::Even, &asked, 100.0).expect("a tree");
    assert_eq!(weights_beside(&moved, 1).len(), 3);
    assert!(!is_even(&moved, &ids(&FIVE)));
    // Back to within 6 px of where 1 and 2 are equal, 100 px back: even, to
    // the bit — 1 and 2 weigh as 3 does.
    for back in [-100.0 - 5.9, -100.0 + 5.9, -100.0] {
        let even = release(&Shape::Custom(moved.clone()), &asked, back).expect("a tree");
        assert_eq!(weights_beside(&even, 1), [1.0, 1.0, 1.0], "{back}");
        assert!(is_even(&even, &ids(&FIVE)), "{back}");
    }
    for back in [-100.0 - 6.1, -100.0 + 6.1] {
        let near = release(&Shape::Custom(moved.clone()), &asked, back).expect("a tree");
        assert!(!is_even(&near, &ids(&FIVE)), "{back}");
    }
    // On the even grid, within 6 px of where it is: nothing moves.
    for by in [5.9, -5.9] {
        assert_eq!(release(&Shape::Even, &asked, by), None, "{by}");
    }
}

#[test]
fn a_release_moves_the_pairs_linked_to_it_and_alone_only_its_own() {
    let asked = ask(&[1, 2, 3, 4], &[], (1, 2), WIDE, false);
    let linked = release(&Shape::Even, &asked, 80.0).expect("a tree");
    let (above, below) = (weights_beside(&linked, 1), weights_beside(&linked, 3));
    assert_eq!(above, below, "one line");
    assert_eq!(above[0] + above[1], 2.0);
    assert!(above[0] > above[1]);
    let alone = ask(&[1, 2, 3, 4], &[], (1, 2), WIDE, true);
    let moved = release(&Shape::Even, &alone, 80.0).expect("a tree");
    assert_eq!(weights_beside(&moved, 1), above);
    assert_eq!(weights_beside(&moved, 3), [1.0, 1.0], "the row below stays");
    // Back within 6 px of even, linked: both rows even, the even grid's tree.
    let even = release(&Shape::Custom(linked), &asked, -80.0 + 3.0).expect("a tree");
    assert!(is_even(&even, &ids(&[1, 2, 3, 4])), "{even:?}");
}

#[test]
fn a_release_near_one_linked_pair_s_even_evens_none_while_another_s_is_further_than_6_px() {
    // Five in the even grid: 1 2 3 over 4 5. 1|2 moved 229 px right stands
    // a third of a px short of 4|5: one line, linked. 4 and 5 are equal
    // where they stand; 1 and 2, 229 px back.
    let alone = ask(&FIVE, &[], (1, 2), WIDE, true);
    let aligned = release(&Shape::Even, &alone, 229.0).expect("a tree");
    let state = holding(Shape::Custom(aligned.clone()), &FIVE, CELL);
    let linked = ask(&FIVE, &[], (4, 5), WIDE, false);
    let mut moving = track(&state, 1, &linked).expect("a track").moving;
    moving.sort_by_key(|divider| divider.before);
    assert_eq!(moving, [between(1, 2), between(4, 5)]);
    // 1 px on: within 6 px of where 4 and 5 are equal, 230 px off where 1
    // and 2 are. The line goes its 1 px: no pair evened, 1 still the wide one.
    let moved = release(&Shape::Custom(aligned.clone()), &linked, 1.0).expect("a tree");
    let (was, top) = (weights_beside(&aligned, 1), weights_beside(&moved, 1));
    assert!(top[0] > was[0] && top[1] < was[1], "{was:?} → {top:?}");
    assert!(near(top[0] + top[1], was[0] + was[1], 1e-9), "{top:?}");
    let bottom = weights_beside(&moved, 4);
    assert!(bottom[0] > bottom[1], "{bottom:?}");
}

#[test]
fn a_release_lays_the_press_s_share_on_the_pair_as_it_stands_with_a_member_come_since() {
    // Pressed between 2 and 3 of the stack; 4 stood after 3 before the
    // release, in the stack.
    let stack = |panes: &[u64]| {
        let column = panes.iter().map(|&pane| (1.0, leaf(pane))).collect();
        split(
            Axis::Across,
            vec![(3.0, leaf(1)), (2.0, split(Axis::Down, column))],
        )
    };
    let asked = ask(&[1, 2, 3], &[], (2, 3), WIDE, false);
    let pressed = release(&Shape::Custom(stack(&[2, 3])), &asked, 70.0).expect("a tree");
    let now = release(&Shape::Custom(stack(&[2, 3, 4])), &asked, 70.0).expect("a tree");
    let shares = weights_beside(&pressed, 2);
    let mut with_four = shares.clone();
    with_four.push(1.0);
    assert_eq!(weights_beside(&now, 2), with_four);
    assert_eq!(
        weights_beside(&now, 1),
        [3.0, 2.0],
        "the lead's split stays"
    );
}

#[test]
fn a_release_that_moves_no_weight_or_leaves_a_part_none_lays_nothing() {
    let shape = Shape::Custom(hidden_between());
    let asked = ask(&[1, 2, 3], &[3], (1, 2), WIDE, false);
    assert_eq!(release(&shape, &asked, 0.0), None, "no weight moved");
    // 0.6 to 1.4, the sum less the one not the other to the bit: released
    // where it was pressed, it stands as it weighs.
    let bits = Shape::Custom(split(Axis::Across, vec![(0.6, leaf(1)), (1.4, leaf(2))]));
    let pair = ask(&[1, 2], &[], (1, 2), WIDE, false);
    assert_eq!(release(&bits, &pair, 0.0), None, "to the bit");
    // At 1400 px of tile width the divider is 7 px from even. At 900 px
    // it is within the snap distance, but returning to the press keeps it.
    let close = Shape::Custom(split(
        Axis::Across,
        vec![(707.0, leaf(1)), (693.0, leaf(2))],
    ));
    let narrow = ask(
        &[1, 2],
        &[],
        (1, 2),
        StageArea {
            width: 900.0 + CHROME.gap,
            ..WIDE
        },
        false,
    );
    assert_eq!(release(&close, &narrow, 0.0), None, "back at the press");
    let snapped = release(&close, &narrow, -1.0).expect("a release that snaps");
    assert_eq!(weights_beside(&snapped, 1), [700.0, 700.0]);
    // 2 spans 545.6 px: past it, 2 would weigh nothing or less.
    assert_eq!(release(&shape, &asked, 545.6), None);
    assert_eq!(release(&shape, &asked, 600.0), None);
    assert!(release(&shape, &asked, 545.0).is_some());
    // No such divider: not neighbours, and the other way round.
    for at in [(2, 1), (1, 3)] {
        let asked = ask(&[1, 2, 3], &[3], at, WIDE, false);
        assert_eq!(release(&shape, &asked, 50.0), None, "{at:?}");
    }
}

#[test]
fn a_double_click_evens_its_split_out_the_hidden_parts_too() {
    // 1, then 3 hidden, then 2: 4 to 1 to 1.
    let uneven = split(
        Axis::Across,
        vec![(4.0, leaf(1)), (1.0, leaf(3)), (1.0, leaf(2))],
    );
    let asked = ask(&[1, 2, 3], &[3], (1, 2), WIDE, false);
    let even = equalized(&Shape::Custom(uneven), &CHROME, &asked).expect("a tree");
    assert_eq!(weights_beside(&even, 1), [2.0, 2.0, 2.0]);
}

#[test]
fn a_double_click_evens_out_the_splits_linked_to_it_and_alone_only_its_own() {
    let row = |pair: [u64; 2]| {
        split(
            Axis::Across,
            vec![(1.2, leaf(pair[0])), (0.8, leaf(pair[1]))],
        )
    };
    let shape = Shape::Custom(split(
        Axis::Down,
        vec![(1.0, row([1, 2])), (1.0, row([3, 4]))],
    ));
    let linked = ask(&[1, 2, 3, 4], &[], (1, 2), WIDE, false);
    let both = equalized(&shape, &CHROME, &linked).expect("a tree");
    assert!(is_even(&both, &ids(&[1, 2, 3, 4])), "{both:?}");
    let alone = ask(&[1, 2, 3, 4], &[], (1, 2), WIDE, true);
    let own = equalized(&shape, &CHROME, &alone).expect("a tree");
    assert_eq!(weights_beside(&own, 1), [1.0, 1.0]);
    assert_eq!(weights_beside(&own, 3), [1.2, 0.8], "the row below stays");
}

#[test]
fn a_double_click_on_a_split_even_already_changes_nothing() {
    let five = ask(&FIVE, &[], (1, 2), WIDE, false);
    assert_eq!(equalized(&Shape::Even, &CHROME, &five), None);
    let state = lead_and_others(CELL);
    let shape = state.shape_of(&team(), &ids(&FIVE));
    let stack = ask(&FIVE, &[], (2, 3), WIDE, false);
    assert_eq!(equalized(&shape, &CHROME, &stack), None);
    let missing = ask(&FIVE, &[], (1, 3), WIDE, false);
    assert_eq!(
        equalized(&shape, &CHROME, &missing),
        None,
        "no such divider"
    );
}

// The track's promise, kept by the release: the machine takes it, the
// frame is laid anew at the press's area, its cells counted.

/// The stage of a window 1366 × 768: the window less the strip's column and
/// the deck's bar of [`CHROME`].
const LAPTOP: StageArea = StageArea {
    width: 1308.0,
    height: 738.0,
};

/// Team 1's state once the divider `asked` names is released with its
/// boundary `by` from the press, as the machine takes the release.
fn released_by_the_machine(state: &State, asked: &TrackAsk, by: f64) -> State {
    let next = update(
        state,
        Event::Asked {
            ask: AskId(1),
            team: team(),
            intent: Intent::Resize {
                track: asked.clone(),
                by,
            },
        },
    );
    next.state.unwrap_or_else(|| state.clone())
}

/// The grid each tile of team 1 holds in the frame the stage shows it in as
/// `asked` lays it, counted at its area: the cells its terminal is sized to.
pub(super) fn cells_shown(state: &State, asked: &TrackAsk) -> Vec<(PaneId, Grid)> {
    let asks = std::slice::from_ref(&asked.frame);
    let shown = framed(state, 1, asks, Some(asked.area)).expect("a frame");
    shown.frames[0]
        .tiles
        .iter()
        .map(|tile| (tile.pane, tile.cells.expect("counted at the area").grid))
        .collect()
}

/// Released where the cursor `d` along the way `toward` — the part after
/// the boundary for 1, before it for −1 — stands the boundary, every moving
/// tile of the track of `asked` holds in the new frame the grid the track
/// promised it there, and every other tile the grid it held; and the next
/// press of the divider shows each moving tile the grid it holds. The state
/// the release leaves, and the boundary's travel.
fn assert_kept(state: &State, asked: &TrackAsk, d: f64, toward: f64) -> (State, f64) {
    let track = track(state, 1, asked).expect("a track");
    let way = if toward > 0.0 {
        &track.after
    } else {
        &track.before
    };
    let by = toward * boundary(way, d);
    let before = cells_shown(state, asked);
    let next = released_by_the_machine(state, asked, by);
    let after = cells_shown(&next, asked);
    for &(pane, grid) in &after {
        let moving = track.grids.iter().any(|tile| tile.pane == pane);
        let promised = if moving {
            grid_of(&track, pane.0, by)
        } else {
            before.iter().find(|(at, _)| *at == pane).expect("shown").1
        };
        assert_eq!(grid, promised, "{pane:?} released at {by} ({d} along)");
    }
    let again = super::track(&next, 2, asked).expect("a track");
    for tile in &again.grids {
        let held = after
            .iter()
            .find(|(at, _)| *at == tile.pane)
            .expect("shown");
        assert_eq!(
            grid_of(&again, tile.pane.0, 0.0),
            held.1,
            "{:?} pressed again after {by}",
            tile.pane
        );
    }
    (next, by)
}

#[test]
fn released_at_the_least_or_the_stop_each_tile_holds_the_grid_the_track_showed() {
    let state = lead_and_others(CELL);
    let to_the_stack = ask(&FIVE, &[], (1, 2), LAPTOP, false);
    // At the least: the four of the stack 20 × 9 — and the next press counts
    // them so, at their least, the boundary going no further their way.
    let (next, by) = assert_kept(&state, &to_the_stack, 354.0, 1.0);
    let track = track(&state, 1, &to_the_stack).expect("a track");
    assert_eq!(by, track.after.least);
    for pane in [2, 3, 4, 5] {
        assert_eq!(grid_of(&track, pane, by), grid(20, 9), "{pane}");
    }
    let again = super::track(&next, 2, &to_the_stack).expect("a track");
    for pane in [2, 3, 4, 5] {
        assert_eq!(grid_of(&again, pane, 0.0), grid(20, 9), "{pane}");
    }
    assert!(again.after.least < 1e-9, "{:?}", again.after);
    // At the stop: 40 columns — and the next press's way to the least is
    // the 20 columns between, 160 px.
    let (next, by) = assert_kept(&state, &to_the_stack, 194.0, 1.0);
    assert_eq!(Some(by), track.after.stop);
    assert_eq!(grid_of(&track, 2, by).cols, 40);
    let again = super::track(&next, 2, &to_the_stack).expect("a track");
    assert_eq!(grid_of(&again, 2, 0.0).cols, 40);
    assert!(near(again.after.least, 160.0, 1e-9), "{:?}", again.after);
    // Above the analyst, at the least: 84.5 px down, 64 × 4.
    let above_the_analyst = ask(&FIVE, &[], (4, 5), LAPTOP, false);
    let (next, by) = assert_kept(&state, &above_the_analyst, 85.0, 1.0);
    assert_eq!(by, 84.5);
    let track = super::track(&state, 1, &above_the_analyst).expect("a track");
    assert_eq!(grid_of(&track, 5, by), grid(64, 4));
    let again = super::track(&next, 2, &above_the_analyst).expect("a track");
    assert_eq!(grid_of(&again, 5, 0.0), grid(64, 4));
    // The plan's stage, at the analyst's stop: 53.5 px down, 67 × 8 — and
    // the next press's way to the least is the 4 rows between, 64 px.
    let above_the_analyst = ask(&FIVE, &[], (4, 5), WIDE, false);
    let (next, by) = assert_kept(&state, &above_the_analyst, 60.0, 1.0);
    assert_eq!(by, 53.5);
    let track = super::track(&state, 1, &above_the_analyst).expect("a track");
    assert_eq!(grid_of(&track, 5, by), grid(67, 8));
    let again = super::track(&next, 2, &above_the_analyst).expect("a track");
    assert_eq!(grid_of(&again, 5, 0.0), grid(67, 8));
    assert!(near(again.after.least, 64.0, 1e-9), "{:?}", again.after);
}

/// The boundary's travels from the press to the places where the divider
/// `press` stands its parts in equal shares, at the stage's `area` — one of
/// each kind — near which a release lands there, not where it stands.
pub(super) fn equal_places(press: &Press, area: &StageArea) -> Vec<f64> {
    let shares = press
        .shares(&press.divider, area)
        .expect("its split as shown");
    Equal::ALL
        .into_iter()
        .map(|equal| shares.at(equal))
        .collect()
}

/// The boundary's travel from the press at which the two parts the divider
/// `asked` names stand between are equal, in the frame the stage shows team
/// 1 in at `asked`'s area: half what the part after it spans past the part
/// before it — each part's tiles spanning it whole.
fn even_at(state: &State, asked: &TrackAsk, axis: Axis) -> f64 {
    let shown = frame(
        &CHROME,
        &asked.frame,
        &state.shape_of(&team(), &asked.frame.members),
    );
    let extent = |pane: PaneId| {
        let tile = shown
            .tiles
            .iter()
            .find(|tile| tile.pane == pane)
            .expect("on a tile");
        let (width, height) = tile.hole.at(&asked.area);
        match axis {
            Axis::Across => width,
            Axis::Down => height,
        }
    };
    (extent(asked.between.after) - extent(asked.between.before)) / 2.0
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    /// Whatever the stage, the team and the divider, released wherever the
    /// cursor stands the boundary short of a release past the least size —
    /// and further than 6 px from where the two it stands between are
    /// equal — every moving tile holds in the new frame the grid the track
    /// promised it there, and every other tile the grid it held; pressed
    /// again, the track shows each tile the grid it holds.
    #[test]
    fn released_anywhere_on_the_way_each_tile_holds_the_grid_the_track_showed(
        width in 800u32..=2600,
        height in 500u32..=1500,
        shape in 0usize..6,
        pressed in 0usize..16,
        toward in prop::sample::select(vec![-1.0, 1.0]),
        place in 0usize..3,
        along in 0.0f64..1.0,
        alone in any::<bool>(),
        scroller in any::<bool>(),
    ) {
        let cell = CellFacts {
            track: if scroller { 15.0 } else { 0.0 },
            ..CELL
        };
        // Lead and others of five, or the even grid of two to six.
        let (state, members) = match shape {
            0 => (lead_and_others(cell), FIVE.to_vec()),
            n => {
                let members: Vec<u64> = (1..=n as u64 + 1).collect();
                (holding(Shape::Even, &members, cell), members)
            }
        };
        let area = StageArea {
            width: f64::from(width),
            height: f64::from(height),
        };
        let shown = frame(
            &CHROME,
            &ask(&members, &[], (1, 2), area, false).frame,
            &state.shape_of(&team(), &ids(&members)),
        );
        let divider = shown.dividers[pressed % shown.dividers.len()];
        let at = (divider.between.before.0, divider.between.after.0);
        let asked = ask(&members, &[], at, area, alone);
        let track = track(&state, 1, &asked).expect("a track");
        let way = if toward > 0.0 { &track.after } else { &track.before };
        // The cursor's travel, to an eighth of a px, short of the release
        // past the least size: anywhere, on the hold at the stop, or at the
        // least size.
        let reached = way.past - 24.0;
        let d = match (place, way.stop) {
            (1, Some(stop)) => stop + along * 24.0,
            (2, _) => reached + along * 24.0,
            _ => along * way.past,
        };
        let d = (d * 8.0).ceil() / 8.0;
        let by = toward * boundary(way, d);
        let shape = state.shape_of(&team(), &asked.frame.members);
        let pictured = picture(&CHROME, &shape, &asked.frame).expect("a picture");
        let pressed = press(&pictured, &[asked.between], alone, CHROME.gap, &area)
            .expect("a press");
        let places = equal_places(&pressed, &area);
        prop_assume!(places.iter().all(|at| (by - at).abs() > 6.0 + 1e-6));
        assert_kept(&state, &asked, d, toward);
    }
}

#[test]
fn a_release_stands_a_boundary_even_only_where_its_way_goes() {
    // The lead and five stacked at its right; the last two's boundary moved
    // 7 px down on a stage 570 px tall, then the stage 490 px tall.
    let six = [1, 2, 3, 4, 5, 6];
    let roster: Vec<Member> = six
        .iter()
        .map(|&id| Member {
            pane: PaneId(id),
            lead: id == 1,
        })
        .collect();
    let shape = Shape::Custom(lead_others(PaneId(1), &roster));
    let state = holding(shape, &six, CELL);
    let tall = StageArea {
        width: 1382.0,
        height: 570.0,
    };
    let moved = released_by_the_machine(&state, &ask(&six, &[], (5, 6), tall, false), 7.0);
    let short = StageArea {
        width: 1382.0,
        height: 490.0,
    };
    let last_two = ask(&six, &[], (5, 6), short, false);
    let rows_of = |state: &State, pane: u64| {
        let cells = cells_shown(state, &last_two);
        cells
            .iter()
            .find(|(at, _)| *at == PaneId(pane))
            .expect("shown")
            .1
            .rows
    };
    // 5 holds 4 rows, 3.96 px over them; 6, smaller than the window leaves
    // a tile, 3: the boundary goes 3.96 px up and not at all down. The two
    // are equal 5.96 px up, past where it goes.
    assert_eq!((rows_of(&moved, 5), rows_of(&moved, 6)), (4, 3));
    let track = track(&moved, 1, &last_two).expect("a track");
    assert!(near(track.before.least, 3.963, 1e-3), "{:?}", track.before);
    assert_eq!(track.after.least, 0.0);
    assert!(near(even_at(&moved, &last_two, Axis::Down), -5.963, 1e-3));
    // Pushed 10 px down, it stands; 10 px up, it stops at 5's 4 rows. Neither
    // release stands the two equal: 5 keeps its 4 rows.
    for (way, toward) in [(&track.after, 1.0), (&track.before, -1.0)] {
        let by = toward * boundary(way, 10.0);
        let next = released_by_the_machine(&moved, &last_two, by);
        assert_eq!(rows_of(&next, 5), 4, "released at {by}");
    }
}

#[test]
fn a_release_stands_the_boundaries_linked_even_only_where_the_way_goes_for_each() {
    // 1 2 3 4 over 5 6 7, the boundary of 2 and 3 on the line of 5 and 6's:
    // the box 1370 px across, each weight the px its part spans.
    let rows = split(
        Axis::Down,
        vec![
            (
                1.0,
                split(
                    Axis::Across,
                    vec![
                        (600.0, leaf(1)),
                        (180.0, leaf(2)),
                        (182.0, leaf(3)),
                        (390.0, leaf(4)),
                    ],
                ),
            ),
            (
                1.0,
                split(
                    Axis::Across,
                    vec![(786.0, leaf(5)), (400.0, leaf(6)), (172.0, leaf(7))],
                ),
            ),
        ],
    );
    let shape = Shape::Custom(rows);
    let members = [1, 2, 3, 4, 5, 6, 7];
    let state = holding(shape.clone(), &members, CELL);
    let linked = ask(&members, &[], (2, 3), WIDE, false);
    let track = track(&state, 1, &linked).expect("a track");
    assert_eq!(track.moving, [between(2, 3), between(5, 6)]);
    // The way goes 18 px left, to 2's 20 columns, and 20 px right, to 3's.
    // 2 and 3 are equal 1 px right; 5 and 6, 193 px left — past the way.
    assert!(near(track.before.least, 18.0, 1e-9), "{:?}", track.before);
    assert!(near(track.after.least, 20.0, 1e-9), "{:?}", track.after);
    let moved = release(&shape, &linked, 4.0).expect("a tree");
    let (above, below) = (weights_beside(&moved, 2), weights_beside(&moved, 5));
    assert!(
        near(above[1], 184.0, 1e-9) && near(above[2], 178.0, 1e-9),
        "{above:?}"
    );
    assert!(
        near(below[0], 790.0, 1e-9) && near(below[1], 396.0, 1e-9),
        "{below:?}"
    );
    // Alone, the pressed two's even stands: 2 and 3 weigh 181 each.
    let alone = ask(&members, &[], (2, 3), WIDE, true);
    let even = release(&shape, &alone, 4.0).expect("a tree");
    assert_eq!(weights_beside(&even, 2), [600.0, 181.0, 181.0, 390.0]);
}

/// Team 1 of four in the even grid — 1 and 2 over 3 and 4 — its boundary
/// across moved 100 px right, then 5 forked off 2: halved with 2, under it,
/// in the deck right after it. The state, and the members in the deck's
/// order.
pub(super) fn forked_under_the_second() -> (State, Vec<u64>) {
    let four = [1, 2, 3, 4];
    let moved = released_by_the_machine(
        &two_by_two(Shape::Even),
        &ask(&four, &[], (1, 2), WIDE, false),
        100.0,
    );
    let arrived = update(
        &moved,
        Event::Arrived {
            ask: AskId(2),
            team: team(),
            pane: PaneId(5),
            after: Some(PaneId(2)),
        },
    );
    let arrived = arrived.state.unwrap_or(moved);
    let members = vec![1, 2, 5, 3, 4];
    let roster = Roster {
        team: team(),
        members: members
            .iter()
            .map(|&id| Member {
                pane: PaneId(id),
                lead: id == 1,
            })
            .collect(),
    };
    let told = update(
        &arrived,
        Event::Roster {
            n: arrived.seen + 1,
            roster,
        },
    );
    (told.state.expect("the members told"), members)
}

/// Where `edge` of `frame` stands down the stage's `area`, in px from the
/// box's top: no tray stands under it.
fn down_at(frame: &Frame, area: &StageArea, edge: Edge) -> f64 {
    let line = frame.down[edge.line as usize];
    line.of * area.height + line.px + edge.px
}

#[test]
fn a_split_inside_a_part_that_moves_goes_its_share_of_the_way_where_the_release_lays_it() {
    let (state, members) = forked_under_the_second();
    let rows = ask(&members, &[], (5, 3), WIDE, false);
    let shape = state.shape_of(&team(), &ids(&members));
    let press = frame(&CHROME, &rows.frame, &shape);
    assert!(
        press
            .dividers
            .iter()
            .any(|divider| divider.between == between(2, 5) && divider.axis == Axis::Down),
        "5 stands under 2: {:?}",
        press.dividers
    );
    // The boundary between the rows pushed 240 px up stands 235 px up: 2
    // and 5 hold 72 × 4 each, short of a release that minimizes them.
    let track = track(&state, 1, &rows).expect("a track");
    let by = -boundary(&track.before, 240.0);
    assert!(near(by, -235.0, 0.5), "{by}");
    assert!(240.0 < track.before.past, "{:?}", track.before);
    assert_eq!(grid_of(&track, 2, by), grid(72, 4));
    assert_eq!(grid_of(&track, 5, by), grid(72, 4));
    // 1's bottom and 5's rides the line; the line between 2 and 5 goes half
    // its way.
    let rider = |pane, edge| Rider {
        pane: PaneId(pane),
        edge,
    };
    assert_eq!(
        track.riders,
        [
            rider(1, TileEdge::Bottom),
            rider(5, TileEdge::Bottom),
            rider(3, TileEdge::Top),
            rider(4, TileEdge::Top),
        ]
    );
    let inner = |pane, edge| InnerEdge {
        pane: PaneId(pane),
        edge,
        share: 0.5,
    };
    assert_eq!(
        track.inner,
        [inner(2, TileEdge::Bottom), inner(5, TileEdge::Top)]
    );
    // The divider between 2 and 5 goes half its way too.
    assert_eq!(
        track.inner_dividers,
        [InnerDivider {
            between: between(2, 5),
            share: 0.5,
        }]
    );
    // Every edge down the box, gone its share of the boundary's way, is
    // where the release lays it; every edge across stands.
    let next = released_by_the_machine(&state, &rows, by);
    let after = frame(
        &CHROME,
        &rows.frame,
        &next.shape_of(&team(), &ids(&members)),
    );
    // Every divider down the box, gone its share of the boundary's way, is
    // where the release lays it: the moving ones the whole of it, the ones
    // inside a part that moves their share, the rest none.
    for was in press
        .dividers
        .iter()
        .filter(|divider| divider.axis == Axis::Down)
    {
        let now = after
            .dividers
            .iter()
            .find(|divider| divider.between == was.between)
            .expect("the divider after the release");
        let share = if track.moving.contains(&was.between) {
            1.0
        } else {
            track
                .inner_dividers
                .iter()
                .find(|inner| inner.between == was.between)
                .map_or(0.0, |inner| inner.share)
        };
        let on = |line: u32| Edge { line, px: 0.0 };
        let ridden = down_at(&press, &WIDE, on(was.line)) + share * by;
        let laid = down_at(&after, &WIDE, on(now.line));
        assert!(
            near(ridden, laid, 1e-9),
            "{:?}: {ridden} against {laid}",
            was.between
        );
    }
    for (was, now) in press.tiles.iter().zip(&after.tiles) {
        assert_eq!(was.pane, now.pane);
        let share = |edge| {
            let on = |rider: &Rider| rider.pane == was.pane && rider.edge == edge;
            let within = |inner: &&InnerEdge| inner.pane == was.pane && inner.edge == edge;
            if track.riders.iter().any(on) {
                1.0
            } else {
                track
                    .inner
                    .iter()
                    .find(within)
                    .map_or(0.0, |inner| inner.share)
            }
        };
        for (edge, from, to) in [
            (TileEdge::Top, was.top, now.top),
            (TileEdge::Bottom, was.bottom, now.bottom),
        ] {
            let ridden = down_at(&press, &WIDE, from) + share(edge) * by;
            let laid = down_at(&after, &WIDE, to);
            assert!(
                near(ridden, laid, 1e-9),
                "{:?} {edge:?}: {ridden} against {laid}",
                was.pane
            );
        }
        let across = |frame: &Frame, edge: Edge| {
            let line = frame.across[edge.line as usize];
            line.of * WIDE.width + line.px + edge.px
        };
        assert!(near(
            across(&press, was.left),
            across(&after, now.left),
            1e-9
        ));
        assert!(near(
            across(&press, was.right),
            across(&after, now.right),
            1e-9
        ));
    }
}

/// A way whose boundary goes along `pieces`, its least size far off.
fn walked(pieces: Vec<Piece>) -> Way {
    Way {
        pieces,
        stop: None,
        least: 1000.0,
        past: 1024.0,
        side: Vec::new(),
        holders: Vec::new(),
        equal: Vec::new(),
    }
}

#[test]
fn the_boundary_is_pulled_to_a_place_of_equal_shares_stands_there_and_is_let_go() {
    // Free to 12 px before it; pulled in over 6 px at twice the pace; held
    // for 12 px, 6 before it and 6 past it; let go over 6 px; free again.
    let way = walked(path(None, &[100.0]));
    for (d, at) in [
        (50.0, 50.0),
        (88.0, 88.0),
        (91.0, 94.0),
        (94.0, 100.0),
        (100.0, 100.0),
        (106.0, 100.0),
        (109.0, 106.0),
        (112.0, 112.0),
        (150.0, 150.0),
    ] {
        assert!(near(boundary(&way, d), at, EPSILON), "{d}: {way:?}");
    }
    assert_whole_and_onward(&way);
    // At the press: held from it, let go the same way.
    let way = walked(path(None, &[0.0]));
    for (d, at) in [
        (0.0, 0.0),
        (3.0, 0.0),
        (6.0, 0.0),
        (9.0, 6.0),
        (12.0, 12.0),
        (40.0, 40.0),
    ] {
        assert!(near(boundary(&way, d), at, EPSILON), "{d}: {way:?}");
    }
    assert_whole_and_onward(&way);
    // Beside a stop, each in its turn.
    let way = walked(path(Some(300.0), &[100.0, 500.0]));
    assert_eq!(boundary(&way, 100.0), 100.0);
    assert_eq!(boundary(&way, 324.0), 300.0);
    assert_eq!(boundary(&way, 500.0), 500.0);
    assert_whole_and_onward(&way);
}

#[test]
fn a_place_of_equal_shares_is_held_clear_of_the_press_the_least_size_and_one_held_a_stop_touching_one_skipped(
) {
    let (none, least): (Vec<f64>, f64) = (Vec::new(), 600.0);
    let held = |equal: &[f64]| holds(equal, f64::INFINITY, least).0;
    // At the press, or its pull and hold, 12 px, clear of it.
    assert_eq!(held(&[0.0]), [0.0]);
    assert_eq!(held(&[1e-9]), none);
    assert_eq!(held(&[12.0]), [12.0]);
    assert_eq!(held(&[11.9]), none);
    // Its pull and hold short of the least size.
    assert_eq!(held(&[588.0]), [588.0]);
    assert_eq!(held(&[588.1]), none);
    // Two whose pulls touch: the first, as they are given.
    assert_eq!(held(&[120.0, 100.0]), [120.0]);
    assert_eq!(held(&[100.0, 124.0]), [100.0, 124.0]);
    // Those held, the nearest first.
    assert_eq!(held(&[124.0, 100.0]), [100.0, 124.0]);
    // A stop whose hold and catch-up, 48 px, touch one's pull is skipped.
    assert_eq!(holds(&[300.0], 312.0, least), (vec![300.0], None));
    assert_eq!(holds(&[300.0], 312.1, least), (vec![300.0], Some(312.1)));
    assert_eq!(holds(&[300.0], 240.0, least), (vec![300.0], None));
    assert_eq!(holds(&[300.0], 239.9, least), (vec![300.0], Some(239.9)));
    // With none held, the stop as it stood: clear of the press and the least.
    assert_eq!(holds(&[], 23.9, least), (none.clone(), None));
    assert_eq!(holds(&[], 300.0, least), (none.clone(), Some(300.0)));
    assert_eq!(holds(&[], 576.1, least), (none, None));
}

/// 1, 2, 3 across, weighing 2, 1 and 1.
fn two_one_one() -> Shape {
    Shape::Custom(split(
        Axis::Across,
        vec![(2.0, leaf(1)), (1.0, leaf(2)), (1.0, leaf(3))],
    ))
}

/// The travels `way` holds the boundary at — its stop's aside — as they
/// come.
fn held_on(way: &Way) -> Vec<f64> {
    way.pieces
        .iter()
        .filter(|piece| piece.rate == 0.0 && Some(piece.at) != way.stop)
        .map(|piece| piece.at)
        .collect()
}

#[test]
fn a_track_holds_where_its_split_and_where_its_pair_stand_in_equal_shares_and_a_release_there_lands_so(
) {
    // 1|2 at a half of the row: where 1 and 2 weigh the same, three eighths
    // — the nearer; where the three do, a third.
    let shape = two_one_one();
    let state = holding(shape.clone(), &[1, 2, 3], CELL);
    let asked = ask(&[1, 2, 3], &[], (1, 2), WIDE, false);
    let track = track(&state, 1, &asked).expect("a track");
    let held = held_on(&track.before);
    assert_eq!(held.len(), 2, "{:?}", track.before);
    assert!(held_on(&track.after).is_empty(), "{:?}", track.after);
    // The way names where it holds, as its pieces stand the boundary.
    assert_eq!(track.before.equal, held);
    assert!(track.after.equal.is_empty());
    let pair = release(&shape, &asked, -held[0]).expect("a tree");
    assert_eq!(weights_beside(&pair, 1), [1.5, 1.5, 1.0]);
    let thirds = release(&shape, &asked, -held[1]).expect("a tree");
    let weights = weights_beside(&thirds, 1);
    assert!(near(weights[0], 4.0 / 3.0, EPSILON), "{weights:?}");
    assert_eq!((weights[0] + weights[1], weights[2]), (3.0, 1.0));
}

#[test]
fn a_release_at_each_line_s_place_in_turn_stands_the_split_in_equal_shares_to_the_bit() {
    let shape = two_one_one();
    let first = ask(&[1, 2, 3], &[], (1, 2), WIDE, false);
    let state = holding(shape.clone(), &[1, 2, 3], CELL);
    let at = held_on(&track(&state, 1, &first).expect("a track").before)[1];
    let third = release(&shape, &first, -at).expect("a tree");
    // 2|3 now: where the three weigh the same, 1|2 at its own place already.
    let shape = Shape::Custom(third);
    let second = ask(&[1, 2, 3], &[], (2, 3), WIDE, false);
    let state = holding(shape.clone(), &[1, 2, 3], CELL);
    let held = held_on(&track(&state, 1, &second).expect("a track").before);
    assert_eq!(
        held.len(),
        1,
        "one place: the split's and the pair's are one"
    );
    let even = release(&shape, &second, -held[0]).expect("a tree");
    let weights = weights_beside(&even, 1);
    assert_eq!(weights, [weights[0]; 3], "to the bit");
    assert!(near(weights[0], 4.0 / 3.0, EPSILON), "{weights:?}");
}

#[test]
fn a_place_is_held_only_where_every_moving_divider_has_one_of_its_kind_within_6_px() {
    // Five in the even grid: 1 2 3 over 4 5. 1|2 moved 229 px right stands
    // a third of a px short of 4|5: one line, linked. 4 and 5 are equal
    // where they stand; 1 and 2, and the three of their row, 229 px back.
    let alone = ask(&FIVE, &[], (1, 2), WIDE, true);
    let shape = Shape::Custom(release(&Shape::Even, &alone, 229.0).expect("a tree"));
    let held = |asked: &TrackAsk| {
        let pictured = picture(&CHROME, &shape, &asked.frame).expect("a picture");
        let pressed = press(
            &pictured,
            &[asked.between],
            asked.alone,
            CHROME.gap,
            &asked.area,
        )
        .expect("a press");
        pressed.equal(&asked.area)
    };
    let own = held(&ask(&FIVE, &[], (4, 5), WIDE, true));
    assert_eq!(own.len(), 2, "both kinds, one place: {own:?}");
    assert!(own.iter().all(|at| at.abs() < 1.0), "{own:?}");
    assert_eq!(
        held(&ask(&FIVE, &[], (4, 5), WIDE, false)),
        Vec::<f64>::new()
    );
}

#[test]
fn a_line_at_a_place_of_equal_shares_holds_there_from_the_press_both_ways() {
    // Two equal across, and two equal over a third twice as tall: each
    // pressed where they stand equal — the stack's line held on down at a
    // third of it too.
    let two = Shape::Custom(split(Axis::Across, vec![(1.0, leaf(1)), (1.0, leaf(2))]));
    let stack = Shape::Custom(split(
        Axis::Down,
        vec![(1.0, leaf(1)), (1.0, leaf(2)), (2.0, leaf(3))],
    ));
    for (shape, members) in [(two, &[1, 2][..]), (stack, &[1, 2, 3][..])] {
        let state = holding(shape, members, CELL);
        let track = track(&state, 1, &ask(members, &[], (1, 2), WIDE, false)).expect("a track");
        for way in [&track.before, &track.after] {
            assert_eq!(held_on(way).first(), Some(&0.0), "{way:?}");
            assert_eq!(boundary(way, 6.0), 0.0);
            assert!(near(boundary(way, 12.0), 12.0, EPSILON), "{way:?}");
        }
    }
}
