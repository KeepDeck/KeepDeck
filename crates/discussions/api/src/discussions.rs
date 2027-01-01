//! Published threads of every review of one work, for its own reader. No
//! comparison is open, so nothing here says what may be done to a thread.
use crate::{GitProvenance, Presentation, ReviewSummary, Thread};
use serde::{Deserialize, Serialize};

/// A thread's place among them: the newest review first, and within a review
/// the order in which its threads became visible.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DiscussionPlace {
    /// The review's number, permanent within the workspace.
    pub review: u32,
    pub message: i64,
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
    /// Each review that has a thread on this page, in the page's order.
    pub reviews: Vec<DiscussedReview>,
    pub threads: Vec<Discussion>,
    pub next: Option<DiscussionPlace>,
}
