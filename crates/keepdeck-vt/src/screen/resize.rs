//! A size change (xterm's `Buffer.resize`, `common/buffer/Buffer.ts:150-265`):
//! the height goes through the history, the width through the reflow (the
//! main buffer) or a cut (the alternate one). When the width changes without
//! growing the height, only a continuation chain into the ring comes back
//! before reflow, and a widening takes whole stored lines after it only for
//! the rows it lacks. When only the height grows, history rows are pulled
//! only as far as the taller screen returns them above the cursor; a mixed
//! resize keeps the old ring path, taking up to `rows` newest stored lines
//! before reflow and handling a wider reflow's shortage after it. When only
//! the height shrinks at the same width, no stored lines come back. The
//! lines above the screen go back to the store after: the tail of a stored
//! line that a taller screen took, unchanged since, into that line.

use super::Screen;
use crate::{Cell, Row};

impl Screen {
    /// Resizes to `cols` × `rows`, both already clamped.
    pub(crate) fn resize(&mut self, cols: usize, rows: usize) {
        let null = Cell::default();
        let (old_cols, old_rows) = (self.cols, self.rows());
        // A reprint settles before the lines move.
        self.close_frame();
        self.departed.forget_lines();
        if cols != old_cols {
            // The reflow may drop cells of a line: what it counted is given
            // back within the resize alone, by its number.
            self.taken.clear();
        }
        // The saved row as an index into the ring, so it moves with its line.
        let mut saved = self.history() + self.saved.row;
        let chain = cols != old_cols && rows <= old_rows;
        let widen = cols > old_cols && rows <= old_rows;
        let grow_height = cols == old_cols && rows > old_rows;
        let mut arrivals = if (cols == old_cols && rows < old_rows) || grow_height {
            Vec::new()
        } else {
            self.pull_back(rows, &mut saved, chain)
        };
        if cols > old_cols {
            for row in &mut self.ring.lines {
                row.resize(cols, &null);
            }
        }
        let mut ybase = self.history();
        let mut pulled = 0;
        // What the store can give back at once: a row whose record is on disk
        // stays there, and the screen takes an empty one.
        let store_rows = if grow_height {
            self.store
                .as_ref()
                .map_or(0, |store| store.tail_rows(rows - old_rows))
        } else {
            0
        };
        let mut height_need = 0;
        if rows > old_rows {
            for _ in old_rows..rows {
                let lines = self.ring.lines.len();
                if lines < rows + ybase {
                    if ybase > 0 && lines <= ybase + self.y + pulled + 1 {
                        // No line below the cursor: one comes back from the
                        // ring's history.
                        ybase -= 1;
                        pulled += 1;
                    } else if lines <= self.y + pulled + 1 && height_need < store_rows {
                        // One comes from the stored history, taken after the
                        // ring's rows.
                        height_need += 1;
                        pulled += 1;
                    } else {
                        self.ring.lines.push_back(Row::new(cols, &null, false));
                    }
                }
            }
        } else {
            for _ in rows..old_rows {
                let lines = self.ring.lines.len();
                if lines > rows + ybase {
                    if lines > ybase + self.y + 1 {
                        // A line below the cursor goes, whatever it holds.
                        self.ring.lines.pop_back();
                    } else {
                        // The top row goes into the history.
                        ybase += 1;
                    }
                }
            }
        }
        self.ring.rows = rows;
        let excess = self
            .ring
            .lines
            .len()
            .saturating_sub(self.ring_limit() + rows);
        if excess > 0 {
            self.ring.lines.drain(..excess);
            saved = saved.saturating_sub(excess);
        }
        self.x = self.x.min(cols - 1);
        self.y = self.y.min(rows - 1) + pulled;
        self.saved.x = self.saved.x.min(cols - 1);
        self.top = 0;
        self.bottom = rows - 1;
        let larger = if self.store.is_some() {
            self.reflow(old_cols, cols, rows, &mut saved)
        } else {
            Default::default()
        };
        let need = if grow_height {
            height_need
        } else {
            larger.need
        };
        let missing = if (widen || grow_height) && need > 0 {
            if let Some(store) = &mut self.store {
                // A record missing for the new width is asked for by whoever
                // reads its lines: the resize waits for none.
                let _ = store.set_width(cols);
            }
            let (pulled_arrivals, obtained) = self.pull_needed(need, &mut saved, grow_height);
            arrivals = pulled_arrivals;
            need.saturating_sub(obtained)
        } else {
            need
        };
        for _ in 0..missing {
            self.y = self.y.saturating_sub(1);
            if self.ring.lines.len() < rows {
                self.ring.lines.push_back(Row::new(cols, &null, false));
            }
        }
        // Rows pulled in front are already in `saved`; removed rows follow.
        saved = saved.saturating_sub(larger.removed);
        if cols < old_cols {
            for row in &mut self.ring.lines {
                row.resize(cols, &null);
            }
        }
        self.cols = cols;
        self.push_back(&arrivals, &mut saved);
        self.saved.row = saved.saturating_sub(self.history()).min(rows - 1);
    }

    /// How many rows the ring may hold above the screen while it resizes:
    /// the main buffer's history limit applies after, to whole lines.
    pub(super) fn ring_limit(&self) -> usize {
        if self.store.is_some() {
            usize::MAX / 4
        } else {
            0
        }
    }
}
