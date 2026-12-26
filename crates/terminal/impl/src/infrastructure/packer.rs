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
//! The lines of a copy are read here too, a portion a job, its records from
//! disk as any other read takes them, and whoever makes the copy hears of a
//! job that panics as well.
//! Every file is written and removed on this one thread, so it is also where
//! a terminal whose write failed waits to hear that another freed room on the
//! disk: no release can slip between its refusal and its wait. What the files
//! take is published from here too ([`Packer::history_usage`]).

mod budget;
mod queue;
mod spill;
mod usage;
#[cfg(feature = "bench-window")]
pub(crate) mod worker_cost;

/// What the worker's spill writes cost, in a bench build only: the jobs it
/// ran, the time each took to prepare its record (geometry and CRC) and to
/// write it to its file — its own thread's time, summed over every
/// terminal. Counted with one relaxed add each, nothing kept per job.
#[cfg(feature = "bench-window")]
pub(crate) mod write_cost {
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
    use std::time::Instant;

    use crate::infrastructure::bench_clock::nanos;

    pub(crate) static JOBS: AtomicU64 = AtomicU64::new(0);
    pub(crate) static PREPARE_NS: AtomicU64 = AtomicU64::new(0);
    pub(crate) static FILE_NS: AtomicU64 = AtomicU64::new(0);
    /// The whole of the last write job, read by its reply on this thread.
    pub(crate) static LAST_NS: AtomicU64 = AtomicU64::new(0);

    /// One job counted: begun at `started`, its record prepared at
    /// `prepared` — none when preparing it failed — and done now.
    pub(super) fn record(started: Instant, prepared: Option<Instant>) {
        let done = Instant::now();
        let prepared_at = prepared.unwrap_or(done);
        JOBS.fetch_add(1, Relaxed);
        PREPARE_NS.fetch_add(nanos(started, prepared_at), Relaxed);
        FILE_NS.fetch_add(nanos(prepared_at, done), Relaxed);
        LAST_NS.store(nanos(started, done), Relaxed);
    }
}

pub use self::usage::{HistoryUsage, SessionUsage};
#[cfg(feature = "bench-window")]
pub use self::worker_cost::WorkerCost;

use std::collections::BTreeMap;
use std::io;
use std::panic::{self, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Once};
use std::thread::{self, JoinHandle};

use keepdeck_lifecycle_api::SessionId;
use keepdeck_vt::record::{self, prepare_spill};
use keepdeck_vt::{
    pack, PackJob, Packed, ReadJob as VtReadJob, Receipt, Refusal, Reserve, SpillJob,
};

use self::budget::Budget;
use self::queue::{Priority, Queue, QueueEvent};
use self::spill::SpillDirs;
use self::usage::Published;
use crate::domain::clipboard::Refused;
use crate::domain::copies::gathering::Gathering;
use crate::domain::copies::portion::Portion;
use crate::domain::packing::{
    Kind, Priority as WaitPriority, Reservation, Sender as PackingSender,
};
use crate::domain::reads::{AttemptId, Priority as ReadPriority, ReadKind};
use crate::infrastructure::lock;
use crate::infrastructure::spill_file::{Error as SpillError, Quota, Removal, WriteError};

/// What one queued worker operation carries to the one Packer thread.
enum Job {
    Pack(PackJob, Box<dyn FnOnce(Packed) + Send>),
    Write(WriteWork),
    Remove(RemoveWork),
    Read(ReadRequest, ReadEvents),
    Copy(CopyWork),
    /// Tries again to remove what the histories left behind, then tells.
    Retry(Box<dyn FnOnce() + Send>),
}

struct CopyWork {
    portion: Arc<Portion>,
    gathering: Gathering,
    reservation: Reserved,
    reply: Box<dyn FnOnce(CopyOutcome) + Send>,
}

struct WriteWork {
    job: SpillJob,
    reservation: Reserved,
    reply: Box<dyn FnOnce(SpillWriteResult) + Send>,
    freed: RoomFreed,
}

/// Tells one terminal that another one's files went off the disk.
type RoomFreed = Box<dyn FnOnce() + Send>;

struct RemoveWork {
    reserve: Reserve,
    reply: Box<dyn FnOnce(SpillRemoveResult) + Send>,
}

/// One spill read request carried with its admission reservation from queue
/// submission through cancellation, rejection, or completion. The sender is
/// derived from `job.reserve()`, never stored separately.
pub(crate) struct ReadRequest {
    pub(crate) attempt: AttemptId,
    pub(crate) kind: ReadKind,
    pub(crate) job: VtReadJob,
    // The guard returns the budget when the request is dropped.
    pub(crate) _reservation: Reserved,
}

/// Event delivery for one queued read, kept separate from the request data.
struct ReadEvents {
    started: Box<dyn FnOnce() + Send>,
    finished: Box<dyn FnOnce(SpillReadResult) + Send>,
}

/// The outcome of preparing and writing one spill job on the worker. The
/// owner applies it to VT or discards it; the worker never calls VT itself.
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
    /// The worker panicked while preparing or writing. The owner cancels
    /// the original spill job to free its VT cell and releases the
    /// reservation, keeping the source available.
    Panicked,
}

/// The worker's reply for one spill write: the original VT job (carrying its
/// generation and attempt), the outcome, and the reservation token, all
/// returned to its owner before application or discard.
pub(crate) struct SpillWriteResult {
    pub(crate) sender: PackingSender,
    pub(crate) job: SpillJob,
    pub(crate) outcome: SpillWriteOutcome,
    pub(crate) reservation: Reserved,
}

/// The worker's reply for one full-Reserve record removal.
pub(crate) struct SpillRemoveResult {
    pub(crate) sender: PackingSender,
    pub(crate) reserve: Reserve,
    pub(crate) outcome: Result<Removal, SpillError>,
}

/// The data a spill read produced: full verified record or verified geometry
/// tied to its original read job.
pub(crate) enum SpillReadData {
    Full(record::ReadDone),
    Geometry(record::GeometryDone),
}

/// Why a spill read did not produce data.
pub(crate) enum SpillReadFailure {
    Error(SpillError),
    Panicked,
}

/// The worker's reply for one spill read: the same request carried by the
/// queue (including its reservation token), with the read outcome and the
/// independent deferred-removal outcome.
pub(crate) struct SpillReadResult {
    pub(crate) request: ReadRequest,
    pub(crate) data: Result<SpillReadData, SpillReadFailure>,
    pub(crate) removal: Result<Removal, SpillError>,
}

/// What reading one portion of a copy's lines came to. The portion is let go
/// of by then, and its reservation released.
pub(crate) enum CopyOutcome {
    /// The portion is added to the text; the next one may be.
    Added(Gathering),
    /// Nothing after the portion is wanted in the text.
    Last(Gathering),
    /// It was not read whole, or the reading panicked: the text is dropped.
    Refused(Refused),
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
    /// The open terminals whose last write failed, each told once when
    /// another frees room.
    waiting: BTreeMap<PackingSender, RoomFreed>,
}

impl Worker {
    fn run(mut self) {
        let mut resume = None;
        let mut intervening = None;
        let mut retry = None;
        while let Some(event) = intervening.take()
            .or_else(|| resume.take())
            .or_else(|| self.queue.pop())
        {
            #[cfg(feature = "bench-window")]
            let _working = worker_cost::begin(&event);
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
                QueueEvent::Work(Job::Read(request, events)) => {
                    let _ =
                        panic::catch_unwind(AssertUnwindSafe(|| self.read(request, events)));
                }
                QueueEvent::Work(Job::Copy(work)) => {
                    let _ = panic::catch_unwind(AssertUnwindSafe(|| self.read_copy(work)));
                }
                QueueEvent::Work(Job::Retry(done)) => {
                    let more = panic::catch_unwind(AssertUnwindSafe(|| {
                        let items = retry.get_or_insert_with(|| self.spill.retries());
                        if let Some(&item) = items.last() {
                            if !self.freeing(None, |worker| worker.spill.retry_batch(item)) {
                                items.pop();
                            }
                        }
                        !items.is_empty()
                    }));
                    if matches!(more, Ok(true)) {
                        resume = Some(QueueEvent::Work(Job::Retry(done)));
                        intervening = self.queue.take_visible().map(QueueEvent::Work);
                    } else {
                        retry = None;
                        let _ = panic::catch_unwind(AssertUnwindSafe(done));
                    }
                }
                QueueEvent::History(path) => {
                    if self.history.is_none() {
                        self.history = Some(path);
                    }
                }
                QueueEvent::Open(sender) => {
                    let _ = panic::catch_unwind(AssertUnwindSafe(|| self.spill.open(sender)));
                }
                QueueEvent::Close(sender) => {
                    self.waiting.remove(&sender);
                    let more = panic::catch_unwind(AssertUnwindSafe(|| {
                        self.freeing(Some(sender), |worker| worker.spill.close_batch(sender))
                    }));
                    if matches!(more, Ok(true)) {
                        resume = Some(QueueEvent::Close(sender));
                        intervening = self.queue.take_visible().map(QueueEvent::Work);
                    }
                }
            }
        }
    }

    /// Does `work`, for `sender` or for none. If files are off the disk after
    /// it, whoever else waits for room is told, and waits no more until its
    /// next write fails; `sender` hears of its own files by their results.
    fn freeing<T>(
        &mut self,
        sender: Option<PackingSender>,
        work: impl FnOnce(&mut Self) -> T,
    ) -> T {
        let used = self.spill.used_bytes();
        let done = work(self);
        if self.spill.used_bytes() < used {
            if let Some(sender) = sender {
                self.waiting.remove(&sender);
            }
            for freed in std::mem::take(&mut self.waiting).into_values() {
                freed();
            }
        }
        done
    }

    fn write(&mut self, work: WriteWork) {
        let WriteWork {
            job,
            reservation,
            reply,
            freed,
        } = work;
        let reserve = job.reserve();
        let sender = sender_for(reserve);
        #[cfg(feature = "bench-window")]
        let started = std::time::Instant::now();
        #[cfg(feature = "bench-window")]
        let mut prepared_at = None;
        let operation = panic::catch_unwind(AssertUnwindSafe(|| match prepare_spill(&job) {
            Ok(prepared) => {
                #[cfg(feature = "bench-window")]
                {
                    prepared_at = Some(std::time::Instant::now());
                }
                let history = self.history.as_deref();
                match self.spill.write(history, sender, &prepared) {
                    Ok(()) => SpillWriteOutcome::Written(prepared.confirm()),
                    Err(error) => SpillWriteOutcome::Failed(error),
                }
            }
            Err(refusal) => SpillWriteOutcome::Refused(refusal),
        }));
        #[cfg(feature = "bench-window")]
        write_cost::record(started, prepared_at);
        let outcome = match operation {
            Ok(outcome) => outcome,
            Err(_) => SpillWriteOutcome::Panicked,
        };
        match &outcome {
            // Its closing may have overtaken the write, whichever way it failed.
            SpillWriteOutcome::Failed(_) | SpillWriteOutcome::Panicked
                if self.spill.is_open(sender) =>
            {
                self.waiting.insert(sender, freed)
            }
            SpillWriteOutcome::Written(_)
            | SpillWriteOutcome::Refused(_)
            | SpillWriteOutcome::Failed(_)
            | SpillWriteOutcome::Panicked => self.waiting.remove(&sender),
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
        let outcome = self.freeing(Some(sender), |worker| {
            panic::catch_unwind(AssertUnwindSafe(|| worker.spill.remove(sender, reserve)))
                .unwrap_or_else(|_| {
                    Err(SpillError::Io(io::Error::new(
                        io::ErrorKind::Other,
                        "spill removal worker panicked",
                    )))
                })
        });
        reply(SpillRemoveResult {
            sender,
            reserve,
            outcome,
        });
    }

    fn read(&mut self, request: ReadRequest, events: ReadEvents) {
        let ReadEvents { started, finished } = events;
        // Started is sent once right after pop; a panicking observer must not
        // prevent the started read from completing and finishing once.
        let _ = panic::catch_unwind(AssertUnwindSafe(move || started()));
        let (data, removal) = self.read_record(request.kind, request.job);
        finished(SpillReadResult {
            request,
            data,
            removal,
        });
    }

    /// The portion of a copy `work` carries added to its text, let go of, and
    /// then told of.
    fn read_copy(&mut self, work: CopyWork) {
        let CopyWork {
            portion,
            mut gathering,
            reservation,
            reply,
        } = work;
        let outcome = panic::catch_unwind(AssertUnwindSafe(move || {
            // No removal comes due here: the feeder asks for none of a record
            // its copy has still to read, and one asked for since waits for
            // this job to end.
            let added = gathering.add(&portion, |job| {
                match self.read_record(ReadKind::Full, job) {
                    (Ok(SpillReadData::Full(record)), _) => Some(record),
                    _ => None,
                }
            });
            match added {
                Ok(flow) if flow.is_continue() => CopyOutcome::Added(gathering),
                Ok(_) => CopyOutcome::Last(gathering),
                Err(refused) => CopyOutcome::Refused(refused),
            }
        }));
        drop(reservation);
        reply(outcome.unwrap_or(CopyOutcome::Refused(Refused::Unreadable)));
    }

    /// One record read from its directory, which then hears the read is over,
    /// whether it panicked or not.
    fn read_record(
        &mut self,
        kind: ReadKind,
        job: VtReadJob,
    ) -> (
        Result<SpillReadData, SpillReadFailure>,
        Result<Removal, SpillError>,
    ) {
        let reserve = job.reserve();
        let sender = sender_for(reserve);
        self.freeing(Some(sender), |worker| {
            let read = panic::catch_unwind(AssertUnwindSafe(|| worker.read_job(sender, kind, job)));
            let (data, removal) = match read {
                Ok(outcome) => outcome,
                Err(_) => (Err(SpillReadFailure::Panicked), Ok(Removal::NotRequested)),
            };
            let _ = panic::catch_unwind(AssertUnwindSafe(|| {
                worker.spill.operation_done(sender, reserve, &removal);
            }));
            (data, removal)
        })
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

/// The packer's thread. Explicit shutdown or dropping the last owner stops
/// admission, clears waiting requests, drains accepted jobs and joins it.
pub struct Packer {
    queue: Arc<Queue<Job>>,
    thread: Mutex<Option<JoinHandle<()>>>,
    budget: Arc<Budget>,
    history_ready: AtomicBool,
    /// What the worker last published of the files.
    usage: Arc<Published>,
    /// The quota the worker writes the files under.
    quota: Arc<Quota>,
    stop: Once,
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
        Self::start_with_spill(history, SpillDirs::new())
    }

    /// Starts the thread with an explicit instance quota owner, for checks
    /// against the same worker accounting without filling the initial GiB.
    #[cfg(test)]
    pub(crate) fn start_with_history_and_quota(
        history: Option<PathBuf>,
        quota: Arc<Quota>,
    ) -> io::Result<Packer> {
        Self::start_with_spill(history, SpillDirs::with_quota(quota))
    }

    fn start_with_spill(history: Option<PathBuf>, spill: SpillDirs) -> io::Result<Packer> {
        let history_ready = history.is_some();
        let usage = spill.published();
        let quota = spill.quota();
        let queue = Arc::new(Queue::with_history(history));
        let worker = Worker {
            queue: Arc::clone(&queue),
            history: None,
            spill,
            waiting: BTreeMap::new(),
        };
        let thread = thread::Builder::new()
            .name("keepdeck-terminal-history-packer".into())
            .spawn(move || worker.run())?;
        Ok(Packer {
            queue,
            thread: Mutex::new(Some(thread)),
            budget: Arc::new(Budget::default()),
            history_ready: AtomicBool::new(history_ready),
            usage,
            quota,
            stop: Once::new(),
        })
    }

    /// What the history files of every session generation take, as the
    /// worker last published them: it waits for neither the disk nor the
    /// worker.
    pub fn history_usage(&self) -> HistoryUsage {
        self.usage.snapshot()
    }

    pub(crate) fn report_pause(
        &self,
        sender: PackingSender,
        stop: Option<crate::domain::spilling::Stop>,
    ) {
        self.usage.pause(sender, stop);
    }

    /// What the quota shared by every terminal lacks now to fit `needed` bytes
    /// more, 0 when they fit: it waits for neither the disk nor the worker.
    pub(crate) fn quota_missing(&self, needed: u64) -> u64 {
        self.quota.missing(needed)
    }

    /// Publishes the ready run path to the one worker once, waking it even
    /// when no work waits. Closed or repeated publication is rejected.
    pub(crate) fn publish_history(&self, path: PathBuf) -> bool {
        if !self.queue.publish_history(path) {
            return false;
        }
        self.history_ready.store(true, Ordering::Release);
        true
    }

    /// Whether the ready run path has been published, whether before or
    /// after terminals opened.
    pub(crate) fn history_ready(&self) -> bool {
        self.history_ready.load(Ordering::Acquire)
    }

    /// Registers the exact sender pair of a terminal that opens, before any
    /// work of its: the worker writes for no other. Its wake address goes to
    /// the budget; a wake whose send fails withdraws that sender's waiting
    /// request.
    pub(crate) fn register(
        &self,
        sender: PackingSender,
        wake: impl Fn(Kind) -> bool + Send + 'static,
    ) {
        self.queue.open_session(sender);
        self.budget.register(sender, wake);
    }

    /// Takes the registration back, the terminal's feeder not started: with
    /// none to say it is gone ([`Packer::gone`]), its session is closed here.
    pub(crate) fn unregister(&self, sender: PackingSender) {
        self.queue.close_session(sender);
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

    /// How long the shared budget stood each way, for a bench to tell.
    #[cfg(feature = "bench-window")]
    pub(crate) fn budget_reading(&self) -> Option<budget::Reading> {
        self.budget.reading()
    }

    /// The feeder calls this after its last reserve, on every exit path,
    /// including a fallen screen and a refused wake. Its session close goes
    /// to the worker as side control, independent of the budget; active
    /// reservations stay charged until their reply tokens drop.
    pub(crate) fn gone(&self, sender: PackingSender) {
        self.close_history(sender);
        self.budget.gone(sender);
    }

    /// The screen is gone. A fallen terminal can still own its budget
    /// registration until the feeder exits, but cannot use its files again.
    pub(crate) fn close_history(&self, sender: PackingSender) {
        self.queue.close_session(sender);
        self.usage.pause(sender, None);
    }

    /// Stops admission, removes waiting budget requests, lets the worker
    /// finish accepted jobs and close their sessions, and waits for the
    /// worker thread to stop even while other Arcs to this Packer remain.
    /// The thread handle lock and all budget/queue state locks are released
    /// before the join; repeated calls wait for the one shutdown and then
    /// return. A dead or panicked worker is joined once, never retried.
    pub(crate) fn shutdown(&self) {
        self.stop.call_once(|| {
            self.queue.close();
            self.budget.shutdown();
            let worker = {
                let mut slot = lock(&self.thread);
                slot.take()
            };
            if let Some(worker) = worker {
                if worker.thread().id() != thread::current().id() {
                    let _ = worker.join();
                }
            }
        });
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
    /// result is dropped once, releasing the reservation exactly once. When
    /// the write failed, `freed` is called after `reply`, at most once: when
    /// another terminal's files go off the disk before this one's next write
    /// ends or it closes.
    pub(crate) fn write_spill(
        &self,
        job: SpillJob,
        reservation: Reserved,
        reply: impl FnOnce(SpillWriteResult) + Send + 'static,
        freed: impl FnOnce() + Send + 'static,
    ) -> bool {
        self.submit(
            Priority::Background,
            Job::Write(WriteWork {
                job,
                reservation,
                reply: Box::new(reply),
                freed: Box::new(freed),
            }),
        )
    }

    /// Removes one record by its full Reserve on the existing worker thread
    /// and hands the outcome back to `reply`.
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

    /// Queues one spill read request with its event callbacks, first at
    /// `priority`: [`Packer::promote_read`] raises it while it waits. The
    /// request (including its reservation) is carried whole; a closed queue
    /// or an existing waiting key returns that same request to the caller.
    pub(crate) fn read_spill(
        &self,
        request: ReadRequest,
        priority: ReadPriority,
        started: impl FnOnce() + Send + 'static,
        finished: impl FnOnce(SpillReadResult) + Send + 'static,
    ) -> Result<(), ReadRequest> {
        let sender = sender_for(request.job.reserve());
        let key = (sender, request.attempt);
        let events = ReadEvents {
            started: Box::new(started),
            finished: Box::new(finished),
        };
        match self
            .queue
            .push_keyed(queue_priority(priority), key, Job::Read(request, events))
        {
            Ok(()) => Ok(()),
            Err(Job::Read(request, events)) => {
                drop(events);
                Err(request)
            }
            Err(_) => unreachable!("keyed read submission returns its own request"),
        }
    }

    /// Has `portion`, the next of a copy's lines, added to `gathering` on the
    /// worker thread, and `reply` told what that came to. `false`, and nothing
    /// told, when the worker takes no more jobs.
    pub(crate) fn read_copy(
        &self,
        portion: Arc<Portion>,
        gathering: Gathering,
        reservation: Reserved,
        reply: impl FnOnce(CopyOutcome) + Send + 'static,
    ) -> bool {
        self.submit(
            Priority::Background,
            Job::Copy(CopyWork {
                portion,
                gathering,
                reservation,
                reply: Box::new(reply),
            }),
        )
    }

    /// Has the worker try once more to remove what this instance's histories
    /// left behind — the failed writes' leftovers of open terminals and the
    /// remaining files of closed ones — publish what remains, and then call
    /// `done`. `false`, and nothing called, when the worker takes no more
    /// jobs. Nothing here waits for the disk.
    pub(crate) fn retry_cleanup(&self, done: impl FnOnce() + Send + 'static) -> bool {
        let cleaning = self.usage.cleaning();
        self.submit(Priority::Background, Job::Retry(Box::new(move || {
            drop(cleaning);
            done();
        })))
    }

    /// Raises a still-waiting read to the visible queue. A started read has
    /// already left the queue and is not moved.
    pub(crate) fn promote_read(&self, sender: PackingSender, attempt: AttemptId) {
        self.queue.promote((sender, attempt));
    }

    /// Cancels a still-waiting keyed read and returns its original request
    /// (with reservation) to the owner. A read already popped for execution
    /// cannot be cancelled here and returns `None`.
    pub(crate) fn cancel_read(
        &self,
        sender: PackingSender,
        attempt: AttemptId,
    ) -> Option<ReadRequest> {
        match self.queue.cancel((sender, attempt)) {
            Some(Job::Read(request, events)) => {
                drop(events);
                Some(request)
            }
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
        self.shutdown();
    }
}

#[cfg(test)]
mod tests;
