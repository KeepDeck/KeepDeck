use keepdeck_lifecycle_api::{PaneId, TeamId};
use keepdeck_terminal_api::{cells_of, CellFacts, CellMetrics, Grid, StageArea};

use super::{track, Rider, TileEdge, Track, TrackAsk, TrackRefusal, Way};
use crate::domain::chrome::Reference;
use crate::domain::frame::{frame, Between, FrameAsk, StageView};
use crate::domain::lead::lead_others;
use crate::domain::machine::{Member, Row, State, Store};
use crate::domain::shape::tests::{leaf, split};
use crate::domain::shape::{Axis, Kept, Shape, Tree};
use crate::domain::tile::tests::{CELL, CHROME};

/// Far below a pixel, far above f64's noise on a stage of a few thousand.
const EPSILON: f64 = 1e-9;

/// The stage of a window 1440 × 900: the window less the strip's column and
/// the deck's bar of [`CHROME`].
const WIDE: StageArea = StageArea {
    width: 1382.0,
    height: 870.0,
};

/// The team lead and others is laid for: the lead 1, then impl-1 2, impl-2
/// 3, the reviewer 4 and the analyst 5, in the deck's order.
const FIVE: [u64; 5] = [1, 2, 3, 4, 5];

/// The least window the app is made.
const REFERENCE: Reference = Reference {
    width: 800.0,
    height: 500.0,
};

fn ids(panes: &[u64]) -> Vec<PaneId> {
    panes.iter().copied().map(PaneId).collect()
}

fn between(before: u64, after: u64) -> Between {
    Between {
        before: PaneId(before),
        after: PaneId(after),
    }
}

fn team() -> TeamId {
    TeamId("team-1".into())
}

/// The arrangement holding [`CHROME`], `cell` and the teams' shapes read,
/// with team 1 of `members`, 1 its lead, in `shape`.
fn holding(shape: Shape, members: &[u64], cell: CellFacts) -> State {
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
fn lead_and_others(cell: CellFacts) -> State {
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
fn ask(members: &[u64], hidden: &[u64], at: (u64, u64), area: StageArea, alone: bool) -> TrackAsk {
    TrackAsk {
        frame: FrameAsk {
            team: team(),
            members: ids(members),
            view: StageView {
                hidden: ids(hidden),
                maximized: None,
            },
            was: None,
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
fn grid_of(track: &Track, pane: u64, by: f64) -> Grid {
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
fn boundary(way: &Way, d: f64) -> f64 {
    let piece = way
        .pieces
        .iter()
        .rev()
        .find(|piece| piece.from <= d)
        .expect("a piece from the press on");
    (piece.at + piece.rate * (d - piece.from)).min(way.least)
}

fn grid(cols: u16, rows: u16) -> Grid {
    Grid { cols, rows }
}

fn near(got: f64, want: f64, within: f64) -> bool {
    (got - want).abs() <= within
}

/// The stop, the least size and the release past it of `way`, each within
/// `within` of `want`.
fn assert_way(way: &Way, want: [f64; 3], within: f64) {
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

/// Four in the even grid: 1 2 over 3 4.
fn two_by_two(shape: Shape) -> State {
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
    // 2 rides the line; 3 moves, but on a line of its own.
    let riders: Vec<PaneId> = track.riders.iter().map(|rider| rider.pane).collect();
    assert_eq!(riders, ids(&[1, 2]));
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
