//! A task's moves along the ladder, read back from its log: the last one,
//! what kind each was, and who held the task before it. Pure; nothing here
//! is stored.

use serde::Serialize;
use ts_rs::TS;

use super::ladder::{move_kind, MoveKind};
use super::log::{Change, LogAuthor, LogChange};
use super::model::{LogField, LogLink, Task, TaskField, TaskLogEntry};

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
            Some(entry) => Moved { at: entry.at, by: LogAuthor::of(&entry.from), created: false },
            None => Moved { at: task.created, by: LogAuthor::of(&task.author), created: true },
        }
    }
}

/// Whether two entries were written by one call: it signs all of its own
/// with one moment and one name.
pub(super) fn same_call(a: &TaskLogEntry, b: &TaskLogEntry) -> bool {
    a.at == b.at && a.from == b.from
}

/// Who held `task` before the call that wrote its log's entry at `index`:
/// its holder now, with every later change of holder undone, and that call's
/// own — a move that clears the holder logs it first.
pub fn holder_before(task: &Task, index: usize) -> Option<&str> {
    let mut holder = task.assignee.as_deref();
    let Some(moved) = task.log.get(index) else { return holder };
    for (at, entry) in task.log.iter().enumerate().rev() {
        if entry.field == LogField::Field(TaskField::Assignee) && (at > index || same_call(entry, moved)) {
            holder = entry.was.as_deref();
        }
    }
    holder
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
    Some(move_kind(was, now, holder_before(task, index) == Some(entry.from.as_str())))
}

#[cfg(test)]
mod tests;
