//! The protected fresh history tail boundary.

use std::collections::BTreeSet;

use super::super::block::Block;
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
    /// Release the resident bytes of the already written body whose stable
    /// identity (`made`) is the one reported by `WindowFacts`, together
    /// with the geometry headers that can be compressed for it. `first` is
    /// the body's oldest held line as the facts report it: VT finds the
    /// record by that number, and applies the same release rules as
    /// [`WindowAction::Release`].
    ReleaseBody { made: u64, first: LineNo },
    /// Drop the held prefix through `through`, inclusive, after the policy
    /// explicitly chose a trim. VT never chooses a trim by itself.
    Trim { through: LineNo },
    /// The same, blocks a view shows included: as with lines past the
    /// history's limit, the owner has its views shown anew.
    TrimShown { through: LineNo },
    /// The same, whatever holds a block of it, as lines past the history's
    /// limit go: a read or a write out for one finds it gone when it is done.
    /// The owner has its views shown anew.
    Evict { through: LineNo },
    /// The same as [`WindowAction::Evict`], for a cleanup the person asked
    /// for: no line is lost to it, as what it drops was let go on purpose.
    Clear { through: LineNo },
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

/// The holds of one block that make `trim_prefix` defer when touched.
pub(super) struct TrimHolds {
    pub(super) shown: bool,
    pub(super) read: bool,
    pub(super) spill: bool,
}

impl TrimHolds {
    pub(super) fn blocks(&self) -> bool {
        self.shown || self.busy()
    }

    /// Whether a job out for the block holds it.
    pub(super) fn busy(&self) -> bool {
        self.read || self.spill
    }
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
        if let WindowAction::Trim { through }
        | WindowAction::TrimShown { through }
        | WindowAction::Evict { through }
        | WindowAction::Clear { through } = action
        {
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
            WindowAction::ReleaseBody { made, first } => {
                self.release_recorded_body(made, first, current)
            }
            WindowAction::Trim { through } => {
                self.trim_prefix(through, current, TrimHolds::blocks)
            }
            WindowAction::TrimShown { through } => {
                self.trim_prefix(through, current, TrimHolds::busy)
            }
            WindowAction::Evict { through } | WindowAction::Clear { through } => {
                self.trim_prefix(through, current, |_| false)
            }
        }
    }

    /// The exact `keep` number of newest held lines whose boundary matches
    /// `protected` for the store's spill selection. `None` when `protected`
    /// names no held block boundary.
    pub(crate) fn keep_for_protected_tail(&self, protected: ProtectedTail) -> Option<usize> {
        let first = match protected {
            ProtectedTail::Between { first: None } => return Some(0),
            ProtectedTail::Between {
                first: Some(first),
            }
            | ProtectedTail::Crossing { first } => first,
        };
        let mut before = 0usize;
        let mut found = false;
        for block in &self.blocks {
            if LineNo(block.number(block.front)) >= first {
                found = true;
                break;
            }
            before = before.saturating_add(block.end - block.front);
        }
        if !found {
            return None;
        }
        Some(self.lines.saturating_sub(before))
    }

    /// The written body `made` whose oldest held line is `first`, released
    /// as [`LineStore::release_recorded`] releases a record: the block
    /// holding `first` names the record, and its base and whole length bound
    /// the blocks its fragments are among. Every fragment there is checked
    /// before any changes, others' blocks between them passed over. Stale
    /// when no block holds `first`, or another's or one with no record does.
    /// O(log B + S), S the blocks within the record's numbers.
    fn release_recorded_body(
        &mut self,
        made: u64,
        first: LineNo,
        protected: ProtectedTail,
    ) -> WindowOutcome {
        let Some(block) = self.holding(first.0).map(|at| &self.blocks[at]) else {
            return WindowOutcome::Stale;
        };
        let reserve = block.recorded_reserve().filter(|_| block.made == made);
        let Some(reserve) = reserve else {
            return WindowOutcome::Stale;
        };
        let span = self.record_span(block.base, block.len());
        self.release_recorded_in(reserve, span, protected)
    }

    /// Drops the held prefix through `through`, unless a block of it is held
    /// as `holds` tells.
    fn trim_prefix(
        &mut self,
        through: LineNo,
        protected: ProtectedTail,
        holds: fn(&TrimHolds) -> bool,
    ) -> WindowOutcome {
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
        if self
            .clip_trim_barrier()
            .is_some_and(|barrier| through.0 >= barrier.0)
        {
            return WindowOutcome::Deferred;
        }

        for block in &self.blocks {
            if block.number(block.front) > through.0 {
                break;
            }
            if holds(&self.trim_holds(block)) {
                return WindowOutcome::Deferred;
            }
        }

        while self.first().is_some_and(|first| first <= through.0) {
            self.evict();
        }
        match self.trimmed_need() {
            Some(need) => WindowOutcome::AppliedNeed(need),
            None => WindowOutcome::Applied,
        }
    }

    /// The first clipped line whose removal would defer a trim, exclusive.
    pub(super) fn clip_trim_barrier(&self) -> Option<LineNo> {
        self.clip?;
        let last = self.blocks.back()?;
        Some(LineNo(last.number(last.end - 1)))
    }

    /// The holds that make a trim touching `block` defer.
    pub(super) fn trim_holds(&self, block: &Block) -> TrimHolds {
        TrimHolds {
            shown: shown(block, &self.windows),
            read: self.read.as_ref().is_some_and(|read| read.made() == block.made),
            spill: self
                .spill
                .as_ref()
                .is_some_and(|spill| spill.made() == block.made),
        }
    }
}

impl LineStore {
    /// Reports the oldest protected held line for `rows` displayed rows of
    /// history at `width`, using the standard line wrapping. Whole blocks
    /// are kept, so the block crossing the requested boundary is protected
    /// entirely, and a record's older fragments are kept with any of its
    /// protected fragments. Returns the `Need` of a record whose exact
    /// geometry is unavailable before changing the boundary, unless its
    /// block is yet to be laid out at the store's width (`surely_rows`).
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
            let block_rows = self.surely_rows(at, width)?;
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

    /// The rows of held block `at` at `width` that its lines surely take. A
    /// block laid out at another width than the store's and not counted at
    /// `width` is taken for a row a line, the least it can have: the tail
    /// then reaches further than it must, and waits for no record.
    fn surely_rows(&self, at: usize, width: usize) -> Result<u64, Need> {
        let block = &self.blocks[at];
        match self.exact_height(at, block, width) {
            Some(rows) => Ok(rows),
            None if block.laid != self.width => Ok((block.end - block.front) as u64),
            None => self.count_block(block, width),
        }
    }

    /// The earliest fragment of any record represented in the protected
    /// suffix from `first` onward, the walk back bounded by number: the
    /// records held from `first` on — and those a walk joins to them —
    /// start at their bases, so a block ending at or before the lowest of
    /// those holds none of them, and neither does any older one, as numbers
    /// rise. Other blocks between fragments do not stop the walk; joined,
    /// their bases lower the bound. Only a record's fragments share a serial
    /// (P4), so only recorded blocks are added to or looked up in the set:
    /// a walk with none to join ends before it starts.
    ///
    /// The bound is not seen to drop: a block joined has a base below it
    /// only when its record's numbers reach over the joining fragment while
    /// the joining record's reach over it, and each block held every number
    /// of its own when it was made, which two blocks never hold at once. The
    /// `min` stays as a guard, for a state no test shows.
    ///
    /// Cost: O(T + C) blocks, T from `first` on and C walked back, with
    /// O((Tr + Cr) log R) for the recorded ones among them and the R records
    /// they join; memory O(R + Cr). Ordinarily T is the protected tail's few
    /// blocks and C stops at its records' lowest base; at worst a chain of
    /// records reaching the oldest block makes it O(B log B).
    pub(super) fn record_fragment_start(&self, first: usize) -> usize {
        let mut first = first;
        let mut records = BTreeSet::new();
        let mut floor = u64::MAX;
        for block in self.blocks.range(first..) {
            if block.has_record() {
                records.insert(block.made);
            }
            floor = floor.min(block.base);
        }
        if records.is_empty() {
            return first;
        }
        let (mut pending, mut pending_floor) = (Vec::new(), u64::MAX);
        let mut at = first;
        while at > 0 {
            at -= 1;
            let block = &self.blocks[at];
            if block.end_number() <= floor {
                break;
            }
            pending_floor = pending_floor.min(block.base);
            if !block.has_record() {
                continue;
            }
            pending.push(block.made);
            if records.contains(&block.made) {
                records.extend(pending.drain(..));
                floor = floor.min(pending_floor);
                pending_floor = u64::MAX;
                first = at;
            }
        }
        first
    }

    /// The same by a pass over every block before `first`, whatever it
    /// holds, each block's serial joined when an older one shares one of
    /// those held from `first` on or joined: the reference
    /// [`LineStore::record_fragment_start`] is checked against. O(B log B).
    #[cfg(test)]
    pub(super) fn record_fragment_start_whole(&self, first: usize) -> usize {
        let mut first = first;
        let mut records: BTreeSet<u64> =
            self.blocks.iter().skip(first).map(|block| block.made).collect();
        let mut pending = Vec::new();
        let mut at = first;
        while at > 0 {
            at -= 1;
            let made = self.blocks[at].made;
            pending.push(made);
            if records.contains(&made) {
                records.extend(pending.drain(..));
                first = at;
            }
        }
        first
    }
}
