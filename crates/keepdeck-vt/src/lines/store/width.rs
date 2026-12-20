//! Laying the held blocks out at the store's width: all that memory lets be
//! at its change, each other one once a read brings what that takes.

use std::ops::Range;

use super::read::geometry_need;
use super::{body, LineStore, Need};

impl LineStore {
    /// Lays the held lines out at `width` from now on, whatever memory lacks:
    /// only their rows are counted again, and a block whose record that takes
    /// stays laid out as it was until the record is read. The need returned
    /// is the first such record's; the width stands all the same.
    pub(crate) fn set_width(&mut self, width: usize) -> Result<(), Need> {
        if width == self.width {
            return Ok(());
        }
        // A cut ends a row at the width it was made at, so it is written at
        // that one. Without its body it stands, and its block keeps the width.
        self.resolve_clip();
        self.width = width;
        self.stale = 0;
        let mut missing = Ok(());
        for at in 0..self.blocks.len() {
            if self.blocks[at].laid != width {
                self.stale += 1;
                missing = missing.and(self.lay(at));
            }
        }
        missing
    }

    /// Lays held block `at`, laid out at another width, out at the store's:
    /// its rows and the store's sums change together. Nothing changes when
    /// memory lacks what that takes, or the body to write a cut standing on
    /// it: a caller that may find one resolves it first.
    pub(super) fn lay(&mut self, at: usize) -> Result<(), Need> {
        if at + 1 == self.blocks.len() {
            if let Some(need) = self.clip_need() {
                return Err(need);
            }
        }
        let width = self.width;
        let block = &self.blocks[at];
        let simple = block.simple_max_cells().is_some();
        let before = block.rows;
        let trimmed = at == 0 && self.trimmed.is_some();
        let after = match block.known_rows(width).filter(|_| simple) {
            Some(rows) => {
                self.blocks[at].lay_sum(width, rows, !trimmed);
                rows
            }
            None => {
                // Forms read for a frame stay as fresh as they are.
                let lines = self.lines_from(
                    block,
                    width,
                    || {
                        let shapes = self.cache.peek_shapes(block.made);
                        shapes.ok_or_else(|| geometry_need(block))
                    },
                    || body::peek(&self.cache, block),
                )?;
                if simple {
                    let rows = lines.map(|(_, rows)| u64::from(rows)).sum();
                    self.blocks[at].lay_sum(width, rows, !trimmed);
                    rows
                } else {
                    let rows: Vec<u32> = lines.map(|(_, rows)| rows).collect();
                    self.blocks[at].lay_lines(width, &rows)
                }
            }
        };
        self.rows = self.rows - before + after;
        self.stale -= 1;
        // The head's trimmed rows went with its old count.
        if trimmed {
            self.trimmed = None;
            self.trim_shifted = true;
        }
        Ok(())
    }

    /// Lays the newest held block out at the store's width, before its lines
    /// are taken back or cut at it. False, with nothing changed, when memory
    /// does not hold what that takes.
    pub(super) fn lay_last(&mut self) -> bool {
        let Some(at) = self.blocks.len().checked_sub(1) else {
            return false;
        };
        self.blocks[at].laid == self.width || self.lay(at).is_ok()
    }

    /// Record `made`, whose lines are numbered `lines`, was read into memory:
    /// its fragments still held are laid out at the store's width, whatever
    /// it changed to meanwhile, and the owner is told that rows shifted. A
    /// cut standing on one is written first.
    pub(super) fn lay_record(&mut self, made: u64, lines: Range<u64>) {
        let before = self.stale;
        if before == 0 {
            return;
        }
        let width = self.width;
        let awaits = |block: &super::Block| block.made == made && block.laid != width;
        if self.blocks.back().is_some_and(awaits) {
            self.resolve_clip();
        }
        let mut at = self
            .blocks
            .partition_point(|block| block.end_number() <= lines.start);
        while let Some(block) = self.blocks.get(at) {
            if block.number(block.front) >= lines.end {
                break;
            }
            if awaits(block) {
                // Forms alone do not lay out a line with a unit: it waits for
                // the body still.
                let _ = self.lay(at);
            }
            at += 1;
        }
        if self.stale != before {
            self.trim_shifted = true;
        }
    }
}
