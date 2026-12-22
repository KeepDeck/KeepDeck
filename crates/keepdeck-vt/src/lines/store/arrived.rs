//! A held row known by its place among the rows its lines arrived in, found
//! at any width: the row that holds its first cell there. A line laid out
//! narrower or wider breaks elsewhere, but no row leaves its line.

use super::super::line::{rearrived, rearrived_simple};
use super::{body, Block, LineStore, Need};
use crate::{LineNo, RowId};

/// A line that counts another number of rows against the limit than it was
/// laid out in when it came: what it had counted before a taller screen took
/// it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Uneven {
    pub(crate) line: u64,
    pub(crate) rows: u32,
    pub(crate) counted: u32,
}

impl LineStore {
    /// The rows the held lines came in: what they count, but for the
    /// `uneven` ones, in the order of their numbers, that are held still.
    /// None when these are of other lines.
    pub(crate) fn arrived_rows(&self, uneven: &[Uneven]) -> Option<u64> {
        let gone = self.first().map_or(uneven.len(), |first| {
            uneven.partition_point(|line| line.line < first)
        });
        let (mut rows, mut counted) = (0, 0);
        for line in &uneven[gone..] {
            rows += u64::from(line.rows);
            counted += u64::from(line.counted);
        }
        self.arrival().checked_sub(counted)?.checked_add(rows)
    }

    /// The row at `width` with the first cell of arrival row `offset`,
    /// counted from the first row of the oldest held line not before
    /// `from`; none when the lines held took fewer. A line of the `uneven`,
    /// in the order of their numbers, came in the rows told there. It passes
    /// the lines between the two, and reads no body but the found line's.
    pub(crate) fn arrived_row(
        &self,
        from: LineNo,
        mut offset: u64,
        width: usize,
        uneven: &[Uneven],
    ) -> Result<Option<RowId>, Need> {
        let mut uneven = uneven.iter().peekable();
        let at = self
            .blocks
            .partition_point(|block| block.end_number() <= from.0);
        for block in self.blocks.range(at..) {
            let first = block.number(block.front).max(from.0) - block.base;
            for index in first as usize..block.end {
                let number = block.number(index);
                while uneven.next_if(|line| line.line < number).is_some() {}
                let rows = uneven
                    .next_if(|line| line.line == number)
                    .map_or_else(|| block.arrival(index), |line| line.rows);
                let rows = u64::from(rows);
                if offset < rows {
                    let sub = self.arrived_sub(block, index, offset as u32, width)?;
                    return Ok(sub.map(|sub| RowId {
                        line: LineNo(number),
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
        let prefix = self.prefix(block, index)?;
        if !prefix.has_unit() {
            return Ok(rearrived_simple(prefix, row, width));
        }
        let read = body::peek_block(&self.cache, block)?;
        let line = read.bytes.view().line(index);
        Ok(rearrived(line, prefix, row, width))
    }
}
