//! An intent: what a caller asks of the board, decided whole on the board as
//! it stands — all of it, or none.

use std::collections::BTreeSet;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::domain::board::Board;
use crate::domain::change::{changed_fields, transition, Context, TaskChange};
use crate::domain::create::{create_task, duplicate_task, NewTask, NotCarried};
use crate::domain::model::{Actor, Task, TaskField, TaskStatus};
use crate::domain::refusal::TaskRefusal;
use crate::domain::text::trimmed;
use crate::domain::transfer::{assign, authorize, version, AgreedLinks, TransferTeams};

/// One thing a caller asks of the board, as the page and the agents ask it
/// today: changes to one task, applied in order; a task made, copied or
/// handed to another team. The uid a new task takes is drawn by the app.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", tag = "kind")]
#[ts(export, export_to = "tasks/")]
pub enum Op {
    /// Changes to the task `id`, each on the board the one before it left.
    Change {
        id: String,
        changes: Vec<TaskChange>,
        #[serde(rename = "expectedAssignmentV", default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        expected_assignment_v: Option<u32>,
        #[serde(rename = "expectedParent", default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        expected_parent: Option<String>,
        #[serde(rename = "parentAssignmentV", default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        parent_assignment_v: Option<u32>,
        #[serde(rename = "oldParentAssignmentV", default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        old_parent_assignment_v: Option<u32>,
        #[serde(rename = "expectedBlockers", default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        expected_blockers: Option<Vec<String>>,
    },
    // Older pages sent separate take and release intents. They have no
    // separate policy and are not offered to new callers.
    #[ts(skip)]
    AcceptTeam {
        id: String,
        #[serde(rename = "expectedAssignmentV")]
        expected_assignment_v: u32,
    },
    #[ts(skip)]
    ReleaseTeam {
        id: String,
        #[serde(rename = "expectedAssignmentV")]
        expected_assignment_v: u32,
    },
    ReassignTeam {
        id: String,
        to: Option<String>,
        #[serde(rename = "expectedAssignmentV", default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        expected_assignment_v: Option<u32>,
    },
    /// A task made, and with `blocks` the task that is to wait on it: both
    /// written, or neither.
    Create {
        task: NewTask,
        uid: String,
        #[ts(optional)]
        blocks: Option<String>,
    },
    Duplicate {
        id: String,
        uid: String,
        #[serde(rename = "expectedAssignmentV", default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        expected_assignment_v: Option<u32>,
    },
    /// A task handed to another team, with the live links the person agreed
    /// to drop for it.
    Transfer {
        id: String,
        teams: TransferTeams,
        #[ts(optional)]
        agreed: Option<AgreedLinks>,
    },
}

impl Op {
    /// The existing task this operation acts on, apart from linked tasks.
    pub(super) fn target(&self) -> Option<&str> {
        match self {
            Op::Create { .. } => None,
            Op::Change { id, .. } | Op::Duplicate { id, .. } | Op::Transfer { id, .. }
            | Op::AcceptTeam { id, .. } | Op::ReleaseTeam { id, .. } | Op::ReassignTeam { id, .. } => Some(id),
        }
    }
}

/// The board and task the person saw when choosing the operation.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "tasks/")]
pub struct IntentGuard {
    #[ts(type = "number")]
    pub life: u64,
    /// The task under the visible key, or none for creation.
    pub uid: Option<String>,
    /// The team whose roster the caller supplied for the existing task.
    #[ts(optional)]
    pub team_id: Option<String>,
}

impl IntentGuard {
    pub(super) fn check_task(&self, board: &Board, id: &str) -> Result<(), BoardRefusal> {
        let matches = |task: &Arc<Task>| self.uid.as_ref() == Some(&task.uid) && self.team_id.as_ref().is_none_or(|team| Some(team) == task.team_id.as_ref());
        if board.find(id).is_some_and(matches) {
            Ok(())
        } else {
            Err(BoardRefusal::UnknownTask { id: id.into() })
        }
    }
}

/// What an [`Op`] asked for, in a word.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "tasks/")]
pub enum AskedAct {
    /// A move, whatever else was changed with it.
    Move { to: TaskStatus },
    Edit,
    Create,
    Duplicate,
    Transfer,
}

impl Op {
    pub(super) fn target_team(&self) -> Option<&str> {
        match self {
            Op::Create { task, .. } => task.team_id.as_deref(),
            Op::ReassignTeam { to, .. } => to.as_deref(),
            _ => None,
        }
    }

    pub(super) fn assignment_target(&self) -> Option<&str> {
        match self {
            Op::AcceptTeam { id, .. } | Op::ReleaseTeam { id, .. } | Op::ReassignTeam { id, .. } => Some(id),
            _ => None,
        }
    }
}

impl AskedAct {
    pub fn of(op: &Op) -> AskedAct {
        match op {
            Op::Change { changes, .. } => {
                let to = changes.iter().rev().find_map(|change| if let TaskChange::Status { to } = change { Some(*to) } else { None });
                to.map_or(AskedAct::Edit, |to| AskedAct::Move { to })
            }
            Op::Create { .. } => AskedAct::Create,
            Op::Duplicate { .. } => AskedAct::Duplicate,
            Op::Transfer { .. } | Op::AcceptTeam { .. } | Op::ReleaseTeam { .. } | Op::ReassignTeam { .. } => AskedAct::Transfer,
        }
    }
}

/// Why the board did not take what was asked: the rules' refusal, or the
/// board's own.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(untagged)]
#[ts(export, export_to = "tasks/")]
pub enum Refusal {
    Task(TaskRefusal),
    Board(BoardRefusal),
}

impl From<TaskRefusal> for Refusal {
    fn from(refusal: TaskRefusal) -> Refusal {
        Refusal::Task(refusal)
    }
}

impl From<BoardRefusal> for Refusal {
    fn from(refusal: BoardRefusal) -> Refusal {
        Refusal::Board(refusal)
    }
}

/// The board's own refusals: what it does not hold, and the states in which
/// it takes nothing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case", tag = "kind")]
#[ts(export, export_to = "tasks/")]
pub enum BoardRefusal {
    UnknownTask { id: String },
    /// A transfer to a team the board does not know to be live.
    UnknownTeam { team: String },
    /// Nothing can be written to the store now, and why.
    ReadOnly { condition: Condition },
    /// The board does not hold together as read.
    Unreadable { fault: LoadFault },
    /// The board is still being read.
    Loading,
    /// The pane, its team or its workspace is closing.
    Closing,
    /// The workspace was forgotten: its board is gone, or going.
    Forgotten,
}

/// Why the store takes no write now.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export, export_to = "tasks/")]
pub enum Condition {
    Damaged,
    Missing,
    TooNew,
    /// The store has not said yet whether its file takes writes.
    Pending,
}

/// Why a board could not be read whole. The world's words travel as data.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case", tag = "kind")]
#[ts(export, export_to = "tasks/")]
pub enum LoadFault {
    /// Its rows do not hold together as one board.
    Inconsistent { detail: String },
    /// The store could not read it now; it is read again after a pause.
    Failed { cause: ReadFailure },
}

/// Why the store could not read a board now: a code, the world's words only
/// as data.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case", tag = "code")]
#[ts(export, export_to = "tasks/")]
pub enum ReadFailure {
    /// Another program holds the task database.
    Busy,
    /// No room on the disk.
    DiskFull,
    /// The disk refused; its words.
    Io { detail: String },
    /// The database cannot be read — damaged, missing, or a newer build's;
    /// the store's facts say which.
    Unusable,
    /// The store refused the read as malformed; its words.
    Invalid { detail: String },
    /// The store answered with a refusal only a write or a restore meets —
    /// a change that conflicts, one for a closed workspace, a database that
    /// is not to be replaced.
    Refused,
    /// The read gave no answer: it panicked, or ran past its limit.
    NoAnswer,
}

/// An intent decided: the board it leaves, the tasks it touched as they now
/// stand, and what a copy left at its default.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Decided {
    pub board: Board,
    pub tasks: Vec<Touched>,
    pub not_carried: Vec<NotCarried>,
}

/// A task an intent touched, as it then stood, and the fields of it the
/// intent changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Touched {
    pub task: Arc<Task>,
    pub changed: Vec<TaskField>,
}

/// `board` decided from `before`, touching `tasks`: each with the fields it changed.
fn decided(before: &Board, board: Board, tasks: Vec<Arc<Task>>, not_carried: Vec<NotCarried>) -> Decided {
    let tasks = tasks
        .into_iter()
        .map(|task| Touched {
            changed: changed_fields(before, &board, &task),
            task,
        })
        .collect();
    Decided { board, tasks, not_carried }
}

/// What a key in an op names: the task it acts on, a blocker it sets or
/// adds, one it takes off (an end of a link agreed to go too), or the epic it puts a task under.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Role {
    Task,
    Blocker,
    Unblocker,
    PreviousParent,
    Epic,
}

/// The keys `ids` mapped by `map`, each naming a `role`.
fn keys(ids: &[String], role: Role, map: &mut impl FnMut(&str, Role) -> Result<String, Refusal>) -> Result<Vec<String>, Refusal> {
    ids.iter().map(|key| map(key, role)).collect()
}

/// `op` with every key it names mapped by `map`, told what the key names.
fn rewrite(op: &Op, map: &mut impl FnMut(&str, Role) -> Result<String, Refusal>) -> Result<Op, Refusal> {
    Ok(match op {
        Op::Change { id, changes, expected_assignment_v, expected_parent, parent_assignment_v, old_parent_assignment_v, expected_blockers } => {
            let mut mapped = Vec::with_capacity(changes.len());
            for change in changes {
                mapped.push(match change {
                    TaskChange::BlockedBy { to } => TaskChange::BlockedBy { to: keys(to, Role::Blocker, map)? },
                    TaskChange::AddBlocker { id } => TaskChange::AddBlocker { id: map(id, Role::Blocker)? },
                    TaskChange::RemoveBlocker { id } => TaskChange::RemoveBlocker { id: map(id, Role::Unblocker)? },
                    TaskChange::Parent { to: Some(epic) } => TaskChange::Parent { to: Some(map(epic, Role::Epic)?) },
                    other => other.clone(),
                });
            }
            let expected_parent = match expected_parent {
                Some(key) if !key.is_empty() => Some(map(key, Role::PreviousParent)?),
                other => other.clone(),
            };
            let expected_blockers = expected_blockers.as_ref().map(|ids| keys(ids, Role::Unblocker, map)).transpose()?;
            Op::Change {
                id: map(id, Role::Task)?, changes: mapped, expected_assignment_v: *expected_assignment_v,
                expected_parent, parent_assignment_v: *parent_assignment_v,
                old_parent_assignment_v: *old_parent_assignment_v, expected_blockers,
            }
        }
        Op::Create { task, uid, blocks } => {
            let blocked_by = match &task.blocked_by {
                Some(ids) => Some(keys(ids, Role::Blocker, map)?),
                None => None,
            };
            let parent = match &task.parent {
                Some(epic) => Some(map(epic, Role::Epic)?),
                None => None,
            };
            let blocks = match blocks {
                Some(waiting) => Some(map(waiting, Role::Task)?),
                None => None,
            };
            Op::Create { task: NewTask { blocked_by, parent, ..task.clone() }, uid: uid.clone(), blocks }
        }
        Op::Duplicate { id, uid, expected_assignment_v } => Op::Duplicate { expected_assignment_v: *expected_assignment_v, id: map(id, Role::Task)?, uid: uid.clone() },
        Op::AcceptTeam { id, expected_assignment_v } => Op::AcceptTeam { id: map(id, Role::Task)?, expected_assignment_v: *expected_assignment_v },
        Op::ReleaseTeam { id, expected_assignment_v } => Op::ReleaseTeam { id: map(id, Role::Task)?, expected_assignment_v: *expected_assignment_v },
        Op::ReassignTeam { id, to, expected_assignment_v } => Op::ReassignTeam { id: map(id, Role::Task)?, to: to.clone(), expected_assignment_v: *expected_assignment_v },
        Op::Transfer { .. } => return Err(TaskRefusal::TransferReplaced.into()),
    })
}

/// The task `key` names on `board` as the rules read a key naming a `role`:
/// the task acted on and a blocker taken off by the key exactly as given, a
/// blocker set and an epic by the key trimmed.
fn named<'a>(board: &'a Board, key: &str, role: Role) -> Option<&'a Arc<Task>> {
    match role {
        Role::Task | Role::PreviousParent | Role::Unblocker => board.find(key),
        Role::Blocker | Role::Epic => board.find(trimmed(key)),
    }
}

/// What every key `op` names stood for on `board` when it was taken, in the
/// order `rewrite` meets them: a task, by its uid, or none. Deciding it again
/// follows those tasks under whatever keys they stand then.
pub(super) fn bind(board: &Board, op: &Op) -> Vec<Option<String>> {
    let mut binding = Vec::new();
    let _ = rewrite(op, &mut |key, role| {
        binding.push(named(board, key, role).map(|task| task.uid.clone()));
        Ok(key.to_string())
    });
    binding
}

/// `op` naming the tasks `binding` bound it to as `board` keys them now. A
/// key that named no task when taken names none now either, whatever stands
/// under it since. A task gone is refused as the rules refuse a key that
/// names nothing — but a blocker taken off that is gone is off already.
pub(super) fn rebind(board: &Board, op: &Op, binding: &[Option<String>]) -> Result<Op, Refusal> {
    let mut bound = binding.iter();
    rewrite(op, &mut |key, role| {
        let Some(uid) = bound.next().and_then(Option::as_deref) else { return Ok(String::new()) };
        match (board.by_uid(uid), role) {
            (Some(task), _) => Ok(task.id.clone()),
            (None, Role::Unblocker) => Ok(String::new()),
            (None, Role::Task) => Err(BoardRefusal::UnknownTask { id: key.to_string() }.into()),
            (None, Role::Blocker) => Err(TaskRefusal::UnknownBlocker { ids: vec![key.to_string()] }.into()),
            (None, Role::PreviousParent) => Err(TaskRefusal::ParentChanged.into()),
            (None, Role::Epic) => Err(TaskRefusal::UnknownEpic { id: key.to_string() }.into()),
        }
    })
}

/// `op` decided on `board` as `actor` asks, at `at`, the task's team's role
/// addresses being `roster` and the workspace's live teams `teams` — or why
/// not. It is decided on a copy, and the board is taken only when all of it
/// passed.
pub(super) fn decide(board: &Board, teams: Option<&BTreeSet<String>>, op: &Op, actor: &Actor, roster: &[String], at: i64) -> Result<Decided, Refusal> {
    let live = |team: &str| {
        if team.trim().is_empty() || !teams.is_some_and(|teams| teams.contains(team)) {
            return Err(BoardRefusal::UnknownTeam { team: team.into() });
        }
        Ok(())
    };
    if let Some(team) = actor.team() {
        live(team)?;
    }
    let ctx = Context { roster, at };
    let mut next = board.clone();
    let found = |id: &str| board.find(id).cloned().ok_or_else(|| Refusal::from(BoardRefusal::UnknownTask { id: id.into() }));
    match op {
        Op::Change { id, changes, expected_assignment_v, expected_parent, parent_assignment_v, old_parent_assignment_v, expected_blockers } => {
            let task = found(id)?;
            version(actor, &task, *expected_assignment_v)?;
            if changes.iter().any(|change| matches!(change, TaskChange::Parent { .. })) {
                if matches!(actor, Actor::User) && expected_assignment_v.is_none() {
                    return Err(TaskRefusal::VersionRequired.into());
                }
                let parent = board.epic_of(&task).map(|p| p.id.as_str()).unwrap_or_default();
                if expected_parent.as_deref() != Some(parent) {
                    return Err(TaskRefusal::ParentChanged.into());
                }
            }
            if changes.iter().any(|change| matches!(change, TaskChange::BlockedBy { .. })) {
                let current = crate::domain::board::keys(board.blockers_of(&task));
                if let Some(expected) = expected_blockers {
                    let expected = crate::domain::change::normalize_ids(expected);
                    if !crate::domain::change::same_set(&expected, &current) {
                        return Err(TaskRefusal::BlockersChanged.into());
                    }
                } else if matches!(actor, Actor::Agent { .. }) {
                    return Err(TaskRefusal::BlockersChanged.into());
                } else if expected_assignment_v.is_some() {
                    return Err(TaskRefusal::VersionRequired.into());
                }
            }
            for change in changes {
                // A point edit compares only the named edge. Other teams can
                // add independent prerequisites while this request is pending.
                if let TaskChange::AddBlocker { id } | TaskChange::RemoveBlocker { id } = change {
                    let adding = matches!(change, TaskChange::AddBlocker { .. });
                    let exists = board.blockers_of(&task).iter().any(|b| b.id == trimmed(id));
                    if !id.is_empty() && exists == adding {
                        return Err(TaskRefusal::BlockersChanged.into());
                    }
                }
                if let TaskChange::Parent { to } = change {
                    if let Some(old) = board.epic_of(&task) {
                        version(actor, old, *old_parent_assignment_v)?;
                    }
                    if let Some(new) = to.as_deref().and_then(|id| board.find(trimmed(id))) {
                        version(actor, new, *parent_assignment_v)?;
                    }
                }
            }
            let task = transition(&mut next, &task, changes, actor, ctx)?;
            Ok(decided(board, next, vec![task], Vec::new()))
        }
        Op::Create { task, uid, blocks } => {
            if let Some(team) = &task.team_id {
                live(team)?;
            }
            let waiting = blocks.as_deref().map(found).transpose()?;
            if let Some(parent) = task.parent.as_deref().and_then(|id| board.find(trimmed(id))) {
                version(actor, parent, task.parent_assignment_v)?;
            }
            if let Some(waiting) = &waiting {
                version(actor, waiting, task.blocks_assignment_v)?;
            }
            let made = create_task(&mut next, task, actor, ctx, uid)?;
            let mut touched = vec![Arc::clone(&made)];
            if let Some(waiting) = waiting {
                // The change that links two tasks already there, asked after
                // the create: the links the new one came with are seen.
                touched.push(transition(&mut next, &waiting, &[TaskChange::AddBlocker { id: made.id.clone() }], actor, ctx)?);
            }
            Ok(decided(board, next, touched, Vec::new()))
        }
        Op::Duplicate { id, uid, expected_assignment_v } => {
            let source = found(id)?;
            version(actor, &source, *expected_assignment_v)?;
            let copied = duplicate_task(&mut next, &source, actor, ctx, uid)?;
            Ok(decided(board, next, vec![copied.copy, copied.source], copied.not_carried))
        }
        Op::Transfer { .. } => Err(TaskRefusal::TransferReplaced.into()),
        Op::AcceptTeam { id, .. } | Op::ReleaseTeam { id, .. } | Op::ReassignTeam { id, .. } => {
            let mut task = found(id)?;
            let check = |expected: Option<u32>| {
                if matches!(actor, Actor::User) && expected.is_none() {
                    return Err(TaskRefusal::VersionRequired);
                }
                version(actor, &task, expected)?;
                if !task.status.is_open() {
                    return Err(TaskRefusal::TransferClosed { status: task.status });
                }
                Ok(())
            };
            let to = match op {
                Op::ReassignTeam { to, expected_assignment_v, .. } => {
                    check(*expected_assignment_v)?;
                    to.clone()
                }
                Op::AcceptTeam { expected_assignment_v, .. } => {
                    check(Some(*expected_assignment_v))?;
                    if task.team_id.is_some() {
                        return Err(TaskRefusal::NotYoursToTransfer.into());
                    }
                    Some(actor.team().ok_or(TaskRefusal::NoTeamNamed)?.to_owned())
                }
                Op::ReleaseTeam { expected_assignment_v, .. } => {
                    check(Some(*expected_assignment_v))?;
                    None
                }
                _ => return Err(TaskRefusal::NotYoursToTransfer.into()),
            };
            authorize(actor, task.team_id.as_deref(), to.as_deref())?;
            if let Some(team) = &to {
                live(team)?;
            }
            if task.team_id == to {
                return Err(TaskRefusal::TransferSameTeam.into());
            }
            if task.assignment_v == u32::MAX {
                return Err(TaskRefusal::CounterExhausted.into());
            }
            assign(Arc::make_mut(&mut task), to, Some(actor), at);
            next.replace_task(Arc::clone(&task));
            Ok(decided(board, next, vec![task], Vec::new()))
        }
    }
}
