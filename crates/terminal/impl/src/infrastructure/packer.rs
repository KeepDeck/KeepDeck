//! The history's packer: one thread for the process that packs the closed
//! blocks of every terminal's history (`keepdeck_vt::pack`), so neither the
//! thread that feeds an emulator nor the render thread spends time on it.
//! It decides nothing: which block and when is the history's
//! (`VtEmulator::take_pack_job`), and whoever owns an emulator sends its jobs
//! here and hands each reply back to it (`VtEmulator::install_packed`). Every
//! terminal shares it, so a job that panics loses its own reply alone.

use std::io;
use std::panic::{self, AssertUnwindSafe};
use std::sync::mpsc::{self, Sender};
use std::thread::{self, JoinHandle};

use keepdeck_vt::{pack, PackJob, Packed};

/// A job, and what takes its result.
type Job = (PackJob, Box<dyn FnOnce(Packed) + Send>);

/// The packer's thread; dropping it ends the thread once the jobs sent
/// before are packed.
pub struct Packer {
    jobs: Option<Sender<Job>>,
    thread: Option<JoinHandle<()>>,
}

impl Packer {
    /// Starts the thread; an error if it does not start.
    pub fn start() -> io::Result<Packer> {
        let (jobs, taken) = mpsc::channel::<Job>();
        let thread = thread::Builder::new()
            .name("keepdeck-terminal-history-packer".into())
            .spawn(move || {
                for (job, reply) in taken {
                    // One that panics loses its reply: its block stays
                    // unpacked, and the jobs after it go on.
                    let _ = panic::catch_unwind(AssertUnwindSafe(|| reply(pack(&job))));
                }
            })?;
        Ok(Packer {
            jobs: Some(jobs),
            thread: Some(thread),
        })
    }

    /// Packs `job` on the thread and hands the result to `reply`, there —
    /// it wakes whoever owns the emulator and must not block. A packing or
    /// a reply that panics loses that reply alone: its block stays unpacked
    /// (`VtEmulator::take_pack_job`), and the jobs after it are packed.
    pub fn pack(&self, job: PackJob, reply: impl FnOnce(Packed) + Send + 'static) {
        if let Some(jobs) = &self.jobs {
            let _ = jobs.send((job, Box::new(reply)));
        }
    }
}

impl Drop for Packer {
    fn drop(&mut self) {
        drop(self.jobs.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests;
