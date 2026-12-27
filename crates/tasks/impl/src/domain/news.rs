//! What happened to a task since the page was last shown it, and how loud it
//! is: told once for each task, from its log. Pure; nothing here is stored.
//!
//! What the person did is no news to them: they saw it happen. A change
//! withdrawn is told apart from these, as a [`super::machine::Notice`].

use serde::Serialize;
use ts_rs::TS;

use super::board::Board;
use super::ladder::MoveKind;
use super::log::{Change, LogAuthor, LogChange};
use super::model::{LogField, LogLink, Task, TaskField};
use super::moves::{kind_at, raised_by, same_call};

/// What an agent did to a task, and how loud it is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "tasks/")]
pub struct News {
    /// The task's uid.
    pub task: String,
    pub by: LogAuthor,
    pub what: What,
    pub weight: Weight,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "tasks/")]
pub enum What {
    /// Put on the board, a copy too.
    Created,
    Accepted,
    Released,
    Moved { step: MoveKind },
    /// Direct assignment between two teams, identified by their IDs.
    Reassigned { from: String, to: String },
    /// The two teams' names, as they were then.
    Transferred { from: String, to: String },
}

/// How loud a thing is for the person.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "tasks/")]
pub enum Weight {
    /// Work stands still until somebody acts.
    Urgent,
    News,
    /// Kept to be read back, and calls nobody.
    History,
}

impl Weight {
    pub fn of(what: &What) -> Weight {
        match what {
            What::Created => Weight::News,
            What::Moved { step } => match step {
                MoveKind::Block => Weight::Urgent,
                MoveKind::Accept | MoveKind::SendBack => Weight::News,
                MoveKind::Queue
                | MoveKind::Park
                | MoveKind::Start
                | MoveKind::HandIn
                | MoveKind::TakeBack
                | MoveKind::Unblock
                | MoveKind::Reopen
                | MoveKind::Cancel
                | MoveKind::Transfer => Weight::History,
            },
            What::Transferred { .. } | What::Reassigned { .. } | What::Accepted | What::Released => Weight::History,
        }
    }
}

/// The news of `task`, new to the board.
pub fn created(task: &Task) -> Option<News> {
    told(task, LogAuthor::of(&task.author, task.author_team_id.as_deref()), What::Created)
}

/// The news of `task` on `board`, whose log is new from its entry `from` on:
/// its handover when there is one, else its last move. None for a task that
/// went along with its epic, which is told for them all; none for a parent the
/// board raised, which nobody moved; and none when that entry's values are no
/// words of this build. The moves before such an entry are not where the task
/// stands.
pub fn since(board: &Board, task: &Task, from: usize) -> Option<News> {
    let last = |field: LogField| (from..task.log.len()).rev().find(|&index| task.log[index].field == field);
    let status = last(LogField::Field(TaskField::Status));
    if let Some(index) = last(LogField::Field(TaskField::Team)).filter(|&i| status.is_none_or(|s| i > s)) {
        let entry = &task.log[index];
        if entry.system {
            return None;
        }
        let what = match (&entry.was, &entry.now) {
            (Some(from), Some(to)) => What::Reassigned { from: from.clone(), to: to.clone() },
            (None, Some(_)) => What::Accepted,
            (Some(_), None) => What::Released,
            (None, None) => return None,
        };
        return told(task, LogAuthor::from_entry(entry), what);
    }
    let transferred = LogField::Link(LogLink::Transferred);
    if let Some(index) = last(transferred) {
        let entry = &task.log[index];
        let Change::Transferred { from, to } = LogChange::of(entry).change else { return None };
        let with_epic = board.epic_of(task).is_some_and(|epic| epic.log.iter().any(|other| other.field == transferred && same_call(other, entry)));
        return if with_epic { None } else { told(task, LogAuthor::from_entry(entry), What::Transferred { from, to }) };
    }
    let index = status?;
    if raised_by(board, task, index).is_some() {
        return None;
    }
    told(task, LogAuthor::from_entry(&task.log[index]), What::Moved { step: kind_at(task, index)? })
}

/// `what` happened to `task`, as news of whoever is not the person.
fn told(task: &Task, by: LogAuthor, what: What) -> Option<News> {
    (by != LogAuthor::Person).then(|| News { task: task.uid.clone(), by, weight: Weight::of(&what), what })
}

#[cfg(test)]
mod tests;
