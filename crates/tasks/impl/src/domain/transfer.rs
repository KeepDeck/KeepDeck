//! An assignment changes one project task. The old wire request remains
//! decodable, so a stale client can be told to refresh without losing links.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::model::{Actor, Task, TaskField, TaskLogEntry};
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

/// Agents act on the current assignment. Honour a guard from an older
/// caller, and keep the page's protection against stale edits.
pub(super) fn version(actor: &Actor, task: &Task, expected: Option<u32>) -> Result<(), TaskRefusal> {
    match expected {
        None if matches!(actor, Actor::User) && task.assignment_v != 0 => Err(TaskRefusal::VersionRequired),
        Some(v) if v != task.assignment_v => Err(TaskRefusal::AssignmentChanged {
            team_id: task.team_id.clone(),
            assignment_v: task.assignment_v,
        }),
        _ => Ok(()),
    }
}

/// A manager can send its own work anywhere in the project. Unassigned
/// work may only be taken for the caller's own team.
pub(super) fn authorize(actor: &Actor, from: Option<&str>, to: Option<&str>) -> Result<(), TaskRefusal> {
    match actor {
        Actor::User => Ok(()),
        Actor::Agent { team_id, manages_board: true, .. }
            if from.or(to) == Some(team_id.as_str()) => Ok(()),
        Actor::Agent { .. } => Err(TaskRefusal::NotYoursToTransfer),
    }
}

/// Also used by reconciliation. No actor means the system released a
/// disbanded team. The assignment and role change share one version.
pub(super) fn assign(task: &mut Task, to: Option<String>, actor: Option<&Actor>, at: i64) {
    let line = |field: TaskField, was, now| TaskLogEntry {
        at,
        from: actor.map(Actor::name).unwrap_or_default().into(),
        author_team_id: actor.and_then(Actor::team).map(str::to_owned),
        system: actor.is_none(),
        field: field.into(),
        was,
        now,
    };
    if let Some(role) = task.assignee.take() {
        task.log.push(line(TaskField::Assignee, Some(role), None));
    }
    task.log.push(line(TaskField::Team, task.team_id.take(), to.clone()));
    task.team_id = to;
    task.assignment_v = task.assignment_v.saturating_add(1);
    task.updated = at;
}

#[cfg(test)]
mod tests;
