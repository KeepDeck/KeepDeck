//! The history: lines that left the main screen, in blocks, numbered for
//! good, counted against the history limit by the rows they arrived in, and
//! laid out at the store's width when read.

use std::collections::VecDeque;
use std::ops::ControlFlow;

#[cfg(test)]
use super::block::BLOCK_LINES;
use super::block::{Block, Body};
use super::line::{layout, rows_at, LineText};
use super::reconcile::{reconcile, Fate};
use super::{LineNo, Toward};
use crate::Row;

pub(crate) struct LineStore {
    /// The held lines' blocks, oldest first; only the last may be open.
    blocks: VecDeque<Block>,
    /// How many rows the history may hold, counted at each line's arrival.
    limit: usize,
    /// The width lines are laid out at when read.
    width: usize,
    /// The held lines' rows at `width`.
    rows: u64,
    /// The held lines' rows at the widths they arrived at.
    arrival: u64,
    lines: usize,
    /// One past the highest number the store has held.
    high: u64,
    /// The limit dropped a line since it last rose: the history is full and
    /// older lines existed.
    cut: bool,
    /// The lines ED3 or RIS set aside until the frame closes.
    pending: Option<Pending>,
}

/// The history ED3 or RIS set aside: matched to the reprint when the frame
/// closes.
struct Pending {
    blocks: VecDeque<Block>,
    /// Every pending number is below it: the ring's first line's number
    /// when the history was set aside.
    end: u64,
    cut: bool,
}

/// A line taken back off the store's tail.
pub(crate) struct Pulled {
    pub(crate) number: u64,
    /// Its rows at the store's width.
    pub(crate) rows: Vec<Row>,
    pub(crate) arrival: u32,
}

/// What closing a frame did.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Closed {
    /// No lines were pending.
    Nothing,
    /// The reprint matched: the pending lines are the history again, and the
    /// ring's first line is numbered `next`; `changed` took new content.
    Matched { next: u64, changed: Vec<LineNo> },
    /// Nothing matched: the pending lines are gone, and the lines stored
    /// since keep their numbers.
    Unmatched,
}

impl LineStore {
    pub(crate) fn new(limit: usize, width: usize) -> Self {
        Self {
            blocks: VecDeque::new(),
            limit,
            width,
            rows: 0,
            arrival: 0,
            lines: 0,
            high: 0,
            cut: false,
            pending: None,
        }
    }

    pub(crate) fn limit(&self) -> usize {
        self.limit
    }

    /// A new limit: a lower one is applied by the caller's `fit`; a higher
    /// one keeps everything, and the history is no longer full.
    pub(crate) fn set_limit(&mut self, limit: usize) {
        if limit > self.limit {
            self.cut = false;
        }
        self.limit = limit;
    }

    /// The held lines' rows at the store's width.
    pub(crate) fn rows(&self) -> u64 {
        self.rows
    }

    /// The held lines' rows at the widths they arrived at.
    pub(crate) fn arrival(&self) -> u64 {
        self.arrival
    }

    pub(crate) fn lines(&self) -> usize {
        self.lines
    }

    /// The first held line's number.
    pub(crate) fn first(&self) -> Option<u64> {
        self.blocks.front().map(|block| block.number(block.front))
    }

    /// One past the highest number the store has held: a number no line had.
    pub(crate) fn high(&self) -> u64 {
        self.high
    }

    pub(crate) fn has_pending(&self) -> bool {
        self.pending.is_some()
    }

    /// Stores the logical line `rows` as line `number`, above every held one;
    /// it counts `arrival` rows against the limit (by default, its rows).
    pub(crate) fn push(&mut self, rows: &[Row], number: u64, arrival: Option<u32>) {
        self.high = self.high.max(number + 1);
        if !self.blocks.back().is_some_and(|block| block.takes(number)) {
            if let Some(last) = self.blocks.back_mut() {
                last.close();
            }
            self.blocks.push_back(Block::new(number));
        }
        let width = self.width;
        let block = self.blocks.back_mut().expect("a block takes the line");
        let Body::Open(builder) = &mut block.body else {
            unreachable!("the block that takes a line is open")
        };
        let mut header = builder.push(rows);
        let full = builder.is_full();
        header.arrival = arrival.unwrap_or(header.arrival);
        header.rows = if usize::from(header.width) == width {
            rows.len() as u32
        } else {
            let view = builder.view();
            rows_at(&header, view.line(block.end).layout, width)
        };
        block.headers.push(header);
        block.end += 1;
        block.rows += u64::from(header.rows);
        self.rows += u64::from(header.rows);
        self.arrival += u64::from(header.arrival);
        self.lines += 1;
        if full {
            block.close();
        }
    }

    /// Evicts the oldest lines while the history and `open` more rows are
    /// over the limit. Returns how many of the `open` rows must go too when
    /// no stored line is left.
    pub(crate) fn fit(&mut self, open: usize) -> usize {
        let limit = self.limit as u64;
        while self.arrival + open as u64 > limit && self.lines > 0 {
            self.evict();
        }
        let over = (self.arrival + open as u64).saturating_sub(limit) as usize;
        if over > 0 {
            self.cut = true;
        }
        over
    }

    /// Line `number`, longer than the limit, goes by: as if stored and
    /// evicted at once, with every held line before it.
    pub(crate) fn pass(&mut self, number: u64) {
        self.evict_all();
        self.high = self.high.max(number + 1);
        self.cut = true;
    }

    /// Whether line `number` is held.
    pub(crate) fn holds(&self, number: u64) -> bool {
        self.blocks
            .iter()
            .any(|block| number >= block.number(block.front) && number < block.end_number())
    }

    /// The oldest held line leaves, in O(1): its block with its last line.
    fn evict(&mut self) {
        let block = self.blocks.front_mut().expect("a held line");
        let header = block.headers[block.front];
        block.front += 1;
        block.rows -= u64::from(header.rows);
        self.rows -= u64::from(header.rows);
        self.arrival -= u64::from(header.arrival);
        self.lines -= 1;
        self.cut = true;
        if block.front == block.end {
            self.blocks.pop_front();
        }
    }

    /// Every held line leaves, as the limit drops them.
    pub(crate) fn evict_all(&mut self) {
        if self.lines > 0 {
            self.cut = true;
        }
        self.blocks.clear();
        (self.rows, self.arrival, self.lines) = (0, 0, 0);
    }

    /// Takes the newest held line back, laid out at the store's width.
    pub(crate) fn pull(&mut self) -> Option<Pulled> {
        let width = self.width;
        let block = self.blocks.back_mut()?;
        let index = block.end - 1;
        let header = block.headers[index];
        let mut rows = Vec::new();
        let view = block.view();
        layout(
            view.line(index),
            &header,
            view.palette(),
            width,
            &mut rows,
            &mut Vec::new(),
        );
        let number = block.number(index);
        block.end -= 1;
        block.rows -= u64::from(header.rows);
        block.trim_open();
        if block.front == block.end {
            self.blocks.pop_back();
        }
        self.rows -= u64::from(header.rows);
        self.arrival -= u64::from(header.arrival);
        self.lines -= 1;
        Some(Pulled {
            number,
            rows,
            arrival: header.arrival,
        })
    }

    /// Lays every held line out at `width` from now on: only their rows are
    /// counted again.
    pub(crate) fn set_width(&mut self, width: usize) {
        if width == self.width {
            return;
        }
        self.width = width;
        self.rows = 0;
        for block in &mut self.blocks {
            let view = block.body.view();
            let mut rows = 0;
            for index in block.front..block.end {
                let header = &mut block.headers[index];
                header.rows = rows_at(header, view.line(index).layout, width);
                rows += u64::from(header.rows);
            }
            block.rows = rows;
            self.rows += rows;
        }
    }

    // --- Reading ------------------------------------------------------------

    /// The block and line holding held row `row` (below `rows()`), and the
    /// row's place in its line.
    fn locate(&self, mut row: u64) -> (usize, usize, u32) {
        for (at, block) in self.blocks.iter().enumerate() {
            if row >= block.rows {
                row -= block.rows;
                continue;
            }
            let held = &block.headers[block.front..block.end];
            for (index, header) in (block.front..).zip(held) {
                let rows = u64::from(header.rows);
                if row < rows {
                    return (at, index, row as u32);
                }
                row -= rows;
            }
        }
        panic!("held row past the store's rows")
    }

    /// Line `index` of block `at` laid out at the store's width.
    fn layout(&self, at: usize, index: usize, rows: &mut Vec<Row>, starts: &mut Vec<u32>) {
        let block = &self.blocks[at];
        let view = block.view();
        layout(
            view.line(index),
            &block.headers[index],
            view.palette(),
            self.width,
            rows,
            starts,
        );
    }

    /// The held rows from `start` on, a line at a time: each line's number,
    /// its rows from the first asked and their first cells' offsets.
    pub(crate) fn rows_from(&self, start: u64) -> StoredRows<'_> {
        let (at, index, skip) = if start < self.rows {
            self.locate(start)
        } else {
            (self.blocks.len(), 0, 0)
        };
        StoredRows {
            store: self,
            at,
            index,
            skip,
        }
    }

    /// The index among the held rows of row `sub` of line `line` (its last
    /// row past them); the next held line's first row for a line not held,
    /// and `rows()` past the last.
    pub(crate) fn index_of(&self, line: u64, sub: u32) -> u64 {
        let mut before = 0;
        for block in &self.blocks {
            if line >= block.end_number() {
                before += block.rows;
                continue;
            }
            for index in block.front..block.end {
                let number = block.number(index);
                let rows = block.headers[index].rows;
                if number == line {
                    return before + u64::from(sub.min(rows - 1));
                }
                if number > line {
                    return before;
                }
                before += u64::from(rows);
            }
        }
        before
    }

    /// Visits the held lines from `from` (or the next held one that way)
    /// toward `toward`, until `visit` breaks; returns whether it did.
    pub(crate) fn scan(
        &self,
        from: u64,
        toward: Toward,
        visit: &mut dyn FnMut(LineNo, &LineText<'_>) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        let mut each = |block: &Block, index: usize| {
            let view = block.view();
            let text = LineText::new(view.line(index), &block.headers[index]);
            visit(LineNo(block.number(index)), &text)
        };
        match toward {
            Toward::Newer => {
                for block in &self.blocks {
                    let start = from.saturating_sub(block.base).max(block.front as u64);
                    for index in start as usize..block.end {
                        each(block, index)?;
                    }
                }
            }
            Toward::Older => {
                for block in self.blocks.iter().rev() {
                    let end = (from + 1).saturating_sub(block.base).min(block.end as u64);
                    for index in (block.front..end as usize).rev() {
                        each(block, index)?;
                    }
                }
            }
        }
        ControlFlow::Continue(())
    }

    // --- ED3, RIS and the frame's close ----------------------------------

    /// ED3 and RIS: the held lines are set aside as pending, every number
    /// below `end`; the store goes on empty. Nothing happens when it holds
    /// no line. Lines must not be pending already.
    pub(crate) fn set_aside(&mut self, end: u64) {
        debug_assert!(self.pending.is_none(), "one cycle at a time");
        if self.lines == 0 {
            return;
        }
        self.pending = Some(Pending {
            blocks: std::mem::take(&mut self.blocks),
            end,
            cut: self.cut,
        });
        (self.rows, self.arrival, self.lines, self.cut) = (0, 0, 0, false);
    }

    /// The frame closed: the lines stored since the history was set aside
    /// are matched to the pending ones (`reconcile`) and the result is the
    /// history. The caller applies the limit after.
    pub(crate) fn close_frame(&mut self, screen_rows: usize) -> Closed {
        let Some(pending) = self.pending.take() else {
            return Closed::Nothing;
        };
        let held = |blocks: &VecDeque<Block>| -> Vec<(usize, usize, u64)> {
            blocks
                .iter()
                .enumerate()
                .flat_map(|(at, block)| {
                    (block.front..block.end)
                        .map(move |index| (at, index, block.headers[index].hash))
                })
                .collect()
        };
        let old = held(&pending.blocks);
        let new = held(&self.blocks);
        let hashes =
            |lines: &[(usize, usize, u64)]| lines.iter().map(|line| line.2).collect::<Vec<_>>();
        let fates = reconcile(&hashes(&old), &hashes(&new), pending.cut, screen_rows);
        if !fates
            .iter()
            .any(|fate| matches!(fate, Fate::Same(_) | Fate::Changed(_)))
        {
            return Closed::Unmatched;
        }
        // What each pending line becomes: kept, or given an incoming line's
        // content.
        let mut named: Vec<Option<Option<usize>>> = vec![None; old.len()];
        for (i, fate) in fates.iter().enumerate() {
            match *fate {
                Fate::Same(p) => named[p] = Some(None),
                Fate::Changed(p) => named[p] = Some(Some(i)),
                Fate::Skipped | Fate::New => {}
            }
        }
        let cut = pending.cut || self.cut || fates.contains(&Fate::Skipped);
        let cycle = std::mem::take(&mut self.blocks);
        (self.rows, self.arrival, self.lines) = (0, 0, 0);
        let mut changed = Vec::new();
        let mut first = 0;
        for mut block in pending.blocks {
            let lines = first..first + (block.end - block.front);
            first = lines.end;
            let kept: Vec<usize> = lines.clone().filter(|&p| named[p].is_some()).collect();
            let (Some(&low), Some(&top)) = (kept.first(), kept.last()) else {
                continue;
            };
            if top - low + 1 == kept.len() && kept.iter().all(|&p| named[p] == Some(None)) {
                // One run, unchanged: the body stays.
                block.front += low - lines.start;
                block.end -= lines.end - 1 - top;
                block.trim_open();
                self.adopt(block);
                continue;
            }
            // Written again, each kept line laid out at its own width.
            for p in kept {
                let index = old[p].1;
                let number = block.number(index);
                let (rows, arrival) = match named[p] {
                    Some(Some(i)) => {
                        changed.push(LineNo(number));
                        own_rows(&cycle[new[i].0], new[i].1)
                    }
                    _ => own_rows(&block, index),
                };
                self.push(&rows, number, Some(arrival));
            }
        }
        let mut next = pending.end;
        for (i, fate) in fates.iter().enumerate() {
            if *fate == Fate::New {
                let (rows, arrival) = own_rows(&cycle[new[i].0], new[i].1);
                self.push(&rows, next, Some(arrival));
                next += 1;
            }
        }
        self.cut = cut;
        Closed::Matched { next, changed }
    }

    /// Takes `block`, a pending one, back as the newest held block.
    fn adopt(&mut self, mut block: Block) {
        if let Some(last) = self.blocks.back_mut() {
            last.close();
        }
        let headers = &block.headers[block.front..block.end];
        block.rows = headers.iter().map(|header| u64::from(header.rows)).sum();
        self.rows += block.rows;
        self.arrival += headers
            .iter()
            .map(|header| u64::from(header.arrival))
            .sum::<u64>();
        self.lines += headers.len();
        self.blocks.push_back(block);
    }

    /// The invariants the fuzzing checks: the sums agree with the lines,
    /// numbers rise, every block holds a line, no block holds more than a
    /// block's lines, and only the last is open.
    #[cfg(test)]
    pub(crate) fn check(&self) -> Result<(), String> {
        let (mut rows, mut arrival, mut lines) = (0, 0, 0);
        let mut next = None;
        for (at, block) in self.blocks.iter().enumerate() {
            if block.front >= block.end || block.end > block.headers.len() {
                return Err(format!(
                    "block {at} holds {}..{} of {}",
                    block.front,
                    block.end,
                    block.headers.len()
                ));
            }
            if block.headers.len() > BLOCK_LINES {
                return Err(format!("block {at} has {} lines", block.headers.len()));
            }
            if at + 1 < self.blocks.len() && matches!(block.body, Body::Open(_)) {
                return Err(format!("block {at} is open before the last"));
            }
            if next.is_some_and(|next| block.number(block.front) < next) {
                return Err(format!("block {at}'s numbers go back"));
            }
            next = Some(block.end_number());
            let headers = &block.headers[block.front..block.end];
            let block_rows: u64 = headers.iter().map(|header| u64::from(header.rows)).sum();
            if block_rows != block.rows {
                return Err(format!(
                    "block {at} counts {} rows of {block_rows}",
                    block.rows
                ));
            }
            rows += block_rows;
            arrival += headers
                .iter()
                .map(|header| u64::from(header.arrival))
                .sum::<u64>();
            lines += headers.len();
        }
        if (rows, arrival, lines) != (self.rows, self.arrival, self.lines) {
            return Err(format!(
                "the store counts {:?} for {:?}",
                (self.rows, self.arrival, self.lines),
                (rows, arrival, lines)
            ));
        }
        if let Some(last) = self.blocks.back().map(|block| block.end_number() - 1) {
            if last >= self.high {
                return Err(format!("line {last} at or past high {}", self.high));
            }
        }
        Ok(())
    }
}

/// Line `index` of `block` laid out at the width it was read at — the rows
/// it was stored from — and the rows it arrived in.
fn own_rows(block: &Block, index: usize) -> (Vec<Row>, u32) {
    let header = block.headers[index];
    let view = block.view();
    let mut rows = Vec::new();
    layout(
        view.line(index),
        &header,
        view.palette(),
        usize::from(header.width),
        &mut rows,
        &mut Vec::new(),
    );
    (rows, header.arrival)
}

/// The store's held rows from a start, one line at a time.
pub(crate) struct StoredRows<'a> {
    store: &'a LineStore,
    at: usize,
    index: usize,
    /// The rows of the next line to leave out.
    skip: u32,
}

impl StoredRows<'_> {
    /// The next line's number, its rows from the first asked, and each row's
    /// first cell's offset in the line, appended to `rows` and `starts`;
    /// `None` past the last.
    pub(crate) fn next_line(
        &mut self,
        rows: &mut Vec<Row>,
        starts: &mut Vec<u32>,
    ) -> Option<(u64, u32)> {
        let block = self.store.blocks.get(self.at)?;
        let (index, skip) = (self.index, std::mem::take(&mut self.skip));
        let (from_rows, from_starts) = (rows.len(), starts.len());
        self.store.layout(self.at, index, rows, starts);
        rows.drain(from_rows..from_rows + skip as usize);
        starts.drain(from_starts..from_starts + skip as usize);
        self.index += 1;
        if self.index >= block.end {
            self.at += 1;
            self.index = self
                .store
                .blocks
                .get(self.at)
                .map_or(0, |block| block.front);
        }
        Some((block.number(index), skip))
    }
}
