use std::collections::VecDeque;
use std::sync::Arc;

use super::super::block::{Block, Recorded, BLOCK_LINES};
use super::super::line::{GeometryLine, Shape};
use super::super::pack::PackedBody;
use super::super::{Descriptor, LineNo};
use super::{count_shapes, span_in};
use super::{LineStore, ProtectedTail};
use crate::record::{self, Error, Geometry, GeometryDone, ReadDone};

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
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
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
    /// The matching verified read data was installed into the cache.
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

/// Which part of an accepted record a read attempt needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadKind {
    /// Only the verified geometry section.
    Geometry,
    /// The full verified record.
    Full,
}

impl ReadKind {
    /// The bytes this read of the record `descriptor` holds at once.
    fn reservation(self, descriptor: &Descriptor) -> Result<u64, Error> {
        match self {
            Self::Geometry => record::geometry_read_reservation(descriptor),
            Self::Full => record::full_read_reservation(descriptor),
        }
    }
}

/// What one non-blocking attempt to take a read job did.
pub enum ReadOutcome<R> {
    /// No record matches the reserve, or the read cell is unavailable.
    NoJob,
    /// The matching record waits for admission; no VT cell was occupied.
    Waiting,
    /// The record was taken exactly once and tied to the caller's token.
    Issued { job: ReadJob, token: R },
}

/// The detailed outcome of completing one read attempt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadFinish {
    /// The verified body or geometry forms were installed.
    Installed,
    /// The matching record is set aside in a pending frame; the read cell
    /// was freed and the read can be tried again after the frame closes.
    Pending,
    /// Foreign, repeated, mismatched, or vanished record; no retry.
    Stale,
}

/// Why a spill record cannot be taken for reading right now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadAvailability {
    /// A valid recorded block matches and the read cell is free.
    Ready,
    /// A frame is pending, so the record cannot be read until it closes.
    FramePending,
    /// Another read attempt occupies the read cell.
    Busy,
    /// No held recorded block matches the reserve.
    Missing,
    /// The matching record's descriptor cannot be represented for the read.
    Invalid,
}

/// What one non-blocking attempt to take a spill job did.
pub enum SpillOutcome<R> {
    /// No spillable block matches, or the spill cell is unavailable.
    NoJob,
    /// A spillable block waits for admission; no VT cell or attempt is
    /// occupied and no reservation token is returned. A targeted call keeps
    /// its target decision outside VT and must obtain a fresh decision after
    /// a wake before taking again.
    Waiting,
    /// The block was taken exactly once and tied to the caller's token.
    Issued { job: SpillJob, token: R },
    /// The selected block cannot be prepared permanently (for example it is
    /// too large); its refusal has been registered on the spill cell and
    /// must be returned to `refuse_spill`, after which later candidates may
    /// be issued. No budget token was reserved because no file work starts.
    Refused(Refusal),
}

/// One accepted record handed out to be read.
///
/// The caller must return this job to [`cancel_read`](crate::VtEmulator::cancel_read)
/// on the original emulator to free the read cell. Dropping the job or a copy
/// of it does not free the cell. The reservation must stay unique among live
/// owners until every late response from a closed owner is impossible; a
/// late cancellation can only clear its own attempt.
///
/// One a snapshot's part gives ([`RecordedPart::read_job`]) takes no read
/// cell, and need not be returned.
///
/// [`RecordedPart::read_job`]: crate::RecordedPart::read_job
#[derive(Clone, Copy)]
pub struct ReadJob {
    identity: Attempt,
    descriptor: Descriptor,
}

impl ReadJob {
    /// A read of `recorded` apart from the history. It is on no attempt the
    /// store counts, as those start from one: the store takes it for stale.
    pub(in crate::lines) fn apart(recorded: Recorded) -> Self {
        Self {
            identity: Attempt {
                made: 0,
                attempt: 0,
                reserve: recorded.reserve,
            },
            descriptor: recorded.descriptor,
        }
    }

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
    packed: Arc<PackedBody>,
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

    /// The `made` serial of the block this receipt belongs to.
    pub fn made(&self) -> u64 {
        self.identity.made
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

    /// The `made` serial of the block this refusal belongs to.
    pub fn made(&self) -> u64 {
        self.identity.made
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

    /// The `made` serial of the packed block this job was taken from.
    pub fn made(&self) -> u64 {
        self.identity.made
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

    pub(super) fn made(&self) -> u64 {
        self.identity.made
    }
}

pub(super) struct Read {
    identity: Attempt,
    /// The record it reads.
    descriptor: Descriptor,
}

impl Read {
    pub(super) fn is_on(&self, made: u64, reserve: Reserve) -> bool {
        self.identity.is_on(made, reserve)
    }

    pub(super) fn descriptor(&self) -> &Descriptor {
        &self.descriptor
    }

    pub(super) fn made(&self) -> u64 {
        self.identity.made
    }
}

/// Where a record's fragment was found.
#[derive(Clone, Copy)]
enum Place {
    Held,
    SetAside,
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

/// The spill boundary where the protected tail `protected` begins: every
/// block whose record ends at or before its first line may go, all of them
/// when it protects no line and none when it protects every held one. O(1):
/// the boundary is taken as the tail gives it, not counted again.
fn protected_boundary(store: &LineStore, protected: ProtectedTail) -> KeepBoundary {
    match protected.first() {
        None => KeepBoundary::All,
        Some(first) if store.first().is_none_or(|oldest| first.0 <= oldest) => {
            KeepBoundary::Closed
        }
        Some(first) => KeepBoundary::Before(first.0),
    }
}

fn before_boundary(block: &Block, boundary: KeepBoundary) -> bool {
    match boundary {
        KeepBoundary::Closed => false,
        KeepBoundary::All => true,
        KeepBoundary::Before(boundary) => block.number(block.len()) <= boundary,
    }
}

/// Which block a take is for.
#[derive(Clone, Copy)]
enum Pick {
    /// The oldest that may go, by a pass from the oldest block.
    Oldest,
    /// The one with serial `made`, by a pass from the oldest block.
    Made(u64),
    /// The one with serial `made` holding line `first`, found by number.
    Holding { made: u64, first: LineNo },
}

/// The block `pick` names, if it may go before `boundary`: packed, not
/// written, and wholly before it. A block holding the line another serial
/// names is not that block, and is not taken in its place. `Holding` finds
/// it in O(log B); the passes O(B).
fn eligible_block(store: &LineStore, boundary: KeepBoundary, pick: Pick) -> Option<&Block> {
    let eligible = |block: &&Block| block.spillable() && before_boundary(block, boundary);
    match pick {
        Pick::Oldest => store.blocks.iter().find(eligible),
        Pick::Made(made) => store
            .blocks
            .iter()
            .find(|block| block.made == made && eligible(block)),
        Pick::Holding { made, first } => store
            .holding(first.0)
            .map(|at| &store.blocks[at])
            .filter(|block| block.made == made && eligible(block)),
    }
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
        let claimed = claim_identity(&mut self.spill, *identity, |spill| spill.identity);
        if claimed {
            self.spill_accepted = false;
        }
        claimed
    }

    /// One non-blocking attempt to take a packed block for spilling, asking
    /// `admit` to reserve its worst-case bytes after verifying the record
    /// descriptor and before the spill cell is occupied. An admission
    /// refusal returns `Waiting` and leaves the same block available for a
    /// later attempt. A pure preparation refusal returns `Refused` with the
    /// spill cell occupied by that refusal's attempt, without a budget token;
    /// pass it to `refuse_spill` so later blocks can be issued.
    pub(crate) fn take_spill_job_with<R>(
        &mut self,
        reserve: Reserve,
        keep: usize,
        admit: impl FnOnce(u64) -> Option<R>,
    ) -> SpillOutcome<R> {
        let boundary = keep_boundary(self, keep);
        self.take_spill_job_with_target(reserve, Pick::Oldest, boundary, admit)
    }

    /// One non-blocking attempt to take the packed block `made`, found by
    /// its oldest held line `first`, for spilling. `made` must match the
    /// block holding `first` even when an older eligible block exists;
    /// missing, changed or unavailable targets return
    /// `NoJob` without substituting another block, calling `admit`, or
    /// occupying the spill cell. Admission refusal returns `Waiting` without
    /// leaving a cell, attempt change or reservation token; a later wake must
    /// get a fresh decision before taking again. The block must lie before
    /// `protected`, the protected tail the owner chose it by, which `rows`
    /// displayed history rows must still have at the store's width, as for a
    /// window action: a tail that moved meanwhile is `NoJob`, nothing taken.
    pub(crate) fn take_spill_job_for_with<R>(
        &mut self,
        reserve: Reserve,
        made: u64,
        first: LineNo,
        rows: usize,
        protected: ProtectedTail,
        admit: impl FnOnce(u64) -> Option<R>,
    ) -> SpillOutcome<R> {
        if self.protected_tail(self.width, rows).ok() != Some(protected) {
            return SpillOutcome::NoJob;
        }
        let boundary = protected_boundary(self, protected);
        let pick = Pick::Holding { made, first };
        self.take_spill_job_with_target(reserve, pick, boundary, admit)
    }

    fn take_spill_job_with_target<R>(
        &mut self,
        reserve: Reserve,
        pick: Pick,
        boundary: KeepBoundary,
        admit: impl FnOnce(u64) -> Option<R>,
    ) -> SpillOutcome<R> {
        if self.pending.is_some() || self.spill.is_some() {
            return SpillOutcome::NoJob;
        }
        if matches!(boundary, KeepBoundary::Closed) {
            return SpillOutcome::NoJob;
        }
        let Some(block) = eligible_block(self, boundary, pick) else {
            return SpillOutcome::NoJob;
        };
        let made = block.made;
        let base = block.base;
        let Some((geometry, packed)) = block.spill_parts() else {
            return SpillOutcome::NoJob;
        };
        // The record's sizes, checked as its preparation checks them, but
        // not its geometry encoded or the sums of its body and geometry
        // taken: the worker does that once, for the job issued.
        let sizes = match record::spill_sizes(base, geometry.as_ref(), packed.bytes.as_ref()) {
            Ok(sizes) => sizes,
            Err(error) => {
                let Some(next) = self.attempt.checked_add(1) else {
                    return SpillOutcome::NoJob;
                };
                self.attempt = next;
                let identity = Attempt {
                    made,
                    attempt: next,
                    reserve,
                };
                let job = SpillJob {
                    identity,
                    base,
                    geometry,
                    packed,
                };
                let refusal = Refusal::new(&job, error);
                self.spill = Some(Spill { identity });
                self.spill_accepted = false;
                return SpillOutcome::Refused(refusal);
            }
        };
        let estimate = match sizes.write_reservation() {
            Ok(estimate) => estimate,
            Err(_) => return SpillOutcome::NoJob,
        };
        let Some(next) = self.attempt.checked_add(1) else {
            return SpillOutcome::NoJob;
        };
        let Some(token) = admit(estimate) else {
            return SpillOutcome::Waiting;
        };
        self.attempt = next;
        let identity = Attempt {
            made,
            attempt: next,
            reserve,
        };
        self.spill = Some(Spill { identity });
        self.spill_accepted = true;
        SpillOutcome::Issued {
            job: SpillJob {
                identity,
                base,
                geometry,
                packed,
            },
            token,
        }
    }

    /// Takes one packed block for spilling, if the spill cell is free, no
    /// frame lines are pending, and the block lies fully before the newest
    /// `keep` held lines.
    pub(crate) fn take_spill_job(&mut self, reserve: Reserve, keep: usize) -> Option<SpillJob> {
        self.take_spill_job_target(reserve, Pick::Oldest, keep)
    }

    /// Takes the packed block `made` for spilling under the plain-job path.
    /// Missing, changed or unavailable targets return `None` without
    /// substituting another block or occupying the spill cell.
    pub(crate) fn take_spill_job_for(
        &mut self,
        reserve: Reserve,
        made: u64,
        keep: usize,
    ) -> Option<SpillJob> {
        self.take_spill_job_target(reserve, Pick::Made(made), keep)
    }

    fn take_spill_job_target(
        &mut self,
        reserve: Reserve,
        pick: Pick,
        keep: usize,
    ) -> Option<SpillJob> {
        if self.pending.is_some() || self.spill.is_some() {
            return None;
        }
        let boundary = keep_boundary(self, keep);
        if matches!(boundary, KeepBoundary::Closed) {
            return None;
        }
        let block = eligible_block(self, boundary, pick)?;
        let made = block.made;
        let base = block.base;
        let (geometry, packed) = block.spill_parts()?;
        let identity = next_attempt(&mut self.attempt, made, reserve)?;
        self.spill = Some(Spill { identity });
        self.spill_accepted = true;
        Some(SpillJob {
            identity,
            base,
            geometry,
            packed,
        })
    }

    /// The accepted record `reserve`, by its serial and descriptor, while a
    /// fragment of it is held or set aside: the base it was accepted at
    /// bounds the blocks it is looked for among, and the block found tells
    /// whether it is the record's. O(log D + log B + S), D the records, B the
    /// blocks and S those within the record's numbers.
    fn accepted_record(&self, reserve: Reserve) -> Option<(u64, Descriptor)> {
        let &base = self.recorded.get(&reserve)?;
        self.fragment(base, BLOCK_LINES, |block| {
            block
                .recorded_descriptor(reserve)
                .map(|descriptor| (block.made, descriptor))
        })
        .map(|(record, _)| record)
    }

    /// What `of` tells of the first block it knows within the `lines` numbers
    /// from `base`, among those held, then among those set aside, and which of
    /// the two it is in.
    fn fragment<T>(
        &self,
        base: u64,
        lines: usize,
        of: impl Fn(&Block) -> Option<T>,
    ) -> Option<(T, Place)> {
        let among =
            |blocks: &VecDeque<Block>| blocks.range(span_in(blocks, base, lines)).find_map(&of);
        let held = among(&self.blocks).map(|found| (found, Place::Held));
        held.or_else(|| {
            let pending = self.pending.as_ref()?;
            Some((among(&pending.blocks)?, Place::SetAside))
        })
    }

    /// Takes one accepted record to read if the read cell is free, no frame
    /// is pending and some held fragment carries a record matching `reserve`.
    pub(crate) fn take_read_job(&mut self, reserve: Reserve) -> Option<ReadJob> {
        if self.pending.is_some() || self.read.is_some() {
            return None;
        }
        let (made, descriptor) = self.accepted_record(reserve)?;
        let identity = next_attempt(&mut self.attempt, made, reserve)?;
        self.read = Some(Read {
            identity,
            descriptor,
        });
        Some(ReadJob {
            identity,
            descriptor,
        })
    }

    /// Classifies whether one accepted record can be handed out for `kind`
    /// now, without taking the read cell or reserving anything.
    pub(crate) fn read_availability(
        &self,
        reserve: Reserve,
        kind: ReadKind,
    ) -> ReadAvailability {
        let Some((_, descriptor)) = self.accepted_record(reserve) else {
            return ReadAvailability::Missing;
        };
        if kind.reservation(&descriptor).is_err() {
            return ReadAvailability::Invalid;
        }
        if self.pending.is_some() {
            return ReadAvailability::FramePending;
        }
        if self.read.is_some() {
            return ReadAvailability::Busy;
        }
        ReadAvailability::Ready
    }

    /// One non-blocking attempt to take an accepted record for `kind` of
    /// read, asking `admit` to reserve its worst-case bytes before the read
    /// cell is occupied. A refusal returns `Waiting` and leaves the same
    /// record available for a later attempt.
    pub(crate) fn take_read_job_with<R>(
        &mut self,
        reserve: Reserve,
        kind: ReadKind,
        admit: impl FnOnce(u64) -> Option<R>,
    ) -> ReadOutcome<R> {
        if self.pending.is_some() || self.read.is_some() {
            return ReadOutcome::NoJob;
        }
        let Some((made, descriptor)) = self.accepted_record(reserve) else {
            return ReadOutcome::NoJob;
        };
        let Ok(estimate) = kind.reservation(&descriptor) else {
            return ReadOutcome::NoJob;
        };
        let Some(next) = self.attempt.checked_add(1) else {
            return ReadOutcome::NoJob;
        };
        let Some(token) = admit(estimate) else {
            return ReadOutcome::Waiting;
        };
        self.attempt = next;
        let identity = Attempt {
            made,
            attempt: next,
            reserve,
        };
        self.read = Some(Read {
            identity,
            descriptor,
        });
        ReadOutcome::Issued {
            job: ReadJob {
                identity,
                descriptor,
            },
            token,
        }
    }

    /// Cancels the read attempt if `job` is still the one in the read cell.
    pub(crate) fn cancel_read(&mut self, job: ReadJob) -> bool {
        claim_identity(&mut self.read, job.identity, |read| read.identity)
    }

    /// Installs one verified read body if `done` matches the occupied read
    /// attempt and its record is still held.
    pub(crate) fn finish_read(&mut self, done: ReadDone) -> Finished {
        match self.finish_read_status(done) {
            ReadFinish::Installed => Finished::Installed,
            ReadFinish::Pending | ReadFinish::Stale => Finished::Stale,
        }
    }

    /// Claims the matching read cell and validates the verified record
    /// identity and actuality against the held or pending record. Returns the
    /// held record's serial, or the reason the completion cannot install.
    fn accept_read(&mut self, job: ReadJob, id: u64, base: u64) -> Result<u64, ReadFinish> {
        let identity = job.identity;
        if !claim_identity(&mut self.read, identity, |read| read.identity) {
            return Err(ReadFinish::Stale);
        }
        let descriptor = job.descriptor();
        let recorded = Recorded {
            reserve: identity.reserve,
            descriptor,
        };
        if id != descriptor.id || base != descriptor.base {
            return Err(ReadFinish::Stale);
        }
        let lines = usize::from(descriptor.lines);
        let found = self.fragment(descriptor.base, lines, |block| {
            block.holds_recorded(identity.made, recorded).then_some(())
        });
        match found {
            Some(((), Place::Held)) => Ok(identity.made),
            Some(((), Place::SetAside)) => Err(ReadFinish::Pending),
            None => Err(ReadFinish::Stale),
        }
    }

    /// Converts verified geometry into forms and immediately resolves the
    /// trimmed head's deferred rows if this record owns them, noting the row
    /// shift for the owner's standard changes channel.
    fn install_geometry(&mut self, made: u64, geometry: Geometry) -> Box<[Shape]> {
        let shapes = geometry
            .lines()
            .iter()
            .copied()
            .map(Shape::from)
            .collect::<Box<[Shape]>>();
        if self
            .trimmed
            .as_ref()
            .is_some_and(|trimmed| trimmed.made == made)
        {
            let resolved = if let Some(head) = self.blocks.front_mut() {
                if let Some(trimmed) = self.trimmed {
                    if head.made == trimmed.made && head.simple_max_cells().is_some() {
                        let rows = count_shapes(&shapes, trimmed.from..head.front, head.laid);
                        head.rows -= rows;
                        rows
                    } else {
                        0
                    }
                } else {
                    0
                }
            } else {
                0
            };
            if resolved > 0 {
                self.rows -= resolved;
                self.trim_shifted = true;
            }
            self.trimmed = None;
        }
        shapes
    }

    /// Completes one read attempt with the reason: installed, temporarily
    /// pending in a set-aside frame, or permanently stale. A matching read
    /// cell is freed exactly once before the record is classified.
    pub(crate) fn finish_read_status(&mut self, done: ReadDone) -> ReadFinish {
        let (job, id, base, body, geometry) = done.into_verified();
        let made = match self.accept_read(job, id, base) {
            Ok(made) => made,
            Err(status) => return status,
        };
        let shapes = self.install_geometry(made, geometry);
        let lines = base..base + shapes.len() as u64;
        self.cache.protect(made, body, shapes);
        self.lay_record(made, lines);
        ReadFinish::Installed
    }

    /// Installs verified geometry forms without touching any cached body or
    /// the forms kept with it, and advances the matching read attempt.
    pub(crate) fn finish_geometry_status(&mut self, done: GeometryDone) -> ReadFinish {
        let (job, id, base, geometry) = done.into_verified();
        let made = match self.accept_read(job, id, base) {
            Ok(made) => made,
            Err(status) => return status,
        };
        let shapes = self.install_geometry(made, geometry);
        let lines = base..base + shapes.len() as u64;
        self.cache.keep_shapes(made, shapes);
        self.lay_record(made, lines);
        ReadFinish::Installed
    }

    /// Takes whether resolving the trimmed head, or laying a record just read
    /// out at the store's width, has shifted the store's rows since the owner
    /// last took the notification.
    pub(crate) fn take_trim_shifted(&mut self) -> bool {
        std::mem::take(&mut self.trim_shifted)
    }

    /// Finishes a confirmed spill, recording its descriptor on the matching
    /// held packed block. The descriptor was made from the job's base and
    /// whole length, which the block keeps however much of its start left,
    /// and which it must match to be recorded: the block is looked for among
    /// those within those numbers alone, in O(log B + S). One set aside in
    /// a pending frame is not held.
    pub(crate) fn finish_spill(&mut self, receipt: Receipt) -> Finished {
        let Receipt {
            identity,
            descriptor,
        } = receipt;
        if !self.claim(&identity) {
            return Finished::Stale;
        }
        let span = self.record_span(descriptor.base, usize::from(descriptor.lines));
        let Some(block) = self
            .blocks
            .range_mut(span)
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
        self.recorded
            .insert(recorded.reserve, recorded.descriptor.base);
        self.recorded_bytes += recorded.descriptor.record_len;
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
