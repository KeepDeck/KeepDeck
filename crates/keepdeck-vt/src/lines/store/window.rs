//! The protected fresh history tail boundary.

use std::collections::BTreeSet;

use super::super::{LineNo, Need};
use super::{shown, LineStore, Reserve};

/// Where the protected fresh history tail begins for a requested number of
/// displayed history rows at a width.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProtectedTail {
    /// The requested rows end exactly at a boundary between blocks. Every
    /// held block from `first` toward newer lines is protected; `first` is
    /// `None` when no stored line is protected.
    Between { first: Option<LineNo> },
    /// The requested rows end inside a block. That block, every other
    /// fragment of its record, and every newer block are protected whole,
    /// starting at `first`.
    Crossing { first: LineNo },
}

impl ProtectedTail {
    /// The oldest protected held line, or `None` when none is protected.
    pub fn first(&self) -> Option<LineNo> {
        match *self {
            Self::Between { first } => first,
            Self::Crossing { first } => Some(first),
        }
    }

    /// Whether the requested rows fell inside a block that is protected
    /// whole.
    pub fn crosses_block(&self) -> bool {
        matches!(self, Self::Crossing { .. })
    }
}

/// One memory-window action chosen by the owner of the protected tail.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowAction {
    /// Release the resident bytes of `reserve`'s already written body and
    /// the geometry headers that can be compressed for it.
    Release { reserve: Reserve },
    /// Drop the held prefix through `through`, inclusive, after the policy
    /// explicitly chose a trim. VT never chooses a trim by itself.
    Trim { through: LineNo },
}

/// What applying a [`WindowAction`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowOutcome {
    /// The action changed memory as asked.
    Applied,
    /// The action changed memory as asked, and the remaining trimmed head
    /// needs this record's exact geometry before its height is exact. Do not
    /// repeat the applied trim; load the needed forms.
    AppliedNeed(Need),
    /// The action cannot run now; nothing changed. Retry only after a new
    /// event (a held job ends, the frame closes, geometry is prepared, or
    /// the width is settled).
    Deferred,
    /// The action no longer matches the held record, prefix or protected
    /// boundary; nothing changed.
    Stale,
}

impl LineStore {
    /// Applies one owner-chosen window action when `rows` displayed history
    /// rows still have the boundary `expected` at the store's own width.
    /// Rechecks all states before changing anything.
    pub(crate) fn apply_window(
        &mut self,
        action: WindowAction,
        rows: usize,
        expected: ProtectedTail,
    ) -> WindowOutcome {
        if self.pending.is_some() {
            return WindowOutcome::Deferred;
        }
        if let WindowAction::Trim { through } = action {
            if self.first().is_none_or(|first| first > through.0) {
                return WindowOutcome::Stale;
            }
        }
        let current = match self.protected_tail(self.width, rows) {
            Ok(current) => current,
            Err(_) => return WindowOutcome::Deferred,
        };
        if current != expected {
            return WindowOutcome::Stale;
        }
        match action {
            WindowAction::Release { reserve } => self.release_recorded(reserve, current),
            WindowAction::Trim { through } => self.trim_prefix(through, current),
        }
    }

    fn trim_prefix(&mut self, through: LineNo, protected: ProtectedTail) -> WindowOutcome {
        let Some(first) = self.first() else {
            return WindowOutcome::Stale;
        };
        if first > through.0 {
            return WindowOutcome::Stale;
        }
        if protected
            .first()
            .is_some_and(|protected_first| through.0 >= protected_first.0)
        {
            return WindowOutcome::Stale;
        }
        let clip_removed = self.clip.is_some()
            && self
                .blocks
                .back()
                .is_some_and(|block| block.number(block.end - 1) <= through.0);

        for block in &self.blocks {
            if block.number(block.front) > through.0 {
                break;
            }
            if shown(block, &self.windows) {
                return WindowOutcome::Deferred;
            }
            if self
                .spill
                .as_ref()
                .is_some_and(|spill| spill.made() == block.made)
                || self
                    .read
                    .as_ref()
                    .is_some_and(|read| read.made() == block.made)
            {
                return WindowOutcome::Deferred;
            }
        }
        if clip_removed {
            return WindowOutcome::Deferred;
        }

        while self.first().is_some_and(|first| first <= through.0) {
            self.evict();
        }
        match self.trimmed_need() {
            Some(need) => WindowOutcome::AppliedNeed(need),
            None => WindowOutcome::Applied,
        }
    }
}

impl LineStore {
    /// Reports the oldest protected held line for `rows` displayed rows of
    /// history at `width`, using the standard line wrapping. Whole blocks
    /// are kept, so the block crossing the requested boundary is protected
    /// entirely, and a record's older fragments are kept with any of its
    /// protected fragments. Returns the `Need` of a record whose exact
    /// geometry is unavailable before changing the boundary.
    pub(crate) fn protected_tail(
        &self,
        width: usize,
        rows: usize,
    ) -> Result<ProtectedTail, Need> {
        if rows == 0 {
            return Ok(ProtectedTail::Between { first: None });
        }
        let requested = u64::try_from(rows).unwrap_or(u64::MAX);
        let mut counted = 0u64;
        let mut selected = None;
        let mut crossing = false;
        for at in (0..self.blocks.len()).rev() {
            let block_rows = self.display_rows(at, width)?;
            let next = counted.saturating_add(block_rows);
            if next >= requested {
                selected = Some(at);
                crossing = next > requested;
                break;
            }
            counted = next;
        }
        let Some(first) = selected else {
            let first = self
                .blocks
                .front()
                .map(|block| LineNo(block.number(block.front)));
            return Ok(ProtectedTail::Between { first });
        };
        let first = self.record_fragment_start(first);
        let block = &self.blocks[first];
        let line = LineNo(block.number(block.front));
        if crossing {
            Ok(ProtectedTail::Crossing { first: line })
        } else {
            Ok(ProtectedTail::Between { first: Some(line) })
        }
    }

    /// The displayed rows of held block `at` at `width`, reading forms or
    /// body through the cache only when exact layout requires them. At the
    /// store's width, held rows are already exact for every block except a
    /// head whose trimmed rows are still deferred.
    fn display_rows(&self, at: usize, width: usize) -> Result<u64, Need> {
        let block = &self.blocks[at];
        if width == self.width {
            if at == 0
                && self
                    .trimmed
                    .as_ref()
                    .is_some_and(|trimmed| trimmed.made == block.made)
            {
                return self.count_block(block, width);
            }
            return Ok(block.rows);
        }
        if let Some(rows) = block.counted(width) {
            return Ok(rows);
        }
        if let Some(max_cells) = block.simple_max_cells() {
            if width >= max_cells as usize {
                return Ok((block.end - block.front) as u64);
            }
        }
        self.count_block(block, width)
    }

    /// The earliest fragment of any record represented in the protected
    /// suffix from `first` onward.
    fn record_fragment_start(&self, first: usize) -> usize {
        let mut first = first;
        let mut records: BTreeSet<u64> = self
            .blocks
            .iter()
            .skip(first)
            .map(|block| block.made)
            .collect();
        loop {
            let Some(earlier) = self
                .blocks
                .iter()
                .take(first)
                .position(|block| records.contains(&block.made))
            else {
                return first;
            };
            records.extend(
                self.blocks
                    .iter()
                    .skip(earlier)
                    .take(first - earlier)
                    .map(|block| block.made),
            );
            first = earlier;
        }
    }
}
