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

/// The cells a hole of `width × height` CSS px holds, counted with the
/// display's `facts`.
pub fn cells_of(width: f64, height: f64, facts: &CellFacts) -> Fit {
    let cols = ((width - facts.track) * facts.scale / f64::from(facts.cell.width)).floor();
    let rows = (height * facts.scale / f64::from(facts.cell.height)).floor();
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
