//! The screen as a renderer reads it, at the width the renderer draws:
//! borrowed where it can be, the history's rows laid out as they are read.

use std::borrow::Cow;
use std::ops::Range;

use crate::screen::Screen;
use crate::{
    Colors, ExactHeight, ExactStep, ExactTarget, LineNo, Need, NoHeight, ProtectedTail, Row, RowId,
    Seek, SeekFrom, SeekResult, TargetRow, Toward,
};

/// A view of the shown screen at a width (`width`): the held rows (history
/// first, then the screen), each known by its `RowId`, the cursor and the
/// colours. At the screen's width its rows are the screen's; at another the
/// history's lines are laid out at the view's width — xterm's reflow — and
/// the screen's rows, with the newest line's rows above it, are cut to it
/// or filled with empty cells, keeping their ids: the screen is live, and
/// its size is the program's. Every row has `width` cells. Cheap to make;
/// use it within the frame.
#[derive(Clone, Copy)]
pub struct RenderView<'a> {
    screen: &'a Screen,
    width: usize,
    cursor: CursorState,
    colors: &'a Colors,
}

/// A held row: its id, the offset of its first cell in its line, and its
/// cells — the screen's borrowed (cut at another width), the history's laid
/// out at the view's width. `end` is the offset of the next row of the same
/// line, none when it is the line's last. The cells do not tell it: a wide
/// character that did not fit leaves empty ones before it, and a cut takes
/// some away.
#[derive(Debug, Clone)]
pub struct ShownRow<'a> {
    pub id: RowId,
    pub start: u32,
    pub end: Option<u32>,
    pub row: Cow<'a, Row>,
}

/// A held row known without its cells: its id and the offset of its first
/// cell in its line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RowStart {
    pub id: RowId,
    pub start: u32,
}

/// A row for painting only. Stored cells retain OSC 8 decoration without
/// the URI. Use the full rows for link targets and copying. Its `end` is
/// [`ShownRow`]'s, known for the last row read too, with none read after it.
#[derive(Debug)]
pub struct DisplayRow<'a> {
    pub id: RowId,
    pub start: u32,
    pub end: Option<u32>,
    pub row: Cow<'a, Row>,
}

/// The available prefix of a display request and where reading stopped.
#[derive(Debug)]
pub struct DisplayRows<'a> {
    pub rows: Vec<DisplayRow<'a>>,
    /// Number of leading rows supplied by stored history in this batch.
    /// The rest come from the live ring, including rows cut to another width.
    pub history_rows: usize,
    pub stop: DisplayStop,
}

/// Where a row stands among the held rows, for drawing a scrollbar. Either
/// number may be an estimate: neither addresses a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScrollExtent {
    /// The rows above it.
    pub above: usize,
    /// All the held rows.
    pub held: usize,
}

/// Why a prepared frame could not replace the view's history window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShowError {
    /// No rows were supplied. Clearing a view is an explicit operation.
    Empty,
    /// The starting history line or screen row is no longer available.
    Lost,
    /// A later row does not follow its predecessor in the held sequence.
    Discontinuous,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisplayStop {
    /// The limit was reached. The next request can start at this row.
    Limit { next: RowId },
    /// Resume at `next` for `remaining` rows after loading the record.
    Need {
        need: Need,
        next: RowId,
        remaining: usize,
    },
    /// The requested line is no longer held.
    Lost,
    /// The last available row was returned.
    End,
}

/// The cursor as a renderer draws it, on the screen's rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CursorState {
    pub row: usize,
    /// The screen's `cols` while a wrap is pending, as xterm's `x`: where to
    /// draw it on the row is the renderer's choice.
    pub col: usize,
    pub visible: bool,
    pub shape: CursorShape,
    /// The program asks it to blink (DECSCUSR 0, 1, 3, 5, `?12` set) or to
    /// stand steady (DECSCUSR 2, 4, 6, `?12` reset); until it asks, the
    /// setup's `cursor_blink`. Whether it blinks is the renderer's choice.
    pub blink: bool,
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
        width: usize,
        cursor: CursorState,
        colors: &'a Colors,
    ) -> Self {
        Self {
            screen,
            width,
            cursor,
            colors,
        }
    }

    /// How many rows are held at the view's width: the history, then the
    /// screen.
    pub fn held(&self) -> usize {
        self.screen.held_at(self.width)
    }

    /// The exact height, including the open line and the screen, or the
    /// record needed to determine it. This does not read the rows' text.
    pub fn try_held(&self) -> Result<usize, Need> {
        self.screen.try_held_at(self.width)
    }

    /// Move by held rows without counting the whole history. Positive
    /// distances move toward newer rows, negative toward older ones.
    pub fn step(&self, from: SeekFrom, by: i64) -> SeekResult {
        self.screen.step(Seek::new(from, self.width, by))
    }

    /// Continue a suspended step on the same screen at the same width.
    pub fn resume_step(&self, resume: Seek) -> SeekResult {
        self.screen.step(resume)
    }

    /// Begin to count the exact height at the view's width of all held now,
    /// a portion at a time (`count_exact`). Rows printed later never enter
    /// it. `top`, a held line and a cell of it, asks for the index of the
    /// row that holds it as well ([`ExactRows::top`](crate::ExactRows::top)),
    /// with no other pass over the rows: it is the same row to the end,
    /// whatever is printed or evicted meanwhile.
    pub fn exact_height(&self, top: Option<(LineNo, u32)>) -> Result<ExactHeight, NoHeight> {
        self.screen.exact_height(self.width, top)
    }

    /// Count the next portion of `height`, at the width it began at. Once
    /// done, choose the row at once: the count borrows the screen.
    pub fn count_exact<'h>(&self, height: &'h mut ExactHeight) -> ExactStep<'h>
    where
        'a: 'h,
    {
        self.screen.count_exact(height)
    }

    /// Where the row chosen by an exact height is now, at the width of that
    /// count. Ask anew each time before it is shown, as output moves it, and
    /// with the same `target` once a record it needs is loaded.
    pub fn target_row(&self, target: &mut ExactTarget) -> TargetRow {
        self.screen.target_row(target)
    }

    /// Read up to `limit` rows starting at `top` without counting history.
    /// A zero limit leaves the position untouched and reads nothing.
    pub fn display_rows(&self, top: RowId, limit: usize) -> DisplayRows<'a> {
        self.screen.display_rows(top, self.width, limit)
    }

    pub fn visible_rows(&self) -> usize {
        self.screen.rows()
    }

    /// The index of the screen's first row among the held ones.
    pub fn visible_start(&self) -> usize {
        self.held() - self.visible_rows()
    }

    /// The live screen's columns, whatever the view's width.
    pub fn cols(&self) -> usize {
        self.screen.cols()
    }

    /// The width the view's rows are laid out at: each has as many cells.
    pub fn width(&self) -> usize {
        self.width
    }

    /// The first held line.
    pub fn first(&self) -> LineNo {
        self.screen.first_line()
    }

    /// The first line of the live screen, with the rows of it that left the
    /// screen: it and those after it are always in memory, and may be
    /// written over. Those before it are the history's, which stay as they
    /// are until they are evicted, the history is wiped or the screen is
    /// resized.
    pub fn live(&self) -> LineNo {
        self.screen.live_line()
    }

    /// The protected fresh history tail for `rows` displayed history rows at
    /// this view's width.
    pub fn protected_tail(&self, rows: usize) -> Result<ProtectedTail, Need> {
        self.screen.protected_tail_at(self.width, rows)
    }

    /// Held row `index`; it panics past `held()`.
    pub fn row(&self, index: usize) -> Cow<'a, Row> {
        self.screen.held_row_at(index, self.width)
    }

    /// Held rows `range`, with their ids.
    pub fn rows(&self, range: Range<usize>) -> impl Iterator<Item = ShownRow<'a>> {
        self.screen.held_rows_at(range, self.width)
    }

    /// Held row `id`, or the record missing to read it; none when no such row
    /// is held at the view's width. The history is not counted for it. Of its
    /// links those are whole whose addresses take no more than `longest`
    /// bytes: a longer one is not copied out of the history, and its cells
    /// only say that there is one. A row of the screen, copied from nowhere,
    /// has every address.
    pub fn row_of(&self, id: RowId, longest: usize) -> Result<Option<ShownRow<'a>>, Need> {
        self.screen.held_row_of(id, self.width, longest)
    }

    /// The row of line `line` that holds its cell `cell` at the view's width,
    /// the line's last for a cell past its end, or the record missing to tell
    /// it; none for a line not held. Nothing is counted for it, and no line
    /// but this one is read.
    pub fn row_holding(&self, line: LineNo, cell: u32) -> Result<Option<RowStart>, Need> {
        self.screen.row_holding(line, cell, self.width)
    }

    /// The one record to load before a view going `toward` older or newer
    /// lines comes to it, `line` being the first line past the rows shown
    /// that way: the one holding `line`, or for a line not held the nearest
    /// that way; with that one in memory and at most `near` lines of it left,
    /// the next one. None when those can be read, and nothing is looked for
    /// beyond them. It reads, unpacks and counts nothing.
    pub fn missing_ahead(&self, line: LineNo, toward: Toward, near: usize) -> Option<Need> {
        self.screen.missing_ahead(line, toward, near)
    }

    /// The index of held row `id`: its line's last row past its rows, the
    /// next held line's first row for a line not held (0 below the first),
    /// and `held()` past the last.
    pub fn index_of(&self, id: RowId) -> usize {
        self.screen.index_of_at(id, self.width)
    }

    /// Where held row `top` stands, for a scrollbar: exact where the rows
    /// are known at the view's width, else estimated from what memory
    /// holds. It reads, unpacks and counts nothing.
    pub fn scroll_extent(&self, top: RowId) -> ScrollExtent {
        self.screen.extent_at(top, self.width)
    }

    pub fn cursor(&self) -> CursorState {
        self.cursor
    }

    pub fn colors(&self) -> &'a Colors {
        self.colors
    }
}
