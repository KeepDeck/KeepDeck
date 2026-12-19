//! A held row known by its place among the rows its lines arrived in, found
//! at any width: the row that holds its first cell there. A line laid out
//! narrower or wider breaks elsewhere, but no row leaves its line.

use super::super::line::{rearrived, rearrived_simple, LinePrefix};
use super::read::geometry_need;
use super::{body, clipped_end, Block, LineStore, Need};
use crate::{LineNo, RowId};

impl LineStore {
    /// The row at `width` with the first cell of arrival row `offset`,
    /// counted from the first row of the oldest held line not before
    /// `from`; none when the lines held took fewer. It passes the lines
    /// between the two, and reads no body but the found line's.
    pub(crate) fn arrived_row(
        &self,
        from: LineNo,
        mut offset: u64,
        width: usize,
    ) -> Result<Option<RowId>, Need> {
        let at = self
            .blocks
            .partition_point(|block| block.end_number() <= from.0);
        for block in self.blocks.range(at..) {
            let first = block.number(block.front).max(from.0) - block.base;
            for index in first as usize..block.end {
                let rows = u64::from(block.arrival(index));
                if offset < rows {
                    let sub = self.arrived_sub(block, index, offset as u32, width)?;
                    return Ok(sub.map(|sub| RowId {
                        line: LineNo(block.number(index)),
                        sub,
                    }));
                }
                offset -= rows;
            }
        }
        Ok(None)
    }

    /// The same within line `index` of `block`.
    fn arrived_sub(
        &self,
        block: &Block,
        index: usize,
        row: u32,
        width: usize,
    ) -> Result<Option<u32>, Need> {
        if row == 0 {
            // A line starts with its first row at every width.
            return Ok(Some(0));
        }
        let shape = if block.simple_max_cells().is_some() {
            let shapes = self.cache.shapes(block.made);
            shapes.ok_or_else(|| geometry_need(block))?[index]
        } else {
            block.shape(index)
        };
        let end = clipped_end(self.clip, &self.blocks, block, index).unwrap_or(shape.cells());
        let prefix = LinePrefix::new(shape, end);
        if !shape.has_unit() {
            return Ok(rearrived_simple(prefix, row, width));
        }
        let read = body::peek_block(&self.cache, block)?;
        let line = read.bytes.view().line(index);
        Ok(rearrived(line, prefix, row, width))
    }
}
