//! Handing a task to another team of the same workspace, with every task under
//! it, however deep. The same tasks — keys, briefs, labels, priorities, artifacts, comments and logs — on the other
//! team, held by no one: a role belongs to its team.

use std::collections::BTreeSet;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::board::{keys, Board};
use super::change::{entry, logged, manages_board, on_team};
use super::log::joined;
use super::model::{Actor, LogLink, Task, TaskField, TaskStatus};
use super::refusal::{TaskRefusal, TeamTie};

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

/// The links the person agreed to drop with a transfer, as the window asking
/// them named them ([`TaskRefusal::TransferLinked`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "tasks/")]
pub struct AgreedLinks {
    pub blockers: Vec<TeamTie>,
    pub dependants: Vec<TeamTie>,
}

impl AgreedLinks {
    /// Whether every live link was agreed to. One agreed to and gone since is
    /// no matter.
    fn cover(&self, blockers: &[TeamTie], dependants: &[TeamTie]) -> bool {
        blockers.iter().all(|tie| self.blockers.contains(tie)) && dependants.iter().all(|tie| self.dependants.contains(tie))
    }
}

/// The tasks a transfer of `task` moves: it and every task under it, however
/// deep — a task's parent is on its own team, so the family goes whole. Each
/// keeps its place in it; `task` alone leaves its parent.
fn transfer_family<'a>(board: &'a Board, task: &'a Task) -> Vec<&'a Task> {
    std::iter::once(task).chain(board.subtree_of(task).into_iter().map(|under| &**under)).collect()
}

/// What handing a task over would do, as the board stands: what the page
/// shows before it is asked, and what `transfer_task` carries out.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "tasks/")]
pub struct TransferPlan {
    /// The task, then every task under it.
    pub movers: Vec<TransferMover>,
    /// The parent the task leaves.
    pub leaves_epic: Option<String>,
}

/// One task a transfer moves. It is held by no one after.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "tasks/")]
pub struct TransferMover {
    pub id: String,
    pub was: TaskStatus,
    pub lands: TaskStatus,
    pub holder: Option<String>,
    /// Whether work under way stops: it goes back to the new team's queue.
    pub stops: bool,
}

impl TransferMover {
    /// Open work goes back to the ladder's start: todo, or the backlog if it
    /// was parked. A closed task under a moving one stays closed — moved,
    /// not reopened.
    fn of(task: &Task) -> TransferMover {
        let lands = match task.status {
            closed if !closed.is_open() => closed,
            TaskStatus::Backlog => TaskStatus::Backlog,
            _ => TaskStatus::Todo,
        };
        TransferMover { id: task.id.clone(), was: task.status, lands, holder: task.assignee.clone(), stops: task.status.under_way() && !lands.under_way() }
    }
}

/// What handing `task` over would do now.
pub fn transfer_plan(board: &Board, task: &Task) -> TransferPlan {
    TransferPlan {
        movers: transfer_family(board, task).into_iter().map(TransferMover::of).collect(),
        leaves_epic: board.epic_of(task).map(|epic| epic.id.clone()),
    }
}

/// The links of `mover` with each of `others` that is not among `moving`;
/// `task` is what is handed over.
fn ties(task: &Task, mover: &Task, others: Vec<String>, moving: &[String]) -> Vec<TeamTie> {
    let member = (mover.uid != task.uid).then(|| mover.id.clone());
    others.into_iter().filter(|other| !moving.contains(other)).map(|other| TeamTie { member: member.clone(), other }).collect()
}

/// What stands in the way of `actor` handing `task` over now, or nothing —
/// everything but the target, which only the caller knows: the rule the
/// transfer applies and a menu asks. Its live links come last, so they are
/// then all that is in the way, and the person may agree to drop them
/// ([`transfer_task`]). Only live links tie a task to its team: a resolved
/// blocker holds nothing, a closed dependant waits on nothing, and a closed
/// task of the family neither — the move takes those links off. A link
/// inside a moving family moves with it.
pub fn transfer_problem(board: &Board, task: &Task, actor: &Actor) -> Option<TaskRefusal> {
    if let Err(refusal) = on_team(actor, &task.team_id) {
        return Some(refusal);
    }
    if !manages_board(actor) {
        return Some(TaskRefusal::NotYoursToTransfer);
    }
    if !task.status.is_open() {
        return Some(TaskRefusal::TransferClosed { status: task.status });
    }
    let movers = transfer_family(board, task);
    let moving: Vec<String> = movers.iter().map(|mover| mover.id.clone()).collect();
    let (mut blockers, mut dependants) = (Vec::new(), Vec::new());
    for mover in movers.iter().filter(|mover| mover.status.is_open()) {
        blockers.extend(ties(task, mover, keys(board.open_blockers_of(mover)), &moving));
        dependants.extend(ties(task, mover, keys(board.unblocks(mover).into_iter().filter(|other| other.status.is_open()).collect()), &moving));
    }
    (!blockers.is_empty() || !dependants.is_empty()).then_some(TaskRefusal::TransferLinked { blockers, dependants })
}

/// Hands `task` to `teams.to`, as `actor` asks at `at`, and answers the task
/// as it now stands — or says why not, and then the board is as it was.
///
/// What moves, where it lands and the epic it leaves are `transfer_plan`'s.
/// No blocker link may cross teams, so the ones that hold nothing
/// go both ways: resolved blockers, and the moving tasks from the closed
/// ones that named them (one reopened would otherwise wait on another team's
/// task). Live ones go too when the person `agreed` to every one of them: one
/// they were not shown refuses it all. An agent's agreement counts for
/// nothing. A link inside the family moves with it; the task leaves its own
/// parent; a copy's link is a fact and stays. Each log says
/// `transferred: A → B` and, before it, every field the move reset.
pub fn transfer_task(board: &mut Board, task: &Arc<Task>, teams: &TransferTeams, agreed: Option<&AgreedLinks>, actor: &Actor, at: i64) -> Result<Arc<Task>, TaskRefusal> {
    // The team it leaves is named into its log: a call that names another
    // than the task's own would write a move that never was.
    if teams.from.id != task.team_id {
        return Err(TaskRefusal::NotOnTeam);
    }
    if teams.to.id == task.team_id {
        return Err(TaskRefusal::TransferSameTeam);
    }
    match transfer_problem(board, task, actor) {
        None => {}
        Some(TaskRefusal::TransferLinked { blockers, dependants }) if *actor == Actor::User && agreed.is_some_and(|agreed| agreed.cover(&blockers, &dependants)) => {}
        Some(problem) => return Err(problem),
    }
    let by = actor.name();
    let plan = transfer_plan(board, task);
    let movers: Vec<Arc<Task>> = plan.movers.iter().filter_map(|mover| board.find(&mover.id).cloned()).collect();
    let moving: BTreeSet<String> = movers.iter().map(|mover| mover.uid.clone()).collect();
    let moving_ids: Vec<String> = movers.iter().map(|mover| mover.id.clone()).collect();
    // Everything is read off the board as it stood, then written.
    let mut moved: Vec<(Arc<Task>, bool)> = Vec::new();
    for (mover, status) in movers.iter().zip(plan.movers.iter().map(|mover| mover.lands)) {
        let waited = board.blockers_of(mover);
        let kept: Vec<String> = keys(waited.iter().filter(|blocker| moving.contains(&blocker.uid)).copied().collect());
        let waited = keys(waited);
        let epic = plan.leaves_epic.clone().filter(|_| mover.uid == task.uid);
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
