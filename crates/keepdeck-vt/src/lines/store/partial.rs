//! Taking only the tail of the newest held line when a resize needs fewer
//! rows than that line has at the store's width.

use super::super::line::{layout, rows_at, LinePrefix, LineText, Shape};
use super::super::pack::Source;
use super::{LineStore, Pulled};

impl LineStore {
    /// Takes only the last `need` rows of the newest held line when it is
    /// taller at the store's width and the cut starts a whole item; replaces
    /// that line with its prefix under the same number and returns the tail
    /// as a new line after it. Invalid cuts and open blocks fall back to
    /// `pull`.
    pub(crate) fn split_last(&mut self, need: usize) -> Option<Pulled> {
        if need == 0 {
            return None;
        }
        let width = self.width;
        let (tail_rows, k, head_arrival) = {
            let Self { blocks, cache, .. } = self;
            let block = blocks.back()?;
            if block.end <= block.front {
                return None;
            }
            if matches!(block.source(), Source::Builder(_)) {
                return None;
            }
            let index = block.end - 1;
            let total_rows = block.rows(index) as usize;
            if need >= total_rows {
                return None;
            }
            let skip = u32::try_from(total_rows - need).ok()?;
            let arrival = block.arrival(index);
            let bytes = cache.take(block.made, block.source());
            let view = bytes.view();
            let (line, shape) = block.line(&view, index);
            let mut tail_rows = Vec::new();
            let mut starts = Vec::new();
            layout(
                line,
                LinePrefix::all(shape),
                view.palette(),
                width,
                skip,
                &mut tail_rows,
                &mut starts,
            );
            if tail_rows.len() != need || starts.is_empty() {
                return None;
            }
            let k = starts[0];
            let cells = shape.cells();
            if k == 0 || k >= cells {
                return None;
            }
            let text = LineText::new(line, LinePrefix::all(shape));
            if !text.clusters().any(|cluster| cluster.cells.start == k) {
                return None;
            }
            let head_arrival = capped_arrival(shape, line.layout, k, arrival);
            (tail_rows, k, head_arrival)
        };

        let mut source = self.blocks.pop_back()?;
        let index = source.end - 1;
        let number = source.number(index);
        let tail = Pulled {
            number: number + 1,
            rows: tail_rows,
            arrival: None,
        };
        self.push_stored(&source, index, number, k, head_arrival);
        let (removed_rows, removed_arrival) = source.drop_back();
        self.rows -= removed_rows;
        self.arrival -= u64::from(removed_arrival);
        self.lines -= 1;
        if source.front < source.end {
            let at = self.blocks.len() - 1;
            self.blocks.insert(at, source);
        } else {
            let made = source.made;
            self.cache.forget(made);
        }
        Some(tail)
    }
}

pub(super) fn capped_arrival(shape: Shape, layout: &[u8], end: u32, arrival: u32) -> u32 {
    if end < shape.cells() {
        arrival.min(rows_at(
            LinePrefix::new(shape, end),
            layout,
            usize::from(shape.width()),
        ))
    } else {
        arrival
    }
}
