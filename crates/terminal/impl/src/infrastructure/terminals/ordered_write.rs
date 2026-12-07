//! A terminal's ordered write: the [`PtyWriter`] its feeder writes through.
//! One queue and one thread per terminal: every buffer — an answer, a paste,
//! an Enter — is written whole before the next, in the order it was queued,
//! so nothing interleaves and the feeder never waits on a program that does
//! not read. The queue has no bound and drops nothing. A size is not queued:
//! the PTY takes it at once. It decides nothing: what is written, and when,
//! is the terminal's; how the bytes reach the PTY is whoever gave the
//! closures.

#[cfg(test)]
mod tests;

use std::io;
use std::sync::mpsc::{self, Sender};
use std::thread;

use crate::domain::terminal::{Grid, PtyWriter};

/// One terminal's ordered write. Dropping it ends its thread once the
/// queue is written.
pub struct OrderedWrite {
    queue: Sender<Vec<u8>>,
    resize: Box<dyn Fn(Grid) + Send + Sync>,
}

impl OrderedWrite {
    /// An empty queue, written on a thread of its own by `write`, a buffer
    /// at a time; `resize` is called at once, on the caller's thread. An
    /// error if the thread does not start.
    pub fn new(
        mut write: impl FnMut(&[u8]) + Send + 'static,
        resize: impl Fn(Grid) + Send + Sync + 'static,
    ) -> io::Result<OrderedWrite> {
        let (queue, queued) = mpsc::channel::<Vec<u8>>();
        thread::Builder::new()
            .name("keepdeck-terminal-writer".into())
            .spawn(move || {
                for bytes in queued {
                    write(&bytes);
                }
            })?;
        Ok(OrderedWrite {
            queue,
            resize: Box::new(resize),
        })
    }
}

impl PtyWriter for OrderedWrite {
    fn write(&self, bytes: Vec<u8>) {
        let _ = self.queue.send(bytes);
    }

    fn resize(&self, grid: Grid) {
        (self.resize)(grid);
    }
}
