use keepdeck_lifecycle_api::{PaneId, TeamId};
use proptest::collection::vec;
use proptest::prelude::*;

use super::{frame, framed, Frame, FrameAsk, FrameRefusal, Line, StageView};
use crate::domain::chrome::{Chrome, Padding};
use crate::domain::even;

/// Far below a pixel, far above f64's noise on a box of a few thousand.
const EPSILON: f64 = 1e-9;

/// Each tile of `frame` as `[x, y, width, height]` in a box of `width` by
/// `height`: its edges' forms resolved as the page's CSS resolves them.
pub(super) fn boxes(frame: &Frame, width: f64, height: f64) -> Vec<[f64; 4]> {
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
    }
}

/// Paddings that differ on every side, so a side taken for another shows.
fn uneven() -> Chrome {
    chrome(6.0, 2.0, 5.0, 7.0, 3.0)
}

fn ask(members: &[u64], hidden: &[u64], maximized: Option<u64>) -> FrameAsk {
    FrameAsk {
        team: TeamId("team-1".into()),
        members: members.iter().copied().map(PaneId).collect(),
        view: StageView {
            hidden: hidden.iter().copied().map(PaneId).collect(),
            maximized: maximized.map(PaneId),
        },
    }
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
        let laid = frame(&uneven(), &ask(&[1, 2, 3, 4], hidden, Some(2)));
        assert_eq!(panes(&laid), [PaneId(2)], "hidden {hidden:?}");
        assert_near(&boxes(&laid, 1000.0, 600.0), &whole);
    }
}

#[test]
fn a_maximized_pane_that_is_no_member_leaves_the_even_frame() {
    let laid = frame(&uneven(), &ask(&[1, 2, 3], &[2], Some(9)));
    assert_eq!(laid, frame(&uneven(), &ask(&[1, 2, 3], &[2], None)));
    assert_eq!(panes(&laid), [PaneId(1), PaneId(3)]);
}

#[test]
fn hidden_members_close_up_in_the_deck_s_order() {
    let laid = frame(&uneven(), &ask(&[5, 3, 8, 1, 4], &[3, 4], None));
    assert_eq!(panes(&laid), [PaneId(5), PaneId(8), PaneId(1)]);
    // Laid as if the hidden ones were not there at all: no place is kept.
    let without = frame(&uneven(), &ask(&[5, 8, 1], &[], None));
    assert_near(
        &boxes(&laid, 1000.0, 600.0),
        &boxes(&without, 1000.0, 600.0),
    );
}

#[test]
fn an_empty_team_and_one_all_hidden_have_no_tiles() {
    assert_eq!(panes(&frame(&uneven(), &ask(&[], &[], None))), []);
    assert_eq!(panes(&frame(&uneven(), &ask(&[1, 2], &[2, 1], None))), []);
    assert_eq!(panes(&frame(&uneven(), &ask(&[], &[], Some(1)))), []);
}

#[test]
fn rows_of_one_length_share_their_lines_and_a_shorter_last_row_has_its_own() {
    // Nine: three rows of three, on the box's two lines and two boundaries
    // each way.
    let nine = frame(&uneven(), &ask(&[1, 2, 3, 4, 5, 6, 7, 8, 9], &[], None));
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
    let five = frame(&uneven(), &ask(&[1, 2, 3, 4, 5], &[], None));
    assert_eq!((five.across.len(), five.down.len()), (5, 3));
    let half = five.tiles[3].right.line;
    assert_eq!(five.tiles[4].left.line, half);
    assert_eq!(five.across[half as usize].of, 0.5);
}

#[test]
fn a_hole_is_its_tile_less_the_border_on_each_side_and_the_header() {
    // One member on the whole box: 992 by 591 inside the padding, less a
    // border of 1 on each side and the header of 28.
    let one = frame(&uneven(), &ask(&[1], &[], None));
    assert_near_holes(&holes(&one, 1000.0, 600.0), &[[990.0, 561.0]]);
    // Every tile of three, in a box of another size: the same rule.
    let three = frame(&uneven(), &ask(&[1, 2, 3], &[], None));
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
    let hidden = frame(&chrome, &ask(&[1, 2, 3], &[2], None));
    assert!(hidden.tray, "a member hidden is on the shelf");
    assert_near_holes(
        &holes(&hidden, 1000.0, 600.0),
        &insides(&hidden, &chrome, 1000.0, 600.0, row),
    );
    // One of several shown alone: the others are on the shelf.
    let alone = frame(&chrome, &ask(&[1, 2, 3], &[], Some(2)));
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
        let laid = frame(&chrome, &every);
        assert!(!laid.tray, "nobody is on the shelf: {every:?}");
        assert_near_holes(
            &holes(&laid, 1000.0, 600.0),
            &insides(&laid, &chrome, 1000.0, 600.0, 0.0),
        );
    }
}

#[test]
fn no_chrome_no_frames() {
    assert_eq!(
        framed(None, 3, &[ask(&[1], &[], None)]),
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
    let answer = framed(Some(&uneven()), 7, &asks).expect("a chrome lays frames");
    assert_eq!(answer.rev, 7);
    let each: Vec<Frame> = asks.iter().map(|ask| frame(&uneven(), ask)).collect();
    assert_eq!(answer.frames, each);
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
        let laid = frame(&chrome(gap, top, right, bottom, left), &ask(&members, &hiding, maximized));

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
        let laid = frame(&chrome, &ask(&members, &hiding, maximized));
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
