use std::sync::Arc;

use super::super::block::{Block, Recorded};
use super::super::line::GeometryLine;
use super::super::pack::Packed;
use super::super::Descriptor;
use super::LineStore;

/// A caller-owned reservation for one spill.
///
/// The caller chooses `session`, `generation`, and `id`. The
/// `(session, generation)` pair must stay unique among live owners and until
/// every late response from a closed owner is impossible; a late result of a
/// closed owner must not be redirected to a new owner. `id` must be unique
/// within that pair.
///
/// A spill attempt ends in one of two ways, not both: to cancel it, pass the
/// issued [`SpillJob`] to `cancel_spill` on the original emulator; to confirm
/// it, pass the [`Receipt`] prepared from that job to `finish_spill` on the
/// original emulator. A successful confirmation needs no cancellation, and
/// dropping the job alone does not free the spill cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reserve {
    /// Caller-assigned session identity; with `generation`, unique among live
    /// owners and until every late response from a closed owner is impossible.
    pub session: u64,
    /// Caller-assigned generation within the session; with `session`, unique
    /// among live owners and until every late response from a closed owner is
    /// impossible.
    pub generation: u64,
    /// Caller-assigned reservation id, unique within `(session, generation)`.
    pub id: u64,
}

/// How a spill job was ended on the history's side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Finished {
    /// The matching cancellation freed its reservation cell.
    Cancelled,
    /// The matching receipt was recorded on the held block.
    Accepted,
    /// No record was accepted. A receipt for the current attempt frees its
    /// spill cell when the block is unavailable (including pending) or its
    /// descriptor does not match. A non-matching receipt or cancellation
    /// leaves the occupied cell untouched.
    Stale,
}

/// The identity of one spill attempt.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Attempt {
    made: u64,
    attempt: u64,
    reserve: Reserve,
}

/// One packed block handed out for spilling.
///
/// To cancel its spill attempt, the caller must return the job to the same
/// emulator; cancellation is not required after its receipt is accepted.
/// Dropping the job itself does not free the emulator's spill cell.
pub struct SpillJob {
    identity: Attempt,
    base: u64,
    geometry: Box<[GeometryLine]>,
    packed: Arc<Packed>,
}

/// A confirmed preparation for one spill job.
///
/// The caller must return the receipt to the same emulator that issued its
/// job. The identity check against the spill cell is not a guarantee against
/// misrouting a receipt after reservation identifiers were reused.
pub struct Receipt {
    identity: Attempt,
    descriptor: Descriptor,
}

impl Receipt {
    pub(crate) fn new(job: &SpillJob, descriptor: Descriptor) -> Self {
        Self {
            identity: job.identity,
            descriptor,
        }
    }
}

impl SpillJob {
    pub fn reserve(&self) -> Reserve {
        self.identity.reserve
    }

    pub(crate) fn base(&self) -> u64 {
        self.base
    }

    pub(crate) fn geometry(&self) -> &[GeometryLine] {
        &self.geometry
    }

    pub(crate) fn bytes(&self) -> &[u8] {
        &self.packed.bytes
    }
}

pub(super) struct Spill {
    identity: Attempt,
}

#[cfg(test)]
impl Spill {
    pub(super) fn made(&self) -> u64 {
        self.identity.made
    }
}

#[derive(Clone, Copy)]
enum KeepBoundary {
    Closed,
    All,
    Before(u64),
}

fn keep_boundary(store: &LineStore, keep: usize) -> KeepBoundary {
    if keep >= store.lines {
        return KeepBoundary::Closed;
    }
    if keep == 0 {
        return KeepBoundary::All;
    }
    let mut skip = store.lines - keep;
    for block in &store.blocks {
        let held = block.end - block.front;
        if skip < held {
            return KeepBoundary::Before(block.number(block.front + skip));
        }
        skip -= held;
    }
    KeepBoundary::Closed
}

fn before_boundary(block: &Block, boundary: KeepBoundary) -> bool {
    match boundary {
        KeepBoundary::Closed => false,
        KeepBoundary::All => true,
        KeepBoundary::Before(boundary) => block.number(block.len()) <= boundary,
    }
}

fn eligible_block(store: &LineStore, boundary: KeepBoundary) -> Option<&Block> {
    store
        .blocks
        .iter()
        .find(|block| block.spillable() && before_boundary(block, boundary))
}

impl LineStore {
    fn claim(&mut self, identity: &Attempt) -> bool {
        if self
            .spill
            .as_ref()
            .is_some_and(|spill| spill.identity == *identity)
        {
            self.spill = None;
            true
        } else {
            false
        }
    }

    /// Takes one packed block for spilling, if the spill cell is free, no
    /// frame lines are pending, and the block lies fully before the newest
    /// `keep` held lines.
    pub(crate) fn take_spill_job(&mut self, reserve: Reserve, keep: usize) -> Option<SpillJob> {
        if self.pending.is_some() || self.spill.is_some() {
            return None;
        }
        let boundary = keep_boundary(self, keep);
        if matches!(boundary, KeepBoundary::Closed) {
            return None;
        }
        let block = eligible_block(self, boundary)?;
        let attempt = self.attempt.checked_add(1)?;
        let identity = Attempt {
            made: block.made,
            attempt,
            reserve,
        };
        let base = block.base;
        let (geometry, packed) = block.spill_parts()?;
        self.attempt = attempt;
        self.spill = Some(Spill { identity });
        Some(SpillJob {
            identity,
            base,
            geometry,
            packed,
        })
    }

    /// Finishes a confirmed spill, recording its descriptor on the matching
    /// held packed block.
    pub(crate) fn finish_spill(&mut self, receipt: Receipt) -> Finished {
        let Receipt {
            identity,
            descriptor,
        } = receipt;
        if !self.claim(&identity) {
            return Finished::Stale;
        }
        let Some(block) = self
            .blocks
            .iter_mut()
            .find(|block| block.made == identity.made)
        else {
            return Finished::Stale;
        };
        let recorded = Recorded {
            reserve: identity.reserve,
            descriptor,
        };
        if recorded.reserve.id != recorded.descriptor.id || !block.record(recorded) {
            return Finished::Stale;
        }
        Finished::Accepted
    }

    /// Cancels one spill job if it is still the one in the cell.
    pub(crate) fn cancel_spill(&mut self, job: SpillJob) -> Finished {
        if self.claim(&job.identity) {
            Finished::Cancelled
        } else {
            Finished::Stale
        }
    }
}

#[cfg(test)]
mod confirm_tests;
#[cfg(test)]
mod lifecycle_tests;
#[cfg(test)]
mod tests;
