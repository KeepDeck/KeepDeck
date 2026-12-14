use std::collections::BTreeMap;

use keepdeck_lifecycle_api::{PaneId, TeamId};
use keepdeck_terminal_api::{cells_in, Grid, StageArea};
use proptest::collection::vec;
use proptest::prelude::*;

use super::{
    frame, framed, Between, Corner, Divider, Edge, Frame, FrameAsk, FrameRefusal, Line, StageView,
    Tile,
};
use crate::domain::chrome::{Chrome, Padding, Reference};
use crate::domain::even;
use crate::domain::fix::fix;
use crate::domain::lead::lead_others;
use crate::domain::machine::{Row, State, Store};
use crate::domain::reconcile::{reconcile, Member};
use crate::domain::shape::tests::{leaf, split, tree_of, Seeded};
use crate::domain::shape::{Axis, Kept, Shape, Tree};
use crate::domain::tile::tests::{CELL, CHROME};
use crate::domain::tile::{first_size, FirstSize, StageMeasure, TileAsk};

/// Far below a pixel, far above f64's noise on a box of a few thousand.
const EPSILON: f64 = 1e-9;

/// Each tile of `frame` as `[x, y, width, height]` in a box of `width` by
/// `height`: its edges' forms resolved as the page's CSS resolves them.
pub(crate) fn boxes(frame: &Frame, width: f64, height: f64) -> Vec<[f64; 4]> {
    let at = |lines: &[Line], line: u32, px: f64, size: f64| {
        let line = lines[line as usize];
        line.of * size + line.px + px
    };
    frame
        .tiles
        .iter()
        .map(|tile| {
            let left = at(&frame.across, tile.left.line, tile.left.px, width);
            let right = at(&frame.across, tile.right.line, tile.right.px, width);
            let top = at(&frame.down, tile.top.line, tile.top.px, height);
            let bottom = at(&frame.down, tile.bottom.line, tile.bottom.px, height);
            [left, top, right - left, bottom - top]
        })
        .collect()
}

/// The step-0 parity fixture, read as `T`. Here rather than in `parity`:
/// the JSON reader is the infrastructure's dependency, and the domain's
/// purity is read from every file of it but a `tests.rs`.
pub(crate) fn parity_fixture<T: serde::de::DeserializeOwned>() -> T {
    serde_json::from_str(include_str!("parity.json")).expect("the reference reads")
}

/// Each tile's hole of `frame` as `[width, height]` at the stage's area of
/// `width` by `height`: its form resolved as the terminal counts it.
fn holes(frame: &Frame, width: f64, height: f64) -> Vec<[f64; 2]> {
    frame
        .tiles
        .iter()
        .map(|tile| {
            let hole = tile.hole;
            [
                hole.width_of * width + hole.width_px,
                hole.height_of * height + hole.height_px,
            ]
        })
        .collect()
}

/// Each tile of `frame` as `[width, height]` inside `chrome`'s border on
/// each side and under its header, the grid's box `width` by `height` less
/// the tray's row `tray` under it — where the page shows its terminal.
fn insides(frame: &Frame, chrome: &Chrome, width: f64, height: f64, tray: f64) -> Vec<[f64; 2]> {
    boxes(frame, width, height - tray)
        .iter()
        .map(|&[_, _, w, h]| {
            [
                w - 2.0 * chrome.border,
                h - 2.0 * chrome.border - chrome.header,
            ]
        })
        .collect()
}

fn assert_near_holes(got: &[[f64; 2]], want: &[[f64; 2]]) {
    assert_eq!(got.len(), want.len(), "{got:?} against {want:?}");
    for (got, want) in got.iter().zip(want) {
        for (g, w) in got.iter().zip(want) {
            assert!((g - w).abs() <= EPSILON, "{got:?} against {want:?}");
        }
    }
}

fn chrome(gap: f64, top: f64, right: f64, bottom: f64, left: f64) -> Chrome {
    Chrome {
        gap,
        padding: Padding {
            top,
            right,
            bottom,
            left,
        },
        header: 28.0,
        border: 1.0,
        tray_row: 30.0,
        dock: 341.0,
        strip: 58.0,
        bar: 30.0,
    }
}

/// Paddings that differ on every side, so a side taken for another shows.
fn uneven() -> Chrome {
    chrome(6.0, 2.0, 5.0, 7.0, 3.0)
}

fn ask(members: &[u64], hidden: &[u64], maximized: Option<u64>) -> FrameAsk {
    FrameAsk {
        team: TeamId("team-1".into()),
        members: ids(members),
        view: view(hidden, maximized),
        was: None,
    }
}

/// The view that keeps `hidden` off the grid and shows `maximized` alone.
fn view(hidden: &[u64], maximized: Option<u64>) -> StageView {
    StageView {
        hidden: ids(hidden),
        maximized: maximized.map(PaneId),
    }
}

/// `ask`, asked with the view the stage shows the team in now: `hidden` off
/// the grid, `maximized` alone.
fn from(ask: FrameAsk, hidden: &[u64], maximized: Option<u64>) -> FrameAsk {
    FrameAsk {
        was: Some(view(hidden, maximized)),
        ..ask
    }
}

fn ids(panes: &[u64]) -> Vec<PaneId> {
    panes.iter().copied().map(PaneId).collect()
}

/// The frame of `ask` in the even grid.
fn evenly(chrome: &Chrome, ask: &FrameAsk) -> Frame {
    frame(chrome, ask, &Shape::Even)
}

fn panes(frame: &Frame) -> Vec<PaneId> {
    frame.tiles.iter().map(|tile| tile.pane).collect()
}

fn assert_near(got: &[[f64; 4]], want: &[[f64; 4]]) {
    assert_eq!(got.len(), want.len(), "{got:?} against {want:?}");
    for (got, want) in got.iter().zip(want) {
        for (g, w) in got.iter().zip(want) {
            assert!((g - w).abs() <= EPSILON, "{got:?} against {want:?}");
        }
    }
}

#[test]
fn a_maximized_member_stands_alone_on_the_whole_box_even_when_hidden() {
    let whole = [[3.0, 2.0, 1000.0 - 3.0 - 5.0, 600.0 - 2.0 - 7.0]];
    for hidden in [&[][..], &[2], &[1, 2, 3]] {
        let laid = evenly(&uneven(), &ask(&[1, 2, 3, 4], hidden, Some(2)));
        assert_eq!(panes(&laid), [PaneId(2)], "hidden {hidden:?}");
        assert_near(&boxes(&laid, 1000.0, 600.0), &whole);
    }
}

#[test]
fn a_maximized_pane_that_is_no_member_leaves_the_even_frame() {
    let laid = evenly(&uneven(), &ask(&[1, 2, 3], &[2], Some(9)));
    assert_eq!(laid, evenly(&uneven(), &ask(&[1, 2, 3], &[2], None)));
    assert_eq!(panes(&laid), [PaneId(1), PaneId(3)]);
}

#[test]
fn hidden_members_close_up_in_the_deck_s_order() {
    let laid = evenly(&uneven(), &ask(&[5, 3, 8, 1, 4], &[3, 4], None));
    assert_eq!(panes(&laid), [PaneId(5), PaneId(8), PaneId(1)]);
    // Laid as if the hidden ones were not there at all: no place is kept.
    let without = evenly(&uneven(), &ask(&[5, 8, 1], &[], None));
    assert_near(
        &boxes(&laid, 1000.0, 600.0),
        &boxes(&without, 1000.0, 600.0),
    );
}

#[test]
fn an_empty_team_and_one_all_hidden_have_no_tiles() {
    assert_eq!(panes(&evenly(&uneven(), &ask(&[], &[], None))), []);
    assert_eq!(panes(&evenly(&uneven(), &ask(&[1, 2], &[2, 1], None))), []);
    assert_eq!(panes(&evenly(&uneven(), &ask(&[], &[], Some(1)))), []);
}

#[test]
fn rows_of_one_length_share_their_lines_and_a_shorter_last_row_has_its_own() {
    // Nine: three rows of three, on the box's two lines and two boundaries
    // each way.
    let nine = evenly(&uneven(), &ask(&[1, 2, 3, 4, 5, 6, 7, 8, 9], &[], None));
    assert_eq!((nine.across.len(), nine.down.len()), (4, 4));
    for row in nine.tiles.chunks(3) {
        let edges: Vec<_> = row.iter().map(|tile| (tile.left, tile.right)).collect();
        let first: Vec<_> = nine.tiles[..3]
            .iter()
            .map(|tile| (tile.left, tile.right))
            .collect();
        assert_eq!(edges, first);
    }
    // Five: a row of three, then a row of two on a boundary of its own,
    // halfway across.
    let five = evenly(&uneven(), &ask(&[1, 2, 3, 4, 5], &[], None));
    assert_eq!((five.across.len(), five.down.len()), (5, 3));
    let half = five.tiles[3].right.line;
    assert_eq!(five.tiles[4].left.line, half);
    assert_eq!(five.across[half as usize].of, 0.5);
}

#[test]
fn a_hole_is_its_tile_less_the_border_on_each_side_and_the_header() {
    // One member on the whole box: 992 by 591 inside the padding, less a
    // border of 1 on each side and the header of 28.
    let one = evenly(&uneven(), &ask(&[1], &[], None));
    assert_near_holes(&holes(&one, 1000.0, 600.0), &[[990.0, 561.0]]);
    // Every tile of three, in a box of another size: the same rule.
    let three = evenly(&uneven(), &ask(&[1, 2, 3], &[], None));
    assert_near_holes(
        &holes(&three, 1382.0, 870.0),
        &insides(&three, &uneven(), 1382.0, 870.0, 0.0),
    );
}

#[test]
fn the_tray_stands_and_its_row_is_in_the_holes_while_a_member_is_off_the_tiles() {
    let chrome = uneven();
    let row = chrome.tray_row;
    // A member hidden: the tray stands, and the box gives its row up.
    let hidden = evenly(&chrome, &ask(&[1, 2, 3], &[2], None));
    assert!(hidden.tray, "a member hidden is on the shelf");
    assert_near_holes(
        &holes(&hidden, 1000.0, 600.0),
        &insides(&hidden, &chrome, 1000.0, 600.0, row),
    );
    // One of several shown alone: the others are on the shelf.
    let alone = evenly(&chrome, &ask(&[1, 2, 3], &[], Some(2)));
    assert!(alone.tray, "the ones behind it are on the shelf");
    assert_near_holes(
        &holes(&alone, 1000.0, 600.0),
        &[[990.0, 600.0 - row - 2.0 - 7.0 - 2.0 - 28.0]],
    );
}

#[test]
fn no_tray_stands_and_no_row_is_in_the_holes_while_every_member_is_on_a_tile() {
    let chrome = uneven();
    // Every member on a tile — the one member shown alone, and the one
    // member shown alone though hidden, too.
    let every = [
        ask(&[1, 2, 3], &[], None),
        ask(&[1], &[], Some(1)),
        ask(&[1], &[1], Some(1)),
    ];
    for every in every {
        let laid = evenly(&chrome, &every);
        assert!(!laid.tray, "nobody is on the shelf: {every:?}");
        assert_near_holes(
            &holes(&laid, 1000.0, 600.0),
            &insides(&laid, &chrome, 1000.0, 600.0, 0.0),
        );
    }
}

/// The least window the app is made.
const REFERENCE: Reference = Reference {
    width: 800.0,
    height: 500.0,
};

/// The arrangement holding `chrome`, if any, and no team's shape.
fn holding(chrome: Option<Chrome>) -> State {
    State {
        chrome,
        ..State::new(REFERENCE)
    }
}

#[test]
fn no_chrome_no_frames() {
    assert_eq!(
        framed(&holding(None), 3, &[ask(&[1], &[], None)], None),
        Err(FrameRefusal::NoChrome)
    );
}

#[test]
fn frames_answer_their_asks_in_order_as_of_the_rev() {
    let asks = [
        ask(&[1, 2, 3], &[], None),
        ask(&[4], &[], None),
        ask(&[5, 6], &[6], None),
    ];
    let answer = framed(&holding(Some(uneven())), 7, &asks, None).expect("a chrome lays frames");
    assert_eq!(answer.rev, 7);
    let each: Vec<Frame> = asks.iter().map(|ask| evenly(&uneven(), ask)).collect();
    assert_eq!(answer.frames, each);
}

#[test]
fn frames_are_laid_in_each_team_s_shape_as_the_arrangement_reconciles_it() {
    // Team 1: lead 1 on the left at 3 to 2, 2 and 3 in a column; its fork 4
    // arrives after 2, not yet stood.
    let column = |ids: &[u64]| split(Axis::Down, ids.iter().map(|&id| (1.0, leaf(id))).collect());
    let mut state = holding(Some(uneven()));
    let team = TeamId("team-1".into());
    let member = |pane, lead| Member {
        pane: PaneId(pane),
        lead,
    };
    state.rosters.insert(
        team.clone(),
        vec![member(1, true), member(2, false), member(3, false)],
    );
    state.rows.insert(
        team.clone(),
        Row {
            shape: Shape::Custom(split(
                Axis::Across,
                vec![(3.0, leaf(1)), (2.0, column(&[2, 3]))],
            )),
            undo: None,
        },
    );
    state
        .arrivals
        .insert(team, BTreeMap::from([(PaneId(4), PaneId(2))]));
    let asks = [ask(&[1, 2, 3, 4], &[], None), {
        let mut other = ask(&[5, 6], &[], None);
        other.team = TeamId("team-2".into());
        other
    }];
    let answer = framed(&state, 2, &asks, None).expect("a chrome lays frames");
    let stood = split(
        Axis::Across,
        vec![(3.0, leaf(1)), (2.0, column(&[2, 4, 3]))],
    );
    assert_eq!(
        answer.frames,
        [
            frame(&uneven(), &asks[0], &Shape::Custom(stood)),
            evenly(&uneven(), &asks[1]),
        ],
        "the fork after its source; a team with no row in the even grid"
    );
}

/// The stage of a window 1440 × 900: the window less the strip's column
/// and the deck's bar of [`CHROME`].
const WIDE: StageArea = StageArea {
    width: 1382.0,
    height: 870.0,
};

/// The team of the five members lead and others is laid for: the lead 1,
/// then 2, 3, 4 and the analyst 5 in the deck's order.
const FIVE: [u64; 5] = [1, 2, 3, 4, 5];

/// The arrangement holding the tile door's facts — [`CHROME`], [`CELL`]
/// and the teams' shapes read — with team 1 of [`FIVE`] arranged lead and
/// others: the lead at the left, the four others stacked at its right.
fn lead_and_others() -> State {
    let team = TeamId("team-1".into());
    let members: Vec<Member> = FIVE
        .iter()
        .map(|&id| Member {
            pane: PaneId(id),
            lead: id == 1,
        })
        .collect();
    let shape = Shape::Custom(lead_others(PaneId(1), &members));
    let mut state = State {
        cell: Some(CELL),
        chrome: Some(CHROME),
        store: Store::Read { writable: true },
        ..State::new(REFERENCE)
    };
    state.rosters.insert(team.clone(), members);
    state.rows.insert(team, Row { shape, undo: None });
    state
}

/// The grid each tile of team 1 of [`lead_and_others`] holds, `hidden`
/// off the tiles, as its frame asked at the stage of a window 1440 × 900
/// counts it.
fn cells_at_wide(hidden: &[u64]) -> Vec<(PaneId, Grid)> {
    let answer = framed(
        &lead_and_others(),
        1,
        &[ask(&FIVE, hidden, None)],
        Some(WIDE),
    )
    .expect("a chrome lays frames");
    answer.frames[0]
        .tiles
        .iter()
        .map(|tile| (tile.pane, tile.cells.expect("counted at the area").grid))
        .collect()
}

#[test]
fn a_frame_asked_at_the_stage_s_area_says_the_size_each_tile_has_there() {
    let grid = |cols, rows| Grid { cols, rows };
    let each = |ids: &[u64], at: Grid| -> Vec<(PaneId, Grid)> {
        ids.iter().map(|&id| (PaneId(id), at)).collect()
    };
    // Every member on a tile: the lead 102 × 52, the others 67 × 11.
    let mut whole = each(&[1], grid(102, 52));
    whole.extend(each(&[2, 3, 4, 5], grid(67, 11)));
    assert_eq!(cells_at_wide(&[]), whole);
    // From here a member is off the tiles: the tray's row stands, 30 px of
    // every tile's height. The four others minimized: the lead alone.
    assert_eq!(cells_at_wide(&[2, 3, 4, 5]), each(&[1], grid(171, 50)));
    // The lead minimized: its group goes whole, the stack takes the width.
    assert_eq!(cells_at_wide(&[1]), each(&[2, 3, 4, 5], grid(171, 10)));
    // The analyst minimized: the lead keeps its column, three share the
    // stack.
    let mut stack = each(&[1], grid(102, 50));
    stack.extend(each(&[2, 3, 4], grid(67, 15)));
    assert_eq!(cells_at_wide(&[5]), stack);
}

/// Asked at the stage's area with the display's cell held, each tile holds
/// the count of its hole there — the grid the tile door gives its first
/// size, to the bit — and the frame is otherwise the frame laid without an
/// area: the even grid's and the person's arrangement's alike, whoever is
/// off the tiles or shown alone.
#[test]
fn each_tile_at_an_area_holds_the_cells_the_tile_door_sizes_it_by() {
    let state = lead_and_others();
    // Decimal CSS px, as a stage sized by a cascade in rem measures.
    let area = StageArea {
        width: 1013.37,
        height: 641.9,
    };
    let other = |hidden: &[u64], maximized| FrameAsk {
        team: TeamId("team-2".into()),
        ..ask(&[6, 7, 8, 9, 10, 11, 12], hidden, maximized)
    };
    let asks = [
        ask(&FIVE, &[], None),
        ask(&FIVE, &[5], None),
        ask(&FIVE, &[1, 3], None),
        ask(&FIVE, &[], Some(4)),
        other(&[], None),
        other(&[7, 11], None),
        other(&[], Some(9)),
    ];
    let counted = framed(&state, 4, &asks, Some(area)).expect("a chrome lays frames");
    let laid = framed(&state, 4, &asks, None).expect("a chrome lays frames");
    let mut tiles = 0;
    for ((ask, at), plain) in asks.iter().zip(&counted.frames).zip(&laid.frames) {
        for tile in &at.tiles {
            let fit = tile.cells.expect("counted at the area");
            assert_eq!(fit, cells_in(&tile.hole, &area, &CELL), "{ask:?}");
            let door = TileAsk {
                team: ask.team.clone(),
                pane: tile.pane,
                members: ask.members.clone(),
                view: ask.view.clone(),
                stage: Some(StageMeasure {
                    area,
                    n: Some(1),
                    dock: false,
                }),
                dock: false,
            };
            assert_eq!(
                first_size(&door, Some(1), &state),
                Ok(FirstSize::Ready { grid: fit.grid }),
                "pane {:?} of {ask:?}",
                tile.pane
            );
            tiles += 1;
        }
        let uncounted = Frame {
            tiles: at
                .tiles
                .iter()
                .map(|&tile| Tile {
                    cells: None,
                    ..tile
                })
                .collect(),
            ..at.clone()
        };
        assert_eq!(&uncounted, plain, "{ask:?}");
    }
    assert_eq!(tiles, 5 + 4 + 3 + 1 + 7 + 5 + 1, "every tile is counted");
}

#[test]
fn without_an_area_or_a_cell_no_tile_says_its_cells() {
    let asks = [ask(&FIVE, &[5], None), ask(&FIVE, &[], Some(2))];
    let uncelled = State {
        cell: None,
        ..lead_and_others()
    };
    for (state, area, why) in [
        (lead_and_others(), None, "no area"),
        (uncelled, Some(WIDE), "no cell"),
    ] {
        let answer = framed(&state, 1, &asks, area).expect("a chrome lays frames");
        let tiles: Vec<_> = answer.frames.iter().flat_map(|laid| &laid.tiles).collect();
        assert_eq!(tiles.len(), 4 + 1, "{why}");
        assert!(tiles.iter().all(|tile| tile.cells.is_none()), "{why}");
    }
}

/// Lead on the left at 3 against 2, a column of three on the right, its
/// middle one twice the others.
fn lead_and_column() -> Tree {
    split(
        Axis::Across,
        vec![
            (3.0, leaf(1)),
            (
                2.0,
                split(
                    Axis::Down,
                    vec![(1.0, leaf(2)), (2.0, leaf(3)), (1.0, leaf(4))],
                ),
            ),
        ],
    )
}

/// The frame of `ask` in the person's arrangement `tree`.
fn arranged(chrome: &Chrome, ask: &FrameAsk, tree: Tree) -> Frame {
    frame(chrome, ask, &Shape::Custom(tree))
}

#[test]
fn an_arrangement_shares_each_split_s_span_by_its_parts_weights() {
    let laid = arranged(&uneven(), &ask(&[1, 2, 3, 4], &[], None), lead_and_column());
    // Across: 1000 less 3 and 5 of padding, less one gap of 6 — 986 px, 3
    // to 2. Down the column: 600 less 2 and 7, less two gaps — 579 px, 1 to
    // 2 to 1.
    assert_near(
        &boxes(&laid, 1000.0, 600.0),
        &[
            [3.0, 2.0, 591.6, 591.0],
            [600.6, 2.0, 394.4, 144.75],
            [600.6, 152.75, 394.4, 289.5],
            [600.6, 448.25, 394.4, 144.75],
        ],
    );
    assert!(!laid.tray, "every member is on a tile");
}

#[test]
fn an_arrangement_s_tiles_come_in_the_deck_s_order() {
    let laid = arranged(&uneven(), &ask(&[4, 2, 1, 3], &[], None), lead_and_column());
    assert_eq!(panes(&laid), [PaneId(4), PaneId(2), PaneId(1), PaneId(3)]);
}

#[test]
fn a_member_off_the_tiles_leaves_its_group_closed_up_by_the_weights_that_stay() {
    // Three hidden: two and four share the column 1 to 1, the lead as it
    // was; the tray stands.
    let laid = arranged(
        &uneven(),
        &ask(&[1, 2, 3, 4], &[3], None),
        lead_and_column(),
    );
    assert!(laid.tray);
    assert_eq!(panes(&laid), [PaneId(1), PaneId(2), PaneId(4)]);
    let closed = split(
        Axis::Across,
        vec![
            (3.0, leaf(1)),
            (2.0, split(Axis::Down, vec![(1.0, leaf(2)), (1.0, leaf(4))])),
        ],
    );
    let without = arranged(&uneven(), &ask(&[1, 2, 4], &[], None), closed);
    assert_near(
        &boxes(&laid, 1000.0, 600.0),
        &boxes(&without, 1000.0, 600.0),
    );
}

#[test]
fn a_group_with_no_one_left_on_the_tiles_goes_whole() {
    let laid = arranged(
        &uneven(),
        &ask(&[1, 2, 3, 4], &[2, 3, 4], None),
        lead_and_column(),
    );
    assert_eq!(panes(&laid), [PaneId(1)]);
    assert_near(
        &boxes(&laid, 1000.0, 600.0),
        &[[3.0, 2.0, 1000.0 - 3.0 - 5.0, 600.0 - 2.0 - 7.0]],
    );
    // The lead hidden: the column takes the whole box.
    let laid = arranged(
        &uneven(),
        &ask(&[1, 2, 3, 4], &[1], None),
        lead_and_column(),
    );
    assert_eq!(panes(&laid), [PaneId(2), PaneId(3), PaneId(4)]);
    for [x, _, w, _] in boxes(&laid, 1000.0, 600.0) {
        assert!((x - 3.0).abs() <= EPSILON && (w - 992.0).abs() <= EPSILON);
    }
}

#[test]
fn a_maximized_member_stands_alone_on_the_whole_box_in_an_arrangement_too() {
    let laid = arranged(
        &uneven(),
        &ask(&[1, 2, 3, 4], &[], Some(3)),
        lead_and_column(),
    );
    assert_eq!(panes(&laid), [PaneId(3)]);
    assert!(laid.tray, "the others are on the shelf");
    assert_near(
        &boxes(&laid, 1000.0, 600.0),
        &[[3.0, 2.0, 1000.0 - 3.0 - 5.0, 600.0 - 2.0 - 7.0]],
    );
}

#[test]
fn every_member_off_the_tiles_leaves_an_arrangement_no_tile() {
    let laid = arranged(
        &uneven(),
        &ask(&[1, 2, 3, 4], &[1, 2, 3, 4], None),
        lead_and_column(),
    );
    assert_eq!(panes(&laid), []);
    assert!(laid.tray);
}

#[test]
fn boundaries_of_one_form_to_the_bit_are_one_line() {
    // Two rows split 2 to 1 alike: the boundary across is one line, the box
    // has its two; a third row split 1 to 1 has a boundary of its own.
    let rows = |second: Vec<(f64, Tree)>| {
        split(
            Axis::Down,
            vec![
                (
                    1.0,
                    split(Axis::Across, vec![(2.0, leaf(1)), (1.0, leaf(2))]),
                ),
                (
                    2.0,
                    split(Axis::Across, vec![(2.0, leaf(3)), (1.0, leaf(4))]),
                ),
                (1.0, split(Axis::Across, second)),
            ],
        )
    };
    let alike = arranged(
        &uneven(),
        &ask(&[1, 2, 3, 4, 5, 6], &[], None),
        rows(vec![(4.0, leaf(5)), (2.0, leaf(6))]),
    );
    assert_eq!(alike.across.len(), 3);
    let shared: Vec<_> = alike.tiles.iter().map(|tile| tile.right.line).collect();
    assert_eq!(shared[0], shared[2]);
    assert_eq!(shared[0], shared[4], "4 to 2 is the same share as 2 to 1");
    let unlike = arranged(
        &uneven(),
        &ask(&[1, 2, 3, 4, 5, 6], &[], None),
        rows(vec![(1.0, leaf(5)), (1.0, leaf(6))]),
    );
    assert_eq!(unlike.across.len(), 4);
}

#[test]
fn boundaries_at_one_share_of_the_box_but_not_one_px_are_two_lines() {
    // Both rows' inner boundary stands at three quarters of the box: the
    // first's 3 to 1 of the whole span, the second's halfway through its
    // right half — past one more gap.
    let tree = split(
        Axis::Down,
        vec![
            (
                1.0,
                split(Axis::Across, vec![(3.0, leaf(1)), (1.0, leaf(2))]),
            ),
            (
                1.0,
                split(
                    Axis::Across,
                    vec![
                        (1.0, leaf(3)),
                        (
                            1.0,
                            split(Axis::Across, vec![(1.0, leaf(4)), (1.0, leaf(5))]),
                        ),
                    ],
                ),
            ),
        ],
    );
    let laid = arranged(&uneven(), &ask(&[1, 2, 3, 4, 5], &[], None), tree);
    let across: Vec<[f64; 2]> = boxes(&laid, 1000.0, 600.0)
        .iter()
        .map(|&[x, _, w, _]| [x, w])
        .collect();
    assert_near_holes(
        &across,
        &[
            [3.0, 739.5],
            [748.5, 246.5],
            [3.0, 493.0],
            [502.0, 243.5],
            [751.5, 243.5],
        ],
    );
}

#[test]
fn an_arrangement_s_holes_are_its_tiles_inside_their_chrome() {
    let chrome = uneven();
    for (hidden, tray) in [(&[][..], 0.0), (&[3][..], chrome.tray_row)] {
        let laid = arranged(
            &chrome,
            &ask(&[1, 2, 3, 4], hidden, None),
            lead_and_column(),
        );
        assert_near_holes(
            &holes(&laid, 1382.0, 870.0),
            &insides(&laid, &chrome, 1382.0, 870.0, tray),
        );
    }
}

#[test]
fn a_row_this_build_cannot_read_lays_as_the_even_grid() {
    let kept = Shape::Unreadable(Kept("{\"v\":9}".into()));
    for ask in [
        ask(&[1, 2, 3, 4, 5], &[], None),
        ask(&[1, 2, 3, 4, 5], &[2], None),
        ask(&[1, 2, 3], &[], Some(2)),
    ] {
        assert_eq!(frame(&uneven(), &ask, &kept), evenly(&uneven(), &ask));
    }
}

#[test]
fn asked_without_the_view_it_was_in_a_frame_says_nothing_of_what_changes() {
    for (ask, shape) in [
        (ask(&[1, 2, 3, 4, 5], &[2], None), Shape::Even),
        (ask(&[1, 2, 3], &[], Some(2)), Shape::Even),
        (
            ask(&[1, 2, 3, 4], &[3], None),
            Shape::Custom(lead_and_column()),
        ),
    ] {
        let laid = frame(&uneven(), &ask, &shape);
        assert_eq!(laid.changed, None, "{ask:?}");
        // The view it was in changes the frame of the view asked in nothing.
        let asked = frame(&uneven(), &from(ask.clone(), &[], None), &shape);
        assert_eq!(
            Frame {
                changed: None,
                ..asked
            },
            laid,
            "{ask:?}"
        );
    }
}

#[test]
fn one_of_two_hidden_back_in_the_even_grid_changes_its_tile_and_those_it_moves() {
    // 3 and 7 hidden: 1 2 4 over 5 6. 3 back, 7 still on the shelf: 1 2 3
    // over 4 5 6 — the first two stand where they stood, the tray's row
    // under them as it was.
    let ask = from(ask(&[1, 2, 3, 4, 5, 6, 7], &[7], None), &[3, 7], None);
    let laid = evenly(&uneven(), &ask);
    assert!(laid.tray, "7 is on the shelf");
    assert_eq!(laid.changed, Some(ids(&[3, 4, 5, 6])));
}

#[test]
fn a_member_back_in_the_lead_s_stack_leaves_the_lead_unchanged() {
    let members: Vec<Member> = [1, 2, 3, 4]
        .into_iter()
        .map(|id| Member {
            pane: PaneId(id),
            lead: id == 1,
        })
        .collect();
    let tree = lead_others(PaneId(1), &members);
    // 3 and 4 hidden: 2 alone at the lead's right. 3 back, 4 still on the
    // shelf: 2 and 3 share the stack.
    let ask = from(ask(&[1, 2, 3, 4], &[4], None), &[3, 4], None);
    let laid = arranged(&uneven(), &ask, tree);
    assert_eq!(laid.changed, Some(ids(&[2, 3])));
}

#[test]
fn a_tile_that_stands_where_it_stood_is_unchanged_on_a_line_laid_at_another_index() {
    // Two rows — 1 beside 2 at 1 to 1, 3 beside 4 at 2 to 1 — and 5 under
    // them, on the shelf all along. 2 hidden: 3 and 4's boundary is the
    // first line laid across. 2 back: 1 and 2's is, and 3 and 4 stand where
    // they stood on the second.
    let tree = split(
        Axis::Down,
        vec![
            (
                1.0,
                split(Axis::Across, vec![(1.0, leaf(1)), (1.0, leaf(2))]),
            ),
            (
                1.0,
                split(Axis::Across, vec![(2.0, leaf(3)), (1.0, leaf(4))]),
            ),
            (1.0, leaf(5)),
        ],
    );
    let before = arranged(
        &uneven(),
        &ask(&[1, 2, 3, 4, 5], &[2, 5], None),
        tree.clone(),
    );
    let ask = from(ask(&[1, 2, 3, 4, 5], &[5], None), &[2, 5], None);
    let laid = arranged(&uneven(), &ask, tree);
    let right_of_3 = |frame: &Frame| {
        let tile = frame.tiles.iter().find(|tile| tile.pane == PaneId(3));
        tile.expect("3 is on a tile").right.line
    };
    assert_ne!(right_of_3(&before), right_of_3(&laid), "another index");
    assert_eq!(laid.changed, Some(ids(&[1, 2])));
}

#[test]
fn another_member_shown_alone_is_the_only_tile_changed() {
    let ask = from(ask(&[1, 2, 3], &[], Some(2)), &[], Some(1));
    assert_eq!(evenly(&uneven(), &ask).changed, Some(ids(&[2])));
}

#[test]
fn the_last_one_back_takes_the_tray_s_row_away_and_changes_every_tile() {
    // 6 hidden: 1 2 3 over 4 5, and the tray. 6 back: 1 2 3 over 4 5 6, no
    // tray — the first row stands where it stood, yet its holes grow by the
    // tray's row.
    let chrome = uneven();
    let back = from(ask(&[1, 2, 3, 4, 5, 6], &[], None), &[6], None);
    let laid = evenly(&chrome, &back);
    let before = evenly(&chrome, &ask(&[1, 2, 3, 4, 5, 6], &[6], None));
    assert!(before.tray && !laid.tray);
    assert_near(
        &boxes(&laid, 1000.0, 600.0)[..3],
        &boxes(&before, 1000.0, 600.0)[..3],
    );
    assert_eq!(laid.changed, Some(ids(&[1, 2, 3, 4, 5, 6])));
}

#[test]
fn the_view_it_was_in_asked_again_changes_no_tile() {
    for (ask, shape) in [
        (ask(&[1, 2, 3, 4, 5], &[2], None), Shape::Even),
        (ask(&[1, 2, 3], &[], Some(2)), Shape::Even),
        (
            ask(&[1, 2, 3, 4], &[3], None),
            Shape::Custom(lead_and_column()),
        ),
    ] {
        let again = FrameAsk {
            was: Some(ask.view.clone()),
            ..ask
        };
        let laid = frame(&uneven(), &again, &shape);
        assert_eq!(laid.changed, Some(Vec::new()), "{again:?}");
    }
}

#[test]
fn an_ask_without_the_view_it_was_in_reads() {
    let read: FrameAsk = serde_json::from_str(
        r#"{"team":"team-1","members":["pane-1","pane-2"],"view":{"hidden":["pane-2"],"maximized":null}}"#,
    )
    .expect("an ask without `was` reads");
    assert_eq!(read, ask(&[1, 2], &[2], None));
}

proptest! {
    /// Whatever the team, its view, the box and the chrome: a tile for each
    /// member shown, in the deck's order, and the tiles cover the box but
    /// for the padding and the gaps — equal in a row, rows of equal height.
    #[test]
    fn the_tiles_leave_no_hole(
        hidden in vec(any::<bool>(), 0..=20),
        maximized in proptest::option::of(0usize..24),
        width in 200.0f64..4000.0,
        height in 150.0f64..3000.0,
        gap in 0.0f64..=24.0,
        top in 0.0f64..=24.0,
        right in 0.0f64..=24.0,
        bottom in 0.0f64..=24.0,
        left in 0.0f64..=24.0,
    ) {
        // Ids against the deck's order, so the order kept is the deck's.
        let n = hidden.len();
        let members: Vec<u64> = (1..=n as u64).rev().collect();
        let hiding: Vec<u64> = members.iter().zip(&hidden).filter(|(_, hide)| **hide).map(|(id, _)| *id).collect();
        let maximized = maximized.map(|i| i as u64 + 1);
        let laid = evenly(&chrome(gap, top, right, bottom, left), &ask(&members, &hiding, maximized));

        let shown: Vec<PaneId> = match maximized {
            Some(id) if members.contains(&id) => vec![PaneId(id)],
            _ => members.iter().filter(|id| !hiding.contains(id)).copied().map(PaneId).collect(),
        };
        prop_assert_eq!(panes(&laid), shown.clone());

        let near = |a: f64, b: f64| (a - b).abs() <= EPSILON;
        let tiles = boxes(&laid, width, height);
        let mut rest = tiles.as_slice();
        let rows = even::rows(shown.len());
        let mut above: Option<[f64; 4]> = None;
        for (r, &k) in rows.iter().enumerate() {
            let (row, after) = rest.split_at(k);
            rest = after;
            let first = row[0];
            for tile in row {
                prop_assert!(near(tile[1], first[1]) && near(tile[3], first[3]), "row {}: {:?}", r, row);
                prop_assert!(near(tile[2], row[0][2]), "row {}'s widths: {:?}", r, row);
            }
            prop_assert!(near(first[0], left), "row {} starts off the padding: {:?}", r, row);
            for pair in row.windows(2) {
                prop_assert!(near(pair[1][0] - (pair[0][0] + pair[0][2]), gap), "row {}'s gap: {:?}", r, row);
            }
            let last = row[k - 1];
            prop_assert!(near(last[0] + last[2], width - right), "row {} ends off the padding: {:?}", r, row);
            match above {
                None => prop_assert!(near(first[1], top), "the first row starts off the padding: {:?}", row),
                Some(above) => {
                    prop_assert!(near(first[1] - (above[1] + above[3]), gap), "the gap above row {}: {:?}", r, row);
                    prop_assert!(near(first[3], above[3]), "row {}'s height: {:?}", r, row);
                }
            }
            above = Some(first);
        }
        if let Some(last) = above {
            prop_assert!(near(last[1] + last[3], height - bottom), "the last row ends off the padding: {:?}", last);
        }
    }

    /// Whatever the team, its view, the stage's area and the chrome: each
    /// hole at the area is its tile, laid in the box the stage leaves over
    /// the tray's row while a member is off the tiles, inside the border and
    /// under the header.
    #[test]
    fn every_hole_at_the_stage_s_area_is_its_tile_inside_its_chrome(
        hidden in vec(any::<bool>(), 0..=20),
        maximized in proptest::option::of(0usize..24),
        width in 200.0f64..4000.0,
        height in 150.0f64..3000.0,
        gap in 0.0f64..=24.0,
        pad in 0.0f64..=24.0,
        header in 0.0f64..=40.0,
        border in 0.0f64..=3.0,
        tray_row in 0.0f64..=40.0,
    ) {
        let members: Vec<u64> = (1..=hidden.len() as u64).collect();
        let hiding: Vec<u64> = members.iter().zip(&hidden).filter(|(_, hide)| **hide).map(|(id, _)| *id).collect();
        let maximized = maximized.map(|i| i as u64 + 1);
        let chrome = Chrome { header, border, tray_row, ..chrome(gap, pad, pad + 1.0, pad + 2.0, pad + 3.0) };
        let laid = evenly(&chrome, &ask(&members, &hiding, maximized));
        let off = laid.tiles.len() < members.len();
        prop_assert_eq!(laid.tray, off, "the tray stands exactly while a member is off the tiles");
        let tray = if off { tray_row } else { 0.0 };
        let want = insides(&laid, &chrome, width, height, tray);
        for (got, want) in holes(&laid, width, height).iter().zip(&want) {
            for (g, w) in got.iter().zip(want) {
                prop_assert!((g - w).abs() <= EPSILON, "{:?} against {:?}", got, want);
            }
        }
    }
}

/// What is wrong with `tiles` (`[x, y, width, height]`) as a cover of the
/// box `width` by `height` but for `chrome`'s padding and gaps — none when
/// they cover it: each edge lies on the padding or a gap from a
/// neighbour's, and the tiles grown by the padding at the box's edges and by
/// half a gap elsewhere overlap nowhere and add up to the box.
pub(crate) fn uncovered(
    tiles: &[[f64; 4]],
    width: f64,
    height: f64,
    chrome: &Chrome,
) -> Option<String> {
    let near = |a: f64, b: f64| (a - b).abs() <= EPSILON;
    let (pad, half) = (chrome.padding, chrome.gap / 2.0);
    // Whether a tile other than `i` ends at `at` — its far edge on `far` —
    // over a stretch of `from..to` on the other axis (`along`).
    let neighbour = |i: usize, far: usize, at: f64, along: usize, from: f64, to: f64| {
        tiles.iter().enumerate().any(|(j, other)| {
            let edge = if far >= 2 {
                other[far - 2] + other[far]
            } else {
                other[far]
            };
            let (lo, hi) = (other[along], other[along] + other[along + 2]);
            j != i && near(edge, at) && hi.min(to) - lo.max(from) > EPSILON
        })
    };
    let mut grown = Vec::with_capacity(tiles.len());
    for (i, &[x, y, w, h]) in tiles.iter().enumerate() {
        let (right, bottom) = (x + w, y + h);
        let left_edge = near(x, pad.left) || neighbour(i, 2, x - chrome.gap, 1, y, bottom);
        let right_edge =
            near(right, width - pad.right) || neighbour(i, 0, right + chrome.gap, 1, y, bottom);
        let top_edge = near(y, pad.top) || neighbour(i, 3, y - chrome.gap, 0, x, right);
        let bottom_edge =
            near(bottom, height - pad.bottom) || neighbour(i, 1, bottom + chrome.gap, 0, x, right);
        if !(left_edge && right_edge && top_edge && bottom_edge) {
            return Some(format!(
                "tile {i} has an edge on neither the padding nor a gap: {tiles:?}"
            ));
        }
        grown.push([
            if near(x, pad.left) { 0.0 } else { x - half },
            if near(y, pad.top) { 0.0 } else { y - half },
            if near(right, width - pad.right) {
                width
            } else {
                right + half
            },
            if near(bottom, height - pad.bottom) {
                height
            } else {
                bottom + half
            },
        ]);
    }
    for (i, a) in grown.iter().enumerate() {
        for b in &grown[i + 1..] {
            let across = a[2].min(b[2]) - a[0].max(b[0]);
            let down = a[3].min(b[3]) - a[1].max(b[1]);
            if across > EPSILON && down > EPSILON {
                return Some(format!("tiles overlap: {a:?} and {b:?} of {tiles:?}"));
            }
        }
    }
    let area: f64 = grown.iter().map(|g| (g[2] - g[0]) * (g[3] - g[1])).sum();
    (!tiles.is_empty() && (area - width * height).abs() > EPSILON * width * height)
        .then(|| format!("the tiles cover {area} of {}: {tiles:?}", width * height))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// After any leaving, whatever the person's arrangement, the view, the
    /// box at least the reference stage and the chrome: a tile for each
    /// member shown, in the deck's order, and the tiles cover the box but
    /// for the padding and the gaps — no place is left empty.
    #[test]
    fn after_any_leaving_the_tiles_shown_cover_the_stage(
        n in 2u64..=8,
        seed in any::<u64>(),
        leaves in vec(any::<bool>(), 8),
        hidden in vec(any::<bool>(), 8),
        maximized in proptest::option::of(0usize..10),
        width in 742.0f64..4000.0,
        height in 470.0f64..3000.0,
        gap in 0.0f64..=24.0,
        top in 0.0f64..=24.0,
        right in 0.0f64..=24.0,
        bottom in 0.0f64..=24.0,
        left in 0.0f64..=24.0,
    ) {
        let mut seeded = Seeded(seed);
        let places: Vec<u64> = seeded.shuffled(&(1..=n).collect::<Vec<_>>());
        let tree = tree_of(&places.iter().copied().map(PaneId).collect::<Vec<_>>(), &mut seeded);
        // Every tile has room at the least box with the widest chrome: none
        // gets narrower for those who leave, a box larger, a chrome thinner.
        let widest = chrome(24.0, 24.0, 24.0, 24.0, 24.0);
        let full = arranged(&widest, &ask(&places, &[], None), tree.clone());
        prop_assume!(boxes(&full, 742.0, 470.0).iter().all(|tile| tile[2] > 1.0 && tile[3] > 1.0));

        let stays: Vec<u64> = seeded.shuffled(
            &places.iter().zip(&leaves).filter(|(_, leaves)| !**leaves).map(|(id, _)| *id).collect::<Vec<_>>(),
        );
        let members: Vec<Member> = stays.iter().map(|&id| Member { pane: PaneId(id), lead: false }).collect();
        let shape = reconcile(&Shape::Custom(tree), &members, &BTreeMap::new(), None);
        let hiding: Vec<u64> = stays.iter().zip(&hidden).filter(|(_, hide)| **hide).map(|(id, _)| *id).collect();
        let maximized = maximized.and_then(|i| stays.get(i)).copied();
        let chrome = chrome(gap, top, right, bottom, left);
        let laid = frame(&chrome, &ask(&stays, &hiding, maximized), &shape);

        let shown: Vec<PaneId> = match maximized {
            Some(id) => vec![PaneId(id)],
            None => stays.iter().filter(|id| !hiding.contains(id)).copied().map(PaneId).collect(),
        };
        prop_assert_eq!(panes(&laid), shown);
        let tiles = boxes(&laid, width, height);
        let wrong = uncovered(&tiles, width, height, &chrome);
        prop_assert!(wrong.is_none(), "{}", wrong.unwrap_or_default());
    }
}

/// The dividers of `frame`, each as the members it stands between and its
/// axis, in the frame's order.
fn named(frame: &Frame) -> Vec<(Between, Axis)> {
    frame
        .dividers
        .iter()
        .map(|divider| (divider.between, divider.axis))
        .collect()
}

fn between(before: u64, after: u64) -> Between {
    Between {
        before: PaneId(before),
        after: PaneId(after),
    }
}

/// The edge `px` past the line `line`.
fn on(line: u32, px: f64) -> Edge {
    Edge { line, px }
}

/// The tile of `pane` in `frame`.
fn tile_of(frame: &Frame, pane: u64) -> Tile {
    *frame
        .tiles
        .iter()
        .find(|tile| tile.pane == PaneId(pane))
        .expect("the pane is on a tile")
}

#[test]
fn the_even_grid_has_a_divider_between_its_rows_and_between_the_tiles_of_each_row() {
    // Five: 1 2 3 over 4 5.
    let laid = evenly(&uneven(), &ask(&[1, 2, 3, 4, 5], &[], None));
    assert_eq!(
        named(&laid),
        [
            (between(3, 4), Axis::Down),
            (between(1, 2), Axis::Across),
            (between(2, 3), Axis::Across),
            (between(4, 5), Axis::Across),
        ]
    );
    let tile = |pane| tile_of(&laid, pane);
    let gap = uneven().gap;
    // Between the rows: on the line the first row ends at, halfway down,
    // the second starting a gap past it, across the whole box.
    let rows = laid.dividers[0];
    assert_eq!(tile(1).bottom, on(rows.line, 0.0));
    assert_eq!(tile(4).top, on(rows.line, gap));
    assert_eq!(laid.down[rows.line as usize].of, 0.5);
    assert_eq!((rows.from, rows.to), (tile(1).left, tile(3).right));
    assert_eq!((rows.from, rows.to), (tile(4).left, tile(5).right));
    // Within a row: on the line the tile before ends at, the one after
    // starting a gap past it, as tall as the row.
    for (divider, (before, after)) in laid.dividers[1..].iter().zip([(1, 2), (2, 3), (4, 5)]) {
        assert_eq!(tile(before).right, on(divider.line, 0.0));
        assert_eq!(tile(after).left, on(divider.line, gap));
        assert_eq!(
            (divider.from, divider.to),
            (tile(before).top, tile(before).bottom)
        );
    }
}

#[test]
fn the_even_grid_s_dividers_name_the_pairs_of_the_tree_fix_makes_of_it() {
    let members = [1, 2, 3, 4, 5, 6, 7];
    let mut divided = 0;
    for hidden in [
        &[][..],
        &[3],
        &[1, 4],
        &[7],
        &[2, 5, 6],
        &[1, 2, 3, 4, 5, 6],
    ] {
        let asked = ask(&members, hidden, None);
        let even = evenly(&uneven(), &asked);
        let fixed = fix(&ids(&members), &panes(&even)).expect("a team of seven");
        let laid = arranged(&uneven(), &asked, fixed);
        assert_eq!(named(&even), named(&laid), "hidden {hidden:?}");
        assert_eq!(even.corners, laid.corners, "hidden {hidden:?}");
        divided += even.dividers.len();
    }
    // Rows of 3 3 1, 3 3, 3 2, 3 3, 2 2 and one tile: the gaps between
    // the rows, and between the tiles of each.
    assert_eq!(divided, 6 + 5 + 4 + 5 + 3);
}

#[test]
fn lead_and_others_has_a_divider_beside_the_lead_and_one_between_each_two_others() {
    let members: Vec<Member> = [1, 2, 3, 4, 5]
        .into_iter()
        .map(|id| Member {
            pane: PaneId(id),
            lead: id == 1,
        })
        .collect();
    let laid = arranged(
        &uneven(),
        &ask(&[1, 2, 3, 4, 5], &[], None),
        lead_others(PaneId(1), &members),
    );
    assert_eq!(
        named(&laid),
        [
            (between(1, 2), Axis::Across),
            (between(2, 3), Axis::Down),
            (between(3, 4), Axis::Down),
            (between(4, 5), Axis::Down),
        ]
    );
    let tile = |pane| tile_of(&laid, pane);
    // The lead's: the box's height; the stack's: the stack's width.
    let lead = laid.dividers[0];
    assert_eq!(tile(1).right, on(lead.line, 0.0));
    assert_eq!((lead.from, lead.to), (tile(1).top, tile(1).bottom));
    for divider in &laid.dividers[1..] {
        assert_eq!((divider.from, divider.to), (tile(2).left, tile(2).right));
    }
}

#[test]
fn a_frame_of_one_tile_has_no_divider() {
    let tree = lead_and_column();
    for (asked, why) in [
        (ask(&[1, 2, 3, 4], &[], Some(2)), "one shown alone"),
        (ask(&[1, 2, 3, 4], &[1, 2, 4], None), "the others hidden"),
        (ask(&[1], &[], None), "a team of one"),
    ] {
        let even = evenly(&uneven(), &asked);
        let laid = arranged(&uneven(), &asked, tree.clone());
        assert_eq!(even.tiles.len(), 1, "{why}");
        assert_eq!(even.dividers, [], "{why}");
        assert_eq!(laid.dividers, [], "{why}");
    }
}

/// Whatever the person's arrangement and the view: each split shown has a
/// divider between each two of its parts, and each divider stands between
/// its two members' tiles — the one before ends on its line, the one after
/// starts a gap past it — and across the span both of them stand in.
#[test]
fn every_divider_stands_between_its_two_members_tiles() {
    let chrome = uneven();
    let (width, height) = (1382.0, 870.0);
    for seed in 0..64 {
        let mut seeded = Seeded(seed);
        let places: Vec<u64> = seeded.shuffled(&(1..=7).collect::<Vec<_>>());
        let tree = tree_of(&ids(&places), &mut seeded);
        let hidden: Vec<u64> = places
            .iter()
            .copied()
            .filter(|_| seeded.below(4) == 0)
            .collect();
        let asked = ask(&[1, 2, 3, 4, 5, 6, 7], &hidden, None);
        let laid = arranged(&chrome, &asked, tree.clone());
        let shown = panes(&laid);
        let kept = tree.keep(&|pane| shown.contains(&pane));
        assert_eq!(
            laid.dividers.len(),
            kept.as_ref().map_or(0, gaps),
            "seed {seed}"
        );
        let lines = |axis| match axis {
            Axis::Across => &laid.across,
            Axis::Down => &laid.down,
        };
        let at = |lines: &[Line], edge: Edge, size: f64| {
            let line = lines[edge.line as usize];
            line.of * size + line.px + edge.px
        };
        for divider in &laid.dividers {
            let (before, after) = (
                tile_of(&laid, divider.between.before.0),
                tile_of(&laid, divider.between.after.0),
            );
            let (ends, starts, spans, across, size) = match divider.axis {
                Axis::Across => (
                    before.right,
                    after.left,
                    [before.top, before.bottom, after.top, after.bottom],
                    Axis::Down,
                    height,
                ),
                Axis::Down => (
                    before.bottom,
                    after.top,
                    [before.left, before.right, after.left, after.right],
                    Axis::Across,
                    width,
                ),
            };
            assert_eq!(ends, on(divider.line, 0.0), "seed {seed}");
            assert_eq!(starts, on(divider.line, chrome.gap), "seed {seed}");
            let from = at(lines(across), divider.from, size);
            let to = at(lines(across), divider.to, size);
            for edge in spans {
                let edge = at(lines(across), edge, size);
                assert!(
                    from - EPSILON <= edge && edge <= to + EPSILON,
                    "seed {seed}"
                );
            }
        }
    }
}

/// The gaps between the parts of every split of `tree`.
fn gaps(tree: &Tree) -> usize {
    match tree {
        Tree::Leaf { .. } => 0,
        Tree::Split { parts, .. } => {
            parts.len() - 1 + parts.iter().map(|part| gaps(&part.tree)).sum::<usize>()
        }
    }
}

/// The corner where the dividers `across` and `down` meet, each named by
/// the members it stands between.
fn corner(across: &[(u64, u64)], down: &[(u64, u64)]) -> Corner {
    let named = |pairs: &[(u64, u64)]| {
        pairs
            .iter()
            .map(|&(before, after)| between(before, after))
            .collect()
    };
    Corner {
        across: named(across),
        down: named(down),
    }
}

#[test]
fn in_the_even_grid_a_row_s_dividers_meet_those_between_the_rows_in_ts_and_crosses() {
    let corners = |n: u64| {
        let members: Vec<u64> = (1..=n).collect();
        evenly(&uneven(), &ask(&members, &[], None)).corners
    };
    // 1 2 over 3: the divider between 1 and 2 ends on the rows'.
    assert_eq!(corners(3), [corner(&[(1, 2)], &[(2, 3)])]);
    // 1 2 over 3 4: rows of one length on one line, a cross.
    assert_eq!(corners(4), [corner(&[(1, 2), (3, 4)], &[(2, 3)])]);
    // 1 2 3 over 4 5: rows of two lengths, a T for each divider of each.
    assert_eq!(
        corners(5),
        [
            corner(&[(1, 2)], &[(3, 4)]),
            corner(&[(2, 3)], &[(3, 4)]),
            corner(&[(4, 5)], &[(3, 4)]),
        ]
    );
    // 1 2 3 over 4 5 6: two crosses.
    assert_eq!(
        corners(6),
        [
            corner(&[(1, 2), (4, 5)], &[(3, 4)]),
            corner(&[(2, 3), (5, 6)], &[(3, 4)]),
        ]
    );
    // Three rows of three: two crosses on each divider between the rows.
    assert_eq!(
        corners(9),
        [
            corner(&[(1, 2), (4, 5)], &[(3, 4)]),
            corner(&[(2, 3), (5, 6)], &[(3, 4)]),
            corner(&[(4, 5), (7, 8)], &[(6, 7)]),
            corner(&[(5, 6), (8, 9)], &[(6, 7)]),
        ]
    );
}

#[test]
fn lead_and_others_has_a_t_on_the_lead_s_divider_for_each_two_others() {
    let members: Vec<Member> = [1, 2, 3, 4, 5]
        .into_iter()
        .map(|id| Member {
            pane: PaneId(id),
            lead: id == 1,
        })
        .collect();
    let laid = arranged(
        &uneven(),
        &ask(&[1, 2, 3, 4, 5], &[], None),
        lead_others(PaneId(1), &members),
    );
    assert_eq!(
        laid.corners,
        [
            corner(&[(1, 2)], &[(2, 3)]),
            corner(&[(1, 2)], &[(3, 4)]),
            corner(&[(1, 2)], &[(4, 5)]),
        ]
    );
}

/// Two columns side by side: 1 over 3, and 2 over 4 — the right one's
/// boundary down at `upper` against `lower`, the left one's even.
fn columns(upper: f64, lower: f64) -> Tree {
    split(
        Axis::Across,
        vec![
            (1.0, split(Axis::Down, vec![(1.0, leaf(1)), (1.0, leaf(3))])),
            (
                1.0,
                split(Axis::Down, vec![(upper, leaf(2)), (lower, leaf(4))]),
            ),
        ],
    )
}

#[test]
fn columns_whose_boundaries_down_stand_on_one_line_meet_their_divider_in_a_cross() {
    let asked = ask(&[1, 2, 3, 4], &[], None);
    let even = arranged(&uneven(), &asked, columns(1.0, 1.0));
    assert_eq!(even.corners, [corner(&[(3, 2)], &[(1, 3), (2, 4)])]);
    // On lines of their own, each meets it in a T.
    let uneven_columns = arranged(&uneven(), &asked, columns(2.0, 1.0));
    assert_eq!(
        uneven_columns.corners,
        [corner(&[(3, 2)], &[(1, 3)]), corner(&[(3, 2)], &[(2, 4)])]
    );
}

/// Two rows — 1 beside 2 over 3 beside 4, their boundaries across on one
/// line off the middle — and 5 under 2, halved with it: the shape a
/// boundary across moved, then a member forked off 2, leaves.
fn forked_under_the_second() -> Tree {
    split(
        Axis::Down,
        vec![
            (
                1.0,
                split(
                    Axis::Across,
                    vec![
                        (3.0, leaf(1)),
                        (2.0, split(Axis::Down, vec![(1.0, leaf(2)), (1.0, leaf(5))])),
                    ],
                ),
            ),
            (
                1.0,
                split(Axis::Across, vec![(3.0, leaf(3)), (2.0, leaf(4))]),
            ),
        ],
    )
}

#[test]
fn a_split_inside_a_part_meets_the_divider_it_ends_on_and_its_own_parts_meet_inside_it() {
    let laid = arranged(
        &uneven(),
        &ask(&[1, 2, 5, 3, 4], &[], None),
        forked_under_the_second(),
    );
    // The rows' divider goes through a cross of the two across; inside the
    // first row, 2's divider from 5 ends on the one between 1 and 2.
    assert_eq!(
        laid.corners,
        [
            corner(&[(1, 2), (3, 4)], &[(5, 3)]),
            corner(&[(1, 2)], &[(2, 5)]),
        ]
    );
}

#[test]
fn a_divider_that_stops_short_of_the_split_s_divider_does_not_meet_it() {
    // 1 beside a stack: 2 and 3 side by side over 4, 3 halved with 5 under
    // it. The divider between 3 and 5 starts at the one between 2 and 3,
    // short of 1's: it meets only the one it starts at.
    let tree = split(
        Axis::Across,
        vec![
            (3.0, leaf(1)),
            (
                2.0,
                split(
                    Axis::Down,
                    vec![
                        (
                            1.0,
                            split(
                                Axis::Across,
                                vec![
                                    (1.0, leaf(2)),
                                    (1.0, split(Axis::Down, vec![(1.0, leaf(3)), (1.0, leaf(5))])),
                                ],
                            ),
                        ),
                        (1.0, leaf(4)),
                    ],
                ),
            ),
        ],
    );
    let laid = arranged(&uneven(), &ask(&[1, 2, 3, 5, 4], &[], None), tree);
    assert_eq!(
        laid.corners,
        [
            corner(&[(1, 2)], &[(5, 4)]),
            corner(&[(2, 3)], &[(5, 4)]),
            corner(&[(2, 3)], &[(3, 5)]),
        ]
    );
}

#[test]
fn a_member_off_the_tiles_leaves_the_corners_of_the_tree_that_stays() {
    let members = [1, 2, 5, 3, 4];
    let corners = |hidden: &[u64]| {
        arranged(
            &uneven(),
            &ask(&members, hidden, None),
            forked_under_the_second(),
        )
        .corners
    };
    // 5 gone, 2 takes its place whole: no T inside the first row.
    assert_eq!(corners(&[5]), [corner(&[(1, 2), (3, 4)], &[(2, 3)])]);
    // 1 gone, the first row is 2 over 5: only the second row's divider
    // across meets the rows', from below.
    assert_eq!(corners(&[1]), [corner(&[(3, 4)], &[(5, 3)])]);
    // In the even grid too: 1 2 over 4, 3 hidden — a T.
    let even = evenly(&uneven(), &ask(&[1, 2, 3, 4], &[3], None));
    assert_eq!(even.corners, [corner(&[(1, 2)], &[(2, 4)])]);
}

#[test]
fn a_divider_that_ends_on_the_padding_meets_none_and_a_frame_of_one_tile_has_no_corner() {
    let tree = forked_under_the_second();
    let members = [1, 2, 5, 3, 4];
    for (asked, why) in [
        (ask(&members, &[], Some(2)), "one shown alone"),
        (ask(&members, &[1, 2, 5, 4], None), "the others hidden"),
        (ask(&members, &[2, 5, 4], None), "two over each other"),
        (ask(&members, &[5, 3, 4], None), "two side by side"),
    ] {
        let even = evenly(&uneven(), &asked);
        let laid = arranged(&uneven(), &asked, tree.clone());
        assert_eq!(even.corners, [], "{why}");
        assert_eq!(laid.corners, [], "{why}");
    }
}

/// The px where `edge` stands on the `axis` of `frame`, in a box `width`
/// by `height`.
fn px_at(frame: &Frame, axis: Axis, edge: Edge, width: f64, height: f64) -> f64 {
    let (lines, size) = match axis {
        Axis::Across => (&frame.across, width),
        Axis::Down => (&frame.down, height),
    };
    let line = lines[edge.line as usize];
    line.of * size + line.px + edge.px
}

/// Whether the divider `arm` ends on the divider `through` of `frame`, laid
/// with the gap `gap`, as the px of a box `width` by `height` tell it: of
/// the other axis, an end of `arm` stands in `through`'s gap, and `arm`'s
/// own gap lies inside `through`'s span.
fn ends_on(
    frame: &Frame,
    gap: f64,
    (width, height): (f64, f64),
    arm: &Divider,
    through: &Divider,
) -> bool {
    if arm.axis == through.axis {
        return false;
    }
    let px = |axis, edge| px_at(frame, axis, edge, width, height);
    // `arm`'s ends are on `through`'s axis's lines, `through`'s span on
    // `arm`'s.
    let gap_starts = px(through.axis, on(through.line, 0.0));
    let in_gap = |end: Edge| {
        let at = px(through.axis, end);
        gap_starts - EPSILON <= at && at <= gap_starts + gap + EPSILON
    };
    let stands = px(arm.axis, on(arm.line, 0.0));
    let (from, to) = (px(arm.axis, through.from), px(arm.axis, through.to));
    (in_gap(arm.from) || in_gap(arm.to)) && from - EPSILON <= stands && stands + gap <= to + EPSILON
}

/// That the corners of `frame`, laid with the gap `gap`, are where its
/// dividers meet in a box `width` by `height`: each is dividers of the
/// frame, on one line of each axis, one of which goes through it and the
/// others end on it; no two stand at one point; and every divider that ends
/// on one of the other axis is in a corner with it, once.
fn assert_corners_meet(frame: &Frame, gap: f64, area: (f64, f64), why: &str) {
    let divider = |between: &Between, axis: Axis| {
        *frame
            .dividers
            .iter()
            .find(|divider| divider.between == *between && divider.axis == axis)
            .unwrap_or_else(|| panic!("{why}: {between:?} is no divider {axis:?} of the frame"))
    };
    let mut points = Vec::new();
    for corner in &frame.corners {
        let across: Vec<Divider> = corner
            .across
            .iter()
            .map(|between| divider(between, Axis::Across))
            .collect();
        let down: Vec<Divider> = corner
            .down
            .iter()
            .map(|between| divider(between, Axis::Down))
            .collect();
        let (Some(x), Some(y)) = (across.first(), down.first()) else {
            panic!("{why}: a corner of one axis alone: {corner:?}");
        };
        assert!(
            across.iter().all(|arm| arm.line == x.line)
                && down.iter().all(|arm| arm.line == y.line),
            "{why}: a corner off one line of each axis: {corner:?}"
        );
        let goes_through = |through: &[Divider], arms: &[Divider]| match through {
            [through] => arms
                .iter()
                .all(|arm| ends_on(frame, gap, area, arm, through)),
            _ => false,
        };
        assert!(
            goes_through(&across, &down) || goes_through(&down, &across),
            "{why}: no divider of {corner:?} goes through it with the others ending on it"
        );
        assert!(
            !points.contains(&(x.line, y.line)),
            "{why}: two corners at one point: {:?}",
            frame.corners
        );
        points.push((x.line, y.line));
    }
    let mut meetings = 0;
    for arm in &frame.dividers {
        for through in &frame.dividers {
            if !ends_on(frame, gap, area, arm, through) {
                continue;
            }
            meetings += 1;
            let met = frame.corners.iter().any(|corner| {
                let (goes, ends) = match through.axis {
                    Axis::Across => (&corner.across, &corner.down),
                    Axis::Down => (&corner.down, &corner.across),
                };
                goes[..] == [through.between] && ends.contains(&arm.between)
            });
            assert!(
                met,
                "{why}: {:?} ends on {:?} in no corner: {:?}",
                arm.between, through.between, frame.corners
            );
        }
    }
    // A corner of one divider through and `k` ending on it is `k` meetings.
    let arms: usize = frame
        .corners
        .iter()
        .map(|corner| corner.across.len() + corner.down.len() - 1)
        .sum();
    assert_eq!(arms, meetings, "{why}: {:?}", frame.corners);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    /// Whatever the person's arrangement or the even grid, the team, its
    /// view, the box and the gap: the corners are where the dividers meet,
    /// as their px tell it — in a box where every tile has a size to tell.
    #[test]
    fn every_corner_is_where_dividers_end_on_one_that_goes_through(
        seed in any::<u64>(),
        n in 1u64..=12,
        even in any::<bool>(),
        width in 800.0f64..2600.0,
        height in 500.0f64..1500.0,
        gap in 2.0f64..=12.0,
    ) {
        let chrome = Chrome { gap, ..uneven() };
        let mut seeded = Seeded(seed);
        let members: Vec<u64> = (1..=n).collect();
        let places = seeded.shuffled(&members);
        let hidden: Vec<u64> = places
            .iter()
            .copied()
            .filter(|_| seeded.below(4) == 0)
            .collect();
        let asked = ask(&members, &hidden, None);
        let laid = if even {
            evenly(&chrome, &asked)
        } else {
            arranged(&chrome, &asked, tree_of(&ids(&places), &mut seeded))
        };
        let sized = boxes(&laid, width, height);
        prop_assume!(sized.iter().all(|tile| tile[2] > 0.0 && tile[3] > 0.0));
        assert_corners_meet(&laid, gap, (width, height), &format!("{laid:?}"));
    }
}
