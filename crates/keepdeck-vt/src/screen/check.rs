//! The grid invariants of one buffer, which the fuzzing checks after every
//! step: what no sequence, resize or reset may break.

use super::Screen;
use crate::Row;

/// The most code points a cell's cluster holds (`print`'s cap).
const CLUSTER_CAP: usize = 32;

impl Screen {
    /// The first invariant this buffer breaks, or `Ok` when it keeps them
    /// all:
    /// 1. every held row has `cols` cells; `cols ≥ 2`, `rows ≥ 1`;
    /// 2. it holds its history and its screen, the history within its limit;
    /// 3. the cursor is on the screen, `x` at most `cols` (a pending wrap),
    ///    and so is the saved cursor's column;
    /// 4. the scroll region lies on the screen, at least two rows tall when
    ///    the screen has two;
    /// 5. a wide head is followed by its spacer in the same row, a spacer
    ///    follows a head, and no head stands in the last column;
    /// 6. no cluster holds more than the cap.
    pub(crate) fn check(&self) -> Result<(), String> {
        let (cols, rows) = (self.cols, self.rows());
        if cols < 2 || rows < 1 {
            return Err(format!("the screen is {cols}×{rows}"));
        }
        if self.held() < rows {
            return Err(format!("{} lines held for {rows} rows", self.held()));
        }
        if self.history() > self.ring.limit {
            return Err(format!(
                "{} lines of history over a limit of {}",
                self.history(),
                self.ring.limit
            ));
        }
        if self.y >= rows || self.x > cols {
            return Err(format!(
                "the cursor at ({}, {}) on {cols}×{rows}",
                self.x, self.y
            ));
        }
        if self.saved.x > cols {
            return Err(format!("the saved column {} past {cols}", self.saved.x));
        }
        if self.top > self.bottom || self.bottom >= rows || (rows >= 2 && self.top == self.bottom) {
            return Err(format!(
                "the region {}..={} on {rows} rows",
                self.top, self.bottom
            ));
        }
        for (index, row) in self.ring.lines.iter().enumerate() {
            check_row(row, cols).map_err(|broken| format!("held line {index}: {broken}"))?;
        }
        Ok(())
    }
}

fn check_row(row: &Row, cols: usize) -> Result<(), String> {
    let cells = row.cells();
    if cells.len() != cols {
        return Err(format!("{} cells for {cols} columns", cells.len()));
    }
    for (x, cell) in cells.iter().enumerate() {
        if cell.joined().len() >= CLUSTER_CAP {
            return Err(format!(
                "a cluster of {} code points at {x}",
                cell.cluster_len()
            ));
        }
        if cell.is_wide() && !cells.get(x + 1).is_some_and(|next| next.is_spacer()) {
            return Err(format!("a wide head at {x} without its spacer"));
        }
        if cell.is_spacer() && !(x > 0 && cells[x - 1].is_wide()) {
            return Err(format!("a spacer at {x} without its head"));
        }
        if cell.is_wide() && cell.is_spacer() {
            return Err(format!("a cell at {x} both head and spacer"));
        }
    }
    Ok(())
}
