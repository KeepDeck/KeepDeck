//! Putting a task on the board: made new, or copied from another. A task
//! made here takes the next key the
//! board's counter gives, and the uid the app drew for it — the domain draws
//! no random numbers.

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::blockers::validate_blockers;
use super::board::{keys, Board};
use super::change::{edit_parent, entry, logged, manages_board, may_label, normalize_ids, on_team, team_of, validate_assignee, Context};
use super::family::{parent_problem, Joining};
use super::log::joined;
use super::model::{Actor, LogLink, RelationKind, RelationTag, Task, TaskField, TaskKind, TaskPriority, TaskRelation, TaskStatus, TASK_KEY_PREFIX};
use super::refusal::TaskRefusal;
use super::board::COUNTER_MAX;
use super::text::{body_problem, kept_title, normalize_labels, title_problem, trimmed};

/// The statuses a task may be made in: on the ladder, or parked.
pub const CREATE_STATUSES: [TaskStatus; 2] = [TaskStatus::Todo, TaskStatus::Backlog];

/// What a caller asks a new task to be, spelled as the page's
/// `CreateTaskInput`. Its status and kind are words as a caller sent them:
/// this is where one the board does not know is refused.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "tasks/")]
pub struct NewTask {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub assignment: Option<InitialAssignment>,
    #[serde(rename = "parentAssignmentV", default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub parent_assignment_v: Option<u32>,
    #[serde(rename = "blocksAssignmentV", default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub blocks_assignment_v: Option<u32>,
    /// The team it is made on — the caller's own when it names none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub team_id: Option<String>,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub body: Option<String>,
    /// A role address, or the pool — absent or `null` alike.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub assignee: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub priority: Option<TaskPriority>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub blocked_by: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub artifacts: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub labels: Option<Vec<String>>,
    /// Where it starts: `todo`, the default, or parked in `backlog`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub status: Option<String>,
    /// A kind the board knows, or none: any task may have others under it, so
    /// each is made a `task`, whichever is named.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub kind: Option<String>,
    /// The task it is made under, by key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub parent: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "tasks/")]
pub enum InitialAssignment {
    None,
}

/// Puts a task on the board, with `uid`, as `actor` asks — or says why not,
/// and then the board is as it was. A role that does not run the board
/// makes a task for itself or for the pool, at the default priority: what
/// to do next is its to say, whom it goes to and how urgently is whoever
/// runs the board's.
pub fn create_task(board: &mut Board, input: &NewTask, actor: &Actor, ctx: Context<'_>, uid: &str) -> Result<Arc<Task>, TaskRefusal> {
    let team_id = match input.assignment {
        Some(InitialAssignment::None) => {
            if !manages_board(actor) || input.team_id.is_some() {
                return Err(TaskRefusal::NotYoursToAssign { field: TaskField::Team });
            }
            if input.assignee.is_some() {
                return Err(TaskRefusal::NoTeamNamed);
            }
            None
        }
        None => {
            let team = team_of(actor, input.team_id.as_deref())?;
            if team.trim().is_empty() {
                return Err(TaskRefusal::NoTeamNamed);
            }
            // Delegation creates work in the other team's pool. Only that
            // team (or the user) may choose one of its roles.
            if !manages_board(actor) || input.assignee.is_some() {
                on_team(actor, Some(team))?;
            }
            Some(team.to_owned())
        }
    };
    if board.next_id() >= COUNTER_MAX {
        return Err(TaskRefusal::CounterExhausted);
    }
    if let Some(problem) = title_problem(&input.title) {
        return Err(problem);
    }
    let body = input.body.clone().unwrap_or_default();
    if let Some(problem) = body_problem(&body) {
        return Err(problem);
    }
    let assignee = input.assignee.clone();
    let priority = input.priority.unwrap_or_default();
    if !manages_board(actor) {
        if assignee.as_deref().is_some_and(|assignee| assignee != actor.name()) {
            return Err(TaskRefusal::NotYoursToAssign { field: TaskField::Assignee });
        }
        if priority != TaskPriority::default() {
            return Err(TaskRefusal::NotYoursToAssign { field: TaskField::Priority });
        }
    }
    validate_assignee(assignee.as_ref(), ctx.roster)?;
    let blocked_by = normalize_ids(input.blocked_by.as_deref().unwrap_or_default());
    validate_blockers(board, None, &blocked_by)?;
    let status_word = input.status.as_deref().unwrap_or(TaskStatus::Todo.name());
    let Some(status) = CREATE_STATUSES.into_iter().find(|status| status.name() == status_word) else {
        return Err(TaskRefusal::BadCreateStatus { status: status_word.into(), allowed: CREATE_STATUSES.to_vec() });
    };
    let labels = normalize_labels(input.labels.as_deref().unwrap_or_default())?;
    // The change's labelling rule: a member that does not run the board
    // labels only what it holds — never a pool task it could not touch again.
    if !labels.is_empty() && !may_label(actor, assignee.as_deref()) {
        return Err(TaskRefusal::NotYoursToLabel { assignee });
    }
    let kind_word = input.kind.as_deref().unwrap_or(TaskKind::Task.name());
    if TaskKind::named(kind_word).is_none() {
        return Err(TaskRefusal::BadCreateKind { value: kind_word.into(), allowed: TaskKind::ALL.to_vec() });
    }
    // Validated: every one is on the board.
    let blocker_uids: Vec<String> = blocked_by.iter().filter_map(|id| board.find(id)).map(|blocker| blocker.uid.clone()).collect();
    let blocker_uids: Vec<&str> = blocker_uids.iter().map(String::as_str).collect();
    let parent = input.parent.as_deref().map(trimmed).filter(|parent| !parent.is_empty());
    let epic = match parent {
        None => None,
        Some(parent) => {
            if let Some(parent) = board.find(parent) {
                edit_parent(actor, parent, team_id.as_deref())?;
            }
            let joining = Joining { status, uid: None };
            if let Some(problem) = parent_problem(board, joining, parent, &blocker_uids) {
                return Err(problem);
            }
            board.find(parent).map(|epic| epic.uid.clone())
        }
    };
    let task = Arc::new(Task {
        uid: uid.into(),
        id: format!("{TASK_KEY_PREFIX}{}", board.next_id()),
        team_id,
        assignment_v: 0,
        author_team_id: actor.team().map(str::to_owned),
        kind: TaskKind::Task,
        title: kept_title(&input.title),
        body,
        body_v: 1,
        briefs: Vec::new(),
        status,
        priority,
        assignee,
        author: actor.name().into(),
        artifacts: normalize_ids(input.artifacts.as_deref().unwrap_or_default()),
        labels,
        comments: Vec::new(),
        log: Vec::new(),
        created: ctx.at,
        updated: ctx.at,
    });
    board.add(Arc::clone(&task));
    board.set_blockers(&task, &blocker_uids, ctx.at, Some(actor));
    if let Some(epic) = epic {
        board.set_epic(&task, Some(&epic), ctx.at, Some(actor));
    }
    Ok(task)
}

/// A field a copy left at its default, and what its source had there.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "tasks/")]
pub struct NotCarried {
    pub field: NotCarriedField,
    pub was: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "tasks/")]
pub enum NotCarriedField {
    Priority,
    Labels,
    Parent,
}

/// A copy, as it was made: the copy, its source as it now stands, and what
/// the copy left at its default.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Copied {
    pub copy: Arc<Task>,
    pub source: Arc<Task>,
    pub not_carried: Vec<NotCarried>,
}

/// Where a copy of a task would stand: what the page shows before it is
/// asked, and what `duplicate_task` carries out.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "tasks/")]
pub struct CopyPlan {
    /// Parked with its source in the backlog, else in todo.
    pub lands: TaskStatus,
    /// The source's epic, while it is open: the copy goes under it.
    pub epic: Option<String>,
    /// The source's epic, when the copy may not go under it.
    pub leaves_epic: Option<String>,
}

/// Where a copy of `source` made now would stand.
pub fn copy_plan(board: &Board, source: &Task, actor: &Actor) -> CopyPlan {
    let lands = if source.status == TaskStatus::Backlog { TaskStatus::Backlog } else { TaskStatus::Todo };
    let joining = Joining { status: lands, uid: None };
    let (epic, leaves_epic) = match board.epic_of(source) {
        // Copying keeps only parents on the caller's team, even when the
        // manager could explicitly link the copy to a project parent later.
        Some(parent) if on_team(actor, parent.team_id.as_deref()).is_ok() && parent_problem(board, joining, &parent.id, &[]).is_none() => (Some(parent.id.clone()), None),
        left => (None, left.map(|parent| parent.id.clone())),
    };
    CopyPlan { lands, epic, leaves_epic }
}

/// A copy of `source`, made as a fresh task with `uid`: its title, brief,
/// priority, labels, artifacts and the blockers that still hold, on its
/// team, in todo — or in the backlog when the source is parked — and held by
/// no one. Not its comments, its log, its dates or its assignee: a copy
/// starts its own history, which opens with where it came from, and the
/// source's log says where it was copied to.
///
/// By the create's own rules: what the actor may not set at creation is left
/// at its default rather than refusing the copy, and said (`not_carried`). A
/// copy of a parent has no tasks under it; a copy goes under the source's
/// parent while it is open and the actor can edit it. A copy is nearly a read of the
/// source: its log records it, but its `updated` stays.
pub fn duplicate_task(board: &mut Board, source: &Arc<Task>, actor: &Actor, ctx: Context<'_>, uid: &str) -> Result<Copied, TaskRefusal> {
    on_team(actor, source.team_id.as_deref())?;
    let priority = if manages_board(actor) { source.priority } else { TaskPriority::default() };
    let labels = if may_label(actor, None) { source.labels.clone() } else { Vec::new() };
    let plan = copy_plan(board, source, actor);
    let input = NewTask {
        team_id: source.team_id.clone(),
        parent_assignment_v: None,
        blocks_assignment_v: None,
        assignment: source.team_id.is_none().then_some(InitialAssignment::None),
        title: source.title.clone(),
        body: Some(source.body.clone()),
        assignee: None,
        priority: Some(priority),
        blocked_by: Some(keys(board.open_blockers_of(source))),
        artifacts: Some(source.artifacts.clone()),
        labels: Some(labels.clone()),
        status: Some(plan.lands.name().into()),
        kind: None,
        parent: plan.epic,
    };
    let made = create_task(board, &input, actor, ctx, uid)?;
    let copy = Arc::new(logged(&made, [entry(ctx.at, actor, LogLink::CopiedFrom, None, Some(source.id.clone()))], ctx.at));
    let original = Arc::new(logged(source, [entry(ctx.at, actor, LogLink::CopiedTo, None, Some(copy.id.clone()))], source.updated));
    board.replace_task(Arc::clone(&copy));
    board.replace_task(Arc::clone(&original));
    board.link(TaskRelation {
        kind: RelationTag::Known(RelationKind::CopiedFrom),
        from: copy.uid.clone(),
        to: source.uid.clone(),
        at: ctx.at,
        by: Some(actor.name().to_owned()),
        by_team_id: actor.team().map(str::to_owned),
    });
    let mut not_carried = Vec::new();
    if priority != source.priority {
        not_carried.push(NotCarried { field: NotCarriedField::Priority, was: source.priority.name().into() });
    }
    if labels.len() < source.labels.len() {
        not_carried.push(NotCarried { field: NotCarriedField::Labels, was: joined(&source.labels).unwrap_or_default() });
    }
    if let Some(epic) = plan.leaves_epic {
        not_carried.push(NotCarried { field: NotCarriedField::Parent, was: epic });
    }
    Ok(Copied { copy, source: original, not_carried })
}

#[cfg(test)]
mod tests;
