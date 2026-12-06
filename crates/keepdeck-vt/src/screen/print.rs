//! Printing (xterm's `print`, `common/InputHandler.ts:507-646`), by grapheme
//! cluster as Ink counts them: where a cluster ends is UAX #29's, how many
//! columns it takes is string-width's (`crate::width`), and it is placed as
//! Ink's output grid places it.
//!
//! The join state is the span, in columns, of the last printed cluster, or 0
//! when nothing may join it; the caller keeps it between prints.

use super::Screen;
use crate::charset::Charset;
use crate::pen::Pen;
use crate::{width, Cell, CellFlags};

/// The most code points one cell's cluster holds; a further joiner is dropped.
const CLUSTER_CAP: usize = 32;

/// What a print reads besides the screen.
pub(crate) struct Print<'a> {
    pub(crate) pen: &'a Pen,
    /// DECAWM.
    pub(crate) wraparound: bool,
    /// IRM.
    pub(crate) insert: bool,
}

impl Print<'_> {
    /// A wide cluster's second cell.
    fn spacer(&self) -> Cell {
        let mut cell = self.pen.blank();
        cell.flags_mut().set(CellFlags::SPACER, true);
        cell
    }
}

impl Screen {
    /// Before a run of prints: a cursor on a wide cluster's spacer blanks
    /// the pair (xterm blanks the head).
    pub(crate) fn begin_print(&mut self, pen: &Pen) {
        let (x, y, cols) = (self.x, self.y, self.cols);
        if x == 0 || x > cols || !self.row(y).cells()[x - 1].is_wide() {
            return;
        }
        let blank = pen.blank();
        let cells = self.row_mut(y).cells_mut();
        cells[x - 1] = blank.clone();
        if x < cols {
            cells[x] = blank;
        }
    }

    /// Prints the code point `c`: it joins the last cluster when no cluster
    /// boundary falls before it, is dropped when it is a default-ignorable
    /// standing alone, and starts a new cluster otherwise.
    pub(crate) fn print(&mut self, c: char, print: &Print<'_>, join: &mut usize) {
        let cols = self.cols;
        if let Some((head, old)) = self.join_target(*join) {
            let (row, scratch) = self.cursor_row_and_scratch();
            let target = &row.cells()[head];
            if width::joins(scratch, target.cluster(), c) {
                if target.cluster_len() < CLUSTER_CAP {
                    let new = width::ink_width(scratch).clamp(1, cols);
                    self.extend(head, old, new, c, print, join);
                }
                return;
            }
        }
        if width::is_default_ignorable(c) {
            *join = 0;
            return;
        }
        let mut utf8 = [0; 4];
        let span = width::ink_width(c.encode_utf8(&mut utf8)).max(1);
        self.put(c, span, print, join);
    }

    /// Prints a run of printable ASCII bytes as `print` prints them one by
    /// one under `charset`, a row's part at a time: each byte is a cluster of
    /// one column. Under a charset that maps, or with DECAWM off, the run
    /// goes byte by byte.
    pub(crate) fn print_ascii(
        &mut self,
        run: &[u8],
        charset: Charset,
        print: &Print<'_>,
        join: &mut usize,
    ) {
        let Some((&first, mut rest)) = run.split_first() else {
            return;
        };
        if charset != Charset::Us || !print.wraparound {
            for &byte in run {
                self.print(charset.map(char::from(byte)), print, join);
            }
            return;
        }
        // Only a cluster whose last code point is not ASCII (a prepended
        // mark) can take an ASCII byte: the first byte asks. ASCII after
        // ASCII never joins.
        if self.ascii_may_join(*join) {
            self.print(char::from(first), print, join);
        } else {
            rest = run;
        }
        let cols = self.cols;
        let blank = print.pen.blank();
        while !rest.is_empty() {
            if self.x >= cols {
                self.wrap(print.pen);
                self.x = 0;
            }
            let (x, y) = (self.x, self.y);
            let (part, next) = rest.split_at(rest.len().min(cols - x));
            let row = self.row_mut(y);
            if print.insert {
                row.insert_cells(x, part.len(), &blank);
            }
            row.cut_pairs(x, x + part.len(), &blank);
            for (cell, &byte) in row.cells_mut()[x..].iter_mut().zip(part) {
                *cell = print.pen.cell(char::from(byte));
            }
            self.x = x + part.len();
            *join = 1;
            rest = next;
        }
    }

    /// Whether the cluster before the cursor may take an ASCII byte: it ends
    /// in a code point that is not ASCII.
    fn ascii_may_join(&mut self, join: usize) -> bool {
        self.join_target(join).is_some_and(|(head, _)| {
            let cell = &self.row(self.y).cells()[head];
            cell.cluster().last().is_some_and(|c| !c.is_ascii())
        })
    }

    /// The head of the cluster a code point may join, and the cluster's span:
    /// the cell before the cursor (the one before that when it is a wide
    /// cluster's spacer) after a span of 1 or 2, the cell `join` columns back
    /// after a wider one — when a cluster of that span stands there: a resize
    /// moves the cursor and keeps the join state. There is none at the
    /// line's start or on an empty cell.
    fn join_target(&mut self, join: usize) -> Option<(usize, usize)> {
        let (x, cols) = (self.x, self.cols);
        let (row, scratch) = self.cursor_row_and_scratch();
        let cells = row.cells();
        let (head, span) = match join {
            0 => return None,
            1 | 2 => {
                let mut head = x.checked_sub(1)?;
                if head > 0 && cells.get(head)?.is_spacer() {
                    head -= 1;
                }
                (head, cells.get(head)?.width().max(1))
            }
            _ => {
                let head = x.checked_sub(join)?;
                scratch.clear();
                scratch.extend(cells.get(head)?.cluster());
                if width::ink_width(scratch).clamp(1, cols) != join {
                    return None;
                }
                (head, join)
            }
        };
        cells
            .get(head)
            .filter(|cell| cell.has_content())
            .map(|_| (head, span))
    }

    /// The cluster at `head`, `old` columns wide, takes `c` and becomes `new`
    /// columns wide.
    fn extend(
        &mut self,
        head: usize,
        old: usize,
        new: usize,
        c: char,
        print: &Print<'_>,
        join: &mut usize,
    ) {
        let (y, cols) = (self.y, self.cols);
        let blank = print.pen.blank();
        if new > old && head + new > cols {
            if !print.wraparound {
                // It does not fit and cannot wrap: `c` goes.
                return;
            }
            // The cluster moves to the next row; the cells it leaves, to the
            // end of the row, are blanked in the pen.
            let row = self.row_mut(y);
            let mut cluster = row.cells()[head].clone();
            cluster.join(c);
            row.cut_pairs(head, cols, &blank);
            row.cells_mut()[head..].fill(blank.clone());
            self.wrap(print.pen);
            self.place(cluster, 0, new, print);
            self.x = new;
            *join = new;
            return;
        }
        let row = self.row_mut(y);
        if new > old {
            row.cut_pairs(head + old, head + new, &blank);
        }
        let cells = row.cells_mut();
        cells[head].join(c);
        cells[head].flags_mut().set(CellFlags::WIDE, new >= 2);
        if new > old {
            // Widening: the spacer, then padding.
            if old == 1 {
                cells[head + 1] = print.spacer();
            }
            cells[head + old.max(2)..head + new].fill(blank);
            self.x += new - old;
        } else if new < old {
            // Narrowing: the cells past the new span are blanked.
            cells[head + new..head + old].fill(blank);
            self.x = head + new;
        }
        *join = new;
    }

    /// Prints a new cluster of one code point, `span` columns wide.
    fn put(&mut self, c: char, span: usize, print: &Print<'_>, join: &mut usize) {
        let cols = self.cols;
        if self.x + span > cols {
            if print.wraparound {
                let (x, y) = (self.x, self.y);
                if x < cols {
                    let blank = print.pen.blank();
                    let row = self.row_mut(y);
                    row.cut_pairs(x, cols, &blank);
                    row.cells_mut()[x..].fill(blank);
                }
                self.wrap(print.pen);
                self.x = 0;
            } else {
                self.x = cols - 1;
                if span == 2 {
                    // A wide character does not fit the last column: it goes,
                    // and the join state says a wide one was printed.
                    *join = 2;
                    return;
                }
            }
        }
        let (x, y) = (self.x, self.y);
        if print.insert {
            self.row_mut(y).insert_cells(x, span, &print.pen.blank());
        }
        self.place(print.pen.cell(c), x, span, print);
        self.x = x + span;
        *join = span;
    }

    /// Writes the cluster `head` at column `x` of the cursor row, `span`
    /// columns wide: the head, its spacer, then padding.
    fn place(&mut self, mut head: Cell, x: usize, span: usize, print: &Print<'_>) {
        let blank = print.pen.blank();
        let y = self.y;
        let row = self.row_mut(y);
        row.cut_pairs(x, x + span, &blank);
        head.flags_mut().set(CellFlags::WIDE, span >= 2);
        let cells = row.cells_mut();
        cells[x] = head;
        if span >= 2 {
            cells[x + 1] = print.spacer();
            cells[x + 2..x + span].fill(blank);
        }
    }

    /// The wrap a print makes: the next row continues this one, the region
    /// scrolling at its bottom.
    fn wrap(&mut self, pen: &Pen) {
        self.y += 1;
        if self.y == self.bottom + 1 {
            self.y -= 1;
            self.scroll(&pen.erased(), true);
        } else {
            self.y = self.y.min(self.rows() - 1);
            let y = self.y;
            self.row_mut(y).set_wrapped(true);
        }
    }

    /// The cluster REP repeats: the one `join` columns before the cursor.
    pub(crate) fn preceding_cluster(&self, join: usize) -> Option<&Cell> {
        let head = self.x.checked_sub(join)?;
        self.row(self.y)
            .cells()
            .get(head)
            .filter(|cell| cell.has_content())
    }

    /// REP: prints `cluster` `count` times as one run. A count larger than
    /// can change anything is cut: once every row the repeats reach holds
    /// the same cells, a row more of them only scrolls (or rewrites the last
    /// row), which is counted rather than printed.
    pub(crate) fn repeat(
        &mut self,
        cluster: &[char],
        count: usize,
        print: &Print<'_>,
        join: &mut usize,
    ) {
        let Some(&first) = cluster.first() else {
            return;
        };
        // The columns one repeat takes: the cluster's own span, which the
        // join state names only while the cursor stands right after it (a
        // resize moves the cursor and keeps the join state).
        self.scratch.clear();
        self.scratch.extend(cluster);
        let span = width::ink_width(&self.scratch).clamp(1, self.cols);
        let per_row = self.cols / span;
        let enough = (self.ring.limit + self.rows() + 2).saturating_mul(per_row);
        let merges = width::joins(&mut self.scratch, cluster.iter().copied(), first);
        // Repeats that join each other fill one cluster up to its cap; past it
        // every code point is dropped.
        let printed = if merges {
            count.min(2 * CLUSTER_CAP)
        } else if !print.wraparound {
            count.min(per_row + 1)
        } else {
            count.min(enough)
        };
        self.begin_print(print.pen);
        let print_all = |screen: &mut Self, times: usize, join: &mut usize| {
            for _ in 0..times {
                for &c in cluster {
                    screen.print(c, print, join);
                }
            }
        };
        print_all(self, printed, join);
        if printed < count && !merges && print.wraparound {
            let rest = count - printed;
            self.count_rows(rest / per_row);
            print_all(self, rest % per_row, join);
        }
    }

    /// `rows` whole rows of repeats that change no cell: each is a scroll
    /// when the cursor is inside the region, a rewrite of its row otherwise.
    fn count_rows(&mut self, rows: usize) {
        if rows == 0 {
            return;
        }
        if (self.top..=self.bottom).contains(&self.y) {
            if self.top == 0 {
                // The history is full by now: each scroll evicts a line.
                self.ring.count_evicted(rows);
            }
            self.mark_scrolled();
        } else {
            let y = self.y;
            self.row_mut(y).mark();
        }
    }
}
