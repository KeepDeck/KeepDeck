//! When the person is told by a banner. Pure: no IO, no clock, nothing of the
//! infrastructure — `tests/domain_is_pure.rs` holds it to that.

use std::time::Duration;

use serde::Serialize;
use ts_rs::TS;

/// How long a banner waits for the person to answer whether the app may show
/// any: they can leave the question unanswered.
pub const QUESTION_LIMIT: Duration = Duration::from_secs(60);

/// How long a banner handed over waits for macOS to say it was taken.
pub const ADD_LIMIT: Duration = Duration::from_secs(5);

/// How long whoever asks what macOS allows waits for it to say.
pub const READ_LIMIT: Duration = Duration::from_secs(5);

/// What macOS allows the app, as the settings page tells it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "banners/")]
pub enum Permission {
    /// The person was never asked, or left the question alone.
    NotAsked,
    Allowed,
    Denied,
    /// No banner can be shown in this run, whatever the person says.
    Unavailable,
    /// It has not said within the limit.
    NoAnswer,
}

/// What macOS allows once it has given `answer` to the person's own wish to be
/// asked: what it says when `read` after that, and where the read stays
/// silent, what it has answered.
pub fn after_asking(answer: &Answer, read: Permission) -> Permission {
    match (read, answer) {
        (Permission::NoAnswer, Answer::Allowed) => Permission::Allowed,
        (Permission::NoAnswer, Answer::Denied { .. }) => Permission::Denied,
        (read, _) => read,
    }
}

/// What the person is told, under the id it is known by when they open it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Banner {
    pub id: String,
    pub title: String,
    pub body: Option<String>,
    /// What it is about: a later banner on the same matter has the same tag.
    pub tag: Option<String>,
}

impl Banner {
    /// It says of the same matter what `other` does, word for word. Without a
    /// tag nothing is known of the matter, and nothing is a copy.
    fn copies(&self, other: &Banner) -> bool {
        self.tag.is_some() && (&self.tag, &self.title, &self.body) == (&other.tag, &other.title, &other.body)
    }
}

/// Whether the app may show banners.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    Allowed,
    /// No, and what macOS says of it, if anything.
    Denied { error: Option<String> },
    /// Nobody has answered within the limit.
    Unanswered,
    /// The same banner waits for the answer already, and is the one to show.
    Copy,
}

/// The request to macOS for the permission, as one more banner comes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request {
    /// None is open: none was made, or macOS has answered it.
    Closed,
    /// Open, and waited for.
    Open,
    /// Open past its limit: the person left the question alone.
    Overdue,
}

/// What a banner that comes to the question does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Arrival {
    /// Makes the request, and waits for its answer.
    Asks,
    /// Waits for the answer to the request that is open.
    Joins,
    /// Hears this at once.
    Hears(Answer),
}

/// What `banner` does as it comes to a request that stands at `request`, with
/// `waiting` waiting for its answer. One request is open at a time, and the
/// person who left the question alone is not asked again until macOS has
/// answered. A copy of one that waits does not wait beside it: after "Allow"
/// both would show.
pub fn arrival<'a>(request: Request, waiting: impl IntoIterator<Item = &'a Banner>, banner: &Banner) -> Arrival {
    match request {
        Request::Closed => Arrival::Asks,
        Request::Overdue => Arrival::Hears(Answer::Unanswered),
        Request::Open if waiting.into_iter().any(|one| banner.copies(one)) => Arrival::Hears(Answer::Copy),
        Request::Open => Arrival::Joins,
    }
}

/// What became of a banner handed over.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Added {
    Taken,
    /// And what macOS says of it.
    Refused { error: String },
    /// Handed over, and nothing was heard of it within the limit.
    Silent,
}

/// Why the person was not told by a banner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotShown {
    /// This run shows none.
    Unavailable,
    Denied { error: Option<String> },
    Unanswered,
    /// The same banner waits already.
    Copy,
    Refused { error: String },
}

/// Where banners go. Each call waits for its answer, no longer than `limit`.
pub trait Center {
    /// Whether the app may show `banner`: the person is asked if they never
    /// were.
    fn ask(&self, banner: &Banner, limit: Duration) -> Answer;

    /// What macOS allows. The person is asked nothing.
    fn permission(&self, limit: Duration) -> Permission;

    /// Hand `banner` over to be shown.
    fn add(&self, banner: &Banner, limit: Duration) -> Added;
}

/// Tell the person by `banner`, or why they were not told. Without a
/// permission nothing is handed over. The question left alone is not the last
/// word: the person can allow banners in System Settings instead, and macOS
/// may never answer the question then. One handed over and not refused counts
/// as told: told again, it could show twice.
pub fn send(center: &impl Center, banner: &Banner) -> Result<(), NotShown> {
    match center.ask(banner, QUESTION_LIMIT) {
        Answer::Allowed => {}
        Answer::Unanswered if center.permission(READ_LIMIT) == Permission::Allowed => {}
        Answer::Unanswered => return Err(NotShown::Unanswered),
        Answer::Denied { error } => return Err(NotShown::Denied { error }),
        Answer::Copy => return Err(NotShown::Copy),
    }
    match center.add(banner, ADD_LIMIT) {
        Added::Taken | Added::Silent => Ok(()),
        Added::Refused { error } => Err(NotShown::Refused { error }),
    }
}

#[cfg(test)]
mod tests;
