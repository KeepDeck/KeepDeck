//! How tall the history is and how far down it a row stands, for a
//! scrollbar: from what memory holds at once. Nothing is read, unpacked or
//! counted for it, and no estimate enters the store's exact counts.

use super::super::block::Block;
use super::LineStore;
use crate::RowId;

impl LineStore {
    /// The rows above `top` and all the held rows, both at `width` and on
    /// one scale: a row further down never stands higher. A line not held
    /// stands where the next held one does.
    pub(crate) fn extent(&self, top: RowId, width: usize) -> (u64, u64) {
        let mut above = 0u64;
        let mut held = 0u64;
        for (at, block) in self.blocks.iter().enumerate() {
            let known = self.exact_height(at, block, width);
            let height = known.unwrap_or_else(|| self.estimated_height(at, block, width));
            if top.line.0 >= block.end_number() {
                above = above.saturating_add(height);
            } else if top.line.0 >= block.number(block.front) {
                let index = (top.line.0 - block.base) as usize;
                // Exact rows of the lines fit only an exact height.
                let offset = known
                    .and_then(|_| self.lines_held(block, width)?.offset(index, top.sub))
                    .unwrap_or_else(|| share(block, height, index, top.sub));
                above = above.saturating_add(offset);
            }
            held = held.saturating_add(height);
        }
        (above, held)
    }

    /// The height of the lines held now, when it is known without a walk.
    pub(super) fn exact_height(&self, at: usize, block: &Block, width: usize) -> Option<u64> {
        if width == self.width && self.trimmed_from(at).is_some() {
            return None;
        }
        self.known_rows(block, width)
    }

    /// The first line the head's rows still count, while those of its
    /// evicted lines are not subtracted yet.
    fn trimmed_from(&self, at: usize) -> Option<usize> {
        self.trimmed
            .filter(|_| at == 0)
            .map(|trimmed| trimmed.from)
    }

    /// Every line takes a row at any width, so only the rows past the first,
    /// its wraps, are scaled from the store's width to `width`.
    fn estimated_height(&self, at: usize, block: &Block, width: usize) -> u64 {
        let lines = (block.end - block.front) as u64;
        let rows = match self.trimmed_from(at) {
            Some(from) => scaled(block.rows, lines, (block.end - from) as u64),
            None => block.rows,
        };
        let width = width.max(1) as u64;
        let wraps = scaled(rows.saturating_sub(lines), self.width as u64, width);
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
