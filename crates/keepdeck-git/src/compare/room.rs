//! Room for a limited number of things of a limited size in all. What was
//! taken is given back when its last user lets go of it, not when its owner
//! forgets about it.
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

/// How soon a waiting caller notices that it should stop.
const POLL: Duration = Duration::from_millis(50);

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Used {
    bytes: usize,
    pieces: usize,
}

#[derive(Debug)]
pub(super) struct Room {
    bytes: usize,
    pieces: usize,
    used: Mutex<Used>,
    freed: Condvar,
}

#[must_use]
#[derive(Debug)]
pub(super) struct Held {
    room: Arc<Room>,
    bytes: usize,
}

impl Room {
    pub(super) fn new(bytes: usize, pieces: usize) -> Arc<Self> {
        Arc::new(Self {
            bytes,
            pieces,
            used: Mutex::default(),
            freed: Condvar::new(),
        })
    }

    pub(super) fn used(&self) -> MutexGuard<'_, Used> {
        self.used.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Bytes and pieces that are left.
    pub(super) fn free(&self) -> (usize, usize) {
        let used = self.used();
        (self.bytes - used.bytes, self.pieces - used.pieces)
    }

    pub(super) fn take(self: &Arc<Self>, bytes: usize) -> Option<Held> {
        let mut used = self.used();
        if used.pieces == self.pieces || bytes > self.bytes - used.bytes {
            return None;
        }
        used.pieces += 1;
        used.bytes += bytes;
        Some(Held {
            room: self.clone(),
            bytes,
        })
    }

    /// Wait for a place. None once the caller has to stop.
    pub(super) fn wait(self: &Arc<Self>, stop: &dyn Fn() -> bool) -> Option<Held> {
        loop {
            if stop() {
                return None;
            }
            if let Some(held) = self.take(0) {
                return Some(held);
            }
            let used = self.used();
            if used.pieces == self.pieces {
                drop(self.freed.wait_timeout(used, POLL));
            }
        }
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        let mut used = self.room.used();
        used.pieces -= 1;
        used.bytes -= self.bytes;
        drop(used);
        self.room.freed.notify_one();
    }
}
