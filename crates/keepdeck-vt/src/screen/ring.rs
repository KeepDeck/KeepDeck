//! The held lines of one buffer — its history, then its screen — in one
//! ring, and the scroll that moves them (`BufferService.scroll`,
//! `common/services/BufferService.ts`).

use std::collections::VecDeque;

use super::Screen;
use crate::{Cell, Row};

pub(crate) struct Ring {
    /// The history, oldest first, then the `rows` lines of the screen.
    pub(super) lines: VecDeque<Row>,
    pub(super) rows: usize,
    /// How many lines the history may hold.
    pub(super) limit: usize,
    /// The lines dropped off the top: the number of `lines[0]`.
    pub(super) evicted: u64,
    /// Whether lines that leave count in `evicted`: the main buffer's lines
    /// are numbered for good, the alternate buffer's are screen positions.
    pub(super) numbered: bool,
}

impl Ring {
    pub(super) fn new(cols: usize, rows: usize, limit: usize, numbered: bool) -> Self {
        let blank = Cell::default();
        Self {
            lines: (0..rows).map(|_| Row::new(cols, &blank, false)).collect(),
            rows,
            limit,
            evicted: 0,
            numbered,
        }
    }

    pub(super) fn history(&self) -> usize {
        self.lines.len() - self.rows
    }

    /// Whether the history is at its limit, so the next line in drops the
    /// oldest.
    pub(super) fn is_full(&self) -> bool {
        self.lines.len() >= self.limit + self.rows
    }

    /// The oldest `count` lines leave.
    pub(super) fn trim_front(&mut self, count: usize) {
        self.lines.drain(..count);
        self.count_evicted(count);
    }

    pub(super) fn count_evicted(&mut self, count: usize) {
        if self.numbered {
            self.evicted += count as u64;
        }
    }
}

impl Screen {
    /// One row up within the scroll region: the line feed, the index and the
    /// wrap at the region's bottom. A region at the top sends its first row
    /// into the history (or drops the oldest line when the history is full)
    /// and opens a blank row in `fill` after its bottom; any other region
    /// turns in place.
    pub(crate) fn scroll(&mut self, fill: &Cell, wrapped: bool) {
        let history = self.ring.history();
        let cols = self.cols;
        if self.top == 0 {
            let bottom = history + self.bottom;
            let full = self.ring.is_full();
            if bottom == self.ring.lines.len() - 1 && full {
                // The oldest line leaves and its row comes back as the blank.
                let mut row = self.ring.lines.pop_front().unwrap_or_default();
                row.reset(cols, fill, wrapped);
                self.ring.lines.push_back(row);
                self.ring.count_evicted(1);
            } else {
                self.ring
                    .lines
                    .insert(bottom + 1, Row::new(cols, fill, wrapped));
                if full {
                    self.ring.trim_front(1);
                }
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
    /// into the history and up; its new row and every row below the region
    /// take new numbers. Anywhere else the region's rows change in place.
    pub(super) fn mark_scrolled(&mut self) {
        if self.ring.numbered && self.top == 0 {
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
