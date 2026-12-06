//! How the painter's caches forget: each counts its ticks, stamps an entry
//! with the tick it was last used on, and drops the entries not used within
//! its last ticks. The glyph atlas and both tiers of the shape cache age so.

use std::collections::HashMap;
use std::hash::BuildHasher;

/// A cache's tick count; it wraps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Tick(u32);

impl Tick {
    pub(super) fn next(self) -> Tick {
        Tick(self.0.wrapping_add(1))
    }
}

/// A cached value and the tick it was last used on.
#[derive(Debug)]
pub(super) struct Kept<T> {
    value: T,
    last_used: Tick,
}

impl<T> Kept<T> {
    /// `value`, used on tick `now`.
    pub(super) fn new(value: T, now: Tick) -> Self {
        Kept {
            value,
            last_used: now,
        }
    }

    /// The value, used again on tick `now`.
    pub(super) fn used(&mut self, now: Tick) -> &T {
        self.last_used = now;
        &self.value
    }

    /// The value, not counted as a use.
    pub(super) fn value(&self) -> &T {
        &self.value
    }
}

/// Drop from `map` what was not used within the last `max_unused` ticks
/// before `now`: unused for `max_unused` ticks an entry stays, for one more it
/// goes.
pub(super) fn forget_unused<K, T, S: BuildHasher>(
    map: &mut HashMap<K, Kept<T>, S>,
    now: Tick,
    max_unused: u32,
) {
    map.retain(|_, kept| now.0.wrapping_sub(kept.last_used.0) <= max_unused);
}

#[cfg(test)]
mod tests;
