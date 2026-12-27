//! Every way a task changes, and who may change it — asked by the commands
//! and the page alike. A refusal is a code;
//! nothing here writes words.
//!
//! Authority is one power, running the board, which the actor's role grants
//! or not: whoever runs it sets the queue and accepts work; a member that
//! does not moves only its own task along the ladder; the person runs every
//! board and walks no ladder at all. A prohibition binds the act, never the
//! channel.

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::blockers::validate_blockers;
use super::board::{keys, Board};
use super::family::{parent_problem, raise_parents, Joining, Stood};
use super::hold::Hold;
use super::ladder::{moved, reachable_statuses};
use super::log::joined;
use super::model::{Actor, LogField, Task, TaskBrief, TaskComment, TaskField, TaskLogEntry, TaskPriority, TaskStatus};
use super::refusal::{CappedField, TaskRefusal};
use super::text::{body_problem, comment_problem, kept, kept_title, normalize_label, normalize_labels, title_problem, trimmed};

/// One change asked of one task, spelled as the page's `TaskChange`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", tag = "kind")]
#[ts(export, export_to = "tasks/")]
pub enum TaskChange {
    /// Take a pool task for yourself, without starting it.
    Claim,
    Assign { assignee: Option<String> },
    Status { to: TaskStatus },
    Priority { to: TaskPriority },
    Title { to: String },
    Body { to: String },
    BlockedBy { to: Vec<String> },
    /// The epic the task is under, by key, or none.
    Parent { to: Option<String> },
    /// One blocker on, or off — applied to the blockers as they stand when
    /// the change lands, so one set meanwhile stays.
    AddBlocker { id: String },
    RemoveBlocker { id: String },
    /// The whole list, replacing what is there.
    Artifacts { to: Vec<String> },
    /// One artifact on, last, or off — applied to the list as it stands when
    /// the change lands, so one attached meanwhile stays.
    AddArtifact { id: String },
    RemoveArtifact { id: String },
    /// The whole set, replacing what is there.
    Labels { to: Vec<String> },
    /// One label on, or off — applied to the labels as they stand when the
    /// change lands, so one put on meanwhile stays.
    AddLabel { label: String },
    RemoveLabel { label: String },
    Comment { body: String },
}

/// What a change is judged and stamped with besides the board.
#[derive(Clone, Copy, Debug)]
pub struct Context<'a> {
    /// The role addresses on the task's team — what an assignee must be.
    pub roster: &'a [String],
    /// When it is made, in milliseconds since the epoch.
    pub at: i64,
}

/// The fields of `task` that differ from what `before` held of it, as a
/// command reports what it changed — its blockers and its epic read off
/// each board's links. A task `before` did not hold changed none: it is
/// new.
pub fn changed_fields(before: &Board, after: &Board, task: &Task) -> Vec<TaskField> {
    let Some(was) = before.by_uid(&task.uid) else { return Vec::new() };
    let epic = |board: &Board, task: &Task| board.epic_of(task).map(|epic| epic.id.clone());
    TaskField::ALL
        .into_iter()
        .filter(|field| match field {
            TaskField::Team => was.team_id != task.team_id,
            TaskField::Status => was.status != task.status,
            TaskField::Assignee => was.assignee != task.assignee,
            TaskField::Priority => was.priority != task.priority,
            TaskField::Title => was.title != task.title,
            TaskField::Body => was.body != task.body,
            TaskField::BlockedBy => keys(before.blockers_of(was)) != keys(after.blockers_of(task)),
            TaskField::Parent => epic(before, was) != epic(after, task),
            TaskField::Artifacts => was.artifacts != task.artifacts,
            TaskField::Labels => was.labels != task.labels,
        })
        .collect()
}

/// Whether `actor` runs the board it acts on: the person, or an agent whose
/// role grants it. The one predicate every power over the board asks.
pub fn manages_board(actor: &Actor) -> bool {
    match actor {
        Actor::User => true,
        Actor::Agent { manages_board, .. } => *manages_board,
    }
}

/// The team a call is of: the one it names, else the caller's own. The
/// person has no team of its own, so it names one.
pub fn team_of<'a>(actor: &'a Actor, named: Option<&'a str>) -> Result<&'a str, TaskRefusal> {
    named.or_else(|| actor.team()).ok_or(TaskRefusal::NoTeamNamed)
}

/// The person passes; an agent must stand on `team_id`.
pub(super) fn on_team(actor: &Actor, team_id: Option<&str>) -> Result<(), TaskRefusal> {
    match actor {
        Actor::Agent { team_id: team, .. } if Some(team.as_str()) != team_id => Err(TaskRefusal::NotOnTeam),
        Actor::User | Actor::Agent { .. } => Ok(()),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum EditScope {
    Standard,
    Planning,
}

/// A board manager can plan open project work without taking it for a team.
/// All other edits still require the usual team and role checks.
pub(super) fn edit_scope(actor: &Actor, task: &Task) -> Result<EditScope, TaskRefusal> {
    let assignment = super::model::Assignment::from_fields(task.team_id.as_deref(), task.assignee.as_deref()).ok_or(TaskRefusal::NoTeamNamed)?;
    if assignment.team().is_none() && task.status.is_open() && actor.team().is_some() {
        return if manages_board(actor) { Ok(EditScope::Planning) } else { Err(TaskRefusal::TeamRequired) };
    }
    on_team(actor, assignment.team())?;
    Ok(EditScope::Standard)
}

/// Attaching or detaching changes the parent's set of subtasks. A manager
/// planning a project parent may link only their own team's or unassigned work.
pub(super) fn edit_parent(actor: &Actor, parent: &Task, child_team: Option<&str>) -> Result<(), TaskRefusal> {
    let scope = edit_scope(actor, parent).map_err(|_| TaskRefusal::CrossTeamEpic { id: parent.id.clone() })?;
    if scope == EditScope::Planning && child_team.is_some() {
        on_team(actor, child_team)?;
    }
    Ok(())
}

/// A field only whoever runs the board sets.
fn manager_sets(actor: &Actor, field: TaskField) -> Result<(), TaskRefusal> {
    if manages_board(actor) {
        Ok(())
    } else {
        Err(TaskRefusal::NotYoursToAssign { field })
    }
}

/// Whether `actor` sets `task`'s labels: whoever runs the board, and the
/// assignee on its own task — a label is how it files what it holds.
pub(super) fn may_label(actor: &Actor, assignee: Option<&str>) -> bool {
    manages_board(actor) || matches!(actor, Actor::Agent { role, .. } if assignee == Some(role.as_str()))
}

/// One line of a task's log.
pub(super) fn entry(at: i64, actor: &Actor, field: impl Into<LogField>, was: Option<String>, now: Option<String>) -> TaskLogEntry {
    TaskLogEntry { at, from: actor.name().into(), author_team_id: actor.team().map(str::to_owned), system: false, field: field.into(), was, now }
}

/// `task` with `entries` added to its log, changed at `at` — the fields the
/// entries tell of are the caller's to set.
pub(super) fn logged(task: &Task, entries: impl IntoIterator<Item = TaskLogEntry>, at: i64) -> Task {
    let mut next = task.clone();
    next.log.extend(entries);
    next.updated = at;
    next
}

/// Keys as a caller named them: trimmed, each once, the blank ones dropped.
pub(super) fn normalize_ids(ids: &[String]) -> Vec<String> {
    let mut kept: Vec<String> = Vec::with_capacity(ids.len());
    for id in ids.iter().map(|id| trimmed(id)).filter(|id| !id.is_empty()) {
        if !kept.iter().any(|seen| seen == id) {
            kept.push(id.to_string());
        }
    }
    kept
}

/// Whether two lists kept as sets — keys, labels — hold the same items, in
/// any order.
pub(super) fn same_set(a: &[String], b: &[String]) -> bool {
    a.len() == b.len() && a.iter().all(|item| b.contains(item))
}

/// Whether `assignee` may hold a task of the team whose role addresses are
/// `roster`: one of them, or the pool.
pub(super) fn validate_assignee(assignee: Option<&String>, roster: &[String]) -> Result<(), TaskRefusal> {
    match assignee.filter(|assignee| assignee.trim().is_empty() || !roster.contains(assignee)) {
        Some(stranger) => Err(TaskRefusal::AssigneeNotOnTeam { assignee: stranger.clone() }),
        None => Ok(()),
    }
}

/// Applies `changes` to `task`, a task on `board`, as `actor` asks in one call
/// — or says why not, and then the board may hold the ones before the refused:
/// a caller asks it of a copy. Each is made on the board the one before it
/// left. A move of the status comes after every other change, whatever order
/// it was asked in: the task goes under its parent, or gets its blockers,
/// before it is moved — so a task is closed first, in a call of its own, to go
/// under a closed parent. Work the call as a whole began under parents that
/// have not puts them in progress with it. Answers the task as it now stands:
/// the same one when nothing changed, and then neither did the board.
pub fn transition(board: &mut Board, task: &Arc<Task>, changes: &[TaskChange], actor: &Actor, ctx: Context<'_>) -> Result<Arc<Task>, TaskRefusal> {
    let scope = edit_scope(actor, task)?;
    if scope == EditScope::Planning && changes.iter().any(|change| matches!(change, TaskChange::Claim | TaskChange::Assign { .. })) {
        return Err(TaskRefusal::TeamRequired);
    }
    let stood = Stood::of(board, task);
    let (moves, rest): (Vec<&TaskChange>, Vec<&TaskChange>) = changes.iter().partition(|change| matches!(change, TaskChange::Status { .. }));
    let mut now = Arc::clone(task);
    for change in rest.into_iter().chain(moves) {
        if let Some(mut next) = change_task(board, &now, change, actor, ctx)? {
            if next.assignee != now.assignee {
                next.assignment_v = now.assignment_v.checked_add(1).ok_or(TaskRefusal::CounterExhausted)?;
            }
            now = Arc::new(next);
            board.replace_task(Arc::clone(&now));
        }
    }
    raise_parents(board, &stood, &now, actor, ctx.at);
    Ok(now)
}

/// The task as `change` leaves it, `None` when it changes nothing; a change
/// of its links is made on `board` once every check has passed.
fn change_task(board: &mut Board, task: &Task, change: &TaskChange, actor: &Actor, ctx: Context<'_>) -> Result<Option<Task>, TaskRefusal> {
    let by = actor.name();
    let at = ctx.at;
    match change {
        TaskChange::Claim => claim(board, task, actor, at),
        TaskChange::Assign { assignee } => {
            manager_sets(actor, TaskField::Assignee)?;
            if task.team_id.is_none() && assignee.is_some() {
                return Err(TaskRefusal::NoTeamNamed);
            }
            validate_assignee(assignee.as_ref(), ctx.roster)?;
            if *assignee == task.assignee {
                return Ok(None);
            }
            let mut next = logged(task, [entry(at, actor, TaskField::Assignee, task.assignee.clone(), assignee.clone())], at);
            next.assignee = assignee.clone();
            Ok(Some(next))
        }
        TaskChange::Status { to } => match moved(board, task, *to, actor, at) {
            Err(TaskRefusal::IllegalTransition { from, to, .. }) => {
                Err(TaskRefusal::IllegalTransition { from, to, reachable: Some(reachable_statuses(board, task, actor)) })
            }
            other => other,
        },
        TaskChange::Priority { to } => {
            manager_sets(actor, TaskField::Priority)?;
            if *to == task.priority {
                return Ok(None);
            }
            let mut next = logged(task, [entry(at, actor, TaskField::Priority, Some(task.priority.name().into()), Some(to.name().into()))], at);
            next.priority = *to;
            Ok(Some(next))
        }
        TaskChange::Title { to } => {
            manager_sets(actor, TaskField::Title)?;
            if let Some(problem) = title_problem(to) {
                return Err(problem);
            }
            let title = kept_title(to);
            if title == task.title {
                return Ok(None);
            }
            let mut next = logged(task, [entry(at, actor, TaskField::Title, Some(task.title.clone()), Some(title.clone()))], at);
            next.title = title;
            Ok(Some(next))
        }
        TaskChange::Body { to } => {
            manager_sets(actor, TaskField::Body)?;
            if let Some(problem) = body_problem(to) {
                return Err(problem);
            }
            if *to == task.body {
                return Ok(None);
            }
            // The previous brief becomes a version; the log says which
            // version replaced which, by whom and when, and holds no text.
            let v = task.body_v + 1;
            let mut next = logged(task, [entry(at, actor, TaskField::Body, Some(task.body_v.to_string()), Some(v.to_string()))], at);
            next.briefs.push(TaskBrief { v: task.body_v, body: task.body.clone() });
            next.body = to.clone();
            next.body_v = v;
            Ok(Some(next))
        }
        TaskChange::BlockedBy { to } => {
            manager_sets(actor, TaskField::BlockedBy)?;
            let ids = normalize_ids(to);
            validate_blockers(board, Some(task), &ids)?;
            let was = keys(board.blockers_of(task));
            if same_set(&ids, &was) {
                return Ok(None);
            }
            // Validated: every one is on the board.
            let uids: Vec<String> = ids.iter().filter_map(|id| board.find(id)).map(|blocker| blocker.uid.clone()).collect();
            let uids: Vec<&str> = uids.iter().map(String::as_str).collect();
            board.set_blockers(task, &uids, at, Some(actor));
            // Both sides in board order: a set named in another order is the
            // same set, and the log does not say otherwise.
            let now = keys(board.blockers_of(task));
            Ok(Some(logged(task, [entry(at, actor, TaskField::BlockedBy, joined(&was), joined(&now))], at)))
        }
        TaskChange::Parent { to } => {
            manager_sets(actor, TaskField::Parent)?;
            let id = to.as_deref().map(trimmed);
            for parent in board.epic_of(task).into_iter().chain(id.and_then(|id| board.find(id))) {
                edit_parent(actor, parent, task.team_id.as_deref())?;
            }
            let was = board.epic_of(task).map(|epic| epic.id.clone());
            if id == was.as_deref() {
                return Ok(None);
            }
            let epic = match id {
                None => None,
                Some(id) => {
                    if let Some(problem) = parent_problem(board, Joining::from(task), id, &[]) {
                        return Err(problem);
                    }
                    board.find(id).map(|epic| epic.uid.clone())
                }
            };
            board.set_epic(task, epic.as_deref(), at, Some(actor));
            Ok(Some(logged(task, [entry(at, actor, TaskField::Parent, was, id.map(str::to_owned))], at)))
        }
        TaskChange::AddBlocker { id } => {
            let mut to = keys(board.blockers_of(task));
            to.push(id.clone());
            change_task(board, task, &TaskChange::BlockedBy { to }, actor, ctx)
        }
        TaskChange::RemoveBlocker { id } => {
            let to = keys(board.blockers_of(task)).into_iter().filter(|blocker| blocker != id).collect();
            change_task(board, task, &TaskChange::BlockedBy { to }, actor, ctx)
        }
        TaskChange::Artifacts { to } => {
            // Any member attaches: the assignee's report belongs on its task.
            let ids = normalize_ids(to);
            if ids == task.artifacts {
                return Ok(None);
            }
            let mut next = logged(task, [entry(at, actor, TaskField::Artifacts, joined(&task.artifacts), joined(&ids))], at);
            next.artifacts = ids;
            Ok(Some(next))
        }
        TaskChange::AddArtifact { id } => {
            let mut to = task.artifacts.clone();
            to.push(id.clone());
            change_task(board, task, &TaskChange::Artifacts { to }, actor, ctx)
        }
        TaskChange::RemoveArtifact { id } => {
            let to = task.artifacts.iter().filter(|artifact| *artifact != id).cloned().collect();
            change_task(board, task, &TaskChange::Artifacts { to }, actor, ctx)
        }
        TaskChange::Labels { to } => {
            if !may_label(actor, task.assignee.as_deref()) {
                return Err(TaskRefusal::NotYoursToLabel { assignee: task.assignee.clone() });
            }
            let labels = normalize_labels(to)?;
            if labels == task.labels {
                return Ok(None);
            }
            let mut next = logged(task, [entry(at, actor, TaskField::Labels, joined(&task.labels), joined(&labels))], at);
            next.labels = labels;
            Ok(Some(next))
        }
        TaskChange::AddLabel { label } => {
            let mut to = task.labels.clone();
            to.push(label.clone());
            change_task(board, task, &TaskChange::Labels { to }, actor, ctx)
        }
        TaskChange::RemoveLabel { label } => {
            let gone = normalize_label(label);
            let to = task.labels.iter().filter(|label| **label != gone).cloned().collect();
            change_task(board, task, &TaskChange::Labels { to }, actor, ctx)
        }
        TaskChange::Comment { body } => {
            if let Some(problem) = comment_problem(body) {
                return Err(problem);
            }
            // Ordinals never repeat: the next is one past the highest.
            let n = task.comments.iter().map(|comment| comment.n).max().unwrap_or(0) + 1;
            let mut next = task.clone();
            next.comments.push(TaskComment { n, at, author_team_id: actor.team().map(str::to_owned), from: by.into(), body: kept(CappedField::Comment, body).into_owned() });
            next.updated = at;
            Ok(Some(next))
        }
    }
}

/// A pool task given to the agent asking, without starting it: in todo, and
/// with nothing to hold its start.
fn claim(board: &Board, task: &Task, actor: &Actor, at: i64) -> Result<Option<Task>, TaskRefusal> {
    let Actor::Agent { role, .. } = actor else { return Err(TaskRefusal::ClaimNeedsAnAgent) };
    if task.assignee.as_deref() == Some(role.as_str()) {
        return Ok(None);
    }
    if let Some(holder) = &task.assignee {
        return Err(TaskRefusal::AlreadyClaimed { assignee: holder.clone() });
    }
    if task.status != TaskStatus::Todo {
        return Err(TaskRefusal::IllegalTransition { from: task.status, to: TaskStatus::InProgress, reachable: None });
    }
    if let Some(problem) = Hold::of(board, task).problem(TaskStatus::InProgress) {
        return Err(problem);
    }
    let mut next = logged(task, [entry(at, actor, TaskField::Assignee, None, Some(role.clone()))], at);
    next.assignee = Some(role.clone());
    Ok(Some(next))
}

#[cfg(test)]
mod tests;
