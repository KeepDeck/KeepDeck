//! Published discussion for a reader without an open comparison. It comes in
//! bounded parts, in the order in which the messages became visible.
use crate::{Decision, PublishedMessage, ThreadStatus};

/// Which part of a public review to read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Slice {
    /// One publication or linked round, for the addressed recipient only.
    Publication { publication_id: String },
    /// One discussion from its first comment, with every decision on it.
    Thread { thread_id: String },
    /// What others have added. The first part starts after this mark.
    Since(Mark),
}

/// How far a reader has come. Each number only grows within one review.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mark {
    pub round: u32,
    pub message: i64,
    pub decision: u32,
}

/// The last message and the last decision already given.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Given {
    pub message: i64,
    pub decision: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Said {
    pub at: Given,
    pub message: PublishedMessage,
    pub status: ThreadStatus,
    /// The thread's version, for a decision on it.
    pub version: u32,
    /// Published replies in the thread that are not deleted.
    pub replies: u32,
    /// The first message of its thread in this slice that owes the quotation.
    pub quoted: bool,
    /// The round whose code the selection is from, also for a later reply.
    /// None when the thread has no recorded selection.
    pub placed: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decided {
    pub at: Given,
    pub decision: Decision,
    pub status: ThreadStatus,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Talk {
    pub number: u32,
    pub round: u32,
    pub linked_round: Option<u32>,
    /// The link was to this thread alone, so it tells nothing of the others.
    pub linked_thread: Option<String>,
    /// Only for the reader who implements this review now.
    pub assignment_epoch: Option<String>,
    pub messages: Vec<Said>,
    pub decisions: Vec<Decided>,
    /// Where the next updates start once this slice has been read to its end.
    pub mark: Mark,
    pub more: bool,
}
