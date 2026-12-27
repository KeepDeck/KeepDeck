//! One xterm `Buffer` (`common/buffer/Buffer.ts`): the held lines, the
//! cursor, the scroll region, the tab stops and the saved cursor, and what
//! xterm's `InputHandler` does to them (`common/InputHandler.ts`).
//!
//! Positions follow xterm's: `x` may stand at `cols` (a wrap is pending), `y`
//! is a screen row, and a held line is an index into the ring (history
//! first).

mod exact;
mod history;
mod live;
mod print;
mod reflow;
mod resize;
mod ring;
mod taken;

#[cfg(test)]
mod check;
#[cfg(test)]
mod tests;

use std::ops::Range;

use crate::lines::{LineStore, Need};
use crate::pen::SavedCursor;
use crate::{Cell, LineNo, Row, Shift};
pub use exact::{ExactHeight, ExactRows, ExactStep, ExactTarget, NoHeight};
use live::Departed;
pub use live::TargetRow;
pub(crate) use print::Print;
use ring::Ring;
use taken::Taken;

/// The default distance between tab stops (xterm's `tabStopWidth`).
const TAB_WIDTH: usize = 8;

pub(crate) struct Screen {
    ring: Ring,
    /// The main buffer's history: the lines that left its screen. The
    /// alternate buffer keeps none.
    store: Option<LineStore>,
    /// The number of the ring's first line. The main buffer's rows join
    /// into lines where they wrap; each of the alternate buffer's rows is a
    /// line of its own, numbered from the line holding the main screen's
    /// first row.
    base: u64,
    cols: usize,
    pub(crate) x: usize,
    pub(crate) y: usize,
    /// The scroll region, screen rows `top..=bottom`.
    pub(crate) top: usize,
    pub(crate) bottom: usize,
    /// The tab stops, kept beyond the width: a shrink keeps them and a grow
    /// sees them again. The vector only grows.
    tabs: Vec<bool>,
    pub(crate) saved: SavedCursor,
    /// Lines stored with changed rows since the last take. None before the
    /// first take, which counts every held line as changed: nothing is
    /// recorded that nobody reads.
    stored_changes: Option<Vec<LineNo>>,
    /// Every ring line counts as changed at the next take: the lines above
    /// them split or lost rows.
    restructured: bool,
    /// Every held line counts as changed at the next take: the ring took
    /// other numbers.
    renumbered: bool,
    /// Where the text went that resizes gave other numbers since the last take.
    shifts: Vec<Shift>,
    /// How many times ED3 or RIS wiped the history: the main buffer's
    /// count; the alternate buffer keeps no history to wipe.
    wipes: u64,
    /// The memory window dropped lines of the history since its last wipe.
    lost: bool,
    /// The main buffer's rows that left the ring's start.
    departed: Departed,
    /// What the ring's lines that a taller screen took off the history
    /// counted there.
    taken: Taken,
    /// Scratch space for the grapheme cluster tests, kept so a join allocates
    /// nothing.
    scratch: String,
}

/// What a reader that tells of no missing record gets: it is for a screen that
/// holds no record whose body has been released, as the alternate one, which
/// has no history. The main screen's readers are those that return the `Need`.
pub(super) fn exact_store<T>(result: Result<T, Need>) -> T {
    match result {
        Ok(value) => value,
        Err(need) => panic!("the screen holds no released record: {need:?}"),
    }
}

impl Screen {
    /// The main buffer: `limit` rows of history, its lines numbered for good,
    /// rewrapped on a width change.
    pub(crate) fn main(cols: usize, rows: usize, limit: usize) -> Self {
        Self::new(
            Ring::new(cols, rows),
            Some(LineStore::new(limit, cols)),
            cols,
        )
    }

    /// The alternate buffer: no history, cut on a width change.
    pub(crate) fn alt(cols: usize, rows: usize) -> Self {
        Self::new(Ring::new(cols, rows), None, cols)
    }

    fn new(ring: Ring, store: Option<LineStore>, cols: usize) -> Self {
        let mut screen = Self {
            bottom: ring.rows - 1,
            ring,
            store,
            base: 0,
            cols,
            x: 0,
            y: 0,
            top: 0,
            tabs: Vec::new(),
            saved: SavedCursor::default(),
            stored_changes: None,
            restructured: false,
            renumbered: false,
            shifts: Vec::new(),
            wipes: 0,
            lost: false,
            departed: Departed::new(),
            taken: Taken::default(),
            scratch: String::new(),
        };
        screen.reset_tabs();
        screen
    }

    pub(crate) fn cols(&self) -> usize {
        self.cols
    }

    pub(crate) fn rows(&self) -> usize {
        self.ring.rows
    }

    /// The rows above the screen: the open line's.
    pub(crate) fn history(&self) -> usize {
        self.ring.history()
    }

    /// Whether lines that leave the top are kept (xterm's `hasScrollback`):
    /// the main buffer with a history limit above 0. Without it the wheel is
    /// the arrow keys and Option+click walks the rows.
    pub(crate) fn has_scrollback(&self) -> bool {
        self.store.as_ref().is_some_and(|store| store.limit() > 0)
    }

    /// Screen row `y`.
    pub(crate) fn row(&self, y: usize) -> &Row {
        &self.ring.lines[self.history() + y]
    }

    pub(crate) fn row_mut(&mut self, y: usize) -> &mut Row {
        let at = self.history() + y;
        &mut self.ring.lines[at]
    }

    /// The cursor row and the scratch string, borrowed together.
    fn cursor_row_and_scratch(&mut self) -> (&mut Row, &mut String) {
        let at = self.history() + self.y;
        (&mut self.ring.lines[at], &mut self.scratch)
    }

    // --- The cursor -------------------------------------------------------

    /// `_restrictCursor(maxCol)`: the cursor back inside the screen, or
    /// inside the scroll region under DECOM.
    pub(crate) fn restrict_to(&mut self, max_col: usize, origin: bool) {
        self.x = self.x.min(max_col);
        self.y = if origin {
            self.y.clamp(self.top, self.bottom)
        } else {
            self.y.min(self.rows() - 1)
        };
    }

    /// `_restrictCursor()`: the cursor on a cell of the screen.
    pub(crate) fn restrict(&mut self, origin: bool) {
        self.restrict_to(self.cols - 1, origin);
    }

    /// `_setCursor`: under DECOM the row counts from the region's top.
    pub(crate) fn set_cursor(&mut self, x: i64, y: i64, origin: bool) {
        let y = if origin { y + self.top as i64 } else { y };
        self.x = x.clamp(0, self.cols as i64 - 1) as usize;
        self.y = y.clamp(0, self.rows() as i64 - 1) as usize;
        self.restrict(origin);
    }

    /// `_moveCursor`: restricted first, then moved by `dx`, `dy` through
    /// `set_cursor` (so under DECOM the row gains the region's top, as in
    /// xterm).
    pub(crate) fn move_cursor(&mut self, dx: i64, dy: i64, origin: bool) {
        self.restrict(origin);
        self.set_cursor(self.x as i64 + dx, self.y as i64 + dy, origin);
    }

    /// CUU: up `count` rows, stopping at the region's top from inside it.
    pub(crate) fn cursor_up(&mut self, count: i64, origin: bool) {
        let to_top = self.y as i64 - self.top as i64;
        let count = if to_top >= 0 {
            count.min(to_top)
        } else {
            count
        };
        self.move_cursor(0, -count, origin);
    }

    /// CUD: down `count` rows, stopping at the region's bottom from inside
    /// it.
    pub(crate) fn cursor_down(&mut self, count: i64, origin: bool) {
        let to_bottom = self.bottom as i64 - self.y as i64;
        let count = if to_bottom >= 0 {
            count.min(to_bottom)
        } else {
            count
        };
        self.move_cursor(0, count, origin);
    }

    /// BS (`backspace`): one column left; with reverse wraparound, from
    /// column 0 back onto the end of the row this one continues.
    pub(crate) fn backspace(&mut self, reverse_wraparound: bool, origin: bool) {
        if !reverse_wraparound {
            self.restrict(origin);
            self.x = self.x.saturating_sub(1);
            return;
        }
        self.restrict_to(self.cols, origin);
        if self.x > 0 {
            self.x -= 1;
        } else if self.y > self.top && self.y <= self.bottom && self.row(self.y).wrapped() {
            let y = self.y;
            self.row_mut(y).set_wrapped(false);
            self.y -= 1;
            self.x = self.cols - 1;
            // An empty cell at the end, left by a wide character that wrapped
            // early: the one before it is the last taken.
            let last = &self.row(self.y).cells()[self.x];
            if !last.is_spacer() && !last.has_content() {
                self.x -= 1;
            }
        }
        self.restrict(origin);
    }

    // --- Line feeds and scrolling ----------------------------------------

    /// `lineFeed` (LF, VT, FF): down one row, scrolling at the region's
    /// bottom; a row reached without a scroll no longer continues the one
    /// above. LNM returns to column 0 first.
    pub(crate) fn line_feed(&mut self, fill: &Cell, new_line_mode: bool) {
        if new_line_mode {
            self.x = 0;
        }
        self.y += 1;
        if self.y == self.bottom + 1 {
            self.y -= 1;
            self.scroll(fill, false);
        } else if self.y >= self.rows() {
            self.y = self.rows() - 1;
        } else {
            let y = self.y;
            self.row_mut(y).set_wrapped(false);
        }
        if self.x >= self.cols {
            self.x -= 1;
        }
    }

    /// IND (`index`): down one row, scrolling at the region's bottom.
    pub(crate) fn index(&mut self, fill: &Cell, origin: bool) {
        self.restrict(origin);
        self.y += 1;
        if self.y == self.bottom + 1 {
            self.y -= 1;
            self.scroll(fill, false);
        } else if self.y >= self.rows() {
            self.y = self.rows() - 1;
        }
        self.restrict(origin);
    }

    /// RI (`reverseIndex`): up one row; at the region's top the region moves
    /// down and a blank row opens there.
    pub(crate) fn reverse_index(&mut self, fill: &Cell, origin: bool) {
        self.restrict(origin);
        if self.y == self.top {
            let history = self.history();
            self.rotate_down(history + self.top, history + self.bottom, fill);
            self.mark_rows(self.top, self.bottom);
        } else {
            self.y = self.y.saturating_sub(1);
            self.restrict(origin);
        }
    }

    /// Whether the cursor row is inside the scroll region.
    fn in_region(&self) -> bool {
        (self.top..=self.bottom).contains(&self.y)
    }

    /// IL (`insertLines`): `count` blank rows open at the cursor row and the
    /// region's bottom rows leave; the cursor goes to column 0.
    pub(crate) fn insert_lines(&mut self, count: usize, fill: &Cell, origin: bool) {
        self.restrict(origin);
        if !self.in_region() {
            return;
        }
        let history = self.history();
        for _ in 0..count.min(self.bottom - self.top + 1) {
            self.rotate_down(history + self.y, history + self.bottom, fill);
        }
        self.mark_rows(self.y, self.bottom);
        self.x = 0;
    }

    /// DL (`deleteLines`): `count` rows leave at the cursor row and blank rows
    /// open at the region's bottom; the cursor goes to column 0.
    pub(crate) fn delete_lines(&mut self, count: usize, fill: &Cell, origin: bool) {
        self.restrict(origin);
        if !self.in_region() {
            return;
        }
        let history = self.history();
        for _ in 0..count.min(self.bottom - self.top + 1) {
            self.rotate_up(history + self.y, history + self.bottom, fill, false);
        }
        self.mark_rows(self.y, self.bottom);
        self.x = 0;
    }

    // --- Cells ------------------------------------------------------------

    /// ICH (`insertChars`).
    pub(crate) fn insert_chars(&mut self, count: usize, fill: &Cell, origin: bool) {
        self.restrict(origin);
        let x = self.x;
        let y = self.y;
        self.row_mut(y).insert_cells(x, count, fill);
    }

    /// DCH (`deleteChars`).
    pub(crate) fn delete_chars(&mut self, count: usize, fill: &Cell, origin: bool) {
        self.restrict(origin);
        let x = self.x;
        let y = self.y;
        self.row_mut(y).delete_cells(x, count, fill);
    }

    /// ECH (`eraseChars`).
    pub(crate) fn erase_chars(&mut self, count: usize, fill: &Cell, origin: bool) {
        self.restrict(origin);
        let x = self.x;
        let y = self.y;
        self.row_mut(y)
            .replace_cells(x, x.saturating_add(count), fill, false);
    }

    /// SL, SR, DECIC and DECDC: every row of the region inserts or deletes
    /// `count` cells at `at` and no longer continues the row above. Nothing
    /// happens when the cursor is outside the region.
    pub(crate) fn shift_columns(&mut self, at: usize, count: usize, insert: bool, fill: &Cell) {
        if !self.in_region() {
            return;
        }
        for y in self.top..=self.bottom {
            let row = self.row_mut(y);
            if insert {
                row.insert_cells(at, count, fill);
            } else {
                row.delete_cells(at, count, fill);
            }
            row.set_wrapped(false);
        }
    }

    /// `_eraseInBufferLine`.
    fn erase_in_row(
        &mut self,
        y: usize,
        cells: Range<usize>,
        clear_wrap: bool,
        fill: &Cell,
        respect_protect: bool,
    ) {
        let row = self.row_mut(y);
        row.replace_cells(cells.start, cells.end, fill, respect_protect);
        if clear_wrap {
            row.set_wrapped(false);
        }
    }

    /// `_resetBufferLine`.
    fn reset_row(&mut self, y: usize, fill: &Cell, respect_protect: bool) {
        let row = self.row_mut(y);
        row.fill(fill, respect_protect);
        row.set_wrapped(false);
    }

    /// ED and DECSED (`eraseInDisplay`).
    pub(crate) fn erase_in_display(
        &mut self,
        mode: i32,
        fill: &Cell,
        respect_protect: bool,
        origin: bool,
    ) {
        self.restrict_to(self.cols, origin);
        let (x, y, cols, rows) = (self.x, self.y, self.cols, self.rows());
        match mode {
            0 => {
                self.erase_in_row(y, x..cols, x == 0, fill, respect_protect);
                for below in y + 1..rows {
                    self.reset_row(below, fill, respect_protect);
                }
            }
            1 => {
                self.erase_in_row(y, 0..x + 1, true, fill, respect_protect);
                // The cursor's row was erased to its end: the screen row
                // below no longer continues it.
                if x + 1 >= cols && y + 1 < rows {
                    self.row_mut(y + 1).set_wrapped(false);
                }
                for above in 0..y {
                    self.reset_row(above, fill, respect_protect);
                }
            }
            2 => {
                for any in 0..rows {
                    self.reset_row(any, fill, respect_protect);
                }
            }
            3 => self.clear_history(),
            _ => {}
        }
    }

    /// EL and DECSEL (`eraseInLine`).
    pub(crate) fn erase_in_line(
        &mut self,
        mode: i32,
        fill: &Cell,
        respect_protect: bool,
        origin: bool,
    ) {
        self.restrict_to(self.cols, origin);
        let (x, y, cols) = (self.x, self.y, self.cols);
        match mode {
            0 => self.erase_in_row(y, x..cols, x == 0, fill, respect_protect),
            1 => self.erase_in_row(y, 0..x + 1, false, fill, respect_protect),
            2 => self.erase_in_row(y, 0..cols, true, fill, respect_protect),
            _ => {}
        }
    }

    /// DECALN: from the cursor row (home, under DECOM the region's top) to
    /// the bottom, every cell holds `fill` and no row continues another.
    pub(crate) fn align(&mut self, fill: &Cell, origin: bool) {
        self.set_cursor(0, 0, origin);
        for y in self.y..self.rows() {
            let row = self.row_mut(y);
            row.fill(fill, false);
            row.set_wrapped(false);
        }
        self.set_cursor(0, 0, origin);
    }

    /// DECSTBM (`setScrollRegion`): set only when `top < bottom`; the cursor
    /// then goes home.
    pub(crate) fn set_region(&mut self, top: i32, bottom: Option<i32>, origin: bool) {
        let rows = self.rows() as i64;
        let top = if top == 0 { 1 } else { i64::from(top) };
        let bottom = match bottom {
            Some(bottom) if bottom != 0 && i64::from(bottom) <= rows => i64::from(bottom),
            _ => rows,
        };
        if bottom > top {
            self.top = (top - 1) as usize;
            self.bottom = (bottom - 1) as usize;
            self.set_cursor(0, 0, origin);
        }
    }

    /// Every row blank in `fill`, the cursor home, the region the whole
    /// screen and the tab stops the defaults: xterm's `Buffer.clear` and the
    /// filling of a new buffer. The saved cursor stays.
    pub(crate) fn clear(&mut self, fill: &Cell) {
        let cols = self.cols;
        for row in &mut self.ring.lines {
            row.reset(cols, fill, false);
        }
        self.x = 0;
        self.y = 0;
        self.top = 0;
        self.bottom = self.rows() - 1;
        self.reset_tabs();
    }

    /// Every screen row blank in `fill`, the history kept: entering the
    /// alternate screen (`fillViewportRows`).
    pub(crate) fn fill_screen(&mut self, fill: &Cell) {
        for y in 0..self.rows() {
            let cols = self.cols;
            self.row_mut(y).reset(cols, fill, false);
        }
    }

    // --- Tab stops ----------------------------------------------------------

    fn is_stop(&self, x: usize) -> bool {
        self.tabs.get(x).copied().unwrap_or(false)
    }

    /// `prevStop`: the stop before `x`, or 0, within the screen.
    fn prev_stop(&self, mut x: usize) -> usize {
        loop {
            if x == 0 {
                break;
            }
            x -= 1;
            if self.is_stop(x) || x == 0 {
                break;
            }
        }
        x.min(self.cols - 1)
    }

    /// `nextStop`: the stop after `x`, or the last column.
    fn next_stop(&self, mut x: usize) -> usize {
        loop {
            x += 1;
            if self.is_stop(x) || x >= self.cols {
                break;
            }
        }
        x.min(self.cols - 1)
    }

    /// HT: to the next stop, unless a wrap is pending.
    pub(crate) fn tab(&mut self, count: usize) {
        if self.x >= self.cols {
            return;
        }
        for _ in 0..count.min(self.cols) {
            self.x = self.next_stop(self.x);
        }
    }

    /// CBT: back `count` stops, unless a wrap is pending.
    pub(crate) fn back_tab(&mut self, count: usize) {
        if self.x >= self.cols {
            return;
        }
        for _ in 0..count.min(self.cols) {
            self.x = self.prev_stop(self.x);
        }
    }

    /// HTS: a stop at the cursor's column.
    pub(crate) fn set_tab(&mut self) {
        let x = self.x;
        if self.tabs.len() <= x {
            self.tabs.resize(x + 1, false);
        }
        self.tabs[x] = true;
    }

    /// TBC: 0 clears the stop at the cursor, 3 every stop.
    pub(crate) fn clear_tabs(&mut self, mode: i32) {
        match mode {
            0 => {
                let x = self.x;
                if let Some(stop) = self.tabs.get_mut(x) {
                    *stop = false;
                }
            }
            3 => self.tabs.fill(false),
            _ => {}
        }
    }

    /// `setupTabStops()`: the default stops only.
    fn reset_tabs(&mut self) {
        self.tabs.fill(false);
        self.stops_from(0);
    }

    /// `setupTabStops(cols)` after a resize: from the last stop at or below
    /// the width, a stop every 8 columns to the width.
    pub(crate) fn extend_tabs(&mut self) {
        let cols = self.cols;
        let from = if self.is_stop(cols) {
            cols
        } else {
            self.prev_stop(cols)
        };
        self.stops_from(from);
    }

    fn stops_from(&mut self, from: usize) {
        if self.tabs.len() < self.cols {
            self.tabs.resize(self.cols, false);
        }
        for x in (from..self.cols).step_by(TAB_WIDTH) {
            self.tabs[x] = true;
        }
    }
}
