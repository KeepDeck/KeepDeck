//! What a pane drew last: the Frame, whether the draw left no glyph out, and
//! the cell it was laid out in.

use std::sync::Arc;

use super::pane::CellLayout;
use crate::domain::frame::Frame;

/// What a pane drew last.
#[derive(Default)]
pub(super) struct RowCache {
    /// The cell the Frame drawn last was laid out in.
    cell: Option<CellLayout>,
    /// The Frame the pane drew last, and whether that draw left no glyph out.
    frame: Option<Arc<Frame>>,
    whole: bool,
}

impl RowCache {
    /// The Frame drawn last, if that draw was whole and laid out in `cell`.
    pub(super) fn shows(&self, cell: &CellLayout) -> Option<&Arc<Frame>> {
        self.frame
            .as_ref()
            .filter(|_| self.whole && self.cell.as_ref() == Some(cell))
    }

    /// `frame` was drawn in `cell`, all of it if `whole`.
    pub(super) fn drew(&mut self, frame: &Arc<Frame>, cell: CellLayout, whole: bool) {
        self.cell = Some(cell);
        self.frame = Some(Arc::clone(frame));
        self.whole = whole;
    }
}
