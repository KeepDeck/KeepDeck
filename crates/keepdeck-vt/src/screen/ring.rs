//! The rows of one buffer — the open line above the screen, then the
//! screen — in one ring, and the scroll that moves them
//! (`BufferService.scroll`, `common/services/BufferService.ts`).

use std::collections::VecDeque;

use super::Screen;
use crate::{Cell, Row};

pub(crate) struct Ring {
    /// The rows above the screen — the main buffer's open line, whose rest
    /// is on the screen, before it goes to the store — then the `rows` rows
    /// of the screen.
    pub(super) lines: VecDeque<Row>,
    pub(super) rows: usize,
    /// A row that went to the store, kept for the next scroll's new row.
    pub(super) spare: Option<Row>,
}

impl Ring {
    pub(super) fn new(cols: usize, rows: usize) -> Self {
        let blank = Cell::default();
        Self {
            lines: (0..rows).map(|_| Row::new(cols, &blank, false)).collect(),
            rows,
            spare: None,
        }
    }

    pub(super) fn history(&self) -> usize {
        self.lines.len() - self.rows
    }

    /// A new row of `cols` cells in `fill`: the spare one when there is one.
    fn blank(&mut self, cols: usize, fill: &Cell, wrapped: bool) -> Row {
        match self.spare.take() {
            Some(mut row) => {
                row.reset(cols, fill, wrapped);
                // A new row: no wrap of its own flipped.
                row.take_rewrapped();
                row
            }
            None => Row::new(cols, fill, wrapped),
        }
    }
}

impl Screen {
    /// One row up within the scroll region: the line feed, the index and the
    /// wrap at the region's bottom. A region at the top sends its first row
    /// above the screen — into the history on the main buffer, out on the
    /// alternate one — and opens a blank row in `fill` after its bottom; any
    /// other region turns in place.
    pub(crate) fn scroll(&mut self, fill: &Cell, wrapped: bool) {
        let history = self.ring.history();
        let cols = self.cols;
        if self.top == 0 {
            let bottom = history + self.bottom;
            if self.store.is_none() && bottom == self.ring.lines.len() - 1 {
                // The top row leaves and comes back as the blank.
                let mut row = self.ring.lines.pop_front().unwrap_or_default();
                row.reset(cols, fill, wrapped);
                self.ring.lines.push_back(row);
            } else {
                let row = self.ring.blank(cols, fill, wrapped);
                self.ring.lines.insert(bottom + 1, row);
                self.settle(&[]);
            }
        } else {
            let mut row = self
                .ring
                .lines
                .remove(history + self.top)
                .unwrap_or_default();
            row.reset(cols, fill, wrapped);
            self.ring.lines.insert(history + self.bottom, row);
        }
        self.mark_scrolled();
    }

    /// Marks the rows a scroll gave other content under their numbers. The
    /// main buffer's region at the top keeps the numbers of the rows it moves
    /// up; its new row and every row below the region take new places.
    /// Anywhere else the region's rows change in place.
    pub(super) fn mark_scrolled(&mut self) {
        if self.store.is_some() && self.top == 0 {
            self.mark_rows(self.bottom, self.rows() - 1);
        } else {
            self.mark_rows(self.top, self.bottom);
        }
    }

    /// Marks screen rows `from..=to` changed.
    pub(super) fn mark_rows(&mut self, from: usize, to: usize) {
        for y in from..=to {
            self.row_mut(y).mark();
        }
    }

    /// SU (`CSI Ps S`): the region's rows move up `count` times; nothing
    /// reaches the history, and the new rows at the bottom are in `fill`.
    pub(crate) fn scroll_up(&mut self, count: usize, fill: &Cell) {
        let count = count.min(self.bottom - self.top + 1);
        let history = self.ring.history();
        for _ in 0..count {
            let mut row = self
                .ring
                .lines
                .remove(history + self.top)
                .unwrap_or_default();
            row.reset(self.cols, fill, false);
            self.ring.lines.insert(history + self.bottom, row);
        }
        self.mark_rows(self.top, self.bottom);
    }

    /// SD (`CSI Ps T`): the region's rows move down `count` times; the new
    /// rows at the top are in the default attributes.
    pub(crate) fn scroll_down(&mut self, count: usize) {
        let count = count.min(self.bottom - self.top + 1);
        let history = self.ring.history();
        let blank = Cell::default();
        for _ in 0..count {
            self.rotate_down(history + self.top, history + self.bottom, &blank);
        }
        self.mark_rows(self.top, self.bottom);
    }

    /// The line at `bottom` leaves and a blank in `fill` comes in at `at`.
    pub(super) fn rotate_down(&mut self, at: usize, bottom: usize, fill: &Cell) {
        let mut row = self.ring.lines.remove(bottom).unwrap_or_default();
        row.reset(self.cols, fill, false);
        self.ring.lines.insert(at, row);
    }

    /// The line at `at` leaves and a blank in `fill` comes in at `bottom`.
    pub(super) fn rotate_up(&mut self, at: usize, bottom: usize, fill: &Cell) {
        let mut row = self.ring.lines.remove(at).unwrap_or_default();
        row.reset(self.cols, fill, false);
        self.ring.lines.insert(bottom, row);
    }
}
