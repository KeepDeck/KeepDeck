//! Where a pointer is in the text of the frame drawn, told by that frame
//! alone: the history may have moved on, and nothing of it is read.

use super::drag_scroll;
use crate::domain::display::Drawn;
use crate::domain::frame::TextPoint;
use crate::domain::gesture::CssPoint;
use crate::domain::selection::{Unit, LINE_END};

/// A pointer's place in the text drawn. Only `cell` says that it is over the
/// text; the rest is the nearest there is, for a drag that goes on past it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    /// The row under it among the frame's: the first or the last one when it
    /// is above or below them.
    pub index: usize,
    /// The cell under it. None beside the grid, where the scrollbar's track
    /// is, outside the view, below the last row, and on the cells a wide
    /// character left empty as it went down to the next row: the line has
    /// none there. Past a line's end its empty cells are its own.
    pub cell: Option<TextPoint>,
    /// `cell`, and on the cells past the row's own its place were the row to
    /// go on: of the same cells in the line, as the next row's are. None
    /// beside the grid, outside the view and below the last row.
    pub spot: Option<TextPoint>,
    /// The boundary between cells nearest to it, in its row.
    pub point: TextPoint,
    /// The whole of its row in the line, the part a narrower view cuts off
    /// too.
    pub row: Unit,
    /// How far a drag there scrolls the view ([`drag_scroll`]).
    pub beyond: i32,
}

impl Place {
    /// The place of `at`, points from the view's corner, in `drawn`: a
    /// gliding frame as it was cut, at the cell and the size it was made for.
    /// None when no row was drawn, or the cell measures nothing.
    pub fn of(drawn: &Drawn, at: CssPoint) -> Option<Place> {
        let Drawn { frame, source } = drawn;
        let metrics = source.metrics?;
        let (cell_pt, row_pt) = (metrics.cell_pt()?, metrics.row_pt()?);
        let height = f64::from(source.rows) * row_pt;
        let y = at.y * metrics.scale + f64::from(frame.shift_px());
        let down = whole(y / f64::from(metrics.cell.height));
        let index = down.min(frame.rows.len().checked_sub(1)?);
        let row = &frame.rows[index];
        if row.cells.is_empty() {
            return None;
        }
        // The cells drawn that are the line's: those after them are no text,
        // and their count would reach into the next row's.
        let own = row.end.map_or(row.cells.len(), |end| {
            row.cells.len().min(end.saturating_sub(row.start) as usize)
        });
        let x = at.x / cell_pt;
        // xterm's `ceil((x + w/2) / w) - 1`, from the first column to past
        // the last.
        let mut nearest = whole((x + 0.5).ceil() - 1.0).min(own);
        // A wide character's tail is its head's.
        if nearest < own && row.tail_at(nearest) {
            nearest += 1;
        }
        let point = |col: u32| TextPoint {
            line: row.id.line,
            col,
        };
        let over = x >= 0.0
            && whole(x) < row.cells.len()
            && (0.0..height).contains(&at.y)
            && down == index;
        let spot = over.then(|| point(row.start + whole(x) as u32));
        Some(Place {
            index,
            cell: spot.filter(|_| whole(x) < own),
            spot,
            point: point(row.start + nearest as u32),
            row: Unit {
                start: point(row.start),
                end: point(row.end.unwrap_or(LINE_END)),
            },
            beyond: drag_scroll(at.y, height),
        })
    }

    /// The cell of its row whose word is under it, in a view `cols` wide: the
    /// one after the boundary, or the row's last where the next row starts
    /// there — but past the view's last column, which no word is under.
    pub(crate) fn word_cell(&self, cols: u32) -> u32 {
        let Unit { start, end } = self.row;
        let col = self.point.col;
        if col - start.col < cols {
            col.min(end.col.saturating_sub(1)).max(start.col)
        } else {
            col
        }
    }
}

/// `n` without its part; 0 below it, and for what is not a number.
fn whole(n: f64) -> usize {
    if n > 0.0 {
        n.floor() as usize
    } else {
        0
    }
}
