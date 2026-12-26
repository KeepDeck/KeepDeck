//! The history's part of a snapshot: what each block gives of a range.

use std::ops::Range;

use super::super::snapshot::{RecordedPart, SnapshotPart};
use super::{clipped_end, LineStore};

impl LineStore {
    /// Puts the held lines numbered in `lines` into `parts`, a part for each
    /// block that has some. No body is read: a record is named, a closed body
    /// shared, and the open block's lines in the range alone copied.
    pub(crate) fn snapshot(&self, lines: Range<u64>, parts: &mut Vec<SnapshotPart>) {
        let first = self
            .blocks
            .partition_point(|block| block.end_number() <= lines.start);
        for block in self.blocks.range(first..) {
            if block.number(block.front) >= lines.end {
                break;
            }
            let start = lines.start.saturating_sub(block.base).max(block.front as u64);
            let end = (lines.end - block.base).min(block.end as u64);
            if start >= end {
                break;
            }
            let places = start as usize..end as usize;
            let clip = clipped_end(self.clip, &self.blocks, block, places.end - 1);
            parts.push(match block.recorded() {
                Some(recorded) => {
                    SnapshotPart::Recorded(RecordedPart::new(recorded, places, clip))
                }
                None => SnapshotPart::Held(block.held_part(places, clip)),
            });
        }
    }
}
