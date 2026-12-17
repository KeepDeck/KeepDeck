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

use keepdeck_vt::{pack, PackJob, Packed};

use self::budget::Budget;
use self::queue::{Priority, Queue, QueueEvent};
use self::spill::SpillDirs;
use crate::domain::packing::{
    Kind, Priority as WaitPriority, Reservation, Sender as PackingSender,
};

/// A job, and what takes its result.
type Job = (PackJob, Box<dyn FnOnce(Packed) + Send>);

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
                QueueEvent::Work((job, reply)) => {
                    // One that panics loses its reply: its block stays
                    // unpacked, and the jobs after it go on.
                    let _ = panic::catch_unwind(AssertUnwindSafe(|| reply(pack(&job))));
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

    /// Enqueues already admitted work at its internal priority. Packing is
    /// background; the queue itself makes no second admission decision.
    fn submit(&self, priority: Priority, job: Job) -> bool {
        self.queue.push(priority, job)
    }

    /// Raw background submission to the worker thread for
    /// [`Packer::pack_reserved`]. A packing or a reply that panics loses
    /// that reply alone: its block stays unpacked
    /// (`VtEmulator::take_pack_job_with`), and the jobs after it are packed.
    fn pack(&self, job: PackJob, reply: impl FnOnce(Packed) + Send + 'static) -> bool {
        self.submit(Priority::Background, (job, Box::new(reply)))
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
