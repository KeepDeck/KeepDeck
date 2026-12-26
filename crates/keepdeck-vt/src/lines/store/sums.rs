//! The held blocks' heights summed up, so that a scrollbar drawn at one width
//! again passes only the blocks that came since: they are summed before it is
//! drawn ([`LineStore::sum_heights`]), then `LineStore::extent` asks how many
//! rows stand above a block, and the answer takes a few blocks around it.
//!
//! A block between the oldest and the newest changes its height only when it is
//! laid out, counted or recorded, and the sums past it are dropped then
//! ([`LineStore::height_changed`]). The other two change with every line, and
//! are never summed.

use std::collections::VecDeque;
use std::ops::Range;

use super::LineStore;

/// The blocks from one sum kept to the next: 8 bytes for that many.
const STEP: u64 = 16;

/// The widths sums are kept for, the one summed at last first.
const WIDTHS: usize = 2;

/// The sums kept, and what their blocks are told by: a block's place among
/// all the store ever held, those that left from the oldest included.
#[derive(Debug, Default)]
pub(super) struct Kept {
    widths: Vec<Sums>,
    /// How many blocks left from the oldest: the place of the oldest held.
    left: u64,
}

/// The heights at one width of the blocks from some place on.
#[derive(Debug)]
struct Sums {
    width: usize,
    /// The sum before each place that [`STEP`] divides, from `first` on.
    marks: VecDeque<u64>,
    first: u64,
    /// The sum before place `to`, where it goes on.
    to: u64,
    rows: u64,
}

impl Kept {
    /// Every block left, or was taken at once.
    pub(super) fn clear(&mut self) {
        self.widths.clear();
    }

    /// The oldest block left.
    pub(super) fn oldest_left(&mut self) {
        self.left += 1;
    }

    /// Held block `at` and those after it are summed no more. The oldest never
    /// was.
    pub(super) fn cut(&mut self, at: usize) {
        if at == 0 {
            return;
        }
        let (place, from) = (self.left + at as u64, self.left + 1);
        for sums in &mut self.widths {
            sums.cut(place, from);
        }
    }

    /// The sums at `width` taken out to go on with, none of a block that left
    /// or is the oldest now.
    fn take(&mut self, width: usize) -> Sums {
        let from = self.left + 1;
        let at = self.widths.iter().position(|sums| sums.width == width);
        at.map_or_else(
            || Sums::new(width, from),
            |at| {
                let mut sums = self.widths.remove(at);
                sums.leave(from);
                sums
            },
        )
    }

    /// Those taken out are kept again, the ones summed at longest ago let go
    /// of for them.
    fn keep(&mut self, sums: Sums) {
        self.widths.truncate(WIDTHS - 1);
        self.widths.insert(0, sums);
    }

    /// The longest stretch summed at `width` between the oldest held block and
    /// held block `end`: its blocks, and their rows together.
    fn within(&self, end: usize, width: usize) -> Option<(Range<usize>, u64)> {
        let sums = self.widths.iter().find(|sums| sums.width == width)?;
        let from = (self.left + 1).next_multiple_of(STEP);
        let to = sums.to.min(self.left + end as u64) / STEP * STEP;
        (from < to).then(|| {
            let blocks = (from - self.left) as usize..(to - self.left) as usize;
            (blocks, sums.between(from, to))
        })
    }
}

impl Sums {
    fn new(width: usize, from: u64) -> Self {
        let mut sums = Self {
            width,
            marks: VecDeque::new(),
            first: from.next_multiple_of(STEP),
            to: from,
            rows: 0,
        };
        sums.mark();
        sums
    }

    /// The blocks before place `from` are summed no more.
    fn leave(&mut self, from: u64) {
        if self.to < from {
            *self = Self::new(self.width, from);
        }
        while self.first < from {
            self.marks.pop_front();
            self.first += STEP;
        }
    }

    /// The block at `place` is summed no more, nor any after it. `from` is the
    /// first that may be.
    fn cut(&mut self, place: u64, from: u64) {
        while self.to > place {
            self.marks.pop_back();
            match self.marks.back() {
                Some(&rows) => {
                    self.to = self.first + (self.marks.len() as u64 - 1) * STEP;
                    self.rows = rows;
                }
                None => {
                    *self = Self::new(self.width, from);
                    return;
                }
            }
        }
    }

    /// The block at the place the sum came to is `height` tall.
    fn add(&mut self, height: u64) {
        self.rows = self.rows.saturating_add(height);
        self.to += 1;
        self.mark();
    }

    fn mark(&mut self) {
        if self.to.is_multiple_of(STEP) {
            self.marks.push_back(self.rows);
        }
    }

    /// The rows between two places marked.
    fn between(&self, from: u64, to: u64) -> u64 {
        let before = |place: u64| self.marks[((place - self.first) / STEP) as usize];
        before(to).saturating_sub(before(from))
    }
}

impl LineStore {
    /// Held block `at` has another height from now on, or is the newest now.
    pub(super) fn height_changed(&mut self, at: usize) {
        self.sums.cut(at);
    }

    /// Sums the heights at `width` of the blocks not summed at it yet, unless
    /// all are few.
    pub(crate) fn sum_heights(&mut self, width: usize) {
        // The newest is not summed.
        let newest = self.blocks.len().saturating_sub(1) as u64;
        if newest <= 2 * STEP {
            return;
        }
        let mut sums = self.sums.take(width);
        let left = self.sums.left;
        while sums.to < left + newest {
            sums.add(self.height((sums.to - left) as usize, width));
        }
        self.sums.keep(sums);
    }

    /// The heights at `width` of the held blocks before `at` together, each as
    /// `height` tells it: asked of those not summed.
    pub(super) fn height_above(&self, at: usize, width: usize) -> u64 {
        let Some((summed, rows)) = self.sums.within(at, width) else {
            return self.heights(0..at, width);
        };
        self.heights(0..summed.start, width)
            .saturating_add(rows)
            .saturating_add(self.heights(summed.end..at, width))
    }

    /// The heights of the held blocks `blocks`, each asked for.
    fn heights(&self, blocks: Range<usize>, width: usize) -> u64 {
        blocks.fold(0, |rows, at| rows.saturating_add(self.height(at, width)))
    }

    /// Whether the sums kept tell what the blocks do, above each of them.
    #[cfg(test)]
    pub(super) fn check_sums(&self) -> Result<(), String> {
        for width in self.sums.widths.iter().map(|sums| sums.width) {
            let mut rows = 0;
            for at in 0..=self.blocks.len() {
                let above = self.height_above(at, width);
                if above != rows {
                    return Err(format!(
                        "{above} rows at {width} above block {at} for {rows}"
                    ));
                }
                if at < self.blocks.len() {
                    rows += self.height(at, width);
                }
            }
        }
        Ok(())
    }
}
