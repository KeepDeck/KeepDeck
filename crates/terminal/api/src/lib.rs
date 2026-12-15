#![doc = include_str!("../README.md")]

mod cells;

pub use cells::{cells_in, cells_of, hole_for, Fit};

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// A terminal's size in cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "terminal/")]
pub struct Grid {
    pub cols: u16,
    pub rows: u16,
}

/// One cell of a pane in the pane's physical pixels: what turns a pane's size
/// into columns and rows, and a pixel scroll offset into lines. The painter
/// measures it; the CellMetrics fact and the views machine read it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "terminal/")]
pub struct CellMetrics {
    pub width: u32,
    pub height: u32,
}

/// What the display says a hole's cells are counted with: its `cell`, in
/// the window's physical pixels; its `scale`, physical pixels to a CSS px;
/// and the `track` its scrollbar takes beside the grid, in CSS px.
#[derive(Clone, Copy, Debug, PartialEq, TS)]
#[ts(export, export_to = "terminal/")]
pub struct CellFacts {
    pub cell: CellMetrics,
    pub scale: f64,
    pub track: f64,
}

/// The stage's area in CSS px: what every tile's hole is a form of.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, TS)]
#[ts(export, export_to = "terminal/")]
pub struct StageArea {
    pub width: f64,
    pub height: f64,
}

/// A tile's hole as a form of the stage's area, in CSS px: at an area, its
/// width is its share of the area's width (`of`) plus its pixels (`px`),
/// and its height the same of the area's height.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "terminal/")]
pub struct HoleForm {
    pub width_of: f64,
    pub width_px: f64,
    pub height_of: f64,
    pub height_px: f64,
}

impl HoleForm {
    /// The hole at the stage's `area`: its width and its height in CSS px,
    /// `(width, height)` — each its share of the area's plus its pixels.
    pub fn at(&self, area: &StageArea) -> (f64, f64) {
        (
            self.width_of * area.width + self.width_px,
            self.height_of * area.height + self.height_px,
        )
    }
}
