//! The history's packer: one thread for the process that packs the closed
//! blocks of every terminal's history (`keepdeck_vt::pack`), so neither the
//! thread that feeds an emulator nor the render thread spends time on it.
//! It decides nothing: which block and when is the history's
//! (`VtEmulator::take_pack_job_with`), its admission is the shared packing
//! budget's (`domain::packing`, applied here under a short lock before the
//! block is taken), and whoever owns an emulator sends its admitted jobs
//! here and hands each reply back to it (`VtEmulator::install_packed`). A
//! granted reservation travels non-cloneably with the job and reply until
//! installed or dropped; every terminal shares the budget and this thread,
//! so a job that panics loses its own reply alone and releases its
//! reservation. Admitted jobs wait in the internal two-priority queue
//! (visible ahead of background, FIFO within each); packing is background.

mod budget;
mod queue;
mod spill;

use std::io;
use std::panic::{self, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::Arc;
use std::thread::{self, JoinHandle};

use keepdeck_lifecycle_api::SessionId;
use keepdeck_vt::record::{self, prepare_spill};
use keepdeck_vt::{
    pack, PackJob, Packed, ReadJob as VtReadJob, Receipt, Refusal, Reserve, SpillJob,
};

use self::budget::Budget;
use self::queue::{Priority, Queue, QueueEvent};
use self::spill::SpillDirs;
use crate::domain::packing::{
    Kind, Priority as WaitPriority, Reservation, Sender as PackingSender,
};
use crate::domain::reads::{AttemptId, Priority as ReadPriority, ReadKind};
use crate::infrastructure::spill_file::{Error as SpillError, Removal, WriteError};

/// What one queued worker operation carries to the one Packer thread.
enum Job {
    Pack(PackJob, Box<dyn FnOnce(Packed) + Send>),
    Write(WriteWork),
    Remove(RemoveWork),
    Read(ReadWork),
}

struct WriteWork {
    job: SpillJob,
    reservation: Reserved,
    reply: Box<dyn FnOnce(SpillWriteResult) + Send>,
}

struct RemoveWork {
    reserve: Reserve,
    reply: Box<dyn FnOnce(SpillRemoveResult) + Send>,
}

struct ReadWork {
    sender: PackingSender,
    attempt: AttemptId,
    kind: ReadKind,
    job: VtReadJob,
    reservation: Reserved,
    started: Box<dyn FnOnce() + Send>,
    reply: Box<dyn FnOnce(SpillReadResult) + Send>,
}

/// The outcome of preparing and writing one spill job on the worker. The
/// owner applies it to VT or discards it; the worker never calls VT itself.
#[allow(dead_code)]
pub(crate) enum SpillWriteOutcome {
    /// The record was written; finish the original attempt with this receipt.
    Written(Receipt),
    /// Preparation permanently refused the job; pass its refusal to VT.
    Refused(Refusal),
    /// No record was written, including closed or not-open sessions. The
    /// owner cancels the original spill job to free its VT cell and releases
    /// the reservation; a retry uses a new Reserve id while the source stays
    /// available.
    Failed(WriteError),
}

/// The worker's reply for one spill write: the original VT job (carrying its
/// generation and attempt), the outcome, and the reservation token, all
/// returned to its owner before application or discard.
#[allow(dead_code)]
pub(crate) struct SpillWriteResult {
    pub(crate) sender: PackingSender,
    pub(crate) job: SpillJob,
    pub(crate) outcome: SpillWriteOutcome,
    pub(crate) reservation: Reserved,
}

/// The worker's reply for one full-Reserve record removal.
#[allow(dead_code)]
pub(crate) struct SpillRemoveResult {
    pub(crate) sender: PackingSender,
    pub(crate) reserve: Reserve,
    pub(crate) outcome: Result<Removal, SpillError>,
}

/// The data a spill read produced: full verified record or geometry alone.
#[allow(dead_code)]
pub(crate) enum SpillReadData {
    Full(record::ReadDone),
    Geometry(record::Geometry),
}

/// Why a spill read did not produce data.
#[allow(dead_code)]
pub(crate) enum SpillReadFailure {
    Error(SpillError),
    Panicked,
}

/// The worker's reply for one spill read: original attempt, read result,
/// independent deferred-removal outcome, and reservation token.
#[allow(dead_code)]
pub(crate) struct SpillReadResult {
    pub(crate) sender: PackingSender,
    pub(crate) attempt: AttemptId,
    pub(crate) kind: ReadKind,
    pub(crate) job: VtReadJob,
    pub(crate) data: Result<SpillReadData, SpillReadFailure>,
    pub(crate) removal: Result<Removal, SpillError>,
    pub(crate) reservation: Reserved,
}

/// A waiting read returned before execution because it could not be queued
/// or was cancelled: the original job and reservation are returned to the
/// owner with the generation and attempt key.
#[allow(dead_code)]
pub(crate) struct SpillReadReturned {
    pub(crate) sender: PackingSender,
    pub(crate) attempt: AttemptId,
    pub(crate) kind: ReadKind,
    pub(crate) job: VtReadJob,
    pub(crate) reservation: Reserved,
}

impl ReadWork {
    fn into_returned(self) -> SpillReadReturned {
        let ReadWork {
            sender,
            attempt,
            kind,
            job,
            reservation,
            ..
        } = self;
        SpillReadReturned {
            sender,
            attempt,
            kind,
            job,
            reservation,
        }
    }
}

fn queue_priority(priority: ReadPriority) -> Priority {
    match priority {
        ReadPriority::Visible => Priority::Visible,
        ReadPriority::Background => Priority::Background,
    }
}

fn sender_for(reserve: Reserve) -> PackingSender {
    PackingSender {
        session: SessionId(reserve.session),
        generation: reserve.generation,
    }
}

/// The one worker's state: the queue it draws from, the ready run path
/// handed over once by the instance owner, and the spill directories owned
/// only on this thread.
struct Worker {
    queue: Arc<Queue<Job>>,
    history: Option<PathBuf>,
    spill: SpillDirs,
}

impl Worker {
    fn run(mut self) {
        while let Some(event) = self.queue.pop() {
            match event {
                QueueEvent::Work(Job::Pack(job, reply)) => {
                    // One that panics loses its reply: its block stays
                    // unpacked, and the jobs after it go on.
                    let _ = panic::catch_unwind(AssertUnwindSafe(|| reply(pack(&job))));
                }
                QueueEvent::Work(Job::Write(work)) => {
                    let _ = panic::catch_unwind(AssertUnwindSafe(|| self.write(work)));
                }
                QueueEvent::Work(Job::Remove(work)) => {
                    let _ = panic::catch_unwind(AssertUnwindSafe(|| self.remove(work)));
                }
                QueueEvent::Work(Job::Read(work)) => {
                    let _ = panic::catch_unwind(AssertUnwindSafe(|| self.read(work)));
                }
                QueueEvent::History(path) => {
                    if self.history.is_none() {
                        self.history = Some(path);
                    }
                }
                QueueEvent::Close(sender) => self.spill.close(sender),
            }
        }
    }

    fn write(&mut self, work: WriteWork) {
        let WriteWork {
            job,
            reservation,
            reply,
        } = work;
        let reserve = job.reserve();
        let sender = sender_for(reserve);
        let outcome = match prepare_spill(&job) {
            Ok(prepared) => {
                let history = self.history.as_deref();
                match self.spill.write(history, sender, &prepared) {
                    Ok(()) => SpillWriteOutcome::Written(prepared.confirm()),
                    Err(error) => SpillWriteOutcome::Failed(error),
                }
            }
            Err(refusal) => SpillWriteOutcome::Refused(refusal),
        };
        reply(SpillWriteResult {
            sender,
            job,
            outcome,
            reservation,
        });
    }

    fn remove(&mut self, work: RemoveWork) {
        let RemoveWork { reserve, reply } = work;
        let sender = sender_for(reserve);
        let outcome = self.spill.remove(sender, reserve);
        reply(SpillRemoveResult {
            sender,
            reserve,
            outcome,
        });
    }

    fn read(&mut self, work: ReadWork) {
        let ReadWork {
            sender,
            attempt,
            kind,
            job,
            reservation,
            started,
            reply,
        } = work;
        let reserve = job.reserve();
        // Started is sent once right after pop; a panicking observer must not
        // prevent the started read from completing and finishing once.
        let _ = panic::catch_unwind(AssertUnwindSafe(move || started()));
        let read = panic::catch_unwind(AssertUnwindSafe(|| self.read_job(sender, kind, job)));
        let (data, removal) = match read {
            Ok(outcome) => outcome,
            Err(_) => (Err(SpillReadFailure::Panicked), Ok(Removal::NotRequested)),
        };
        let _ = panic::catch_unwind(AssertUnwindSafe(|| {
            self.spill.operation_done(sender, reserve, &removal);
        }));
        reply(SpillReadResult {
            sender,
            attempt,
            kind,
            job,
            data,
            removal,
            reservation,
        });
    }

    fn read_job(
        &mut self,
        sender: PackingSender,
        kind: ReadKind,
        job: VtReadJob,
    ) -> (
        Result<SpillReadData, SpillReadFailure>,
        Result<Removal, SpillError>,
    ) {
        let hold = match self.spill.take_read(sender, job) {
            Ok(hold) => hold,
            Err(error) => {
                return (
                    Err(SpillReadFailure::Error(error)),
                    Ok(Removal::NotRequested),
                );
            }
        };
        match kind {
            ReadKind::Full => {
                let outcome = hold.read();
                (
                    outcome
                        .read
                        .map(SpillReadData::Full)
                        .map_err(SpillReadFailure::Error),
                    outcome.removal,
                )
            }
            ReadKind::Geometry => {
                let outcome = hold.read_geometry();
                (
                    outcome
                        .read
                        .map(SpillReadData::Geometry)
                        .map_err(SpillReadFailure::Error),
                    outcome.removal,
                )
            }
        }
    }
}

/// The packer's thread; dropping it ends the thread once the jobs sent
/// before are packed.
pub struct Packer {
    queue: Arc<Queue<Job>>,
    thread: Option<JoinHandle<()>>,
    budget: Arc<Budget>,
}

/// Non-cloneable ownership of one granted history-work reservation. Moving
/// it with the job and its reply keeps the reservation charged until the
/// result is installed or discarded; dropping it releases exactly its token
/// once, wherever that happens.
pub(crate) struct Reserved {
    budget: Arc<Budget>,
    reservation: Reservation,
}

impl Drop for Reserved {
    fn drop(&mut self) {
        self.budget.release(self.reservation);
    }
}

impl Packer {
    /// Starts the thread with no history path yet; an error if it does
    /// not start.
    pub fn start() -> io::Result<Packer> {
        Self::start_with_history(None)
    }

    /// Starts the thread with the ready run path, if the owner prepared it
    /// before the terminals were created.
    pub(crate) fn start_with_history(history: Option<PathBuf>) -> io::Result<Packer> {
        let queue = Arc::new(Queue::with_history(history));
        let worker = Worker {
            queue: Arc::clone(&queue),
            history: None,
            spill: SpillDirs::new(),
        };
        let thread = thread::Builder::new()
            .name("keepdeck-terminal-history-packer".into())
            .spawn(move || worker.run())?;
        Ok(Packer {
            queue,
            thread: Some(thread),
            budget: Arc::new(Budget::default()),
        })
    }

    /// Publishes the ready run path to the one worker once, waking it even
    /// when no work waits. Closed or repeated publication is rejected.
    pub(crate) fn publish_history(&self, path: PathBuf) -> bool {
        self.queue.publish_history(path)
    }

    /// Registers the wake address for the exact live sender pair. A wake
    /// whose send fails withdraws that sender's waiting request.
    pub(crate) fn register(
        &self,
        sender: PackingSender,
        wake: impl Fn(Kind) -> bool + Send + 'static,
    ) {
        self.budget.register(sender, wake);
    }

    pub(crate) fn unregister(&self, sender: PackingSender) {
        self.budget.unregister(sender);
    }

    /// Synchronously asks the shared history budget for `estimate` bytes
    /// for `sender` and `kind`. Only a grant to that exact request returns
    /// its non-cloneable reservation; a refusal or another request's effect
    /// returns `None`.
    pub(crate) fn reserve(
        &self,
        sender: PackingSender,
        kind: Kind,
        estimate: u64,
        priority: WaitPriority,
    ) -> Option<Reserved> {
        let reservation = self.budget.reserve(sender, kind, estimate, priority)?;
        Some(Reserved {
            budget: Arc::clone(&self.budget),
            reservation,
        })
    }

    pub(crate) fn withdraw(&self, sender: PackingSender, kind: Kind) {
        self.budget.withdraw(sender, kind);
    }

    /// Whether the shared budget holds a waiting request for this exact
    /// sender and kind; a late wake for an answered wait is ignored.
    pub(crate) fn is_waiting(&self, sender: PackingSender, kind: Kind) -> bool {
        self.budget.is_waiting(sender, kind)
    }

    /// The feeder calls this after its last reserve, on every exit path,
    /// including a fallen screen and a refused wake. Its session close goes
    /// to the worker as side control, independent of the budget; active
    /// reservations stay charged until their reply tokens drop.
    pub(crate) fn gone(&self, sender: PackingSender) {
        self.queue.close_session(sender);
        self.budget.gone(sender);
    }

    /// Packs a job already admitted by the budget and hands its packed
    /// result and reservation to `reply` on the worker thread. The reply
    /// closure owns the reservation until it moves it into its message; a
    /// failed submission, pack panic or dropped reply releases it once.
    pub(crate) fn pack_reserved(
        &self,
        job: PackJob,
        reservation: Reserved,
        reply: impl FnOnce(Packed, Reserved) + Send + 'static,
    ) -> bool {
        self.pack(job, move |packed| reply(packed, reservation))
    }

    /// Writes one admitted spill job on the existing worker thread and hands
    /// its original job, outcome and reservation token back to `reply`. The
    /// worker does not finish VT; the owner applies the outcome (or cancels
    /// the original job) and releases the token. If the receiver is gone the
    /// result is dropped once, releasing the reservation exactly once.
    #[allow(dead_code)]
    pub(crate) fn write_spill(
        &self,
        job: SpillJob,
        reservation: Reserved,
        reply: impl FnOnce(SpillWriteResult) + Send + 'static,
    ) -> bool {
        self.submit(
            Priority::Background,
            Job::Write(WriteWork {
                job,
                reservation,
                reply: Box::new(reply),
            }),
        )
    }

    /// Removes one record by its full Reserve on the existing worker thread
    /// and hands the outcome back to `reply`.
    #[allow(dead_code)]
    pub(crate) fn remove_spill(
        &self,
        reserve: Reserve,
        reply: impl FnOnce(SpillRemoveResult) + Send + 'static,
    ) -> bool {
        self.submit(
            Priority::Background,
            Job::Remove(RemoveWork {
                reserve,
                reply: Box::new(reply),
            }),
        )
    }

    /// Queues one spill read keyed by its exact session/generation pair and
    /// attempt id, with its admission reservation. A closed queue or an
    /// existing waiting key returns the original job and reservation to the
    /// owner instead of accepting it.
    #[allow(dead_code)]
    pub(crate) fn read_spill(
        &self,
        attempt: AttemptId,
        kind: ReadKind,
        priority: ReadPriority,
        job: VtReadJob,
        reservation: Reserved,
        started: impl FnOnce() + Send + 'static,
        reply: impl FnOnce(SpillReadResult) + Send + 'static,
    ) -> Result<(), SpillReadReturned> {
        let sender = sender_for(job.reserve());
        let work = ReadWork {
            sender,
            attempt,
            kind,
            job,
            reservation,
            started: Box::new(started),
            reply: Box::new(reply),
        };
        match self
            .queue
            .push_keyed(queue_priority(priority), (sender, attempt), Job::Read(work))
        {
            Ok(()) => Ok(()),
            Err(Job::Read(work)) => Err(work.into_returned()),
            Err(_) => unreachable!("keyed read submission returns its own work"),
        }
    }

    /// Raises a still-waiting read to the visible queue. A started read has
    /// already left the queue and is not moved.
    #[allow(dead_code)]
    pub(crate) fn promote_read(&self, sender: PackingSender, attempt: AttemptId) {
        self.queue.promote((sender, attempt));
    }

    /// Cancels a still-waiting keyed read and returns its original job and
    /// reservation to the owner. A read already popped for execution cannot
    /// be cancelled here and returns `None`.
    #[allow(dead_code)]
    pub(crate) fn cancel_read(
        &self,
        sender: PackingSender,
        attempt: AttemptId,
    ) -> Option<SpillReadReturned> {
        match self.queue.cancel((sender, attempt)) {
            Some(Job::Read(work)) => Some(work.into_returned()),
            _ => None,
        }
    }

    /// Enqueues already admitted work at its internal priority. Packing is
    /// background; the queue itself makes no second admission decision.
    fn submit(&self, priority: Priority, job: Job) -> bool {
        self.queue.push(priority, job)
    }

    /// Raw background submission to the worker thread for
    /// [`Packer::pack_reserved`]. A job or reply that panics loses that
    /// reply alone: its block stays unpacked
    /// (`VtEmulator::take_pack_job_with`), its reservation drops once, and
    /// the jobs after it go on.
    fn pack(&self, job: PackJob, reply: impl FnOnce(Packed) + Send + 'static) -> bool {
        self.submit(Priority::Background, Job::Pack(job, Box::new(reply)))
    }
}

impl Drop for Packer {
    fn drop(&mut self) {
        self.queue.close();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests;
