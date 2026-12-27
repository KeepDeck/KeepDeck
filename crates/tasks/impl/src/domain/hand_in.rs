//! A task's last hand-in for review, read back from its log and its thread:
//! who handed it in, which time it was, the comment that went with it, and
//! what came of it. Pure; nothing here is stored.

use serde::Serialize;
use ts_rs::TS;

use super::ladder::MoveKind;
use super::log::LogAuthor;
use super::model::{LogField, LogLink, Task, TaskField};
use super::moves::{holder_before, kind_at};

/// The last time a task was handed in for review.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "tasks/")]
pub struct HandIn {
    pub by: LogAuthor,
    #[ts(type = "number")]
    pub at: i64,
    /// Which hand-in it is, from 1, since the task was last reopened or came
    /// from another team through a legacy transfer.
    pub round: u32,
    /// The number of the comment made with it. The last one its people made
    /// for it, not certainly a report: no comment is marked as one.
    #[ts(type = "number | null")]
    pub comment: Option<u64>,
    /// The move that took the task out of review; none while it stands there.
    pub then: Option<Then>,
}

/// The move that ended a review.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "tasks/")]
pub struct Then {
    pub by: LogAuthor,
    #[ts(type = "number")]
    pub at: i64,
    pub kind: MoveKind,
}

/// `task`'s last hand-in, a parent's as any other's: it is work of its own.
/// Reopening and legacy transfers end a round. A change of team preserves it.
pub fn hand_in_of(task: &Task) -> Option<HandIn> {
    let over = |index: usize| task.log[index].field == LogField::Link(LogLink::Transferred) || kind_at(task, index) == Some(MoveKind::Reopen);
    let begun = (0..task.log.len()).rev().find(|&index| over(index)).map_or(0, |index| index + 1);
    let hand_ins: Vec<usize> = (begun..task.log.len()).filter(|&index| kind_at(task, index) == Some(MoveKind::HandIn)).collect();
    let &index = hand_ins.last()?;
    let handed_in = &task.log[index];
    let then = (index + 1..task.log.len()).find_map(|next| {
        let moved = &task.log[next];
        kind_at(task, next).map(|kind| Then { by: LogAuthor::from_entry(moved), at: moved.at, kind })
    });
    Some(HandIn {
        by: LogAuthor::from_entry(handed_in),
        at: handed_in.at,
        round: hand_ins.len() as u32,
        comment: comment_with(task, index, then.as_ref().map(|then| then.at)),
        then,
    })
}

/// The number of the comment that went with the hand-in at `index` of
/// `task`'s log: the last one by who handed it in, or by its holder then,
/// since the move before it — else their first one after it, before the
/// review `ended`. A comment sent in one call with a move has the move's own
/// moment and belongs to it.
fn comment_with(task: &Task, index: usize, ended: Option<i64>) -> Option<u64> {
    let handed_in = &task.log[index];
    let holder = holder_before(task, index);
    let since = (0..index).rev().find(|&at| kind_at(task, at).is_some()).map(|at| task.log[at].at);
    // A person also signs without a team. Old, unsigned reports can
    // belong only to the assignment before the first recorded team change.
    let unsigned = handed_in.author_team_id.is_none() && !task.log[..index].iter().any(|entry| entry.field == LogField::Field(TaskField::Team));
    let theirs = || {
        task.comments.iter().filter(|comment| {
            let sender = !handed_in.system && comment.from == handed_in.from && comment.author_team_id == handed_in.author_team_id;
            sender || holder.is_some_and(|holder| match comment.author_team_id.as_deref() {
                None => unsigned && holder.same_address(&comment.from),
                team => holder.matches(&comment.from, team),
            })
        })
    };
    let before = theirs().rfind(|comment| comment.at <= handed_in.at && since.is_none_or(|since| comment.at > since));
    let after = || theirs().find(|comment| comment.at > handed_in.at && ended.is_none_or(|ended| comment.at < ended));
    before.or_else(after).map(|comment| comment.n)
}

#[cfg(test)]
mod tests;
