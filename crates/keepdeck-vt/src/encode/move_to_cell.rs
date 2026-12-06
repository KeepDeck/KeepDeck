//! Option+click: the arrow keys that walk the shell's cursor to a clicked
//! cell, a port of xterm 5.5's `moveToCellSequence`
//! (`browser/input/MoveToCell.ts:21-249`).
//!
//! Two differences from xterm: a walk that would never end (xterm's
//! `bufferLine` loops for ever and the page hangs) sends nothing at all, and
//! a row above the screen reads as no line (xterm's answer on a ring that has
//! not rotated).

#[cfg(test)]
mod tests;

use super::{arrows, Arrow};
use crate::screen::Screen;
use crate::Row;

/// The bytes that move the cursor to screen cell (`col`, `row`), clamped to
/// the screen; `None` for none. Reads the active buffer and changes nothing.
pub(crate) fn move_to_cell(
    screen: &Screen,
    col: usize,
    row: usize,
    cursor_keys_app: bool,
) -> Option<Vec<u8>> {
    let walker = Walker {
        screen,
        cols: to_i64(screen.cols()),
        rows: to_i64(screen.rows()),
    };
    let target_x = to_i64(col.min(screen.cols() - 1));
    let target_y = to_i64(row.min(screen.rows() - 1));
    let (x, y) = (to_i64(screen.x), to_i64(screen.y));
    let bytes = if screen.has_scrollback() {
        walker.along_lines(x, y, target_x, target_y, cursor_keys_app)
    } else {
        walker.across_rows(x, y, target_x, target_y, cursor_keys_app)?
    };
    (!bytes.is_empty()).then_some(bytes)
}

fn to_i64(n: usize) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

/// `n` presses of `arrow`; none for `n ≤ 0` (`repeat`, 242-249).
fn presses(arrow: Arrow, n: i64, cursor_keys_app: bool) -> Vec<u8> {
    arrows(arrow, usize::try_from(n).unwrap_or(0), cursor_keys_app)
}

struct Walker<'a> {
    screen: &'a Screen,
    cols: i64,
    rows: i64,
}

impl Walker<'_> {
    /// A buffer with scrollback moves only left and right, counting the
    /// columns through the row ends (32-43; `colsFromRowBeginning` is
    /// `x - 1`, as xterm has it).
    fn along_lines(&self, x: i64, y: i64, tx: i64, ty: i64, app: bool) -> Vec<u8> {
        if y == ty {
            let arrow = if x > tx { Arrow::Left } else { Arrow::Right };
            return presses(arrow, (x - tx).abs(), app);
        }
        let up = y > ty;
        let arrow = if up { Arrow::Left } else { Arrow::Right };
        let from_end = self.cols - if up { tx } else { x };
        let from_beginning = if up { x } else { tx } - 1;
        let n = from_end + ((y - ty).abs() - 1) * self.cols + 1 + from_beginning;
        presses(arrow, n, app)
    }

    /// A buffer without scrollback moves between rows, skipping the wrapped
    /// ones (26-30). `None` when a walk would never end.
    fn across_rows(&self, x: i64, y: i64, tx: i64, ty: i64, app: bool) -> Option<Vec<u8>> {
        let rows = self.rows_to_move(y, ty);
        // `resetStartingRow` (65-73): back to the start of the cursor's line.
        let reset = if rows > 0 {
            let first = y - self.wrapped_above(y);
            self.units(x, y, x, first, false)?
        } else {
            0
        };
        // `moveToRequestedCol` (91-106).
        let start_row = if rows > 0 {
            ty - self.wrapped_above(ty)
        } else {
            y
        };
        let horizontal = self.horizontal(x, y, tx, ty);
        let cols = self.units(x, start_row, tx, ty, horizontal == Arrow::Right)?;
        let vertical = if y > ty { Arrow::Up } else { Arrow::Down };
        Some(
            [
                presses(Arrow::Left, reset, app),
                presses(vertical, rows, app),
                presses(horizontal, cols, app),
            ]
            .concat(),
        )
    }

    /// `moveToRequestedRow` (79-86): the rows between the two lines' first
    /// rows, less the wrapped ones.
    fn rows_to_move(&self, sy: i64, ty: i64) -> i64 {
        let start = sy - self.wrapped_above(sy);
        let end = ty - self.wrapped_above(ty);
        (start - end).abs() - self.wrapped_between(sy, ty)
    }

    /// `wrappedRowsCount` (116-130).
    fn wrapped_between(&self, sy: i64, ty: i64) -> i64 {
        let start = sy - self.wrapped_above(sy);
        let end = ty - self.wrapped_above(ty);
        let step = if sy > ty { -1 } else { 1 };
        let wrapped = (0..(start - end).abs()).filter(|i| self.is_wrapped(start + step * i));
        wrapped.count() as i64
    }

    /// `wrappedRowsForRow` (136-148): how many rows above `row` belong to its
    /// line.
    fn wrapped_above(&self, mut row: i64) -> i64 {
        let mut count = 0;
        while (0..self.rows).contains(&row) && self.is_wrapped(row) {
            count += 1;
            row -= 1;
        }
        count
    }

    /// `horizontalDirection` (157-172), with its quirk: it asks for the rows
    /// to move from the target's column as if it were a row.
    fn horizontal(&self, x: i64, y: i64, tx: i64, ty: i64) -> Arrow {
        let start_row = if self.rows_to_move(tx, ty) > 0 {
            ty - self.wrapped_above(ty)
        } else {
            y
        };
        if (x < tx && start_row <= ty) || (x >= tx && start_row < ty) {
            Arrow::Right
        } else {
            Arrow::Left
        }
    }

    /// The line at buffer index `i`: the screen row `i` modulo the rows (the
    /// ring of a buffer without scrollback is full), none above the screen.
    fn line(&self, i: i64) -> Option<&Row> {
        let row = usize::try_from(i.checked_rem(self.rows)?).ok()?;
        Some(self.screen.row(row))
    }

    fn is_wrapped(&self, i: i64) -> bool {
        self.line(i).is_some_and(Row::wrapped)
    }

    /// `bufferLine` (190-225), in UTF-16 units: the text walked over from
    /// (`col`, `row`) to (`end_col`, `end_row`). `None` when the walk would
    /// never reach its end.
    fn units(&self, col: i64, row: i64, end_col: i64, end_row: i64, forward: bool) -> Option<i64> {
        let ends = (col, row) == (end_col, end_row)
            || (end_col < self.cols
                && if forward {
                    (end_row, end_col) > (row, col)
                } else {
                    (end_row, end_col) < (row, col)
                });
        if !ends {
            return None;
        }
        let (mut col, mut row, mut start) = (col, row, col);
        let mut units = 0;
        while (col, row) != (end_col, end_row) {
            col += if forward { 1 } else { -1 };
            if forward && col > self.cols - 1 {
                units += self.text(row, start, col);
                (col, start, row) = (0, 0, row + 1);
            } else if !forward && col < 0 {
                units += self.text(row, 0, start + 1);
                col = self.cols - 1;
                (start, row) = (col, row - 1);
            }
        }
        Some(units + self.text(row, start, col))
    }

    /// `translateBufferLineToString(row, false, from, to)` in UTF-16 units
    /// (`BufferLine.translateToString`): a cell with content gives its
    /// cluster and steps over its width; an empty cell, a spacer or a column
    /// past the edge gives a space.
    fn text(&self, row: i64, from: i64, to: i64) -> i64 {
        let Some(line) = self.line(row) else {
            return 0;
        };
        let (mut col, mut units) = (from, 0);
        while col < to {
            let cell = usize::try_from(col)
                .ok()
                .filter(|_| col < self.cols)
                .and_then(|at| line.cells().get(at))
                .filter(|cell| cell.has_content());
            match cell {
                Some(cell) => {
                    units += cell.cluster().map(char::len_utf16).sum::<usize>() as i64;
                    col += cell.width().max(1) as i64;
                }
                None => {
                    units += 1;
                    col += 1;
                }
            }
        }
        units
    }
}
