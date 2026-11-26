//! What the domain's tests build boards from (`src/domain/tasks/testSupport.ts`):
//! a task with every field defaulted, so a test names only what it asserts,
//! and links named by the tasks' keys — a task's uid is `uid-<key>`.

use std::sync::Arc;

use super::board::Board;
use super::model::{RelationKind, RelationTag, Task, TaskKind, TaskPriority, TaskRelation, TaskStatus};

/// The task `id` of `team-1`, in `todo`, made by the lead at 1 000.
pub fn task(id: &str) -> Task {
    Task {
        uid: format!("uid-{id}"),
        id: id.into(),
        team_id: "team-1".into(),
        kind: TaskKind::Task,
        title: format!("Task {id}"),
        body: String::new(),
        body_v: 1,
        briefs: Vec::new(),
        status: TaskStatus::Todo,
        priority: TaskPriority::Normal,
        assignee: None,
        author: "lead".into(),
        artifacts: Vec::new(),
        labels: Vec::new(),
        comments: Vec::new(),
        log: Vec::new(),
        created: 1_000,
        updated: 1_000,
    }
}

/// The task `id` in `status`.
pub fn in_status(id: &str, status: TaskStatus) -> Task {
    Task { status, ..task(id) }
}

/// The epic `id`.
pub fn epic(id: &str) -> Task {
    Task { kind: TaskKind::Epic, ..task(id) }
}

/// A link between two tasks by their keys, made by the lead at 1 000.
pub fn relation(kind: RelationKind, from: &str, to: &str) -> TaskRelation {
    link(RelationTag::Known(kind), &format!("uid-{from}"), &format!("uid-{to}"))
}

/// A link between two uids, of any kind, made by the lead at 1 000.
pub fn link(kind: RelationTag, from: &str, to: &str) -> TaskRelation {
    TaskRelation { kind, from: from.into(), to: to.into(), at: 1_000, by: Some("lead".into()) }
}

/// `from` blocks `to`, by their keys.
pub fn blocks(from: &str, to: &str) -> TaskRelation {
    relation(RelationKind::Blocks, from, to)
}

/// A board of `tasks` in this order, linked by `relations`, its next key the
/// one after them.
pub fn board(tasks: Vec<Task>, relations: Vec<TaskRelation>) -> Board {
    let next = tasks.len() as u64 + 1;
    Board::new(next, tasks.into_iter().map(Arc::new).collect(), relations)
}

/// The keys of `tasks`, in their order.
pub fn keys(tasks: &[&Arc<Task>]) -> Vec<String> {
    tasks.iter().map(|task| task.id.clone()).collect()
}
