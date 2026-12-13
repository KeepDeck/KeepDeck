//! The size of a terminal's text and of its cell.

use serde::Deserialize;
use ts_rs::TS;

/// One cell of a pane in the pane's physical pixels: the terminal's api
/// holds it, as other features count a hole's cells in it too.
pub use keepdeck_terminal_api::CellMetrics;

/// How big a terminal's text is, in CSS px: its font size and its line —
/// the page's, which its claim brings; the painter measures a cell from it.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "terminal/")]
pub struct TextSize {
    pub size: f32,
    pub line_height: f32,
}
