//! A task's moves along the ladder, read back from its log: the last one,
//! what kind each was, and who held the task before it. Pure; nothing here
//! is stored.

use std::sync::Arc;

use serde::Serialize;
use ts_rs::TS;

use super::board::Board;
use super::ladder::{move_kind, MoveKind};
use super::log::{Change, LogAuthor, LogChange};
use super::model::{LogField, LogLink, Task, TaskField, TaskLogEntry, TaskStatus};

/// When a task's status last moved, and by whom.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "tasks/")]
pub struct Moved {
    #[ts(type = "number")]
    pub at: i64,
    pub by: LogAuthor,
    /// It never moved: this is when it was made, and who made it.
    pub created: bool,
}

impl Moved {
    /// The last move in `task`'s log, by its place there and not by its
    /// time: an entry appended is not dated in order. One whose statuses are
    /// an older build's words is a move all the same.
    pub fn of(task: &Task) -> Moved {
        match task.log.iter().rev().find(|entry| entry.field == LogField::Field(TaskField::Status)) {
            Some(entry) => Moved { at: entry.at, by: LogAuthor::from_entry(entry), created: false },
            None => Moved { at: task.created, by: LogAuthor::of(&task.author, task.author_team_id.as_deref()), created: true },
        }
    }
}

/// Whether two entries were written by one call: it signs all of its own
/// with one moment and one author.
pub(super) fn same_call(a: &TaskLogEntry, b: &TaskLogEntry) -> bool {
    a.at == b.at && a.system == b.system && a.from == b.from && a.author_team_id == b.author_team_id
}

/// A role address only identifies a holder together with its team.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Holder<'a> {
    address: &'a str,
    team_id: &'a str,
}

impl Holder<'_> {
    pub(super) fn matches(self, address: &str, team_id: Option<&str>) -> bool {
        self.address == address && Some(self.team_id) == team_id
    }

    /// Only for historical records from before team signatures.
    pub(super) fn same_address(self, address: &str) -> bool {
        self.address == address
    }
}

/// Undo changes to both parts of the assignment, including changes in the
/// move itself. Legacy transfers only recorded names, so the former team's
/// identity cannot be recovered across one.
pub(super) fn holder_before(task: &Task, index: usize) -> Option<Holder<'_>> {
    let mut address = task.assignee.as_deref();
    let mut team = task.team_id.as_deref();
    if let Some(moved) = task.log.get(index) {
        for (at, entry) in task.log.iter().enumerate().rev() {
            if at <= index && !same_call(entry, moved) {
                continue;
            }
            match entry.field {
                LogField::Field(TaskField::Assignee) => address = entry.was.as_deref(),
                LogField::Field(TaskField::Team) => team = entry.was.as_deref(),
                LogField::Link(LogLink::Transferred) => team = None,
                _ => {}
            }
        }
    }
    Some(Holder { address: address?, team_id: team? })
}

/// What the move `task`'s log holds at `index` was; none when that entry is
/// no move, or its statuses are no words of this build.
pub fn kind_at(task: &Task, index: usize) -> Option<MoveKind> {
    let entry = task.log.get(index)?;
    let Change::Status { was, now } = LogChange::of(entry).change else { return None };
    let handed_over = task.log.iter().any(|other| other.field == LogField::Link(LogLink::Transferred) && same_call(other, entry));
    if handed_over {
        return Some(MoveKind::Transfer);
    }
    // Older entries have no team. Within that historical assignment the
    // address alone distinguished the holder. Never use it to route a message.
    let own = !entry.system && holder_before(task, index).is_some_and(|holder| match entry.author_team_id.as_deref() {
        Some(id) => holder.matches(&entry.from, Some(id)),
        None => holder.same_address(&entry.from),
    });
    Some(move_kind(was, now, own))
}

/// The task whose move put `task`, a parent, in progress by the entry at
/// `index` of its log; none when somebody moved it themselves. Read and not
/// stored: the call that raised a parent signed the move under it as it signed
/// the raise, and of the tasks it touched the lowest is the one that was moved,
/// those between having been raised too.
///
/// It is read by where the tasks stand now, so a later move of the links can
/// make it name another: one between, when the task moved has left, or stands
/// higher now than that one; and a task put over the one it was under is told
/// of as raised by it, though somebody began it.
pub fn raised_by<'a>(board: &'a Board, task: &Task, index: usize) -> Option<&'a Arc<Task>> {
    let raise = task.log.get(index)?;
    let Change::Status { was, now: TaskStatus::InProgress } = LogChange::of(raise).change else { return None };
    if !was.not_begun() {
        return None;
    }
    let brought = |entry: &TaskLogEntry| match LogChange::of(entry).change {
        Change::Status { now, .. } => now.work_begun(),
        Change::Parent { .. } => true,
        _ => false,
    };
    let touched = |under: &&Arc<Task>| under.log.iter().any(|entry| same_call(entry, raise) && brought(entry));
    board.subtree_of(task).into_iter().filter(touched).max_by_key(|under| board.parents_of(under).len())
}

/// `task`'s log from its entry `from` on, each entry read, with what raised a
/// parent.
pub fn log_from(board: &Board, task: &Task, from: usize) -> Vec<LogChange> {
    let read = |index: usize| LogChange { raised_by: raised_by(board, task, index).map(|cause| cause.id.clone()), ..LogChange::of(&task.log[index]) };
    (from..task.log.len()).map(read).collect()
}

#[cfg(test)]
mod tests;
