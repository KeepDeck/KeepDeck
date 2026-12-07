//! The screen as a renderer reads it: borrowed where it can be, the
//! history's rows laid out as they are read.

use std::borrow::Cow;
use std::ops::Range;

use crate::screen::Screen;
use crate::{Colors, LineNo, Row, RowId};

/// A view of the shown screen: the held rows (history first, then the
/// screen), each known by its `RowId`, the cursor and the colours. Cheap to
/// make; use it within the frame.
#[derive(Clone, Copy)]
pub struct RenderView<'a> {
    screen: &'a Screen,
    cursor: CursorState,
    colors: &'a Colors,
}

/// A held row: its id, the offset of its first cell in its line, and its
/// cells — the screen's borrowed, the history's laid out at the width.
#[derive(Debug, Clone)]
pub struct ShownRow<'a> {
    pub id: RowId,
    pub start: u32,
    pub row: Cow<'a, Row>,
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
    pub(crate) fn new(screen: &'a Screen, cursor: CursorState, colors: &'a Colors) -> Self {
        Self {
            screen,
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

    /// The first held line.
    pub fn first(&self) -> LineNo {
        self.screen.first_line()
    }

    /// Held row `index`; it panics past `held()`.
    pub fn row(&self, index: usize) -> Cow<'a, Row> {
        self.screen.held_row(index)
    }

    /// Held rows `range`, with their ids.
    pub fn rows(&self, range: Range<usize>) -> impl Iterator<Item = ShownRow<'a>> {
        self.screen.held_rows(range)
    }

    /// The index of held row `id`: its line's last row past its rows, the
    /// next held line's first row for a line not held (0 below the first),
    /// and `held()` past the last.
    pub fn index_of(&self, id: RowId) -> usize {
        self.screen.index_of(id)
    }

    pub fn cursor(&self) -> CursorState {
        self.cursor
    }

    pub fn colors(&self) -> &'a Colors {
        self.colors
    }
}
