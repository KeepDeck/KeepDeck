//! What a board is read as: an agent's list, a task whole, its past, what
//! changed since a mark, the brief of whoever runs the board, and the store's
//! search held to the caller's team; and, for the task a person has open, its
//! details, what it could be linked to and the lists its pickers offer. Each
//! answer is the rules' word on what may be seen of a task — never its uid by
//! an agent, its thread in a task whole only while it is open. Codes and data
//! only: the commands word them.

use std::collections::BTreeSet;
use std::sync::Arc;

use serde::{Deserialize, Serialize, Serializer};
use ts_rs::TS;

use super::blockers::{blocker_candidates, has_blocker_candidate, new_task_blockers, BlockerSide};
use super::board::{keys, labels_of, Board, EpicProgress, LabelCount, StatusCounts};
use super::change::{manages_board, on_team};
use super::create::{copy_plan, CopyPlan};
use super::family::{epic_candidates, epic_task_candidates, Joining};
use super::hand_in::{hand_in_of, HandIn};
use super::ladder::may_start;
use super::log::LogChange;
use super::machine::Landing;
use super::model::{Actor, LogField, Task, TaskBrief, TaskComment, TaskKind, TaskLogEntry, TaskPriority, TaskStatus};
use super::moves::log_from;
use super::offer::Offer;
use super::refusal::TaskRefusal;
use super::relations::Source;
use super::text::normalize_label;
use super::transfer::{transfer_plan, TransferPlan};
use super::view::CopySource;

/// Why a read is not answered.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "kebab-case", tag = "kind")]
#[ts(export, export_to = "tasks/")]
pub enum ReadRefusal {
    /// The board holds no task of this key.
    UnknownTask { id: String },
    /// The rules': the caller is no agent on a team, or not on this one.
    Task { refusal: TaskRefusal },
    /// A holder filter naming a role that is not on the team and holds none
    /// of its tasks.
    UnknownRole { role: String },
    /// A label filter that names no label.
    NotALabel { label: String },
    /// A log filter that names no field or link this build knows.
    UnknownField { field: String },
    /// A revision mark above the store's count of the board: never given by
    /// the row in place. The caller's marks are void: it reads the list
    /// again and takes the revision its answer gives.
    MarkAhead {
        #[ts(type = "number")]
        mark: i64,
        #[ts(type = "number")]
        count: i64,
    },
    /// The brief is for whoever runs the team's board.
    ManagesNoBoard,
}

impl From<TaskRefusal> for ReadRefusal {
    fn from(refusal: TaskRefusal) -> ReadRefusal {
        ReadRefusal::Task { refusal }
    }
}

/// What an answer about a task leaves for another call, counted: the agent
/// sees it is there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "tasks/")]
pub struct More {
    #[ts(type = "number")]
    pub comments: usize,
    /// The change log's entries.
    #[ts(type = "number")]
    pub history: usize,
    #[ts(type = "number")]
    pub brief_versions: usize,
}

impl More {
    pub fn of(task: &Task) -> More {
        More { comments: task.comments.len(), history: task.log.len(), brief_versions: task.briefs.len() }
    }
}

/// A task as a list shows it to an agent: identity and standing, never its
/// brief or thread. What only some tasks have is said only where it is: an
/// epic says so, with its progress; a task under an epic names it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "tasks/")]
pub struct Row {
    pub id: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub kind: Option<TaskKind>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub progress: Option<EpicProgress>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub parent: Option<String>,
    pub status: TaskStatus,
    pub priority: TaskPriority,
    pub assignee: Option<String>,
    pub author: String,
    pub blocked_by: Vec<String>,
    pub labels: Vec<String>,
    /// Whether its reader may start it now ([`may_start`]).
    pub issuable: bool,
    /// How many artifacts it carries.
    #[ts(type = "number")]
    pub artifacts: usize,
    #[ts(type = "number")]
    pub updated: i64,
    pub more: More,
}

/// The epic a task stands under, as a task whole names it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "tasks/")]
pub struct Parent {
    pub id: String,
    pub title: String,
}

/// A task it waits on, and where that one stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "tasks/")]
pub struct Blocker {
    pub id: String,
    pub status: TaskStatus,
}

/// A task as it stands now, whole, with what the board knows around it: its
/// brief, and while it is open its thread. Its log and earlier briefs are
/// its past's; a closed task's comments are too. Its uid stays out: an agent
/// addresses a task by its key alone.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "tasks/")]
pub struct Full {
    pub id: String,
    pub team_id: String,
    pub kind: TaskKind,
    pub title: String,
    pub body: String,
    pub body_v: u32,
    pub status: TaskStatus,
    pub priority: TaskPriority,
    pub assignee: Option<String>,
    pub author: String,
    pub artifacts: Vec<String>,
    pub labels: Vec<String>,
    #[ts(type = "number")]
    pub created: i64,
    #[ts(type = "number")]
    pub updated: i64,
    pub parent: Option<Parent>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub progress: Option<EpicProgress>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub comments: Option<Vec<TaskComment>>,
    pub more: More,
    pub blocked_by: Vec<String>,
    /// As a [`Row`]'s.
    pub issuable: bool,
    pub blockers: Vec<Blocker>,
    pub unblocks: Vec<String>,
    /// None for a task that is no copy.
    pub copied_from: Option<CopySource>,
    pub copies: Vec<String>,
}

/// Whom a list's tasks are held by.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "kebab-case", tag = "kind", content = "value")]
#[ts(export, export_to = "tasks/")]
pub enum Holder {
    /// Nobody: the pool.
    Pool,
    Role(String),
}

/// What task a list's tasks stand right under.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "kebab-case", tag = "kind", content = "value")]
#[ts(export, export_to = "tasks/")]
pub enum Under {
    NoEpic,
    Epic(String),
}

/// What every list-shaped answer is held to, besides the caller's team.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, TS)]
#[serde(default)]
#[ts(export, export_to = "tasks/")]
pub struct Filters {
    #[ts(optional = nullable)]
    pub statuses: Option<Vec<TaskStatus>>,
    #[ts(optional = nullable)]
    pub assignee: Option<Holder>,
    #[ts(optional = nullable)]
    pub priority: Option<TaskPriority>,
    /// As typed: it is matched as the board keeps labels.
    #[ts(optional = nullable)]
    pub label: Option<String>,
    #[ts(optional = nullable)]
    pub kind: Option<TaskKind>,
    #[ts(optional = nullable)]
    pub parent: Option<Under>,
}

/// The task `id`, if the caller may read it: on the board, of a team the
/// caller stands on.
pub fn visible<'a>(board: &'a Board, actor: &Actor, id: &str) -> Result<&'a Arc<Task>, ReadRefusal> {
    let task = board.find(id).ok_or_else(|| ReadRefusal::UnknownTask { id: id.into() })?;
    on_team(actor, &task.team_id)?;
    Ok(task)
}

fn progress(board: &Board, task: &Task) -> Option<EpicProgress> {
    board.has_subtasks(task).then(|| EpicProgress::of(board.epic_counts(task)))
}

/// `task`'s kind as agents are told it and ask for it: an `epic` has subtasks,
/// whatever it was stored as.
fn kind_of(board: &Board, task: &Task) -> TaskKind {
    if board.has_subtasks(task) { TaskKind::Epic } else { TaskKind::Task }
}

/// `task` as a list shows it to `actor`.
pub fn row(board: &Board, actor: &Actor, task: &Task) -> Row {
    let progress = progress(board, task);
    Row {
        id: task.id.clone(),
        title: task.title.clone(),
        kind: progress.map(|_| TaskKind::Epic),
        progress,
        parent: board.epic_of(task).map(|epic| epic.id.clone()),
        status: task.status,
        priority: task.priority,
        assignee: task.assignee.clone(),
        author: task.author.clone(),
        blocked_by: keys(board.blockers_of(task)),
        labels: task.labels.clone(),
        issuable: may_start(board, task, actor),
        artifacts: task.artifacts.len(),
        updated: task.updated,
        more: More::of(task),
    }
}

/// `task` whole, as `actor` reads it.
pub fn full(board: &Board, actor: &Actor, task: &Task) -> Full {
    let blockers = board.blockers_of(task);
    Full {
        id: task.id.clone(),
        team_id: task.team_id.clone(),
        kind: kind_of(board, task),
        title: task.title.clone(),
        body: task.body.clone(),
        body_v: task.body_v,
        status: task.status,
        priority: task.priority,
        assignee: task.assignee.clone(),
        author: task.author.clone(),
        artifacts: task.artifacts.clone(),
        labels: task.labels.clone(),
        created: task.created,
        updated: task.updated,
        parent: board.epic_of(task).map(|epic| Parent { id: epic.id.clone(), title: epic.title.clone() }),
        progress: progress(board, task),
        comments: task.status.is_open().then(|| task.comments.clone()),
        more: More::of(task),
        blocked_by: blockers.iter().map(|blocker| blocker.id.clone()).collect(),
        issuable: may_start(board, task, actor),
        blockers: blockers.iter().map(|blocker| Blocker { id: blocker.id.clone(), status: blocker.status }).collect(),
        unblocks: keys(board.unblocks(task)),
        copied_from: board.copied_from(task).map(|source| match source {
            Source::Task(source) => CopySource::Task { id: source.id.clone() },
            Source::Gone => CopySource::Gone,
        }),
        copies: keys(board.copies_of(task)),
    }
}

/// Whether `role` is known on `team`: on its `roster` now, or the holder of
/// a task of it still — of a closed one, it may be, after it left.
fn known_role(board: &Board, roster: &[String], team: &str, role: &str) -> bool {
    roster.iter().any(|known| known == role) || board.tasks_of_team(team).any(|task| task.assignee.as_deref() == Some(role))
}

/// The tasks of `team`, whose roles are `roster`, that `filters` hold, in
/// board order, for a caller on that team. A filter naming what is not there
/// is refused: an empty answer would hide the mistake.
pub fn matching<'a>(board: &'a Board, actor: &Actor, roster: &[String], team: &str, filters: &Filters) -> Result<Vec<&'a Arc<Task>>, ReadRefusal> {
    on_team(actor, team)?;
    let label = match &filters.label {
        Some(raw) => match normalize_label(raw) {
            label if label.is_empty() => return Err(ReadRefusal::NotALabel { label: raw.clone() }),
            label => Some(label),
        },
        None => None,
    };
    if let Some(Holder::Role(role)) = &filters.assignee {
        if !known_role(board, roster, team, role) {
            return Err(ReadRefusal::UnknownRole { role: role.clone() });
        }
    }
    if let Some(Under::Epic(id)) = &filters.parent {
        visible(board, actor, id)?;
    }
    let held = |task: &Task| match &filters.assignee {
        None => true,
        Some(Holder::Pool) => task.assignee.is_none(),
        Some(Holder::Role(role)) => task.assignee.as_deref() == Some(role.as_str()),
    };
    let under = |task: &Task| match &filters.parent {
        None => true,
        Some(Under::NoEpic) => board.epic_of(task).is_none(),
        Some(Under::Epic(id)) => board.epic_of(task).is_some_and(|epic| &epic.id == id),
    };
    Ok(board
        .tasks_of_team(team)
        .filter(|task| filters.statuses.as_ref().is_none_or(|statuses| statuses.contains(&task.status)))
        .filter(|task| held(task))
        .filter(|task| filters.priority.is_none_or(|priority| task.priority == priority))
        .filter(|task| label.as_ref().is_none_or(|label| task.labels.contains(label)))
        .filter(|task| filters.kind.is_none_or(|kind| kind_of(board, task) == kind))
        .filter(|task| under(task))
        .collect())
}

/// The tasks of `team` that `filters` hold, as a list shows them.
pub fn list(board: &Board, actor: &Actor, roster: &[String], team: &str, filters: &Filters) -> Result<Vec<Row>, ReadRefusal> {
    Ok(matching(board, actor, roster, team, filters)?.into_iter().map(|task| row(board, actor, task)).collect())
}

/// How many tasks stand in each open status, in ladder order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OpenCounts(pub StatusCounts);

impl Serialize for OpenCounts {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let open = TaskStatus::ALL.into_iter().filter(|status| status.is_open());
        serializer.collect_map(open.map(|status| (status.name(), self.0.get(status))))
    }
}

/// The most labels a brief names: past these are the rare ones.
const BRIEF_LABELS: usize = 40;

/// For whoever runs the board: where the team's open work stands, what waits
/// on their decision, most urgent first, and the labels its tasks carry,
/// closed ones too, most used first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "tasks/")]
pub struct Brief {
    #[ts(type = "Record<string, number>")]
    pub board: OpenCounts,
    pub waiting_on_you: Vec<Row>,
    pub labels: Vec<LabelCount>,
}

/// The brief of `team`, for whoever runs its board.
pub fn brief(board: &Board, actor: &Actor, team: &str) -> Result<Brief, ReadRefusal> {
    on_team(actor, team)?;
    if !manages_board(actor) {
        return Err(ReadRefusal::ManagesNoBoard);
    }
    let counts = StatusCounts::of(board.tasks_of_team(team).map(|task| task.status));
    let waiting = board.awaiting_decision(team).into_iter().map(|task| row(board, actor, task)).collect();
    let mut labels = labels_of(board.tasks_of_team(team));
    labels.truncate(BRIEF_LABELS);
    Ok(Brief { board: OpenCounts(counts), waiting_on_you: waiting, labels })
}

/// Which part of a task's past is asked for.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "kebab-case", tag = "kind")]
#[ts(export, export_to = "tasks/")]
pub enum Past {
    /// The change log, or only the changes of one field of it — named as
    /// the log spells it.
    Log { field: Option<String> },
    /// Its thread, or only the comments numbered after `after`.
    Comments {
        #[serde(default)]
        #[ts(optional = nullable)]
        after: Option<u32>,
    },
    /// Its earlier briefs, beside the number of the current one.
    Briefs,
}

/// A part of a task's past.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase", tag = "kind")]
#[ts(export, export_to = "tasks/")]
pub enum TaskPast {
    Log { id: String, log: Vec<TaskLogEntry>, more: More },
    Comments { id: String, comments: Vec<TaskComment>, more: More },
    Briefs { id: String, current: u32, briefs: Vec<TaskBrief>, more: More },
}

/// The part `past` of the past of the task `id`. A field this build does
/// not know is refused: no log could hold it, and an empty answer would
/// hide the mistake.
pub fn history(board: &Board, actor: &Actor, id: &str, past: Past) -> Result<TaskPast, ReadRefusal> {
    let task = visible(board, actor, id)?;
    let (id, more) = (task.id.clone(), More::of(task));
    Ok(match past {
        Past::Log { field } => {
            let field = field.map(|name| LogField::named(&name).ok_or(ReadRefusal::UnknownField { field: name })).transpose()?;
            let log = task.log.iter().filter(|entry| field.is_none_or(|field| entry.field == field)).cloned().collect();
            TaskPast::Log { id, log, more }
        }
        Past::Comments { after } => {
            let comments = task.comments.iter().filter(|comment| after.is_none_or(|after| comment.n > u64::from(after))).cloned().collect();
            TaskPast::Comments { id, comments, more }
        }
        Past::Briefs => TaskPast::Briefs { id, current: task.body_v, briefs: task.briefs.clone(), more },
    })
}

/// A mark changes are counted from: a revision of the store's board, exact,
/// or a moment, in milliseconds since the epoch — a task changed at that
/// moment changed since it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "kebab-case", tag = "kind", content = "value")]
#[ts(export, export_to = "tasks/")]
pub enum Mark {
    Rev(#[ts(type = "number")] i64),
    At(#[ts(type = "number")] i64),
}

/// What changed on a task after a mark.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "tasks/")]
pub struct ChangedSince {
    /// Made after the mark.
    pub new: bool,
    /// The comments it gained after the mark.
    #[ts(type = "number")]
    pub comments: usize,
    /// The fields its log says moved after the mark, each once, in order.
    pub fields: Vec<LogField>,
}

/// A task as a list shows it, with what changed on it since a mark.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "tasks/")]
pub struct Since {
    #[serde(flatten)]
    #[ts(flatten)]
    pub row: Row,
    pub changed: ChangedSince,
}

/// The last moment anything of `task` changed: its making, its fields, its
/// log and its thread. Every entry is read: appended in order is not dated
/// in order, since clocks step back.
pub fn changed_at(task: &Task) -> i64 {
    let entries = task.log.iter().map(|entry| entry.at).chain(task.comments.iter().map(|comment| comment.at));
    entries.fold(task.created.max(task.updated), i64::max)
}

/// What changed on `task` after `mark`, or nothing when nothing did. A
/// revision is read off where its parts landed in the store; with nothing
/// known to have landed, nothing changed.
pub fn change_since(task: &Task, mark: Mark, landing: Option<&Landing>) -> Option<ChangedSince> {
    match mark {
        Mark::Rev(rev) => {
            let landing = landing.filter(|landing| landing.rev > rev)?;
            let log = task.log.iter().enumerate().filter(|(n, _)| landing.log.get(*n).is_some_and(|at| *at > rev)).map(|(_, entry)| entry);
            Some(ChangedSince { new: landing.created > rev, comments: landing.comments.iter().filter(|at| **at > rev).count(), fields: fields_of(log) })
        }
        Mark::At(at) => {
            if changed_at(task) < at {
                return None;
            }
            let comments = task.comments.iter().filter(|comment| comment.at >= at).count();
            Some(ChangedSince { new: task.created >= at, comments, fields: fields_of(task.log.iter().filter(|entry| entry.at >= at)) })
        }
    }
}

fn fields_of<'a>(entries: impl Iterator<Item = &'a TaskLogEntry>) -> Vec<LogField> {
    let mut fields = Vec::new();
    for entry in entries {
        if !fields.contains(&entry.field) {
            fields.push(entry.field);
        }
    }
    fields
}

/// The tasks of `team` that changed after `mark`, read off `landings` — each
/// task's, by uid — where the store's count of the board is `count`. The
/// count only rises while the board's row lives, so a revision above it was
/// never given by this row — one that went since, its file restored or
/// started empty, the board forgotten, an import thrown away: refused,
/// never answered as nothing changed.
pub fn since(board: &Board, landings: &std::collections::BTreeMap<String, Landing>, count: i64, actor: &Actor, team: &str, mark: Mark) -> Result<Vec<Since>, ReadRefusal> {
    on_team(actor, team)?;
    if let Mark::Rev(rev) = mark {
        if rev > count {
            return Err(ReadRefusal::MarkAhead { mark: rev, count });
        }
    }
    Ok(board
        .tasks_of_team(team)
        .filter_map(|task| change_since(task, mark, landings.get(&task.uid)).map(|changed| Since { row: row(board, actor, task), changed }))
        .collect())
}

/// Where the store's search found a task: its title or brief, or one of its
/// comments.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase", tag = "kind")]
#[ts(export, export_to = "tasks/")]
pub enum Matched {
    Brief,
    Comment {
        #[ts(type = "number")]
        n: i64,
    },
}

/// A hit of the store's search, ranked over the whole board.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub uid: String,
    /// The comment it matched in, by its number; none for the task itself.
    pub comment: Option<i64>,
    pub snippet: String,
}

/// A task the search found, as a list shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "tasks/")]
pub struct Hit {
    #[serde(flatten)]
    #[ts(flatten)]
    pub row: Row,
    pub matched: Matched,
    pub snippet: String,
}

/// The first `limit` tasks of `found`, in the store's ranking, that are
/// `team`'s and the `filters` hold: each once, where it matched best. A hit of a task no longer on the board is
/// passed over: the search reads what was saved.
pub fn hits(board: &Board, actor: &Actor, roster: &[String], team: &str, filters: &Filters, found: &[Found], limit: usize) -> Result<Vec<Hit>, ReadRefusal> {
    let held = matching(board, actor, roster, team, filters)?;
    let mut kept = BTreeSet::new();
    Ok(found
        .iter()
        .filter_map(|found| {
            let task = held.iter().find(|task| task.uid == found.uid)?;
            if !kept.insert(&task.uid) {
                return None;
            }
            let matched = found.comment.map_or(Matched::Brief, |n| Matched::Comment { n });
            Some(Hit { row: row(board, actor, task), matched, snippet: found.snippet.clone() })
        })
        .take(limit)
        .collect())
}

/// What a task a person has open shows beyond its view: its brief, thread,
/// earlier briefs, log and last hand-in, with its uid — the page follows the task it has
/// open by uid.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "tasks/")]
pub struct TaskDetails {
    pub uid: String,
    pub id: String,
    pub body: String,
    pub body_v: u32,
    pub comments: Vec<TaskComment>,
    pub briefs: Vec<TaskBrief>,
    pub log: Vec<LogChange>,
    pub hand_in: Option<HandIn>,
}

impl TaskDetails {
    pub fn of(board: &Board, task: &Task) -> TaskDetails {
        TaskDetails {
            uid: task.uid.clone(),
            id: task.id.clone(),
            body: task.body.clone(),
            body_v: task.body_v,
            comments: task.comments.clone(),
            briefs: task.briefs.clone(),
            log: log_from(board, task, 0),
            hand_in: hand_in_of(task),
        }
    }
}

/// Whether a task could be added to those that wait on the one a person has
/// open, and where its own wait starts. Each answer weighs the task against every other or walks the board
/// from it, so it is read for the open task alone, never published for every
/// task.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "tasks/")]
pub struct Links {
    /// Whether some task could be added as one it waits on.
    pub can_add_blocker: bool,
    /// Whether some task could be added as one that waits on it.
    pub can_add_dependant: bool,
    /// The tasks it could go under, in board order.
    pub epics: Vec<String>,
    /// Whether some task could be put under it.
    pub admits_task: bool,
    /// Where its wait starts ([`Board::chain_starts`]): its own open
    /// blockers, when they wait on nothing themselves.
    pub chain_starts: Vec<String>,
}

impl Links {
    pub fn of(board: &Board, task: &Task) -> Links {
        Links {
            can_add_blocker: has_blocker_candidate(board, task, BlockerSide::BlockedBy),
            epics: keys(epic_candidates(board, Joining::from(task)).taken),
            admits_task: !epic_task_candidates(board, task).taken.is_empty(),
            can_add_dependant: has_blocker_candidate(board, task, BlockerSide::Blocks),
            chain_starts: keys(board.chain_starts(task)),
        }
    }
}

/// Which list a picker of the open task offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "kebab-case", tag = "kind", content = "value")]
#[ts(export, export_to = "tasks/")]
pub enum Pick {
    /// The tasks it could be linked to on that side.
    Blockers(BlockerSide),
    /// The tasks that could be put under it.
    EpicTasks,
    /// The tasks it could be put under.
    Parents,
}

/// What a picker of the open task shows, by key, in board order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "tasks/")]
pub struct Candidates {
    /// What the change would take.
    pub offered: Vec<String>,
    /// What it would not, and why. A task linked so already is in neither.
    pub refused: Vec<RefusedCandidate>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "tasks/")]
pub struct RefusedCandidate {
    pub id: String,
    pub refusal: TaskRefusal,
}

/// An act on the open task the person is asked to confirm.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export, export_to = "tasks/")]
pub enum PlannedAct {
    Transfer,
    Copy,
}

/// What such an act would do, as the board stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "kebab-case", tag = "act")]
#[ts(export, export_to = "tasks/")]
pub enum Plan {
    Transfer(TransferPlan),
    Copy(CopyPlan),
}

impl Plan {
    pub fn of(board: &Board, task: &Task, act: PlannedAct) -> Plan {
        match act {
            PlannedAct::Transfer => Plan::Transfer(transfer_plan(board, task)),
            PlannedAct::Copy => Plan::Copy(copy_plan(board, task)),
        }
    }
}

/// What `pick` shows for `task`: exactly what the change would take is
/// offered, and what it would not says why.
pub fn candidates(board: &Board, task: &Task, pick: Pick) -> Candidates {
    let Offer { taken, refused } = match pick {
        Pick::Blockers(side) => blocker_candidates(board, task, side),
        Pick::EpicTasks => epic_task_candidates(board, task),
        Pick::Parents => epic_candidates(board, Joining::from(task)),
    };
    let refused = refused.into_iter().map(|(task, refusal)| RefusedCandidate { id: task.id.clone(), refusal }).collect();
    Candidates { offered: keys(taken), refused }
}

/// The keys a picker offers a task of `team` not made yet, under `epic` or
/// none, as what it could wait on: exactly what the create would take.
pub fn new_task_candidates(board: &Board, team: &str, epic: Option<&str>) -> Vec<String> {
    keys(new_task_blockers(board, team, epic))
}

#[cfg(test)]
mod tests;
