//! What to write: the change from the board the store confirmed to the board
//! held now (`src/app/tasks/storeDiff.ts`).
//!
//! Always against the confirmed board, never the previous one in memory: a
//! write that failed moved nothing, so the next carries its changes too. A
//! change replaces only the tasks it touches — every other task is the same
//! `Arc` — so a task at the same place is passed over by pointer first, then
//! by value: a board read again whole is no change where nothing changed.
//!
//! History is appended: the confirmed comments, log lines and earlier briefs
//! must be the start of the new ones. A board that rewrote one breaks an
//! invariant, and is refused here rather than written.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use serde::Serialize;
use ts_rs::TS;

use super::board::Board;
use super::change::same_set;
use super::model::{Task, TaskRelation};

/// One task to write: the task whole as it stands, where it stands, and
/// what of it the store does not hold yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskDiff {
    pub task: Arc<Task>,
    /// Its place on the board.
    pub pos: usize,
    /// New to the board: it brings its key.
    pub arrives: bool,
    /// Its labels are another set than the store holds; a reordering is none.
    pub labels: bool,
    /// Its artifacts are another list; they are in order, so a reordering is one.
    pub artifacts: bool,
    /// Where the comments the store does not hold begin.
    pub comments_from: usize,
    /// Where the log lines the store does not hold begin — the first one's
    /// place in the whole log.
    pub log_from: usize,
    /// Where the earlier briefs the store does not hold begin.
    pub briefs_from: usize,
}

/// The change from one board to the next, as the store applies it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoardDiff {
    pub next_id: u64,
    pub tasks: Vec<TaskDiff>,
    /// The uids of the tasks that left the board.
    pub removed: Vec<String>,
    /// The links new, or put back with another time or author.
    pub relations_put: Vec<TaskRelation>,
    /// The links taken away, as the store holds them.
    pub relations_removed: Vec<TaskRelation>,
}

/// Which part of a task's history was rewritten.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export, export_to = "tasks/")]
pub enum History {
    Comments,
    Log,
    Briefs,
}

/// A board whose task does not continue the history the store holds: an
/// entry lost or changed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "tasks/")]
pub struct HistoryRewritten {
    /// The task's key.
    pub task: String,
    pub part: History,
}

/// The change from `confirmed` to `next`, `None` when there is nothing to
/// write — or the history `next` rewrote.
pub fn board_diff(confirmed: &Board, next: &Board) -> Result<Option<BoardDiff>, HistoryRewritten> {
    let mut tasks = Vec::new();
    for (pos, task) in next.tasks().iter().enumerate() {
        let was = confirmed.place(&task.uid).map(|at| (at, &confirmed.tasks()[at]));
        if let Some((at, was)) = was {
            if at == pos && was == task {
                continue;
            }
        }
        tasks.push(task_diff(was.map(|(_, was)| &**was), task, pos)?);
    }
    let removed: Vec<String> = confirmed.tasks().iter().filter(|task| next.place(&task.uid).is_none()).map(|task| task.uid.clone()).collect();
    let before: BTreeMap<(&str, &str, &str), &TaskRelation> = confirmed.relations().iter().map(|link| (link_key(link), link)).collect();
    let now: BTreeSet<(&str, &str, &str)> = next.relations().iter().map(link_key).collect();
    // A link is compared whole: taken off and put back in one change, its
    // time and author are new though its ends are the same.
    let relations_put: Vec<TaskRelation> =
        next.relations().iter().filter(|link| before.get(&link_key(link)).is_none_or(|old| old.at != link.at || old.by != link.by)).cloned().collect();
    let relations_removed: Vec<TaskRelation> = confirmed.relations().iter().filter(|link| !now.contains(&link_key(link))).cloned().collect();
    let unchanged = tasks.is_empty() && removed.is_empty() && relations_put.is_empty() && relations_removed.is_empty() && next.next_id() == confirmed.next_id();
    Ok((!unchanged).then_some(BoardDiff { next_id: next.next_id(), tasks, removed, relations_put, relations_removed }))
}

/// A link by its kind and its ends.
fn link_key(link: &TaskRelation) -> (&str, &str, &str) {
    (link.kind.name(), link.from.as_str(), link.to.as_str())
}

/// `task` at `pos` as it is written over `was`, the task the store holds —
/// none for a task new to the board.
fn task_diff(was: Option<&Task>, task: &Arc<Task>, pos: usize) -> Result<TaskDiff, HistoryRewritten> {
    let rewritten = |part| HistoryRewritten { task: task.id.clone(), part };
    Ok(TaskDiff {
        task: Arc::clone(task),
        pos,
        arrives: was.is_none(),
        labels: was.is_none_or(|was| !same_set(&was.labels, &task.labels)),
        artifacts: was.is_none_or(|was| was.artifacts != task.artifacts),
        comments_from: appended(was.map(|was| &was.comments[..]), &task.comments).ok_or_else(|| rewritten(History::Comments))?,
        log_from: appended(was.map(|was| &was.log[..]), &task.log).ok_or_else(|| rewritten(History::Log))?,
        briefs_from: appended(was.map(|was| &was.briefs[..]), &task.briefs).ok_or_else(|| rewritten(History::Briefs))?,
    })
}

/// Where what `now` adds after `before` begins — `before` must be its
/// unchanged start — or `None` when it is not.
fn appended<T: PartialEq>(before: Option<&[T]>, now: &[T]) -> Option<usize> {
    let before = before.unwrap_or_default();
    (now.len() >= before.len() && now[..before.len()] == *before).then_some(before.len())
}

#[cfg(test)]
mod tests;
