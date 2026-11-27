//! Handing a task to another team of the same workspace — an epic with every
//! task under it (`src/domain/tasks/transition.ts`). The same tasks — keys,
//! briefs, labels, priorities, artifacts, comments and logs — on the other
//! team, held by no one: a role belongs to its team.

use std::collections::BTreeSet;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::board::{keys, Board};
use super::change::{entry, joined, logged, may_assign, on_team};
use super::model::{Actor, LogLink, Task, TaskField, TaskKind, TaskStatus};
use super::refusal::TaskRefusal;

/// A team as a transfer names it: its id, and its name as the log keeps it —
/// a team id is used again once its team is gone, a name read back is what
/// the board was then.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "tasks/")]
pub struct TeamName {
    pub id: String,
    pub name: String,
}

/// The teams a transfer is between. The target is a live team of the
/// workspace: the deck's to know, not the board's.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "tasks/")]
pub struct TransferTeams {
    pub from: TeamName,
    pub to: TeamName,
}

/// The tasks a transfer of `task` moves: an epic with every task under it —
/// a task's epic is on its own team, so the family goes whole — and any
/// other task alone, out of its epic.
pub fn transfer_family<'a>(board: &'a Board, task: &'a Task) -> Vec<&'a Task> {
    let mut family = vec![task];
    if task.kind == TaskKind::Epic {
        family.extend(board.tasks_of_epic(task).into_iter().map(|work| &**work));
    }
    family
}

/// Pushes each of `ids` not yet in `into` and not among `moving`, in order.
fn gather(into: &mut Vec<String>, ids: Vec<String>, moving: &[String]) {
    for id in ids {
        if !moving.contains(&id) && !into.contains(&id) {
            into.push(id);
        }
    }
}

/// Why `task` may not be handed over by `actor` now, or nothing — everything
/// but the target, which only the caller knows: the rule the transfer
/// applies and a menu asks before offering it. Only live links tie a task to
/// its team: a resolved blocker holds nothing, a closed dependant waits on
/// nothing, and a closed task of the family neither — the move takes those
/// links off. A link inside a moving family moves with it.
pub fn transfer_problem(board: &Board, task: &Task, actor: &Actor) -> Option<TaskRefusal> {
    if let Err(refusal) = on_team(actor, &task.team_id) {
        return Some(refusal);
    }
    if !may_assign(actor) {
        return Some(TaskRefusal::NotYoursToTransfer);
    }
    if !task.status.is_open() {
        return Some(TaskRefusal::TransferClosed { status: task.status });
    }
    let movers = transfer_family(board, task);
    let moving: Vec<String> = movers.iter().map(|mover| mover.id.clone()).collect();
    let (mut blockers, mut dependants) = (Vec::new(), Vec::new());
    for mover in movers.iter().filter(|mover| mover.status.is_open()) {
        gather(&mut blockers, keys(board.open_blockers_of(mover)), &moving);
        gather(&mut dependants, keys(board.unblocks(mover).into_iter().filter(|other| other.status.is_open()).collect()), &moving);
    }
    (!blockers.is_empty() || !dependants.is_empty()).then_some(TaskRefusal::TransferLinked { blockers, dependants })
}

/// Hands `task` to `teams.to`, as `actor` asks at `at`, and answers the task
/// as it now stands — or says why not, and then the board is as it was.
///
/// Open work goes back to the ladder's start: todo, or the backlog if it was
/// parked; a closed task under a moving epic stays closed — moved, not
/// reopened. No blocker link may cross teams, so the ones that hold nothing
/// go both ways: resolved blockers, and the moving tasks from the closed
/// ones that named them (one reopened would otherwise wait on another team's
/// task). A link inside the family moves with it; a task moved alone leaves
/// its epic; a copy's link is a fact and stays. Each log says
/// `transferred: A → B` and, before it, every field the move reset.
pub fn transfer_task(board: &mut Board, task: &Arc<Task>, teams: &TransferTeams, actor: &Actor, at: i64) -> Result<Arc<Task>, TaskRefusal> {
    // The team it leaves is named into its log: a call that names another
    // than the task's own would write a move that never was.
    if teams.from.id != task.team_id {
        return Err(TaskRefusal::NotOnTeam);
    }
    if teams.to.id == task.team_id {
        return Err(TaskRefusal::TransferSameTeam);
    }
    if let Some(problem) = transfer_problem(board, task, actor) {
        return Err(problem);
    }
    let by = actor.name().unwrap_or_default();
    let movers = transfer_family(board, task);
    let moving: BTreeSet<String> = movers.iter().map(|mover| mover.uid.clone()).collect();
    let moving_ids: Vec<String> = movers.iter().map(|mover| mover.id.clone()).collect();
    // Everything is read off the board as it stood, then written.
    let mut moved: Vec<(Arc<Task>, bool)> = Vec::new();
    for mover in &movers {
        let status = match mover.status {
            closed if !closed.is_open() => closed,
            TaskStatus::Backlog => TaskStatus::Backlog,
            _ => TaskStatus::Todo,
        };
        let waited = board.blockers_of(mover);
        let kept: Vec<String> = keys(waited.iter().filter(|blocker| moving.contains(&blocker.uid)).copied().collect());
        let waited = keys(waited);
        let epic = if moving.len() == 1 { board.epic_of(mover).map(|epic| epic.id.clone()) } else { None };
        let mut entries = Vec::new();
        if let Some(holder) = &mover.assignee {
            entries.push(entry(at, by, TaskField::Assignee, Some(holder.clone()), None));
        }
        if mover.status != status {
            entries.push(entry(at, by, TaskField::Status, Some(mover.status.name().into()), Some(status.name().into())));
        }
        if kept.len() < waited.len() {
            entries.push(entry(at, by, TaskField::BlockedBy, joined(&waited), joined(&kept)));
        }
        if let Some(epic) = &epic {
            entries.push(entry(at, by, TaskField::Parent, Some(epic.clone()), None));
        }
        entries.push(entry(at, by, LogLink::Transferred, Some(teams.from.name.clone()), Some(teams.to.name.clone())));
        let mut next = logged(mover, entries, at);
        next.team_id = teams.to.id.clone();
        next.assignee = None;
        next.status = status;
        moved.push((Arc::new(next), epic.is_some()));
    }
    // What stays and waited on what moves loses those blockers, logged once
    // each — yet nobody touched it, so its `updated` stays.
    let mut left: Vec<Arc<Task>> = Vec::new();
    for mover in &movers {
        for dependant in board.unblocks(mover) {
            if moving.contains(&dependant.uid) || left.iter().any(|other| other.uid == dependant.uid) {
                continue;
            }
            let was = keys(board.blockers_of(dependant));
            let now: Vec<String> = was.iter().filter(|id| !moving_ids.contains(id)).cloned().collect();
            left.push(Arc::new(logged(dependant, [entry(at, by, TaskField::BlockedBy, joined(&was), joined(&now))], dependant.updated)));
        }
    }
    let mut answer = Arc::clone(task);
    for (next, leaves_epic) in moved {
        board.replace_task(Arc::clone(&next));
        if leaves_epic {
            board.set_epic(&next, None, at, Some(by));
        }
        if next.uid == task.uid {
            answer = next;
        }
    }
    for dependant in left {
        board.replace_task(dependant);
    }
    // Every blocker link between what moves and what stays goes.
    board.without_gates(&moving);
    Ok(answer)
}

#[cfg(test)]
mod tests;
