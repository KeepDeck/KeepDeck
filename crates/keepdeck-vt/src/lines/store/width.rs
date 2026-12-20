//! Changing the width of held lines, with all needed bodies checked before
//! the width and row sums are committed.

use super::super::block::{count_line, Counted};
use super::{body, LineStore, Need};

impl LineStore {
    /// Lays every held line out at `width` from now on: only their rows are
    /// counted again. A missing body returns its need before width, rows or
    /// held-line counts change. Simple records keep completed counts in
    /// `Counted` while their forms are loaded one record at a time.
    pub(crate) fn set_width(&mut self, width: usize) -> Result<(), Need> {
        if width == self.width {
            return Ok(());
        }

        for block in &self.blocks {
            if block.has_units() {
                if let Some(need) = body::missing(&self.cache, block) {
                    return Err(need);
                }
            }
        }
        if let Some(need) = self.clip_need() {
            return Err(need);
        }

        for at in 0..self.blocks.len() {
            let block = &self.blocks[at];
            if block.simple_max_cells().is_none() || block.counted(width).is_some() {
                continue;
            }
            let rows = self.count_block(block, width)?;
            let block = &mut self.blocks[at];
            block.other = Some(Counted {
                width,
                front: block.front,
                end: block.end,
                rows,
            });
        }

        let mut prepared = Vec::new();
        for (at, block) in self.blocks.iter().enumerate() {
            if block.has_units() && block.source().is_err() {
                let bytes = body::peek(&self.cache, block)?;
                let view = bytes.view();
                let mut rows = Vec::with_capacity(block.end - block.front);
                for index in block.front..block.end {
                    let (_, shape) = block.line(&view, index);
                    rows.push(count_line(shape, shape.cells(), Some(&view), index, width));
                }
                prepared.push((at, rows));
            }
        }

        if self.clip.is_some() && !self.resolve_clip() {
            return Ok(());
        }

        let trimmed_made = self.trimmed.as_ref().map(|trimmed| trimmed.made);
        let mut total = 0u64;
        let Self {
            blocks,
            cache,
            trimmed,
            ..
        } = self;
        let mut prepared = prepared.into_iter().peekable();
        for (at, block) in blocks.iter_mut().enumerate() {
            if prepared.peek().is_some_and(|(index, _)| *index == at) {
                let (_, rows) = prepared.next().expect("prepared rows");
                total += block.set_recounted_rows(&rows, width);
            } else if block.simple_max_cells().is_some() {
                let rows = block
                    .counted(width)
                    .expect("simple rows were counted before commit");
                let was_trimmed = at == 0 && trimmed_made == Some(block.made);
                if was_trimmed {
                    block.other = None;
                } else {
                    block.other = Some(Counted {
                        width: block.laid,
                        front: block.front,
                        end: block.end,
                        rows: block.rows,
                    });
                }
                (block.laid, block.rows) = (width, rows);
                total += rows;
            } else {
                total += block.recount(width, cache)?;
            }
        }
        self.width = width;
        self.rows = total;
        self.stale = 0;
        *trimmed = None;
        Ok(())
    }

    /// Lays the newest held block out at the store's width, before its lines
    /// are taken back or cut at it: its rows and the store's change
    /// together. False, with nothing changed, when memory does not hold what
    /// that takes.
    pub(super) fn lay_last(&mut self) -> bool {
        let Self {
            blocks,
            cache,
            width,
            rows,
            stale,
            trimmed,
            trim_shifted,
            ..
        } = self;
        let alone = blocks.len() == 1;
        let Some(block) = blocks.back_mut() else {
            return false;
        };
        if block.laid == *width {
            return true;
        }
        let before = block.rows;
        let Ok(after) = block.recount(*width, cache) else {
            return false;
        };
        *rows = *rows - before + after;
        *stale -= 1;
        // The head's trimmed rows went with its old count.
        if alone && trimmed.take().is_some() {
            *trim_shifted = true;
        }
        true
    }
}
