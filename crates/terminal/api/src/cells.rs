//! How many cells of a terminal a hole holds — the one count the first size
//! of a tile and the grid of every view are taken from.
//!
//! A hole of `width × height` CSS px holds `⌊(width − track) · scale / cell.width⌋`
//! columns and `⌊height · scale / cell.height⌋` rows: its size in physical
//! pixels, less the scrollbar's track beside the grid, over the cell. A part
//! of a cell left over is not a cell. The count is made in that order, so
//! the same inputs give the same grid wherever it is asked.
//!
//! A hole too small to hold one whole cell either way is no whole fit; the
//! grid it answers stands at the floor of one cell on that axis, as a
//! terminal is never sized to nothing. A count past what a grid holds stands
//! at its ceiling.
//!
//! The least hole that holds a grid is the count turned around: the grid's
//! cells over the scale, the track beside its width — at the very float the
//! count first gives them, so a hole any smaller holds fewer.

#[cfg(test)]
mod tests;

use serde::Serialize;
use ts_rs::TS;

use crate::{CellFacts, Grid, HoleForm, StageArea};

/// A hole's count: the `grid` a terminal shown in it is sized to, and
/// whether the hole holds a `whole` cell both ways.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "terminal/")]
pub struct Fit {
    pub grid: Grid,
    pub whole: bool,
}

/// How far from the float a hole's size is first reached by may lie: the
/// rounding of its division and sum is a float or two.
const NUDGE: usize = 16;

/// The cells a hole of `width × height` CSS px holds, counted with the
/// display's `facts`.
pub fn cells_of(width: f64, height: f64, facts: &CellFacts) -> Fit {
    let cols = cols_of(width, facts);
    let rows = rows_of(height, facts);
    Fit {
        grid: Grid {
            cols: at_least_one(cols),
            rows: at_least_one(rows),
        },
        whole: holds_one(cols) && holds_one(rows),
    }
}

/// The cells the hole of `form` holds at the stage's `area`, counted with
/// the display's `facts`.
pub fn cells_in(form: &HoleForm, area: &StageArea, facts: &CellFacts) -> Fit {
    cells_of(
        form.width_of * area.width + form.width_px,
        form.height_of * area.height + form.height_px,
        facts,
    )
}

/// The least hole that holds `grid` whole, counted with the display's
/// `facts`: its width and its height in CSS px, `(width, height)`. A hole
/// any smaller either way holds fewer cells that way.
pub fn hole_for(grid: Grid, facts: &CellFacts) -> (f64, f64) {
    let (cols, rows) = (f64::from(grid.cols), f64::from(grid.rows));
    let width = cols * f64::from(facts.cell.width) / facts.scale + facts.track;
    let height = rows * f64::from(facts.cell.height) / facts.scale;
    (
        least(width, |width| cols_of(width, facts) >= cols),
        least(height, |height| rows_of(height, facts) >= rows),
    )
}

/// The whole columns a hole `width` CSS px wide holds: its physical pixels
/// less the track's, over the cell's width.
fn cols_of(width: f64, facts: &CellFacts) -> f64 {
    ((width - facts.track) * facts.scale / f64::from(facts.cell.width)).floor()
}

/// The whole rows a hole `height` CSS px tall holds: its physical pixels
/// over the cell's height.
fn rows_of(height: f64, facts: &CellFacts) -> f64 {
    (height * facts.scale / f64::from(facts.cell.height)).floor()
}

/// The least float `holds` is true of, from `near` it: up a float at a time
/// while it is not, then down while the float below still is. Facts that
/// count no cell at all are never reached: the search stops after
/// [`NUDGE`] floats either way.
fn least(near: f64, holds: impl Fn(f64) -> bool) -> f64 {
    let mut at = near;
    for _ in 0..NUDGE {
        if holds(at) {
            break;
        }
        at = at.next_up();
    }
    for _ in 0..NUDGE {
        let below = at.next_down();
        if !holds(below) {
            break;
        }
        at = below;
    }
    at
}

/// A count of whole cells that is one or more.
fn holds_one(count: f64) -> bool {
    count.is_finite() && count >= 1.0
}

/// A count of whole cells as one axis of a grid: a cast saturates — a count
/// past the ceiling is `u16::MAX`, a negative one and not-a-number are 0 —
/// and the floor is one cell.
fn at_least_one(count: f64) -> u16 {
    (count as u16).max(1)
}
