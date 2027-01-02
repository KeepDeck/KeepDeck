//! Published threads of one comparison or one review, for the work's own
//! reader. None needs its comparison open, so nothing here says what may be
//! done to a thread.
use crate::{
    anchor::Side, Assignment, Author, Closure, GitProvenance, Presentation, ReviewSummary, Thread,
    ThreadStatus,
};
use serde::{Deserialize, Serialize};
use std::ops::Range;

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

/// The lines a thread was started on, in the comparison it was started on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscussionSpan {
    pub path: Vec<u8>,
    pub side: Side,
    /// Zero-based, with an exclusive end.
    pub lines: Range<u32>,
}

/// What a list shows of a thread. Its comment and quotation are read apart.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListedDiscussion {
    pub review_uid: String,
    pub thread_id: String,
    /// As in `Discussion`.
    pub at: i64,
    pub author: Author,
    /// The round it was started in.
    pub round: u32,
    pub status: ThreadStatus,
    /// Present exactly while the thread is closed.
    pub closure: Option<Closure>,
    pub version: u32,
    /// Published replies that are not deleted.
    pub replies: u32,
    /// The number of its last reply. Numbers stay when a reply is deleted.
    pub last_reply: u32,
    pub presentation: Presentation,
    /// None for a thread on the whole review.
    pub span: Option<DiscussionSpan>,
    /// Its author deleted the comment that started it. Nothing is left of it
    /// to preview.
    pub deleted: bool,
    /// Where the comment begins, and never all of it unless `cut` is false.
    pub preview: String,
    pub cut: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Discussion {
    pub thread: Thread,
    /// Its place in its own review, as `DiscussionPlace::message` and the
    /// review's pages of threads count. A page after the number before it
    /// begins with this thread.
    pub at: i64,
    /// Published replies that are not deleted.
    pub replies: u32,
    /// As in `ListedDiscussion`.
    pub last_reply: u32,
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
    /// Of everything asked for, not of this page.
    pub totals: DiscussionTotals,
    /// Each review that has a thread on this page, in the page's order.
    pub reviews: Vec<DiscussedReview>,
    pub threads: Vec<ListedDiscussion>,
    /// Where to read on in the same direction.
    pub next: Option<DiscussionPlace>,
}

/// Threads asked for by their places, in full and in the order of the list.
/// Those that are not there are left out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscussionsAt {
    pub reviews: Vec<DiscussedReview>,
    pub threads: Vec<Discussion>,
}

/// A page of the places threads were started at. Those on a whole review have
/// none and are not here. All pages are read first, and then what has changed
/// since the first of them was. The changes also come in pages, and the next
/// ones are asked for since the first page of these: what changed while they
/// were read may stand on either side.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscussionPlaces {
    pub totals: DiscussionTotals,
    /// Reviews no longer among those asked for, by their numbers. What was
    /// known of them goes before the threads here are taken.
    pub left: Vec<u32>,
    pub reviews: Vec<PlacedReview>,
    /// Where to read on. The page before it may have been empty.
    pub next: Option<DiscussionPlace>,
}

/// Neighbours on a page, of one review and started on one comparison.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlacedReview {
    pub review_uid: String,
    pub number: u32,
    pub presentation: Presentation,
    pub threads: Vec<PlacedThread>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlacedThread {
    pub thread_id: String,
    /// As in `Discussion`.
    pub at: i64,
    pub open: bool,
    pub span: DiscussionSpan,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscussedReviews {
    /// Of everything asked for, not of this page.
    pub totals: DiscussionTotals,
    pub reviews: Vec<DiscussedReview>,
    pub next: Option<DiscussedReviewPlace>,
}
