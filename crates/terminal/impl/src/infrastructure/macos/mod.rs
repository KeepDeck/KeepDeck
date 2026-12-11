//! What the terminal takes from macOS.

#![cfg(target_os = "macos")]

use std::time::Duration;

pub mod display;
pub mod fonts;
pub mod scroll_source;

/// A time of the system's uptime clock — seconds since the machine
/// started, the clock of `NSEvent`'s timestamps and of the display link's
/// refreshes — as a duration; none before it, which it never gives, is its
/// start.
pub(crate) fn uptime(seconds: f64) -> Duration {
    Duration::try_from_secs_f64(seconds).unwrap_or(Duration::ZERO)
}

/// Now, on the system's uptime clock.
pub(crate) fn now() -> Duration {
    uptime(objc2_quartz_core::CACurrentMediaTime())
}
