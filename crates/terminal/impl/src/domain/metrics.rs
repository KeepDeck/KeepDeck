//! The size of a terminal's cell.

/// One cell of a pane in the pane's physical pixels: what turns a pane's size
/// into columns and rows, and a pixel scroll offset into lines. The painter
/// measures it; the CellMetrics fact and the views machine read it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellMetrics {
    pub width: u32,
    pub height: u32,
}
