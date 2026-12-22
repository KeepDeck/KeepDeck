//! How long to wait before something that failed is tried again.

use std::time::Duration;

/// The longest wait, and the pace of what goes on by itself.
pub const LONGEST: Duration = Duration::from_secs(60);

/// After the `failures`-th failure in a row.
pub fn pause(failures: u32) -> Duration {
    match failures {
        0 | 1 => Duration::from_secs(5),
        2 => Duration::from_secs(15),
        3 => Duration::from_secs(30),
        _ => LONGEST,
    }
}
