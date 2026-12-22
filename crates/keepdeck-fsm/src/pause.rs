//! How long a machine waits before it tries again what failed: ever longer,
//! up to a minute.

use std::time::Duration;

/// The longest pause.
pub const LONGEST: Duration = Duration::from_secs(60);

/// The pause after so many failures in a row, for [`Owed::after`].
///
/// [`Owed::after`]: crate::Owed::after
pub fn pause(failures: u32) -> Duration {
    match failures {
        0 | 1 => Duration::from_secs(5),
        2 => Duration::from_secs(15),
        3 => Duration::from_secs(30),
        _ => LONGEST,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_grows_with_every_failure_up_to_a_minute() {
        assert_eq!([0, 1, 2, 3, 4, 5].map(|failures| pause(failures).as_secs()), [5, 5, 15, 30, 60, 60]);
    }
}
