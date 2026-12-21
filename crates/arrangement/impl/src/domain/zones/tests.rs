use keepdeck_lifecycle_api::PaneId;
use keepdeck_terminal_api::{Grid, StageArea};

use super::{
    moved, zones, BoxRect, How, Lands, Moved, Standing, Target, Zone, Zones, ZonesAsk, ZonesRefusal,
};
use crate::domain::fix::fix;
use crate::domain::frame::{changed, lay, FrameAsk, StageView};
use crate::domain::gesture::tests::{
    grid, holding, ids, lead_and_others, team, EPSILON, FIVE, WIDE,
};
use crate::domain::machine::State;
use crate::domain::shape::tests::{focused, leaf, split};
use crate::domain::shape::{Axis, Shape, Tree};
use crate::domain::tile::tests::{CELL, CHROME};

/// The stage of the least window, 800 × 500: the window less the strip's
/// column and the deck's bar of [`CHROME`].
pub(crate) const LEAST_STAGE: StageArea = StageArea {
    width: 742.0,
    height: 470.0,
};

/// Every way a release moves the source.
const HOWS: [How; 5] = [How::Swap, How::Left, How::Right, How::Above, How::Below];

/// The move of `source` of team 1 of `members`, `hidden` off the tiles, at
/// the stage's `area`.
pub(crate) fn ask(members: &[u64], hidden: &[u64], source: u64, area: StageArea) -> ZonesAsk {
    ZonesAsk {
        frame: FrameAsk {
            team: team(),
            members: ids(members),
            view: StageView {
                hidden: ids(hidden),
                maximized: None,
            },
        },
        area,
        source: PaneId(source),
    }
}

/// What a release of the move `asked` on `target`, `how`, lays on its team
/// as `state` holds it: on the shape its zones are laid in, written as the
/// machine writes it.
fn moved_on(state: &State, asked: &ZonesAsk, target: PaneId, how: How) -> Moved {
    let (team, members) = (&asked.frame.team, &asked.frame.members);
    let shape = state.shape_of(team, members);
    let settle = |tree| state.reconciled(team, &Shape::Custom(tree), members);
    let standing = Standing {
        shape: &shape,
        settle: &settle,
    };
    moved(&standing, &CHROME, &CELL, asked, target, how)
}

/// A release that lays the team in the person's `tree`, as the machine
/// writes it.
fn custom(tree: Tree) -> Moved {
    Moved::Shape(Shape::Custom(tree))
}

/// The zones of `source` of team 1 of [`FIVE`], every member on a tile, at
/// the stage of a window 1440 × 900.
fn five(state: &State, source: u64) -> Zones {
    zones(state, &ask(&FIVE, &[], source, WIDE)).expect("zones")
}

fn target(zones: &Zones, pane: u64) -> &Target {
    zones
        .targets
        .iter()
        .find(|target| target.pane == PaneId(pane))
        .expect("a target")
}

fn zone(target: &Target, how: How) -> &Zone {
    target
        .zones
        .iter()
        .find(|zone| zone.how == how)
        .expect("a zone")
}

/// What a release on `pane` of `zones`, `how`, lands.
fn lands(zones: &Zones, pane: u64, how: How) -> &Lands {
    &zone(target(zones, pane), how).lands
}

/// `[left, top, right, bottom]` of `rect`.
fn edges(rect: BoxRect) -> [f64; 4] {
    [rect.left, rect.top, rect.right, rect.bottom]
}

/// `got`'s edges, each within [`EPSILON`] of `want`'s.
fn assert_rect(got: BoxRect, want: [f64; 4]) {
    assert!(
        edges(got)
            .iter()
            .zip(want)
            .all(|(got, want)| (got - want).abs() <= EPSILON),
        "{got:?} against {want:?}"
    );
}

/// Each tile a release lays anew: its pane, its rect's edges, and its grid.
fn landed(lands: &Lands) -> Vec<(PaneId, [f64; 4], Grid)> {
    let Lands::Moves { tiles } = lands else {
        panic!("a release that moves: {lands:?}");
    };
    tiles
        .iter()
        .map(|tile| (tile.pane, edges(tile.rect), tile.grid))
        .collect()
}

/// `landed`, each rect within [`EPSILON`] of `want`'s.
fn assert_landed(lands: &Lands, want: &[(u64, [f64; 4], Grid)]) {
    let got = landed(lands);
    assert_eq!(got.len(), want.len(), "{got:?}");
    for ((pane, rect, grid), (want_pane, want_rect, want_grid)) in got.iter().zip(want) {
        assert_eq!((*pane, *grid), (PaneId(*want_pane), *want_grid), "{got:?}");
        assert!(
            rect.iter()
                .zip(want_rect)
                .all(|(got, want)| (got - want).abs() <= EPSILON),
            "{got:?} against {want:?}"
        );
    }
}

/// Whether `rect` holds the point `(x, y)`: its left and top edges in it,
/// its right and bottom ones not.
fn holds(rect: BoxRect, x: f64, y: f64) -> bool {
    rect.left <= x && x < rect.right && rect.top <= y && y < rect.bottom
}

/// The zones of `zones` whose rects hold the point `(x, y)`: the target's
/// pane and the zone's way.
fn hit(zones: &Zones, x: f64, y: f64) -> Vec<(PaneId, How)> {
    zones
        .targets
        .iter()
        .flat_map(|target| {
            target
                .zones
                .iter()
                .filter(move |zone| zone.rects.iter().any(|&rect| holds(rect, x, y)))
                .map(|zone| (target.pane, zone.how))
        })
        .collect()
}

/// What is wrong with `target`'s zones as a cover of its tile — none when
/// they cover it: each rect inside the tile, no two overlapping, their
/// areas adding up to the tile's.
fn uncovered(target: &Target) -> Option<String> {
    let rects: Vec<BoxRect> = target
        .zones
        .iter()
        .flat_map(|zone| zone.rects.iter().copied())
        .collect();
    let tile = target.tile;
    let area = |rect: BoxRect| (rect.right - rect.left) * (rect.bottom - rect.top);
    for (i, &rect) in rects.iter().enumerate() {
        let inside = rect.left >= tile.left - EPSILON
            && rect.top >= tile.top - EPSILON
            && rect.right <= tile.right + EPSILON
            && rect.bottom <= tile.bottom + EPSILON
            && rect.left <= rect.right
            && rect.top <= rect.bottom;
        if !inside {
            return Some(format!("{rect:?} is not inside {tile:?}"));
        }
        for &other in &rects[i + 1..] {
            let across = rect.right.min(other.right) - rect.left.max(other.left);
            let down = rect.bottom.min(other.bottom) - rect.top.max(other.top);
            if across > EPSILON && down > EPSILON {
                return Some(format!("{rect:?} overlaps {other:?}"));
            }
        }
    }
    let covered: f64 = rects.iter().map(|&rect| area(rect)).sum();
    ((covered - area(tile)).abs() > 1e-6)
        .then(|| format!("{covered} of {} covered: {rects:?}", area(tile)))
}

#[test]
fn the_centre_of_a_stack_tile_is_the_middle_half_of_its_hole_each_way() {
    let zones = five(&lead_and_others(CELL), 5);
    let impl_2 = target(&zones, 3);
    assert_rect(impl_2.tile, [830.4, 217.5, 1376.0, 429.0]);
    let rects = |how| zone(impl_2, how).rects.clone();
    let swap = rects(How::Swap);
    assert_eq!(swap.len(), 2, "{swap:?}");
    // The header, down to the hole.
    assert_rect(swap[0], [830.4, 217.5, 1376.0, 246.5]);
    // The centre: 271.8 × 90.75, half the hole's 543.6 × 181.5 each way.
    assert_rect(swap[1], [967.3, 291.875, 1239.1, 382.625]);
    assert!((swap[1].right - swap[1].left - 271.8).abs() <= EPSILON);
    assert!((swap[1].bottom - swap[1].top - 90.75).abs() <= EPSILON);
    // Each strip a quarter of the hole from its edge, the border with it;
    // the left and right ones the body's whole height.
    assert_eq!(rects(How::Left).len(), 1);
    assert_rect(rects(How::Left)[0], [830.4, 246.5, 967.3, 429.0]);
    assert_rect(rects(How::Right)[0], [1239.1, 246.5, 1376.0, 429.0]);
    assert_rect(rects(How::Above)[0], [967.3, 246.5, 1239.1, 291.875]);
    assert_rect(rects(How::Below)[0], [967.3, 382.625, 1239.1, 429.0]);
    // The source stands at the stack's foot, and is no target.
    assert_eq!(zones.source, PaneId(5));
    assert_rect(zones.source_tile, [830.4, 652.5, 1376.0, 864.0]);
    let targets: Vec<PaneId> = zones.targets.iter().map(|target| target.pane).collect();
    assert_eq!(targets, ids(&[1, 2, 3, 4]));
    // The lead's, the box's height at the left.
    assert_rect(target(&zones, 1).tile, [6.0, 0.0, 824.4, 864.0]);
}

#[test]
fn a_strip_is_a_quarter_of_the_hole_however_large_the_tile() {
    let zones = zones(&lead_and_others(CELL), &ask(&FIVE, &[], 5, LEAST_STAGE)).expect("zones");
    let impl_2 = target(&zones, 3);
    // The tile 289.6 × 111.5, its hole 287.6 × 81.5 from (447.4, 146.5).
    assert_rect(impl_2.tile, [446.4, 117.5, 736.0, 229.0]);
    let strip = |how| zone(impl_2, how).rects[0];
    // Across, a quarter is 71.9. Down, a quarter is 20.375.
    assert!((strip(How::Left).right - (447.4 + 71.9)).abs() <= EPSILON);
    assert!((strip(How::Right).left - (735.0 - 71.9)).abs() <= EPSILON);
    assert!((strip(How::Above).bottom - (146.5 + 20.375)).abs() <= EPSILON);
    assert!((strip(How::Below).top - (228.0 - 20.375)).abs() <= EPSILON);
    // At the wide stage, the lead's hole is 816.4 × 834: a quarter is 204.1
    // across and 208.5 down — no cap on a large tile.
    let wide = five(&lead_and_others(CELL), 5);
    let lead = target(&wide, 1);
    let strip = |how| zone(lead, how).rects[0];
    assert!((strip(How::Left).right - (7.0 + 204.1)).abs() <= EPSILON);
    assert!((strip(How::Above).bottom - (29.0 + 208.5)).abs() <= EPSILON);
}

#[test]
fn the_six_zones_of_every_target_cover_its_tile_with_no_gap_and_no_overlap() {
    let pictures = [
        (lead_and_others(CELL), ask(&FIVE, &[], 5, WIDE)),
        (lead_and_others(CELL), ask(&FIVE, &[], 1, LEAST_STAGE)),
        // The tray's row under the box: the reviewer hidden.
        (lead_and_others(CELL), ask(&FIVE, &[4], 2, WIDE)),
        (
            holding(Shape::Even, &[1, 2, 3, 4, 5, 6, 7], CELL),
            ask(&[1, 2, 3, 4, 5, 6, 7], &[], 7, LEAST_STAGE),
        ),
        // Tiles too small for their border and header: 14 px tall, 1 px
        // wide.
        two(stacked(), 742.0, 40.0),
        two(
            Shape::Custom(split(Axis::Across, vec![(1.0, leaf(1)), (1.0, leaf(2))])),
            20.0,
            470.0,
        ),
    ];
    for (state, asked) in pictures {
        let zones = zones(&state, &asked).expect("zones");
        assert_eq!(zones.targets.len(), zones.frame.tiles.len() - 1);
        for target in &zones.targets {
            assert_eq!(target.zones.len(), 5);
            assert_eq!(uncovered(target), None, "{:?}", target.pane);
        }
    }
}

#[test]
fn the_moved_tile_the_gaps_and_the_padding_have_no_zone() {
    let zones = five(&lead_and_others(CELL), 5);
    // Where the line between the lead and the stack is laid, the gap
    // between them is drawn: 824.4 to 830.4.
    assert_eq!(hit(&zones, 827.0, 300.0), []);
    // The stack's border, not yet its hole: impl-2's left strip.
    assert_eq!(hit(&zones, 830.6, 300.0), [(PaneId(3), How::Left)]);
    assert_eq!(hit(&zones, 824.0, 300.0), [(PaneId(1), How::Right)]);
    // The gap between impl-2 and the reviewer: 429 to 435.
    assert_eq!(hit(&zones, 1000.0, 432.0), []);
    assert_eq!(hit(&zones, 1000.0, 429.0), []);
    assert_eq!(hit(&zones, 1000.0, 435.0), [(PaneId(4), How::Swap)]);
    // The padding under the box and at its right.
    assert_eq!(hit(&zones, 1000.0, 867.0), []);
    assert_eq!(hit(&zones, 1379.0, 300.0), []);
    assert_eq!(hit(&zones, 3.0, 300.0), []);
    // The moved tile, the analyst at the stack's foot.
    assert_eq!(hit(&zones, 1000.0, 760.0), []);
    // Its neighbour's centre and header swap.
    assert_eq!(hit(&zones, 1000.0, 330.0), [(PaneId(3), How::Swap)]);
    assert_eq!(hit(&zones, 1000.0, 230.0), [(PaneId(3), How::Swap)]);
}

#[test]
fn the_analyst_beside_impl_2_stands_the_stack_in_three_rows_the_two_halving_the_second() {
    let state = lead_and_others(CELL);
    let zones = five(&state, 5);
    // Figure 8: the stack closes up to three rows of 284, impl-2 and the
    // analyst halving the second. The lead stays as it stood.
    assert_landed(
        lands(&zones, 3, How::Right),
        &[
            (2, [830.4, 0.0, 1376.0, 284.0], grid(67, 15)),
            (3, [830.4, 290.0, 1100.2, 574.0], grid(33, 15)),
            (4, [830.4, 580.0, 1376.0, 864.0], grid(67, 15)),
            (5, [1106.2, 290.0, 1376.0, 574.0], grid(33, 15)),
        ],
    );
    let asked = ask(&FIVE, &[], 5, WIDE);
    let second_row = |row: Tree| {
        custom(split(
            Axis::Across,
            vec![
                (0.6, focused(1)),
                (
                    0.4,
                    split(Axis::Down, vec![(1.0, leaf(2)), (1.0, row), (1.0, leaf(4))]),
                ),
            ],
        ))
    };
    assert_eq!(
        moved_on(&state, &asked, PaneId(3), How::Right),
        second_row(split(Axis::Across, vec![(1.0, leaf(3)), (1.0, leaf(5))]))
    );
    // On its left, the analyst stands first in the row.
    assert_eq!(
        moved_on(&state, &asked, PaneId(3), How::Left),
        second_row(split(Axis::Across, vec![(1.0, leaf(5)), (1.0, leaf(3))]))
    );
    assert_landed(
        lands(&zones, 3, How::Left),
        &[
            (2, [830.4, 0.0, 1376.0, 284.0], grid(67, 15)),
            (3, [1106.2, 290.0, 1376.0, 574.0], grid(33, 15)),
            (4, [830.4, 580.0, 1376.0, 864.0], grid(67, 15)),
            (5, [830.4, 290.0, 1100.2, 574.0], grid(33, 15)),
        ],
    );
}

#[test]
fn a_swap_trades_two_tiles_places_and_lays_only_them_anew() {
    let zones = five(&lead_and_others(CELL), 3);
    // impl-2 onto the lead: each takes the other's place and size.
    assert_landed(
        lands(&zones, 1, How::Swap),
        &[
            (1, [830.4, 217.5, 1376.0, 429.0], grid(67, 11)),
            (3, [6.0, 0.0, 824.4, 864.0], grid(102, 52)),
        ],
    );
    // Two tiles of one size trade places all the same.
    assert_landed(
        lands(&zones, 4, How::Swap),
        &[
            (3, [830.4, 435.0, 1376.0, 646.5], grid(67, 11)),
            (4, [830.4, 217.5, 1376.0, 429.0], grid(67, 11)),
        ],
    );
}

#[test]
fn beside_along_its_group_the_target_shares_its_weight_and_the_source_s_group_closes_up() {
    let state = lead_and_others(CELL);
    let asked = ask(&FIVE, &[], 1, WIDE);
    // The lead above impl-1: the split across closes up to the stack, and
    // impl-1's share of it is the two's.
    let stack = |parts: Vec<(f64, u64)>| {
        custom(split(
            Axis::Down,
            parts.into_iter().map(|(w, id)| (w, leaf(id))).collect(),
        ))
    };
    assert_eq!(
        moved_on(&state, &asked, PaneId(2), How::Above),
        stack(vec![(0.5, 1), (0.5, 2), (1.0, 3), (1.0, 4), (1.0, 5)])
    );
    assert_eq!(
        moved_on(&state, &asked, PaneId(4), How::Below),
        stack(vec![(1.0, 2), (1.0, 3), (0.5, 4), (0.5, 1), (1.0, 5)])
    );
    // Every tile stands anew: the stack is the box's width now.
    let zones = zones(&state, &asked).expect("zones");
    let panes: Vec<PaneId> = landed(lands(&zones, 2, How::Above))
        .into_iter()
        .map(|(pane, ..)| pane)
        .collect();
    assert_eq!(panes, ids(&FIVE));
}

/// A team of two in `shape`, `2` moved, at a stage of `width` by `height`.
fn two(shape: Shape, width: f64, height: f64) -> (State, ZonesAsk) {
    let area = StageArea { width, height };
    (holding(shape, &[1, 2], CELL), ask(&[1, 2], &[], 2, area))
}

/// Team 1 of two, 1 over 2.
fn stacked() -> Shape {
    Shape::Custom(split(Axis::Down, vec![(1.0, leaf(1)), (1.0, leaf(2))]))
}

#[test]
fn beside_with_a_half_under_20_columns_or_4_rows_has_no_room() {
    // Side by side, each half's hole is (width − 18) / 2 − 2 px wide: 160
    // px hold 20 columns of 8, 159.5 hold 19.
    for (width, cols, room) in [(342.0, 20, true), (341.0, 19, false)] {
        let (state, asked) = two(stacked(), width, 870.0);
        let zones = zones(&state, &asked).expect("zones");
        let landed = lands(&zones, 1, How::Right);
        let laid = moved_on(&state, &asked, PaneId(1), How::Right);
        if room {
            let grids: Vec<Grid> = landed_grids(landed);
            assert_eq!(grids, [grid(cols, 52), grid(cols, 52)], "at {width}");
            assert!(matches!(laid, Moved::Shape(_)), "{laid:?}");
        } else {
            assert_eq!(*landed, Lands::NoRoom, "at {width}");
            assert_eq!(laid, Moved::NoRoom);
        }
    }
    // One over the other, each half's hole is (height − 12) / 2 − 30 px
    // tall: 64 px hold 4 rows of 16, 63.5 hold 3.
    for (height, rows, room) in [(200.0, 4, true), (199.0, 3, false)] {
        let (state, asked) = two(Shape::Even, 1382.0, height);
        let zones = zones(&state, &asked).expect("zones");
        let landed = lands(&zones, 1, How::Below);
        if room {
            assert_eq!(
                landed_grids(landed),
                [grid(171, rows), grid(171, rows)],
                "at {height}"
            );
        } else {
            assert_eq!(*landed, Lands::NoRoom, "at {height}");
        }
    }
    // A swap lays no new size, so it has room even where the two stand
    // under the least size already: side by side at 341, 19 columns each.
    let (state, asked) = two(Shape::Even, 341.0, 870.0);
    let zones = zones(&state, &asked).expect("zones");
    assert_eq!(
        landed_grids(lands(&zones, 1, How::Swap)),
        [grid(19, 52), grid(19, 52)]
    );
}

fn landed_grids(lands: &Lands) -> Vec<Grid> {
    landed(lands).into_iter().map(|(.., grid)| grid).collect()
}

#[test]
fn beside_where_the_moved_tile_stands_already_stays() {
    let state = lead_and_others(CELL);
    let analyst = five(&state, 5);
    // The analyst stands under the reviewer already.
    assert_eq!(*lands(&analyst, 4, How::Below), Lands::Stays);
    // Over it, it trades places with it.
    assert!(matches!(
        lands(&analyst, 4, How::Above),
        Lands::Moves { .. }
    ));
    let reviewer = five(&state, 4);
    assert_eq!(*lands(&reviewer, 5, How::Above), Lands::Stays);
    assert_eq!(*lands(&reviewer, 3, How::Below), Lands::Stays);
    // The stack is no leaf: right of the lead lays it anew.
    assert!(matches!(
        lands(&reviewer, 1, How::Right),
        Lands::Moves { .. }
    ));
    let asked = ask(&FIVE, &[], 4, WIDE);
    assert_eq!(
        moved_on(&state, &asked, PaneId(5), How::Above),
        Moved::Stays
    );
}

#[test]
fn beside_focus_s_tile_where_the_moved_one_stands_already_stays_both_ways() {
    let two = split(Axis::Across, vec![(0.6, focused(1)), (0.4, leaf(2))]);
    let state = holding(Shape::Custom(two), &[1, 2], CELL);
    let moving = |source| zones(&state, &ask(&[1, 2], &[], source, WIDE)).expect("zones");
    assert_eq!(*lands(&moving(2), 1, How::Right), Lands::Stays);
    assert_eq!(*lands(&moving(1), 2, How::Left), Lands::Stays);
}

#[test]
fn beside_where_the_moved_tile_shows_already_stays_though_a_hidden_one_stands_between() {
    // 6, hidden, stands between 2 and 3 in the stack: the frame shows 3
    // under 2.
    let tree = split(
        Axis::Across,
        vec![
            (0.6, leaf(1)),
            (
                0.4,
                split(
                    Axis::Down,
                    vec![(1.0, leaf(2)), (1.0, leaf(6)), (1.0, leaf(3))],
                ),
            ),
        ],
    );
    let state = holding(Shape::Custom(tree), &[1, 2, 3, 6], CELL);
    let zones = zones(&state, &ask(&[1, 2, 3, 6], &[6], 3, WIDE)).expect("zones");
    assert_eq!(*lands(&zones, 2, How::Below), Lands::Stays);
}

#[test]
fn the_even_grid_is_moved_in_the_tree_fix_makes_of_its_picture() {
    let members = [1, 2, 3, 4, 5, 6];
    let state = holding(Shape::Even, &members, CELL);
    let asked = ask(&members, &[], 6, WIDE);
    let zones = zones(&state, &asked).expect("zones");
    // Rows of three: 6 under 3 halves 3's tile down; 4 and 5 share their
    // row. 1 and 2 stand as they stood, to the bit.
    let panes: Vec<PaneId> = landed(lands(&zones, 3, How::Below))
        .into_iter()
        .map(|(pane, ..)| pane)
        .collect();
    assert_eq!(panes, ids(&[3, 4, 5, 6]));
    let row = |ids: &[u64]| {
        split(
            Axis::Across,
            ids.iter().map(|&id| (1.0, leaf(id))).collect(),
        )
    };
    assert_eq!(
        moved_on(&state, &asked, PaneId(3), How::Below),
        custom(split(
            Axis::Down,
            vec![
                (
                    1.0,
                    split(
                        Axis::Across,
                        vec![
                            (1.0, leaf(1)),
                            (1.0, leaf(2)),
                            (1.0, split(Axis::Down, vec![(1.0, leaf(3)), (1.0, leaf(6))])),
                        ],
                    ),
                ),
                (1.0, row(&[4, 5])),
            ],
        ))
    );
    // A swap of two of a row lays them alone anew.
    let panes: Vec<PaneId> = landed(lands(&zones, 1, How::Swap))
        .into_iter()
        .map(|(pane, ..)| pane)
        .collect();
    assert_eq!(panes, ids(&[1, 6]));
}

#[test]
fn a_release_lands_as_the_machine_writes_its_tree_the_even_grid_if_that_is_what_it_is() {
    // 1 in the tray: 2 | 3 over 4. 3 left of 4 lays the even grid of the
    // four, which the machine writes as the even grid: it shows the three
    // as they stand.
    let four = [1, 2, 3, 4];
    let asked = ask(&four, &[1], 3, WIDE);
    // The team in the even grid already: the release changes nothing.
    let even = holding(Shape::Even, &four, CELL);
    let zones_of = |state: &State| zones(state, &asked).expect("zones");
    assert_eq!(*lands(&zones_of(&even), 4, How::Left), Lands::Stays);
    assert_eq!(moved_on(&even, &asked, PaneId(4), How::Left), Moved::Stays);
    // From a tree of its own, the release makes it the even grid — which
    // lays no tile shown anew.
    let row = split(
        Axis::Across,
        vec![(1.0, leaf(1)), (1.0, leaf(2)), (1.0, leaf(3))],
    );
    let own = holding(
        Shape::Custom(split(Axis::Down, vec![(1.0, row), (1.0, leaf(4))])),
        &four,
        CELL,
    );
    assert_eq!(
        *lands(&zones_of(&own), 4, How::Left),
        Lands::Moves { tiles: Vec::new() }
    );
    assert_eq!(
        moved_on(&own, &asked, PaneId(4), How::Left),
        Moved::Shape(Shape::Even)
    );
}

#[test]
fn a_member_hidden_keeps_its_place_through_a_move() {
    let state = lead_and_others(CELL);
    // The reviewer is in the tray: the box gives its row up.
    let asked = ask(&FIVE, &[4], 5, WIDE);
    let Moved::Shape(Shape::Custom(tree)) = moved_on(&state, &asked, PaneId(3), How::Right) else {
        panic!("a tree");
    };
    let Tree::Split { parts, .. } = &tree else {
        panic!("a split: {tree:?}");
    };
    assert_eq!(parts[1].tree.places(), ids(&[2, 3, 5, 4]));
    // Laid without the reviewer, in a box of 870 − 30 down: two rows of
    // (834 − 6) / 2.
    let zones = zones(&state, &asked).expect("zones");
    assert_landed(
        lands(&zones, 3, How::Right),
        &[
            (2, [830.4, 0.0, 1376.0, 414.0], grid(67, 24)),
            (3, [830.4, 420.0, 1100.2, 834.0], grid(33, 24)),
            (5, [1106.2, 420.0, 1376.0, 834.0], grid(33, 24)),
        ],
    );
}

#[test]
fn the_zones_frame_is_the_picture_with_each_tile_s_cells_at_the_area() {
    let zones = five(&lead_and_others(CELL), 5);
    let cells: Vec<Option<Grid>> = zones
        .frame
        .tiles
        .iter()
        .map(|tile| tile.cells.map(|fit| fit.grid))
        .collect();
    assert_eq!(
        cells,
        [
            Some(grid(102, 52)),
            Some(grid(67, 11)),
            Some(grid(67, 11)),
            Some(grid(67, 11)),
            Some(grid(67, 11)),
        ]
    );
}

#[test]
fn no_zones_are_given_without_the_chrome_the_cell_or_the_source_on_a_tile() {
    let unfed = State {
        chrome: None,
        ..lead_and_others(CELL)
    };
    let asked = ask(&FIVE, &[], 5, WIDE);
    assert_eq!(zones(&unfed, &asked), Err(ZonesRefusal::NoChrome));
    let uncelled = State {
        cell: None,
        ..lead_and_others(CELL)
    };
    assert_eq!(zones(&uncelled, &asked), Err(ZonesRefusal::NoCell));
    let state = lead_and_others(CELL);
    // In the tray, or no member at all.
    assert_eq!(
        zones(&state, &ask(&FIVE, &[5], 5, WIDE)),
        Err(ZonesRefusal::NoSource)
    );
    assert_eq!(
        zones(&state, &ask(&FIVE, &[], 9, WIDE)),
        Err(ZonesRefusal::NoSource)
    );
}

#[test]
fn a_move_whose_pair_stands_on_no_two_tiles_is_gone() {
    let state = lead_and_others(CELL);
    let laid = |hidden: &[u64], source, target| {
        let asked = ask(&FIVE, hidden, source, WIDE);
        moved_on(&state, &asked, PaneId(target), How::Swap)
    };
    assert_eq!(laid(&[3], 5, 3), Moved::PairGone, "the target in the tray");
    assert_eq!(laid(&[5], 5, 3), Moved::PairGone, "the source in the tray");
    assert_eq!(laid(&[], 9, 3), Moved::PairGone, "the source no member");
    assert_eq!(
        laid(&[], 5, 5),
        Moved::PairGone,
        "the source its own target"
    );
    assert!(matches!(laid(&[], 5, 3), Moved::Shape(_)));
}

#[test]
fn the_machine_s_release_lands_as_the_zone_says() {
    let cases = [
        (lead_and_others(CELL), ask(&FIVE, &[], 5, WIDE)),
        (lead_and_others(CELL), ask(&FIVE, &[4], 1, LEAST_STAGE)),
        (
            holding(Shape::Even, &[1, 2, 3, 4, 5, 6, 7], CELL),
            ask(&[1, 2, 3, 4, 5, 6, 7], &[2], 7, LEAST_STAGE),
        ),
    ];
    for (state, asked) in cases {
        let zones = zones(&state, &asked).expect("zones");
        for target in &zones.targets {
            for how in HOWS {
                let lands = &zone(target, how).lands;
                let laid = moved_on(&state, &asked, target.pane, how);
                let alike = matches!(
                    (lands, &laid),
                    (Lands::Moves { .. }, Moved::Shape(_))
                        | (Lands::Stays, Moved::Stays)
                        | (Lands::NoRoom, Moved::NoRoom)
                );
                assert!(
                    alike,
                    "{:?} {how:?}: {lands:?} against {laid:?}",
                    target.pane
                );
                // A release that moves lays some tile anew.
                if let Lands::Moves { tiles } = lands {
                    assert!(!tiles.is_empty(), "{:?} {how:?}", target.pane);
                }
            }
        }
    }
}

/// A zone of the even grid says what changes against the picture the stage
/// draws, laid row by row, while a release lays the tree [`fix`] makes of
/// it: the two lay every tile at the same forms to the bit, for every team
/// the deck holds (16 at most), with members in the tray or not — so a
/// tile a release leaves where it stood is not said to change.
///
/// [`fix`]: crate::domain::fix::fix
#[test]
fn the_even_grid_lays_each_tile_where_the_tree_fix_makes_of_it_does_to_the_bit() {
    for n in 2..=16 {
        let members: Vec<u64> = (1..=n).collect();
        for hidden in [vec![], vec![1], vec![n], vec![2, 3]] {
            if hidden.len() + 1 >= members.len() {
                continue;
            }
            let asked = ask(&members, &hidden, 1, WIDE).frame;
            let even = lay(&CHROME, &asked.members, &asked.view, &Shape::Even);
            let on: Vec<PaneId> = even.tiles.iter().map(|tile| tile.pane).collect();
            let tree = fix(&asked.members, &on).expect("a team of two or more");
            let laid = lay(&CHROME, &asked.members, &asked.view, &Shape::Custom(tree));
            assert_eq!(changed(&even, &laid), [], "{n} members, {hidden:?} hidden");
        }
    }
}
