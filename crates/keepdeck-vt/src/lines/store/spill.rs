use std::sync::Arc;

use super::super::block::{Block, Recorded};
use super::super::block::count_line;
use super::super::line::{GeometryLine, Shape};
use super::super::pack::Packed;
use super::super::Descriptor;
use super::LineStore;
use crate::record::{Error, ReadDone};

/// A caller-owned reservation for one spill.
///
/// The caller chooses `session`, `generation`, and `id`. The
/// `(session, generation)` pair must stay unique among live owners and until
/// every late response from a closed owner is impossible; a late result of a
/// closed owner must not be redirected to a new owner. `id` must be unique
/// within that pair.
///
/// A spill attempt ends in one of three ways, not more than one: to cancel
/// it, pass the issued [`SpillJob`] to `cancel_spill` on the original
/// emulator; to confirm it, pass the [`Receipt`] prepared from that job to
/// `finish_spill` on the original emulator; or, when `prepare_spill` rejects
/// the immutable job data, pass its [`Refusal`] to `refuse_spill` on the
/// original emulator. A successful confirmation needs no cancellation, and
/// dropping the job alone does not free the spill cell. Use cancellation for
/// an I/O error after preparation.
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

/// How a job was ended on the history's side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Finished {
    /// The matching cancellation freed its reservation cell.
    Cancelled,
    /// The matching receipt was recorded on the held block.
    Accepted,
    /// The matching refusal marked a packed block as not spillable.
    Refused,
    /// The matching verified read body was installed into the cache.
    Installed,
    /// The attempt ended without accepting a record, refusal or read. A receipt
    /// for the current attempt frees its spill cell when the block is
    /// unavailable (including pending) or its descriptor does not match; a
    /// refusal for the current attempt frees it when the block is not an
    /// unrecorded packed block. A matching read frees its cell and installs
    /// only for the still-held recorded block. A non-matching receipt,
    /// refusal, cancellation or read leaves the occupied cell untouched.
    Stale,
}

/// The identity of one spill attempt.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Attempt {
    made: u64,
    attempt: u64,
    reserve: Reserve,
}

impl Attempt {
    fn is_on(&self, made: u64, reserve: Reserve) -> bool {
        self.made == made && self.reserve == reserve
    }
}

/// One accepted record handed out to be read.
///
/// The caller must return this job to [`cancel_read`](crate::VtEmulator::cancel_read)
/// on the original emulator to free the read cell. Dropping the job or a copy
/// of it does not free the cell. The reservation must stay unique among live
/// owners until every late response from a closed owner is impossible; a
/// late cancellation can only clear its own attempt.
#[derive(Clone, Copy)]
pub struct ReadJob {
    identity: Attempt,
    descriptor: Descriptor,
}

impl ReadJob {
    /// The reservation this read attempt was issued for.
    pub fn reserve(&self) -> Reserve {
        self.identity.reserve
    }

    /// The accepted record's descriptor.
    pub fn descriptor(&self) -> Descriptor {
        self.descriptor
    }
}

/// One packed block handed out for spilling.
///
/// To cancel its spill attempt, the caller must return the job to the same
/// emulator; cancellation is not required after its receipt is accepted or
/// its job is refused. Dropping the job itself does not free the emulator's
/// spill cell.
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

/// A permanent refusal to prepare one spill job.
///
/// This is returned when the pure preparation of the immutable job data
/// fails; the same job and data cannot be prepared later. Pass it to
/// `refuse_spill` on the original emulator. An I/O failure after successful
/// preparation is not a refusal: cancel the job so the block may be issued
/// again.
pub struct Refusal {
    identity: Attempt,
    error: Error,
}

impl Refusal {
    pub(crate) fn new(job: &SpillJob, error: Error) -> Self {
        Self {
            identity: job.identity,
            error,
        }
    }

    /// The preparation error behind this refusal.
    pub fn error(&self) -> Error {
        self.error
    }
}

impl std::fmt::Debug for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Refusal")
            .field("error", &self.error)
            .finish()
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

impl Spill {
    pub(super) fn is_on(&self, made: u64, reserve: Reserve) -> bool {
        self.identity.is_on(made, reserve)
    }
}

pub(super) struct Read {
    identity: Attempt,
}

impl Read {
    pub(super) fn is_on(&self, made: u64, reserve: Reserve) -> bool {
        self.identity.is_on(made, reserve)
    }
}

#[cfg(test)]
impl Spill {
    pub(super) fn made(&self) -> u64 {
        self.identity.made
    }
}

#[derive(Clone, Copy)]
pub(super) enum KeepBoundary {
    Closed,
    All,
    Before(u64),
}

pub(super) fn keep_boundary(store: &LineStore, keep: usize) -> KeepBoundary {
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

fn next_attempt(counter: &mut u64, made: u64, reserve: Reserve) -> Option<Attempt> {
    let attempt = counter.checked_add(1)?;
    *counter = attempt;
    Some(Attempt {
        made,
        attempt,
        reserve,
    })
}

fn claim_identity<T>(
    cell: &mut Option<T>,
    identity: Attempt,
    held: impl FnOnce(&T) -> Attempt,
) -> bool {
    if cell.as_ref().is_some_and(|value| held(value) == identity) {
        *cell = None;
        true
    } else {
        false
    }
}

impl LineStore {
    fn claim(&mut self, identity: &Attempt) -> bool {
        claim_identity(&mut self.spill, *identity, |spill| spill.identity)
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
        let made = block.made;
        let base = block.base;
        let (geometry, packed) = block.spill_parts()?;
        let identity = next_attempt(&mut self.attempt, made, reserve)?;
        self.spill = Some(Spill { identity });
        Some(SpillJob {
            identity,
            base,
            geometry,
            packed,
        })
    }

    /// Takes one accepted record to read if the read cell is free, no frame
    /// is pending and some held fragment carries a record matching `reserve`.
    pub(crate) fn take_read_job(&mut self, reserve: Reserve) -> Option<ReadJob> {
        if self.pending.is_some() || self.read.is_some() {
            return None;
        }
        let (made, descriptor) = self.blocks.iter().find_map(|block| {
            block
                .recorded_descriptor(reserve)
                .map(|descriptor| (block.made, descriptor))
        })?;
        let identity = next_attempt(&mut self.attempt, made, reserve)?;
        self.read = Some(Read { identity });
        Some(ReadJob {
            identity,
            descriptor,
        })
    }

    /// Cancels the read attempt if `job` is still the one in the read cell.
    pub(crate) fn cancel_read(&mut self, job: ReadJob) -> bool {
        claim_identity(&mut self.read, job.identity, |read| read.identity)
    }

    /// Installs one verified read body if `done` matches the occupied read
    /// attempt and its record is still held.
    pub(crate) fn finish_read(&mut self, done: ReadDone) -> Finished {
        let (job, id, base, body, geometry) = done.into_verified();
        let identity = job.identity;
        if !claim_identity(&mut self.read, identity, |read| read.identity) {
            return Finished::Stale;
        }
        let descriptor = job.descriptor();
        let recorded = Recorded {
            reserve: identity.reserve,
            descriptor,
        };
        if id != descriptor.id
            || base != descriptor.base
            || !self
                .blocks
                .iter()
                .any(|block| block.holds_recorded(identity.made, recorded))
        {
            return Finished::Stale;
        }
        let shapes = geometry
            .lines()
            .iter()
            .copied()
            .map(Shape::from)
            .collect::<Box<[Shape]>>();
        if self
            .trimmed
            .as_ref()
            .is_some_and(|trimmed| trimmed.made == identity.made)
        {
            let width = self.width;
            let mut resolved = 0u64;
            if let Some(head) = self.blocks.front_mut() {
                if let Some(trimmed) = self.trimmed {
                    if head.made == trimmed.made && head.simple_max_cells().is_some() {
                        for index in trimmed.from..head.front {
                            let shape = shapes[index];
                            resolved += u64::from(count_line(
                                shape,
                                shape.cells(),
                                None,
                                index,
                                width,
                            ));
                        }
                        head.rows -= resolved;
                    }
                }
            }
            if resolved > 0 {
                self.rows -= resolved;
            }
            self.trimmed = None;
        }
        self.cache.protect(identity.made, body, shapes);
        Finished::Installed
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

    /// Marks the unrecorded packed block named by a permanent preparation
    /// refusal as not spillable, if the refusal matches the spill cell.
    pub(crate) fn refuse_spill(&mut self, refusal: Refusal) -> Finished {
        let Refusal { identity, .. } = refusal;
        if !self.claim(&identity) {
            return Finished::Stale;
        }
        let Self {
            blocks, pending, ..
        } = self;
        let block = blocks
            .iter_mut()
            .chain(
                pending
                    .iter_mut()
                    .flat_map(|pending| pending.blocks.iter_mut()),
            )
            .find(|block| block.made == identity.made);
        match block {
            Some(block) => {
                if block.refuse() {
                    Finished::Refused
                } else {
                    Finished::Stale
                }
            }
            None => Finished::Stale,
        }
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
mod refusal_tests;
#[cfg(test)]
mod tests;
