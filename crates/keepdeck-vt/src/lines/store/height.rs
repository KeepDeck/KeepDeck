//! The exact height of the lines held below a fixed one, at any width,
//! counted a portion at a time from the newest of them to the oldest: the
//! oldest are the ones that leave meanwhile, so what is counted stays right.
//! The walk borrows nothing and knows its place by line numbers alone. It
//! stands while the lines below its end only leave from the oldest: a
//! resize, ED3 and RIS change them otherwise, and take a new walk.

use super::{LineStore, Need};
use crate::LineNo;

/// The most marks a walk keeps, 16 bytes each.
const MARKS: usize = 4096;

/// The most lines one portion passes. A block holds fewer.
const PORTION: usize = 4096;

/// How far a height is counted, and the marks to go back to when lines
/// already counted leave.
#[derive(Debug)]
pub(crate) struct HeightWalk {
    width: usize,
    /// The lines are counted below this one.
    until: u64,
    /// The held lines from this one to `until` are counted.
    from: u64,
    /// Their rows.
    rows: u64,
    /// Places passed, the newest first.
    marks: Vec<Mark>,
    /// The fragments passed from one mark to the next, so that a walk over
    /// all of them keeps no more than [`MARKS`].
    every: usize,
    /// The fragments passed since the last mark.
    unmarked: usize,
}

/// The held lines from `line` to the walk's end take `rows`.
#[derive(Clone, Copy, Debug)]
struct Mark {
    line: u64,
    rows: u64,
}

/// What a portion of the count came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HeightStep {
    /// Every line still held below the walk's end is counted: their rows.
    Done(u64),
    /// More is left for another portion.
    Paused,
    /// The next fragment takes this record; it is not counted yet.
    Need(Need),
    /// The rows do not fit in the count.
    Overflow,
}

impl HeightWalk {
    /// The lines before `first` left. The rest of the count is kept from
    /// the oldest mark not among them, and the lines before that mark are
    /// counted again.
    fn trim(&mut self, first: u64) {
        if first <= self.from {
            return;
        }
        while self.marks.last().is_some_and(|mark| mark.line < first) {
            self.marks.pop();
        }
        (self.from, self.rows) = self
            .marks
            .last()
            .map_or((self.until, 0), |mark| (mark.line, mark.rows));
        self.unmarked = 0;
    }

    /// A whole fragment is counted, down to its first held line `from`:
    /// `rows` with those before it.
    fn pass(&mut self, from: u64, rows: u64) {
        (self.from, self.rows) = (from, rows);
        self.unmarked += 1;
        if self.unmarked >= self.every && self.marks.len() < MARKS {
            self.marks.push(Mark { line: from, rows });
            self.unmarked = 0;
        }
    }
}

impl LineStore {
    /// Begin counting the rows at `width` of the lines held below `until`.
    /// Lines stored from `until` on never enter the count.
    pub(crate) fn height_walk(&self, width: usize, until: LineNo) -> HeightWalk {
        let until = until.0;
        HeightWalk {
            width: width.max(1),
            until,
            from: until,
            rows: 0,
            marks: Vec::new(),
            every: self.fragments_below(until).div_ceil(MARKS).max(1),
            unmarked: 0,
        }
    }

    /// Count the next portion: at most [`PORTION`] lines, and at most one
    /// fragment whose body is unpacked for it. At least one fragment is
    /// passed unless it needs a record. The store keeps none of the count.
    pub(crate) fn count_height(&self, walk: &mut HeightWalk) -> HeightStep {
        walk.trim(self.first().unwrap_or(walk.until));
        let mut passed = 0;
        let mut unpacked = false;
        let below = self.fragments_below(walk.from);
        for (at, block) in self.blocks.range(..below).enumerate().rev() {
            // The walk's end may fall inside the block that was open then.
            let end = (walk.from - block.base).min(block.end as u64) as usize;
            let lines = end - block.front;
            if passed > 0 && passed + lines > PORTION {
                return HeightStep::Paused;
            }
            let known = (end == block.end)
                .then(|| self.exact_height(at, block, walk.width))
                .flatten();
            let rows = match known {
                Some(rows) => rows,
                None => {
                    if self.lines_held(block, walk.width).is_none() {
                        if unpacked {
                            return HeightStep::Paused;
                        }
                        unpacked = true;
                    }
                    match self.count_to(block, end, walk.width) {
                        Ok(rows) => rows,
                        Err(need) => return HeightStep::Need(need),
                    }
                }
            };
            let Some(rows) = walk.rows.checked_add(rows) else {
                return HeightStep::Overflow;
            };
            walk.pass(block.number(block.front), rows);
            passed += lines;
        }
        HeightStep::Done(walk.rows)
    }

    /// How many fragments hold a line below `line`.
    fn fragments_below(&self, line: u64) -> usize {
        self.blocks
            .partition_point(|block| block.number(block.front) < line)
    }
}
