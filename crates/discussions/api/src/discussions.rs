//! Published threads of one comparison or one review, for the work's own
//! reader. None needs its comparison open, so nothing here says what may be
//! done to a thread.
use crate::{GitProvenance, Presentation, ReviewSummary, Thread};
use serde::{Deserialize, Serialize};

/// Whose threads to read. It only narrows what the reader may see already.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiscussionScope {
    /// Every review of the same branch against the same base, whichever
    /// commits its latest round shows.
    Branch(Box<GitProvenance>),
    Review(String),
}

/// A thread's place among them: the newest review first, and within a review
/// the order in which its threads became visible. Neither number ever moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DiscussionPlace {
    /// The state that the page before was read from. Another one answers
    /// Conflict. Without it a new reading starts after this place.
    #[serde(default)]
    pub revision: Option<i64>,
    /// The review's number, permanent within the workspace.
    pub review: u32,
    pub message: i64,
}

/// Kept with every write, so reading them visits no thread.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DiscussionTotals {
    /// Threads that are not closed.
    pub open: u32,
    /// Grows with each publication, decision and round. Zero before the first.
    pub revision: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Discussion {
    pub thread: Thread,
    /// Published replies.
    pub replies: u32,
    /// What its author had open. The selection is from there, whatever the
    /// review shows now.
    pub presentation: Presentation,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscussedReview {
    pub review: ReviewSummary,
    /// None for a round recorded before its inputs were.
    pub provenance: Option<GitProvenance>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Discussions {
    /// Of everything asked for, not of this page.
    pub totals: DiscussionTotals,
    /// Each review that has a thread on this page, in the page's order.
    pub reviews: Vec<DiscussedReview>,
    pub threads: Vec<Discussion>,
    pub next: Option<DiscussionPlace>,
}
