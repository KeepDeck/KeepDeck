//! Published threads of one comparison or one review, for the work's own
//! reader. None needs its comparison open, so nothing here says what may be
//! done to a thread.
use crate::{Assignment, Author, GitProvenance, Presentation, ReviewSummary, Thread};
use serde::{Deserialize, Serialize};

/// Whose threads to read. It only narrows what the reader may see already.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiscussionScope {
    /// Every review of the same branch against the same base, whichever
    /// commits its latest round shows.
    Branch(Box<GitProvenance>),
    /// Reviews whose latest round never recorded what it compared. They belong
    /// to no branch, and nobody guesses one.
    Unrecorded,
    Review(String),
    /// A few threads the reader has met before, each by its place. One that
    /// is not there is left out.
    Threads(Vec<DiscussionAt>),
}

/// A thread's root by its review and its place there.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DiscussionAt {
    pub review_uid: String,
    pub at: i64,
}

/// Which page to read. The order of the answer is the same for all three.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiscussionPage {
    First,
    After(DiscussionPlace),
    Before(DiscussionPlace),
}

/// A thread's place among them: the newest review first, and within a review
/// the order in which its threads became visible. Neither number ever moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DiscussionPlace {
    /// The state that the page before was read from. Another one answers
    /// Conflict, and the reading starts over: what is new may stand before
    /// this place.
    pub revision: i64,
    /// The review's number, permanent within the workspace.
    pub review: u32,
    pub message: i64,
}

/// The same for the reviews themselves, newest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DiscussedReviewPlace {
    pub revision: i64,
    pub review: u32,
}

/// Kept with every write, so reading them visits no thread.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DiscussionTotals {
    /// Threads that are not closed.
    pub open: u32,
    /// Grows with each publication, decision, round and assignment. Zero before the first.
    pub revision: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Discussion {
    pub thread: Thread,
    /// Its place in its own review, as `DiscussionPlace::message` and the
    /// review's pages of threads count. A page after the number before it
    /// begins with this thread.
    pub at: i64,
    /// Published replies.
    pub replies: u32,
    /// What its author had open. The selection is from there, whatever the
    /// review shows now.
    pub presentation: Presentation,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscussedReview {
    pub review: ReviewSummary,
    /// Who published in it first.
    pub author: Author,
    /// None if nobody was ever assigned.
    pub assignment: Option<Assignment>,
    /// Its threads that are not closed.
    pub open: u32,
    /// None for a round recorded before its inputs were.
    pub provenance: Option<GitProvenance>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Discussions {
    /// Of everything asked for, not of this page. Zero for named threads.
    pub totals: DiscussionTotals,
    /// Each review that has a thread on this page, in the page's order.
    pub reviews: Vec<DiscussedReview>,
    pub threads: Vec<Discussion>,
    /// Where to read on in the same direction.
    pub next: Option<DiscussionPlace>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscussedReviews {
    /// Of everything asked for, not of this page.
    pub totals: DiscussionTotals,
    pub reviews: Vec<DiscussedReview>,
    pub next: Option<DiscussedReviewPlace>,
}
