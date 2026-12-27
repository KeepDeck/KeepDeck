//! The shapes that cross the store's boundary — what a board looks like
//! when it is loaded, and what a change to a board looks like when it is
//! applied. Every word of a vocabulary (a status, a priority, a relation
//! kind, a log field) is a plain string here: the board's machine reads
//! them into its own types (`board::wire`) and refuses what it cannot read.
//! A value a newer build wrote is carried, never refused by this store.
//!
//! A change is serialized only to be digested: the digest of its JSON tells
//! a request sent again from another one under the same id (`digest_of` in
//! `board.rs`), and is kept with the request — so its JSON form stays as it
//! is, and a test there holds it. Omit new fields at their migration
//! defaults so an earlier request still has the same digest.

use std::ops::Range;

use serde::Serialize;

/// One board as stored: the tasks in board order, the links whose `from`
/// end is on it, its counter and the number of its latest change.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredBoard {
    /// The board's own id — never a workspace id, which is reused.
    pub board: String,
    /// The workspace this board belongs to; none for an unattached board.
    pub workspace: Option<String>,
    pub next_id: i64,
    /// The number of the board's latest change; 0 for a board never written.
    pub rev: i64,
    /// The id of the latest request applied to it — whether a write whose
    /// answer was lost landed, after the request table let its id go. None
    /// for a board no request has written since the store kept receipts.
    pub receipt: Option<String>,
    pub tasks: Vec<StoredTask>,
    pub relations: Vec<StoredRelation>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StoredTask {
    pub uid: String,
    /// Its current address on this board (`task-N`).
    pub key: String,
    /// Addresses it had before — on this board or another — that still
    /// lead to it.
    pub old_keys: Vec<StoredKey>,
    pub team_id: Option<String>,
    pub assignment_v: i64,
    pub title: String,
    pub body: String,
    /// The number of the brief's current version.
    pub body_v: i64,
    /// What it is — work, or an epic — in the domain's words.
    pub kind: String,
    pub status: String,
    pub priority: String,
    pub assignee: Option<String>,
    pub author: String,
    pub author_team_id: Option<String>,
    pub created: i64,
    pub updated: i64,
    /// The board change that last touched this task.
    pub rev: i64,
    pub labels: Vec<String>,
    /// In their order on the task.
    pub artifacts: Vec<String>,
    pub comments: Vec<StoredComment>,
    pub log: Vec<StoredLogEntry>,
    /// Earlier versions of the brief, oldest first; the current one is `body`.
    pub briefs: Vec<StoredBrief>,
    /// Read only — what "changed since a rev" is told from; ignored when
    /// boards are written whole. The board change that made the task (0
    /// for one an earlier build brought in from its files), and the one
    /// each comment and each log entry landed in, in their order.
    pub created_rev: i64,
    pub comment_revs: Vec<i64>,
    pub log_revs: Vec<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct StoredKey {
    pub board: String,
    pub id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredComment {
    pub n: i64,
    pub at: i64,
    pub author: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author_team_id: Option<String>,
    pub body: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredLogEntry {
    /// Its place in the task's whole log, from 0.
    pub seq: i64,
    pub at: i64,
    pub author: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author_team_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author_kind: Option<String>,
    pub field: String,
    pub was: Option<String>,
    pub now: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredBrief {
    pub v: i64,
    pub body: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredRelation {
    pub kind: String,
    pub from: String,
    pub to: String,
    pub at: i64,
    pub by: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by_team_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RelationKey {
    pub kind: String,
    pub from: String,
    pub to: String,
}

/// One change to one board, applied as ONE transaction: all of it lands or
/// none of it does. `request_id` makes it safe to send again — a change
/// already applied answers so, and is not applied twice.
///
/// The board is one: a board is a workspace's, and nothing moves a task
/// between workspaces.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangeSet {
    pub request_id: String,
    pub board: BoardChange,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BoardChange {
    pub board: String,
    /// The workspace the board belongs to: a board being created takes it,
    /// an existing one must have it.
    pub workspace: String,
    /// The board's rev the change was computed against; 0 for a new board.
    pub expected_rev: i64,
    /// Never less than the stored counter.
    pub next_id: i64,
    /// Tasks written in full: new ones and changed ones.
    pub tasks: Vec<TaskWrite>,
    /// Tasks that left the board altogether.
    pub removed: Vec<String>,
    pub relations_put: Vec<StoredRelation>,
    pub relations_removed: Vec<RelationKey>,
}

/// A task as written. Its scalar fields replace the stored ones; `labels`
/// and `artifacts` replace theirs when present; comments, log entries and
/// brief versions are APPENDED — the store never deletes one, and one sent
/// again exactly as stored is no change.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskWrite {
    pub uid: String,
    pub board_pos: i64,
    pub team_id: Option<String>,
    #[serde(skip_serializing_if = "is_zero")]
    pub assignment_v: i64,
    pub title: String,
    pub body: String,
    pub body_v: i64,
    /// Written with every write of the task: a write that left it out
    /// would not keep it, it would reset it.
    pub kind: String,
    pub status: String,
    pub priority: String,
    pub assignee: Option<String>,
    pub author: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author_team_id: Option<String>,
    pub created: i64,
    pub updated: i64,
    /// A new task's address on this board; a task already there keeps its
    /// own, and brings none.
    pub key: Option<String>,
    pub labels: Option<Vec<String>>,
    pub artifacts: Option<Vec<String>>,
    pub comments: Vec<StoredComment>,
    pub log: Vec<StoredLogEntry>,
    pub briefs: Vec<StoredBrief>,
}

fn is_zero(value: &i64) -> bool {
    *value == 0
}

/// How an applied change went.
#[derive(Debug, Clone, PartialEq)]
pub enum Applied {
    /// Applied now; the board's new rev.
    Applied { rev: i64 },
    /// This request was applied before (its answer was lost); its rev
    /// THEN — a board written since has moved on, so whoever hears this
    /// reads the board again before trusting it.
    AlreadyApplied { rev: i64 },
}

/// One search hit, best first.
#[derive(Debug, Clone, PartialEq)]
pub struct SearchHit {
    pub uid: String,
    pub board: String,
    /// Where it matched: the task itself, or one of its comments (`n`).
    pub comment: Option<i64>,
    /// The match in context, with `[` `]` around the matched words.
    pub snippet: String,
}

/// A text with what the search found in it: byte ranges, in order.
#[derive(Debug, Clone, PartialEq)]
pub struct MarkedText {
    pub text: String,
    pub marks: Vec<Range<usize>>,
}

/// One search hit with its whole text, best first.
#[derive(Debug, Clone, PartialEq)]
pub struct MarkedHit {
    pub uid: String,
    /// Where it matched: the task itself, or one of its comments (`n`).
    pub comment: Option<i64>,
    /// The task's title; none for a comment.
    pub title: Option<MarkedText>,
    /// The task's brief, or the comment.
    pub text: MarkedText,
}
