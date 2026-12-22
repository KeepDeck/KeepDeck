//! The status ladder: every move a task makes, whose it is, what it waits
//! for, and who holds the task after. The
//! person walks no ladder: any status from any status, blockers
//! notwithstanding — the board is theirs to correct — but for the family's
//! rule, which binds everyone ([`FamilyHold::problem`]).

use serde::Serialize;
use ts_rs::TS;

use super::board::{keys, Board};
use super::change::{entry, logged, manages_board, on_team};
use super::family::FamilyHold;
use super::model::{Actor, Task, TaskField, TaskStatus};
use super::refusal::TaskRefusal;

/// The assignee's own steps — whoever runs the board's and the person's too. A backlog task
/// is no one's to start until it is moved to todo; one handed in for review
/// is withdrawn by its own assignee to finish what review found missing.
pub const WORKER_STEPS: [(TaskStatus, TaskStatus); 7] = [
    (TaskStatus::Backlog, TaskStatus::Todo),
    (TaskStatus::Todo, TaskStatus::Backlog),
    (TaskStatus::Todo, TaskStatus::InProgress),
    (TaskStatus::InProgress, TaskStatus::Blocked),
    (TaskStatus::Blocked, TaskStatus::InProgress),
    (TaskStatus::InProgress, TaskStatus::Review),
    (TaskStatus::Review, TaskStatus::InProgress),
];

/// Whose a move is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Who {
    /// The assignee's, and whoever runs the board's.
    Worker,
    /// Whoever runs the board's only.
    Acceptor,
}

/// Whose the move from `from` to `to` is, or `None` when an agent has no such
/// move. The worker's are [`WORKER_STEPS`]; whoever runs the board runs the
/// queue: any move between open statuses, acceptance from review only (done
/// means accepted, a step of its own even on its own task), cancelling
/// anything open, and reopening a closed task into todo or the backlog.
fn edge(from: TaskStatus, to: TaskStatus) -> Option<Who> {
    if from == to {
        return None;
    }
    if WORKER_STEPS.contains(&(from, to)) {
        return Some(Who::Worker);
    }
    let acceptor = (from.is_open() && (to.is_open() || to == TaskStatus::Cancelled))
        || (from == TaskStatus::Review && to == TaskStatus::Done)
        || (!from.is_open() && matches!(to, TaskStatus::Todo | TaskStatus::Backlog));
    acceptor.then_some(Who::Acceptor)
}

/// What a move between two statuses was, whoever made it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "tasks/")]
pub enum MoveKind {
    /// Into todo, from the backlog or from work begun or held up.
    Queue,
    /// Into the backlog, from any open status.
    Park,
    Start,
    HandIn,
    /// Out of review by another than its holder: something is missing.
    SendBack,
    /// Out of review by its own holder.
    TakeBack,
    Accept,
    Block,
    Unblock,
    Reopen,
    Cancel,
    /// To another team: the ladder's step is what the handover did to it.
    Transfer,
}

/// What the move from `from` to `to`, another status, was; `own` when who
/// made it held the task before it. Never [`MoveKind::Transfer`]: that a move
/// was a handover's the log says, not its two statuses
/// ([`super::moves::kind_at`]).
pub fn move_kind(from: TaskStatus, to: TaskStatus, own: bool) -> MoveKind {
    use TaskStatus::{Backlog, Blocked, Cancelled, Done, InProgress, Review, Todo};
    match (from, to) {
        (_, Cancelled) => MoveKind::Cancel,
        (_, Done) => MoveKind::Accept,
        (Done | Cancelled, _) => MoveKind::Reopen,
        (_, Blocked) => MoveKind::Block,
        (_, Review) => MoveKind::HandIn,
        (_, Backlog) => MoveKind::Park,
        (Review, Todo | InProgress) if own => MoveKind::TakeBack,
        (Review, Todo | InProgress) => MoveKind::SendBack,
        (_, Todo) => MoveKind::Queue,
        (Blocked, InProgress) => MoveKind::Unblock,
        (_, InProgress) => MoveKind::Start,
    }
}

/// A move that starts or resumes work — from the queue or a block. Out of
/// review into in-progress is a send-back, or the assignee's withdrawal to
/// finish what review found: back to work already begun, not a start.
fn enters_work(from: TaskStatus, to: TaskStatus) -> bool {
    to == TaskStatus::InProgress && from != TaskStatus::Review
}

/// Where an agent's move needs every blocker resolved: entering work and
/// acceptance — a task waiting on open work is neither to be begun nor called
/// done. Every other move steps away from the work and is never held up.
fn needs_blockers_resolved(from: TaskStatus, to: TaskStatus) -> bool {
    enters_work(from, to) || (from == TaskStatus::Review && to == TaskStatus::Done)
}

/// Who holds a task after an agent's move: a pool task started is the
/// starter's — whether its role runs the board or not; work sent back to the
/// queue (todo or the backlog) goes back to the pool. Every other move leaves
/// the holder as it was.
fn holder_after(task: &Task, to: TaskStatus, role: Option<&str>) -> Option<String> {
    if task.assignee.is_none() && enters_work(task.status, to) {
        return role.map(str::to_owned);
    }
    if task.status.under_way() && to.not_begun() {
        return None;
    }
    task.assignee.clone()
}

/// Whether `actor`, on the task's team, may move `task` to `to` — another
/// status than its own — and who holds it after, or why not. `family` is what
/// its family holds it to.
fn decide(board: &Board, task: &Task, family: &FamilyHold<'_>, to: TaskStatus, actor: &Actor) -> Result<Option<String>, TaskRefusal> {
    if let Some(problem) = family.problem(to) {
        return Err(problem);
    }
    // The person takes nothing and is held to nothing else.
    let Actor::Agent { role, .. } = actor else { return Ok(task.assignee.clone()) };
    let who = edge(task.status, to).ok_or(TaskRefusal::IllegalTransition { from: task.status, to, reachable: None })?;
    let manages = manages_board(actor);
    if who == Who::Acceptor && !manages {
        return Err(TaskRefusal::NotYoursToMove);
    }
    // A member that does not run the board moves its own task — or a pool
    // task waiting in todo, which it takes by starting it, and only so.
    let takes_pool = task.assignee.is_none() && task.status == TaskStatus::Todo && enters_work(task.status, to);
    if !manages && task.assignee.as_deref() != Some(role.as_str()) && !takes_pool {
        return Err(TaskRefusal::NotYourTask { assignee: task.assignee.clone() });
    }
    if needs_blockers_resolved(task.status, to) {
        let open = board.open_blockers_of(task);
        if !open.is_empty() {
            return Err(TaskRefusal::BlockedByOpen { blockers: keys(open) });
        }
    }
    Ok(holder_after(task, to, Some(role)))
}

/// `task` moved to `to` by `actor`, signed `by` at `at`: the holder logged
/// first when it changes, then the status. `None` when it stands there.
pub(super) fn moved(board: &Board, task: &Task, to: TaskStatus, actor: &Actor, by: &str, at: i64) -> Result<Option<Task>, TaskRefusal> {
    if to == task.status {
        return Ok(None);
    }
    let holder = decide(board, task, &FamilyHold::of(board, task), to, actor)?;
    let mut entries = Vec::new();
    if holder != task.assignee {
        entries.push(entry(at, by, TaskField::Assignee, task.assignee.clone(), holder.clone()));
    }
    entries.push(entry(at, by, TaskField::Status, Some(task.status.name().into()), Some(to.name().into())));
    let mut next = logged(task, entries, at);
    next.status = to;
    next.assignee = holder;
    Ok(Some(next))
}

/// Whether `actor` may start `task` now: it waits in todo with every blocker
/// resolved, and the ladder lets them — its own or the pool's, or any for
/// whoever runs the board. The one asked for an agent; that a task is ready
/// for somebody is [`Board::issuable`].
pub fn may_start(board: &Board, task: &Task, actor: &Actor) -> bool {
    board.issuable(task) && decide(board, task, &FamilyHold::of(board, task), TaskStatus::InProgress, actor).is_ok()
}

/// The statuses `actor` may move `task` to from where it stands, in ladder
/// order — the picker's options and the board's drop targets, asked of the
/// same rules as the move, so the two never disagree.
pub fn reachable_statuses(board: &Board, task: &Task, actor: &Actor) -> Vec<TaskStatus> {
    reachable_within(board, task, &FamilyHold::of(board, task), actor)
}

/// [`reachable_statuses`], for a caller that has read what the family holds
/// the task to.
pub(super) fn reachable_within(board: &Board, task: &Task, family: &FamilyHold<'_>, actor: &Actor) -> Vec<TaskStatus> {
    if on_team(actor, &task.team_id).is_err() {
        return Vec::new();
    }
    TaskStatus::ALL.into_iter().filter(|&to| to != task.status && decide(board, task, family, to, actor).is_ok()).collect()
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod written {
    use super::WORKER_STEPS;
    use crate::domain::model::{TaskKind, TaskPriority, TaskStatus, POOL, TASK_KEY_PREFIX};
    use crate::domain::text::{BODY_MAX, COMMENT_MAX, LABELS_MAX, LABEL_MAX, TITLE_MAX};

    /// The statuses, the open ones and the assignee's own steps, the kinds
    /// and the priorities a task may have, how much its fields hold, the word
    /// for nobody and what a key begins with, written beside
    /// the exported types for the agents' commands to read and word their
    /// arguments by. It is only
    /// written when it changed, so the generated folder's drift check
    /// covers it.
    #[test]
    fn the_ladder_is_written_beside_the_exported_types() {
        let name = |status: TaskStatus| serde_json::to_string(&status).expect("a status");
        let statuses = TaskStatus::ALL.map(name).join(", ");
        let open = TaskStatus::ALL.into_iter().filter(|status| status.is_open()).map(name).collect::<Vec<_>>().join(", ");
        let steps = WORKER_STEPS.map(|(from, to)| format!("[{}, {}]", name(from), name(to))).join(", ");
        let kinds = TaskKind::ALL.map(|kind| serde_json::to_string(&kind).expect("a kind")).join(", ");
        let priorities = TaskPriority::ALL.map(|priority| serde_json::to_string(&priority).expect("a priority")).join(", ");
        let text = [
            "// Written by the tasks crate's test `the_ladder_is_written_beside_the_exported_types`. Do not edit.".to_string(),
            "import type { TaskKind } from \"./TaskKind\";".to_string(),
            "import type { TaskPriority } from \"./TaskPriority\";".to_string(),
            "import type { TaskStatus } from \"./TaskStatus\";".to_string(),
            String::new(),
            "/** Every kind a task may be. */".to_string(),
            format!("export const TASK_KINDS: readonly TaskKind[] = [{kinds}];"),
            String::new(),
            "/** Every priority a task may have, highest first. */".to_string(),
            format!("export const TASK_PRIORITIES: readonly TaskPriority[] = [{priorities}];"),
            String::new(),
            "/** Every status, in ladder order. */".to_string(),
            format!("export const TASK_STATUSES: readonly TaskStatus[] = [{statuses}];"),
            String::new(),
            "/** Those of work not finished, in ladder order. */".to_string(),
            format!("export const OPEN_STATUSES: readonly TaskStatus[] = [{open}];"),
            String::new(),
            "/** How much a task's fields hold: a text in characters, the labels in number, each label in characters. */".to_string(),
            format!("export const CAPS = {{ title: {TITLE_MAX}, body: {BODY_MAX}, comment: {COMMENT_MAX}, labels: {LABELS_MAX}, label: {LABEL_MAX} }} as const;"),
            String::new(),
            "/** The assignee's own steps: whoever runs the board's and the person's too. */".to_string(),
            format!("export const WORKER_STEPS: readonly (readonly [TaskStatus, TaskStatus])[] = [{steps}];"),
            String::new(),
            "/** The word an agent writes for nobody: the pool, as a list's filter and as an assignee cleared. */".to_string(),
            format!("export const POOL = {};", serde_json::to_string(POOL).expect("a word")),
            String::new(),
            "/** What a task's key begins with, before its number. */".to_string(),
            format!("export const TASK_KEY_PREFIX = {};", serde_json::to_string(TASK_KEY_PREFIX).expect("a prefix")),
            String::new(),
        ]
        .join("\n");
        let dir = std::path::PathBuf::from(std::env::var("TS_RS_EXPORT_DIR").expect("set by .cargo/config.toml")).join("tasks");
        let file = dir.join("ladder.ts");
        if std::fs::read_to_string(&file).ok().as_deref() != Some(text.as_str()) {
            std::fs::create_dir_all(&dir).expect("the folder");
            std::fs::write(&file, text).expect("written");
        }
    }
}
