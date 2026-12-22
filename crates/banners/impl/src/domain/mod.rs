//! When the person is told by a banner. Pure: no IO, no clock, nothing of the
//! infrastructure — `tests/domain_is_pure.rs` holds it to that.

use std::time::Duration;

/// How long a banner waits for the person to answer whether the app may show
/// any: they can leave the question unanswered.
pub const QUESTION_LIMIT: Duration = Duration::from_secs(60);

/// How long a banner handed over waits for macOS to say it was taken.
pub const ADD_LIMIT: Duration = Duration::from_secs(5);

/// What the person is told, under the id it is known by when they open it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Banner {
    pub id: String,
    pub title: String,
    pub body: Option<String>,
}

/// Whether the app may show banners.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Allowed,
    Denied,
    /// Nobody has answered within the limit.
    Unanswered,
}

/// What became of a banner handed over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Added {
    Taken,
    Refused,
    /// Handed over, and nothing was heard of it within the limit.
    Silent,
}

/// Where banners go. Both calls wait for their answer, no longer than `limit`.
pub trait Center {
    /// Whether the app may show banners: the person is asked if they never
    /// were.
    fn ask(&self, limit: Duration) -> Answer;

    /// Hand `banner` over to be shown.
    fn add(&self, banner: &Banner, limit: Duration) -> Added;
}

/// Tell the person by `banner`, and whether they were told. Without a
/// permission nothing is handed over. One handed over and not refused counts
/// as told: told again, it could show twice.
pub fn send(center: &impl Center, banner: &Banner) -> bool {
    match center.ask(QUESTION_LIMIT) {
        Answer::Allowed => match center.add(banner, ADD_LIMIT) {
            Added::Taken | Added::Silent => true,
            Added::Refused => false,
        },
        Answer::Denied | Answer::Unanswered => false,
    }
}

#[cfg(test)]
mod tests;
