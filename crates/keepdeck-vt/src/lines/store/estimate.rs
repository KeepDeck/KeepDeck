//! How tall the history is and how far down it a row stands, for a
//! scrollbar: from what memory holds at once. Nothing is read, unpacked or
//! counted for it, and no estimate enters the store's exact counts.

use std::ops::Range;

use super::super::block::Block;
use super::LineStore;
use crate::RowId;

impl LineStore {
    /// The rows above `top` and all the held rows, both at `width` and on
    /// one scale: a row further down never stands higher. A line not held
    /// stands where the next held one does.
    ///
    /// While every block is laid out at `width`, all the rows are the kept
    /// sum, and the blocks are passed from the nearer end to `top` alone:
    /// none for a row below the history. Otherwise each is passed once.
    pub(crate) fn extent(&self, top: RowId, width: usize) -> (u64, u64) {
        let line = top.line.0;
        let at = self
            .blocks
            .partition_point(|block| block.end_number() <= line);
        let sum = |blocks: Range<usize>| {
            blocks.fold(0u64, |rows, at| rows.saturating_add(self.height(at, width)))
        };
        let (before, held) = match self.laid_height(width) {
            Some(held) if at > self.blocks.len() / 2 => {
                (held.saturating_sub(sum(at..self.blocks.len())), held)
            }
            Some(held) => (sum(0..at), held),
            None => {
                let before = sum(0..at);
                (before, before.saturating_add(sum(at..self.blocks.len())))
            }
        };
        let above = before.saturating_add(self.rows_before(at, top, width));
        (above, held)
    }

    /// The held rows at `width`, when every block is laid out at it: their
    /// kept sum, but for the head's part of it while that still counts lines
    /// that left.
    fn laid_height(&self, width: usize) -> Option<u64> {
        if width != self.width || self.stale != 0 {
            return None;
        }
        let head = self.blocks.front().filter(|_| self.trimmed.is_some());
        Some(head.map_or(self.rows, |head| {
            (self.rows - head.rows).saturating_add(self.height(0, width))
        }))
    }

    /// Held block `at`'s height at `width`, estimated when it is not known.
    fn height(&self, at: usize, width: usize) -> u64 {
        let block = &self.blocks[at];
        self.exact_height(at, block, width)
            .unwrap_or_else(|| self.estimated_height(at, block, width))
    }

    /// The rows of block `at` above `top`: none when it does not hold its
    /// line.
    fn rows_before(&self, at: usize, top: RowId, width: usize) -> u64 {
        let holds = |block: &&Block| top.line.0 >= block.number(block.front);
        let Some(block) = self.blocks.get(at).filter(holds) else {
            return 0;
        };
        let index = (top.line.0 - block.base) as usize;
        // Exact rows of the lines fit only an exact height.
        self.exact_height(at, block, width)
            .and_then(|_| self.lines_held(block, width)?.offset(index, top.sub))
            .unwrap_or_else(|| share(block, self.height(at, width), index, top.sub))
    }

    /// The height of the lines held now, when it is known without a walk.
    pub(super) fn exact_height(&self, at: usize, block: &Block, width: usize) -> Option<u64> {
        if width == block.laid && self.trimmed_from(at).is_some() {
            return None;
        }
        block.known_rows(width)
    }

    /// The first line the head's rows still count, while those of its
    /// evicted lines are not subtracted yet.
    fn trimmed_from(&self, at: usize) -> Option<usize> {
        self.trimmed
            .filter(|_| at == 0)
            .map(|trimmed| trimmed.from)
    }

    /// Every line takes a row at any width, so only the rows past the first,
    /// its wraps, are scaled from the block's width to `width`.
    fn estimated_height(&self, at: usize, block: &Block, width: usize) -> u64 {
        let lines = (block.end - block.front) as u64;
        let rows = match self.trimmed_from(at) {
            Some(from) => scaled(block.rows, lines, (block.end - from) as u64),
            None => block.rows,
        };
        let width = width.max(1) as u64;
        let wraps = scaled(rows.saturating_sub(lines), block.laid as u64, width);
        let height = lines.saturating_add(wraps);
        match block.simple_max_cells() {
            // No line of the block is longer than this.
            Some(max_cells) => {
                height.min(lines.saturating_mul(u64::from(max_cells).div_ceil(width).max(1)))
            }
            None => height,
        }
    }
}

/// How far down a block `height` rows tall a row stands when its lines
/// share the height evenly. The row stays within its line's share.
fn share(block: &Block, height: u64, index: usize, sub: u32) -> u64 {
    let lines = (block.end - block.front) as u128;
    // At most `height`, as no more than `lines` are above.
    let above = |before: usize| (u128::from(height) * before as u128 / lines) as u64;
    let before = index - block.front;
    let start = above(before);
    let rows = above(before + 1) - start;
    start + u64::from(sub).min(rows.saturating_sub(1))
}

/// `value * by / of`, rounded.
fn scaled(value: u64, by: u64, of: u64) -> u64 {
    let of = u128::from(of.max(1));
    let scaled = (u128::from(value) * u128::from(by) + of / 2) / of;
    u64::try_from(scaled).unwrap_or(u64::MAX)
}
