use std::sync::Arc;

use super::super::block::{Block, Body, Recorded};
use super::super::line::GeometryLine;
use super::super::pack::Packed;
use super::super::Descriptor;
use super::LineStore;

/// A caller-owned reservation for one spill.
///
/// The caller chooses `session`, `generation`, and `id`, and guarantees that
/// the `(session, generation)` pair is unique among live owners and that `id`
/// identifies the reservation within that pair. It must return the issued
/// [`SpillJob`] to the same emulator for cancellation; dropping a job does not
/// free its spill cell on its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reserve {
    /// Caller-assigned session identity, unique with `generation` among live owners.
    pub session: u64,
    /// Caller-assigned generation within the session.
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
    /// No record was accepted. When a matching receipt's block is gone or
    /// pending, its own stale reservation cell is freed; a foreign receipt
    /// leaves another owner's occupied cell untouched. A non-matching
    /// cancellation likewise leaves the cell untouched.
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
/// The caller must return the job to the same emulator for cancellation.
/// Dropping the job itself does not free the emulator's spill cell.
pub struct SpillJob {
    identity: Attempt,
    base: u64,
    geometry: Box<[GeometryLine]>,
    packed: Arc<Packed>,
}

/// A confirmed preparation for one spill job; only the matching emulator can
/// accept it.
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
        KeepBoundary::Before(boundary) => block.number(block.headers.len()) <= boundary,
    }
}

fn eligible_block(store: &LineStore, boundary: KeepBoundary) -> Option<&Block> {
    store.blocks.iter().find(|block| {
        matches!(block.body, Body::Packed(_))
            && block.record.is_none()
            && before_boundary(block, boundary)
    })
}

impl LineStore {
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
        let geometry: Box<[GeometryLine]> = block
            .headers
            .iter()
            .map(GeometryLine::from)
            .collect::<Vec<_>>()
            .into_boxed_slice();
        let packed = match &block.body {
            Body::Packed(packed) => Arc::clone(packed),
            _ => unreachable!("the selected block is packed"),
        };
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
        let Some(spill) = self.spill.as_ref() else {
            return Finished::Stale;
        };
        if spill.identity != identity {
            return Finished::Stale;
        }
        self.spill = None;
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
        if block.record.is_some()
            || recorded.reserve.id != recorded.descriptor.id
            || recorded.descriptor.base != block.base
            || usize::from(recorded.descriptor.lines) != block.headers.len()
            || !matches!(block.body, Body::Packed(_))
        {
            return Finished::Stale;
        }
        block.record = Some(recorded);
        Finished::Accepted
    }

    /// Cancels one spill job if it is still the one in the cell.
    pub(crate) fn cancel_spill(&mut self, job: SpillJob) -> Finished {
        if self
            .spill
            .as_ref()
            .is_some_and(|spill| spill.identity == job.identity)
        {
            self.spill = None;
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
