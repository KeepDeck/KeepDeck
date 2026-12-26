//! The exact height of the lines held below a fixed one, at any width,
//! counted a portion at a time from the newest of them to the oldest: the
//! oldest are the ones that leave meanwhile, so what is counted stays right.
//! The walk borrows nothing and knows its place by line numbers alone. It
//! stands while the lines below its end only leave from the oldest: a
//! resize, ED3 and RIS change them otherwise, and take a new walk. Once all
//! of them are counted, the row at an index among theirs is found from the
//! nearest mark after it. A top row given to the walk has its own index
//! found on the way: the rows from it to the walk's end stay as they are,
//! whatever leaves before it.

use super::{LineStore, Need, Seek, SeekFrom, SeekResult};
use crate::{LineNo, RowId};

/// The most marks a walk keeps, 16 bytes each.
const MARKS: usize = 4096;

/// The most work one portion does: one for a fragment whose rows are known,
/// however many lines it has, and one for each line of any other. A block
/// holds fewer lines.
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
    top: Option<Top>,
}

/// The row whose index the walk finds: the one that holds a cell of a line.
#[derive(Clone, Copy, Debug)]
struct Top {
    line: u64,
    cell: u32,
    /// The rows from it to the walk's end, itself too; none until the walk
    /// comes to it.
    rest: Option<u64>,
}

/// The held lines from `line` to the walk's end take `rows`.
#[derive(Clone, Copy, Debug)]
struct Mark {
    line: u64,
    rows: u64,
}

/// What a portion of the count came to.
pub(crate) enum HeightStep<'a> {
    /// Every line still held below the walk's end is counted.
    Done(CountedLines<'a>),
    /// More is left for another portion.
    Paused,
    /// The next fragment takes this record; it is not counted yet.
    Need(Need),
    /// The rows do not fit in the count.
    Overflow,
}

/// The lines below a walk's end, all counted. Only a finished count gives
/// it, and while it is borrowed none of them can leave.
pub(crate) struct CountedLines<'a> {
    store: &'a LineStore,
    walk: &'a HeightWalk,
}

/// What looking for a counted row came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum IndexedRow {
    Found(RowId),
    /// Load this record and go on from `resume`: the row looked for stays
    /// the same, whatever leaves meanwhile.
    Need { need: Need, resume: Seek },
    /// The row itself left.
    Lost,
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

    /// The top row's line and cell, if it is not found yet and its line is
    /// not before `first`.
    fn top_from(&self, first: u64) -> Option<(u64, u32)> {
        self.top
            .filter(|top| top.rest.is_none() && top.line >= first)
            .map(|top| (top.line, top.cell))
    }

    /// The top row is found, `rest` rows before the walk's end.
    fn found_top(&mut self, rest: u64) {
        if let Some(top) = &mut self.top {
            top.rest = Some(rest);
        }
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
    /// Lines stored from `until` on never enter the count. `top` is a line
    /// below `until` and a cell of it: the index of the row that holds it is
    /// found too ([`CountedLines::top`]).
    pub(crate) fn height_walk(
        &self,
        width: usize,
        until: LineNo,
        top: Option<(LineNo, u32)>,
    ) -> HeightWalk {
        let until = until.0;
        HeightWalk {
            width: width.max(1),
            until,
            from: until,
            rows: 0,
            marks: Vec::new(),
            every: self.fragments_below(until).div_ceil(MARKS).max(1),
            unmarked: 0,
            top: top.map(|(line, cell)| Top {
                line: line.0,
                cell,
                rest: None,
            }),
        }
    }

    /// Count the next portion: at most [`PORTION`] of work, and at most one
    /// fragment whose body is unpacked for it. At least one fragment is
    /// passed unless it needs a record. The store keeps the rows of each
    /// counted whole at a width other than its own ([`Self::keep_count`]), so
    /// another count at that width reads no record for them.
    /// The top row's fragment has its lines passed even if its rows are
    /// known, once in the whole count.
    pub(crate) fn count_height<'a>(&'a self, walk: &'a mut HeightWalk) -> HeightStep<'a> {
        walk.trim(self.first().unwrap_or(walk.until));
        let mut work = 0;
        let mut unpacked = false;
        let below = self.fragments_below(walk.from);
        for (at, block) in self.blocks.range(..below).enumerate().rev() {
            // The walk's end may fall inside the block that was open then.
            let end = (walk.from - block.base).min(block.end as u64) as usize;
            let first = block.number(block.front);
            let mut top = walk.top_from(first);
            if top.is_some_and(|(line, _)| line >= block.base + end as u64) {
                // Not held any more: the next held line stands in its place.
                walk.found_top(walk.rows);
                top = None;
            }
            let exact = (end == block.end)
                .then(|| self.exact_height(at, block, walk.width))
                .flatten();
            // The top needs its position within the block even if the total
            // is known. Counting it again must not invalidate later sums.
            let known = exact.filter(|_| top.is_none());
            let cost = known.map_or(end - block.front, |_| 1);
            if work > 0 && work + cost > PORTION {
                return HeightStep::Paused;
            }
            let (rows, above) = match known {
                Some(rows) => (rows, 0),
                None => {
                    // The top row may take the body where its block's rows
                    // do not.
                    if top.is_some() || self.lines_held(block, walk.width).is_none() {
                        if unpacked {
                            return HeightStep::Paused;
                        }
                        unpacked = true;
                    }
                    let counted = match top {
                        Some((line, cell)) => {
                            let index = (line - block.base) as usize;
                            self.count_around(block, end, (index, cell), walk.width)
                        }
                        None => self.count_to(block, end, walk.width).map(|rows| (rows, 0)),
                    };
                    match counted {
                        Ok(counted) => counted,
                        Err(need) => return HeightStep::Need(need),
                    }
                }
            };
            if exact.is_none() && end == block.end {
                self.keep_count(at, walk.width, rows);
            }
            let Some(rows) = walk.rows.checked_add(rows) else {
                return HeightStep::Overflow;
            };
            if top.is_some() {
                walk.found_top(rows - above);
            }
            walk.pass(first, rows);
            work += cost;
        }
        HeightStep::Done(CountedLines { store: self, walk })
    }

    /// The held lines of block `at` were counted at `width`: they take `rows`. A
    /// block keeps the count of one other width, the last. Not at the store's
    /// own, nor for a block still to be laid out at it, whose count may be of
    /// that one: laying it out tells the rows.
    fn keep_count(&self, at: usize, width: usize, rows: u64) {
        let block = &self.blocks[at];
        if width == self.width || block.laid != self.width {
            return;
        }
        block.keep_count(width, rows);
        self.sums.borrow_mut().cut(at);
    }

    /// The row `seek` looks for, or where a missing record stopped it.
    pub(crate) fn indexed_row(&self, seek: Seek) -> IndexedRow {
        match self.seek(seek) {
            // Stopped short by the first held row: the one looked for left.
            SeekResult::Reached { moved, .. } if moved != seek.by => IndexedRow::Lost,
            SeekResult::Reached { position, .. } => IndexedRow::Found(position),
            SeekResult::Need { need, resume } => IndexedRow::Need { need, resume },
            SeekResult::Lost | SeekResult::Empty => IndexedRow::Lost,
        }
    }

    /// How many fragments hold a line below `line`.
    fn fragments_below(&self, line: u64) -> usize {
        self.blocks
            .partition_point(|block| block.number(block.front) < line)
    }
}

impl CountedLines<'_> {
    pub(crate) fn rows(&self) -> u64 {
        self.walk.rows
    }

    /// The index from the oldest of the walk's top row, 0 once it left;
    /// none when the walk was given none.
    pub(crate) fn top(&self) -> Option<u64> {
        let rows = self.walk.rows;
        // Fewer rows are held than there were from it on, once it left.
        self.walk
            .top
            .map(|top| top.rest.map_or(0, |rest| rows.saturating_sub(rest)))
    }

    /// The width they are counted at.
    pub(crate) fn width(&self) -> usize {
        self.walk.width
    }

    /// The way to row `index` from the oldest, for `indexed_row`: from the
    /// nearest mark after it, so no more fragments are crossed than lie
    /// between two marks. None past the last row, or when the row is further
    /// from its mark than a seek can go.
    pub(crate) fn seek(&self, index: u64) -> Option<Seek> {
        let Self { store, walk } = self;
        // The rows from the one looked for to the walk's end, itself too.
        let rest = walk.rows.checked_sub(index).filter(|&rest| rest > 0)?;
        // The walk's end is a mark too, with no rows after it. Each mark
        // has more rows than the one before.
        let newer = walk.marks.partition_point(|mark| mark.rows < rest);
        let (line, rows) = newer
            .checked_sub(1)
            .map_or((walk.until, 0), |at| (walk.marks[at].line, walk.marks[at].rows));
        let at = store.fragments_below(line).checked_sub(1)?;
        // The last row held before the mark: the numbers may skip there, and
        // the block open at the walk's start may go on past it.
        let from = RowId {
            line: LineNo(line.min(store.blocks[at].end_number()) - 1),
            sub: u32::MAX,
        };
        let by = 0i64.checked_sub_unsigned(rest - rows - 1)?;
        Some(Seek::new(SeekFrom::Row(from), walk.width, by))
    }
}
