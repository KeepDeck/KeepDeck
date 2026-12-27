//! How often a piece of work was done and how long it took in all, in a
//! bench build only: two relaxed adds as it ends, nothing kept per piece,
//! no lock.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Instant;

/// The time from `from` to `to`, in ns; none when `to` is the earlier.
pub(crate) fn nanos(from: Instant, to: Instant) -> u64 {
    u64::try_from(to.saturating_duration_since(from).as_nanos()).unwrap_or(u64::MAX)
}

/// The sums of one kind of work since the process began.
pub(crate) struct Clock {
    calls: AtomicU64,
    ns: AtomicU64,
}

impl Clock {
    pub(crate) const fn new() -> Self {
        Self {
            calls: AtomicU64::new(0),
            ns: AtomicU64::new(0),
        }
    }

    /// A piece of the work begun now, counted once as what this returns is
    /// dropped, however the work ends.
    pub(crate) fn begin(&self) -> Running<'_> {
        Running {
            clock: self,
            started: Instant::now(),
        }
    }

    /// The sums now. A piece still running is in neither.
    pub(crate) fn spent(&self) -> Spent {
        Spent {
            calls: self.calls.load(Relaxed),
            ns: self.ns.load(Relaxed),
        }
    }
}

/// A piece of work under way.
#[must_use]
pub(crate) struct Running<'a> {
    clock: &'a Clock,
    started: Instant,
}

impl Drop for Running<'_> {
    fn drop(&mut self) {
        let ns = nanos(self.started, Instant::now());
        self.clock.calls.fetch_add(1, Relaxed);
        self.clock.ns.fetch_add(ns, Relaxed);
    }
}

/// What a [`Clock`] had counted at one moment, or between two.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Spent {
    pub(crate) calls: u64,
    pub(crate) ns: u64,
}

impl Spent {
    /// What came since `earlier`.
    pub(crate) fn since(self, earlier: Spent) -> Spent {
        Spent {
            calls: self.calls - earlier.calls,
            ns: self.ns - earlier.ns,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_piece_of_work_counts_once_as_it_ends() {
        let clock = Clock::new();
        let running = clock.begin();
        assert_eq!(clock.spent(), Spent::default(), "still running");
        drop(running);
        let first = clock.spent();
        assert_eq!(first.calls, 1);
        drop(clock.begin());
        assert_eq!(clock.spent().since(first).calls, 1);
    }
}
