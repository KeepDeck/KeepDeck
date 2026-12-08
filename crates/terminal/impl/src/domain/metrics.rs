//! The size of a terminal's text and of its cell.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// One cell of a pane in the pane's physical pixels: what turns a pane's size
/// into columns and rows, and a pixel scroll offset into lines. The painter
/// measures it; the CellMetrics fact and the views machine read it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "terminal/")]
pub struct CellMetrics {
    pub width: u32,
    pub height: u32,
}

/// How big a terminal's text is, in CSS px: its font size and its line —
/// the page's, which its claim brings; the painter measures a cell from it.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "terminal/")]
pub struct TextSize {
    pub size: f32,
    pub line_height: f32,
}
