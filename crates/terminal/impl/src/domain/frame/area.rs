//! A rectangle among the rows of one width: the rows from its upper corner's
//! to its lower one's, and the same columns of each. Rows go in order of
//! their ids, so a row is in it or not by its id alone, however far the
//! corners stand from the rows shown.

use std::ops::{Range, RangeInclusive};

use keepdeck_vt::{RowId, RowStart};

use super::shown::RowSource;
use super::{FrameRow, TextPoint};

/// Where a text point stands at one width: the row of its line that holds
/// its cell, and its column on that row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Corner {
    row: RowId,
    col: u32,
}

impl Corner {
    /// `point` on `row`, the one that holds it in a view `width` wide.
    pub(crate) fn of(point: TextPoint, row: RowStart, width: usize) -> Self {
        Self {
            row: row.id,
            col: column(point, row.start, width),
        }
    }
}

/// The column of `point` on the row of its line that holds it and starts at
/// cell `start`: no farther than the row's end.
pub(crate) fn column(point: TextPoint, start: u32, width: usize) -> u32 {
    let width = u32::try_from(width).unwrap_or(u32::MAX);
    point.col.saturating_sub(start).min(width)
}

/// The rows and the columns between two corners.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Area {
    rows: RangeInclusive<RowId>,
    pub(super) cols: Range<u32>,
}

impl Area {
    pub(crate) fn between(a: Corner, b: Corner) -> Self {
        Self {
            rows: a.row.min(b.row)..=a.row.max(b.row),
            cols: a.col.min(b.col)..a.col.max(b.col),
        }
    }

    /// Whether it has no column.
    pub(crate) fn is_empty(&self) -> bool {
        self.cols.is_empty()
    }

    /// The cells of its line it takes of `row`, whose next one on the line
    /// starts at cell `end`, none for the line's last; none for a row out of
    /// it.
    pub(crate) fn cells(&self, row: RowStart, end: Option<u32>) -> Option<Range<u32>> {
        if !self.rows.contains(&row.id) {
            return None;
        }
        let cell = |col| row.start.saturating_add(col).min(end.unwrap_or(u32::MAX));
        Some(cell(self.cols.start)..cell(self.cols.end))
    }

    /// Which of `rows`, in order, it covers.
    pub(super) fn among(&self, rows: &[FrameRow]) -> Range<usize> {
        let from = rows.partition_point(|row| row.id < *self.rows.start());
        let to = rows.partition_point(|row| row.id <= *self.rows.end());
        from..to
    }
}

/// The one of `rows`, in order, that holds `point`, its line's last for a
/// cell past the line's end; none when that row is not among them.
pub(crate) fn row_holding(rows: &[RowSource<'_>], point: TextPoint) -> Option<RowStart> {
    let after = rows.partition_point(|row| {
        let start = TextPoint {
            line: row.id().line,
            col: row.start(),
        };
        start <= point
    });
    let row = &rows[after.checked_sub(1)?];
    let holds = row.id().line == point.line && row.end().is_none_or(|end| point.col < end);
    holds.then(|| RowStart {
        id: row.id(),
        start: row.start(),
    })
}
