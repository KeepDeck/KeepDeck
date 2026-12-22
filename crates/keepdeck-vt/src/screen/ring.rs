//! The rows of one buffer — the open line above the screen, then the
//! screen — in one ring, and the scroll that moves them
//! (`BufferService.scroll`, `common/services/BufferService.ts`).

use std::collections::VecDeque;

use super::history::Leaving;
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

    /// The first line's rows, when it ends within the first `rows` ones and
    /// a row stands after it.
    pub(super) fn first_line_end(&self, rows: usize) -> Option<usize> {
        (1..=rows).find(|&row| !self.lines[row].wrapped())
    }

    /// How many lines its rows join into.
    pub(super) fn line_count(&self) -> usize {
        1 + self
            .lines
            .iter()
            .skip(1)
            .filter(|row| !row.wrapped())
            .count()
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
    /// One row up within the scroll region: the line feed, the index, the
    /// wrap and SU at the region's bottom. The main buffer's region at the
    /// top sends its first row above the screen, into the history, where
    /// the row after it still continues it; any other region's first row
    /// leaves. A blank row in `fill` opens after the region's bottom.
    pub(crate) fn scroll(&mut self, fill: &Cell, wrapped: bool) {
        let history = self.ring.history();
        if self.top == 0 && self.store.is_some() {
            let row = self.ring.blank(self.cols, fill, wrapped);
            self.put_in(history + self.bottom + 1, row);
            self.settle(Leaving::Output);
        } else {
            self.rotate_up(history + self.top, history + self.bottom, fill, wrapped);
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

    /// SU (`CSI Ps S`): `count` scrolls, each a line feed's at the region's
    /// bottom, no more than the region has rows; the cursor stays.
    pub(crate) fn scroll_up(&mut self, count: usize, fill: &Cell) {
        for _ in 0..count.min(self.bottom - self.top + 1) {
            self.scroll(fill, false);
        }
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
        let mut row = self.take_out(bottom);
        row.reset(self.cols, fill, false);
        self.put_in(at, row);
    }

    /// The line at `at` leaves and a blank in `fill`, continuing the row
    /// above when `wrapped`, comes in at `bottom`.
    pub(super) fn rotate_up(&mut self, at: usize, bottom: usize, fill: &Cell, wrapped: bool) {
        let mut row = self.take_out(at);
        row.reset(self.cols, fill, wrapped);
        self.put_in(bottom, row);
    }

    /// Takes ring row `at` out: the row that comes up into its place stands
    /// under another row.
    fn take_out(&mut self, at: usize) -> Row {
        let row = self.ring.lines.remove(at).unwrap_or_default();
        self.under_another(at);
        row
    }

    /// Puts `row` in at ring index `at`: the row it pushes down stands under
    /// it.
    fn put_in(&mut self, at: usize, row: Row) {
        self.ring.lines.insert(at, row);
        self.under_another(at + 1);
    }

    /// Ring row `at`, when there is one, stands under another row than the
    /// one it wrapped from, or under none: it no longer continues the row
    /// above, so no two lines join where a row was taken out or put in. The
    /// ring's first row moved up stands under the store's last line, or,
    /// with none held (the alternate buffer, an empty history), under no
    /// row: its line's head is gone, and it starts a line of its own.
    fn under_another(&mut self, at: usize) {
        if let Some(row) = self.ring.lines.get_mut(at) {
            row.set_wrapped(false);
        }
    }
}
