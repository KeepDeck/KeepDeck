//! The screen as a renderer reads it: borrowed, not copied.

use std::ops::Range;

use crate::screen::Screen;
use crate::{Colors, LineNo, Row};

/// A borrowed view of the shown screen: the held rows (history first, then the
/// screen), their line numbers, the cursor and the colours. Cheap to make; use
/// it within the frame.
#[derive(Clone, Copy)]
pub struct RenderView<'a> {
    screen: &'a Screen,
    first: LineNo,
    cursor: CursorState,
    colors: &'a Colors,
}

/// The cursor as a renderer draws it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CursorState {
    pub row: usize,
    /// `cols` while a wrap is pending, as xterm's `x`: where to draw it on
    /// the row is the renderer's choice.
    pub col: usize,
    pub visible: bool,
    pub shape: CursorShape,
}

/// The cursor's shape (DECSCUSR).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CursorShape {
    #[default]
    Block,
    Underline,
    Bar,
}

impl<'a> RenderView<'a> {
    pub(crate) fn new(
        screen: &'a Screen,
        first: LineNo,
        cursor: CursorState,
        colors: &'a Colors,
    ) -> Self {
        Self {
            screen,
            first,
            cursor,
            colors,
        }
    }

    /// How many rows are held: the history, then the screen.
    pub fn held(&self) -> usize {
        self.screen.held()
    }

    pub fn visible_rows(&self) -> usize {
        self.screen.rows()
    }

    /// The index of the screen's first row among the held ones.
    pub fn visible_start(&self) -> usize {
        self.held() - self.visible_rows()
    }

    pub fn cols(&self) -> usize {
        self.screen.cols()
    }

    /// The number of held row 0; row `i` is line `first + i`.
    pub fn first(&self) -> LineNo {
        self.first
    }

    /// Held row `index`; it panics past `held()`.
    pub fn row(&self, index: usize) -> &'a Row {
        self.screen.held_row(index)
    }

    pub fn rows(&self, range: Range<usize>) -> impl Iterator<Item = &'a Row> {
        self.screen.held_rows(range)
    }

    pub fn cursor(&self) -> CursorState {
        self.cursor
    }

    pub fn colors(&self) -> &'a Colors {
        self.colors
    }
}
