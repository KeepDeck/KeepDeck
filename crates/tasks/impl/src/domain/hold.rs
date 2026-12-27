//! What holds a task where it is, whoever asks — the person as every agent:
//! its family, the blockers it waits on itself, and a parent that waits. Read
//! off the board once and asked of every status the task could go to, by the
//! move and by the menu that says why one is refused, so the two never
//! disagree.
//!
//! A parent waits while it stands in `blocked` or has an open blocker, and all
//! under it, at any depth, waits with it: work there does not begin. What was
//! begun is not held by a parent: it is handed in and closed. A task's own
//! blockers hold its close too: nothing is done while what it waits on is
//! open. Every way out of the work — to park it, to queue it, to say it is
//! blocked, to cancel it — is always free.

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::board::{keys, Board};
use super::family::admits_open_work;
use super::model::{Task, TaskStatus};
use super::refusal::{OpenWork, TaskRefusal};
use super::relations::walk;

/// A parent whose wait holds what is under it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "tasks/")]
pub struct WaitingParent {
    pub id: String,
    /// The open tasks it waits on, in board order; none when all that holds
    /// it is that it stands in `blocked`.
    pub blockers: Vec<String>,
}

/// What holds one task.
pub struct Hold<'a> {
    task: &'a Task,
    /// The parent it is under, when that one is closed.
    closed_epic: Option<&'a Arc<Task>>,
    /// The tasks right under it still open.
    open: Vec<&'a Arc<Task>>,
    /// The tasks under it, at any depth, that are under way.
    under_way: Vec<&'a Arc<Task>>,
    /// The tasks it waits on itself that are open.
    blockers: Vec<&'a Arc<Task>>,
    /// The nearest parent over it that waits.
    waiting: Option<WaitingParent>,
    /// Of what that parent waits on, its own subtasks, at any depth. Only a
    /// board from an older file has such a wait.
    own: Vec<String>,
}

impl<'a> Hold<'a> {
    pub fn of(board: &'a Board, task: &'a Task) -> Hold<'a> {
        let waiting = board.waiting_parents_of(task).next();
        let is_under = |blocker: &Task, parent: &Task| board.parents_of(blocker).iter().any(|over| over.uid == parent.uid);
        let own = waiting.iter().flat_map(|(parent, blockers)| blockers.iter().filter(|blocker| is_under(blocker, parent)));
        Hold {
            own: own.map(|blocker| blocker.id.clone()).collect(),
            task,
            closed_epic: board.epic_of(task).filter(|epic| !admits_open_work(epic)),
            open: board.open_work_under(task),
            under_way: board.work_under_way_under(task),
            blockers: board.open_blockers_of(task),
            waiting: waiting.map(|(parent, blockers)| WaitingParent { id: parent.id.clone(), blockers: keys(blockers) }),
        }
    }

    /// Whether any work under the task, at any depth, is under way.
    pub fn under_way_below(&self) -> bool {
        !self.under_way.is_empty()
    }

    /// The open tasks it waits on itself.
    pub fn blockers(&self) -> &[&'a Arc<Task>] {
        &self.blockers
    }

    /// The nearest parent over it that waits, where that holds the task: work
    /// that goes on, or is closed, waits for no parent.
    pub fn waiting_parent(&self) -> Option<&WaitingParent> {
        self.waiting.as_ref().filter(|_| self.task.status.is_open() && !goes_on(self.task.status))
    }

    /// Whether the task may be handed out or taken: it waits in `todo`, and
    /// nothing holds its start.
    pub fn ready(&self) -> bool {
        self.task.team_id.is_some() && self.task.status == TaskStatus::Todo && self.problem(TaskStatus::InProgress).is_none()
    }

    /// Why the task may not go to `to`, another status than its own, or
    /// nothing.
    pub fn problem(&self, to: TaskStatus) -> Option<TaskRefusal> {
        self.family_problem(to).or_else(|| self.wait_problem(to))
    }

    /// What the move to `to` breaks of the family: a parent does not close
    /// while a task right under it is open, a closed task does not reopen
    /// under a closed parent, and a parent whose own work has begun is not
    /// sent back to where it has not while any under it is under way. One that
    /// has not begun goes between the queue and the backlog freely: work under
    /// it may be marked as blocked before anything begins there.
    fn family_problem(&self, to: TaskStatus) -> Option<TaskRefusal> {
        let named = |work: &[&Arc<Task>]| work.iter().map(|work| OpenWork { id: work.id.clone(), status: work.status }).collect();
        if !to.is_open() && !self.open.is_empty() {
            return Some(TaskRefusal::EpicHasOpenWork { id: self.task.id.clone(), open: named(&self.open) });
        }
        if !self.task.status.is_open() && to.is_open() {
            if let Some(epic) = self.closed_epic {
                return Some(TaskRefusal::ClosedEpic { id: epic.id.clone() });
            }
        }
        if !self.task.status.not_begun() && to.not_begun() && self.under_way_below() {
            return Some(TaskRefusal::EpicHasWorkUnderWay { id: self.task.id.clone(), work: named(&self.under_way) });
        }
        None
    }

    /// What the move to `to` would not wait for: the task's own blockers, or
    /// a parent's.
    fn wait_problem(&self, to: TaskStatus) -> Option<TaskRefusal> {
        let begins = begins_work(self.task.status, to);
        if (begins || to == TaskStatus::Done) && !self.blockers.is_empty() {
            return Some(TaskRefusal::BlockedByOpen { blockers: keys(self.blockers.clone()) });
        }
        self.waiting.as_ref().filter(|_| begins).map(|parent| TaskRefusal::ParentWaits { id: parent.id.clone(), blockers: parent.blockers.clone(), own: self.own.clone() })
    }
}

/// Whether the move from `from` to `to` begins the work, or says that it was
/// begun: into in-progress, unless from review, which sends work back; and
/// past it, into review or done, of work not in progress or handed in.
fn begins_work(from: TaskStatus, to: TaskStatus) -> bool {
    match to {
        TaskStatus::InProgress => from != TaskStatus::Review,
        TaskStatus::Review => from != TaskStatus::InProgress,
        TaskStatus::Done => !goes_on(from),
        TaskStatus::Backlog | TaskStatus::Todo | TaskStatus::Blocked | TaskStatus::Cancelled => false,
    }
}

/// Whether work in this status goes on to its close whatever a parent waits
/// on: in progress, or handed in.
fn goes_on(status: TaskStatus) -> bool {
    matches!(status, TaskStatus::InProgress | TaskStatus::Review)
}

impl Board {
    /// The parents over `task` that wait, the nearest first, each with the
    /// open tasks it waits on.
    fn waiting_parents_of<'a>(&'a self, task: &Task) -> impl Iterator<Item = (&'a Arc<Task>, Vec<&'a Arc<Task>>)> + 'a {
        let open = self.parents_of(task).into_iter().filter(|parent| parent.status.is_open());
        open.map(|parent| (parent, self.open_blockers_of(parent))).filter(|(parent, blockers)| parent.status == TaskStatus::Blocked || !blockers.is_empty())
    }

    /// Whether `task` may be handed out or taken ([`Hold::ready`]), whoever
    /// starts it. One that waits stays in its column with a mark, which is not
    /// the `blocked` status: that one is the assignee saying "I am waiting".
    pub fn issuable(&self, task: &Task) -> bool {
        Hold::of(self, task).ready()
    }

    /// Where the wait of `task` starts: the open tasks reached from it through
    /// what each is held by that nothing holds themselves, in board order —
    /// what to go on with for this one to go on. None in a loop that no other
    /// task holds: an old file may carry one.
    pub fn chain_starts(&self, task: &Task) -> Vec<&Arc<Task>> {
        let holding = |uid: &str| self.by_uid(uid).map(|task| self.held_by(task)).unwrap_or_default();
        let reached = walk([task.uid.as_str()], |at| holding(at).into_iter().map(|held_by| held_by.uid.as_str()));
        self.present(reached.into_iter().filter(|&uid| uid != task.uid && holding(uid).is_empty()))
    }

    /// The open tasks `task` waits for: its own blockers and, unless its work
    /// goes on, those of each parent that waits — or that parent itself, when
    /// it only stands in `blocked`.
    fn held_by(&self, task: &Task) -> Vec<&Arc<Task>> {
        let mut held_by = self.open_blockers_of(task);
        if !goes_on(task.status) {
            held_by.extend(self.waiting_parents_of(task).flat_map(|(parent, blockers)| if blockers.is_empty() { vec![parent] } else { blockers }));
        }
        held_by
    }
}

#[cfg(test)]
mod tests;
