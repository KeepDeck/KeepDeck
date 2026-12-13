//! The frame against the grid the stage laid out before it: `parity.json`,
//! the reference taken of that grid as it stood, case by case — n = 1..16
//! members on three stages, with and without the tray's row. The tiles stand
//! where they stood, within the reference's tolerance, and each hole at the
//! stage's area is its tile's size there, the tray's row given up.

use keepdeck_lifecycle_api::{PaneId, TeamId};
use serde::Deserialize;

use super::tests::boxes;
use super::{frame, FrameAsk, StageView};
use crate::domain::chrome::{Chrome, Padding};
use crate::domain::shape::Shape;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Reference {
    chrome: GridChrome,
    tolerance_px: f64,
    cases: Vec<Case>,
}

/// The chrome the reference was taken in: the grid's gap and padding, and
/// the tray's row the grid gave up while the tray showed.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GridChrome {
    gap: f64,
    padding: Padding,
    tray_row: f64,
}

/// One stage box (`.deck__workspace`), whether the tray showed under the
/// grid, how many members stood on it, and each tile as
/// `[x, y, width, height]` from the stage's top left.
#[derive(Deserialize)]
struct Case {
    stage: Stage,
    tray: bool,
    n: u64,
    tiles: Vec<[f64; 4]>,
}

#[derive(Deserialize)]
struct Stage {
    width: f64,
    height: f64,
}

#[test]
fn the_frame_lays_every_tile_where_the_grid_before_it_did() {
    let reference: Reference =
        serde_json::from_str(include_str!("parity.json")).expect("the reference reads");
    assert_eq!(
        reference.cases.len(),
        96,
        "every case of the reference is read"
    );
    let grid = &reference.chrome;
    // A frame is laid with the gap and the padding alone; the rest of the
    // chrome is the page's, which the reference did not take.
    let chrome = Chrome {
        gap: grid.gap,
        padding: grid.padding,
        header: 0.0,
        border: 0.0,
        tray_row: grid.tray_row,
        dock: 0.0,
        strip: 0.0,
        bar: 0.0,
    };
    for case in &reference.cases {
        // The tray showed while a member was off the grid: one more member,
        // hidden, which takes no place on it.
        let off = u64::from(case.tray);
        let ask = FrameAsk {
            team: TeamId("team-1".into()),
            members: (1..=case.n + off).map(PaneId).collect(),
            view: StageView {
                hidden: (case.n + 1..=case.n + off).map(PaneId).collect(),
                maximized: None,
            },
        };
        // The grid's box starts at the stage's top left; the tray's row,
        // while it shows, is the stage's bottom.
        let tray = if case.tray { grid.tray_row } else { 0.0 };
        let (width, height) = (case.stage.width, case.stage.height - tray);
        let laid = frame(&chrome, &ask, &Shape::Even);
        let at = format!(
            "{width}×{} with tray {}, n = {}",
            case.stage.height, case.tray, case.n
        );
        let tiles = boxes(&laid, width, height);
        assert_eq!(tiles.len(), case.tiles.len(), "{at}");
        for (i, (got, want)) in tiles.iter().zip(&case.tiles).enumerate() {
            let off = got
                .iter()
                .zip(want)
                .map(|(g, w)| (g - w).abs())
                .fold(0.0, f64::max);
            assert!(
                off <= reference.tolerance_px,
                "{at}, tile {i}: {got:?} against {want:?}"
            );
        }
        // No border and no header in the reference's chrome: a hole at the
        // stage's area is its tile's size.
        for (i, (tile, want)) in laid.tiles.iter().zip(&case.tiles).enumerate() {
            let hole = tile.hole;
            let got = [
                hole.width_of * case.stage.width + hole.width_px,
                hole.height_of * case.stage.height + hole.height_px,
            ];
            let off = (got[0] - want[2]).abs().max((got[1] - want[3]).abs());
            assert!(
                off <= reference.tolerance_px,
                "{at}, hole {i}: {got:?} against {want:?}"
            );
        }
    }
}
