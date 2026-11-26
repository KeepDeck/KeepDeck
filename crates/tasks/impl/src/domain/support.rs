//! What the domain's tests build boards from (`src/domain/tasks/testSupport.ts`):
//! a task with every field defaulted, so a test names only what it asserts,
//! and links named by the tasks' keys — a task's uid is `uid-<key>`.

use std::sync::Arc;

use super::board::Board;
use super::model::{Actor, RelationKind, RelationTag, Standing, Task, TaskKind, TaskPriority, TaskRelation, TaskStatus};

/// The role addresses on `team-1`.
pub fn roster() -> Vec<String> {
    ["lead", "impl-1", "impl-2"].map(String::from).to_vec()
}

/// An agent holding `role`, standing as it does, on `team`.
pub fn agent(role: &str, standing: Standing, team: &str) -> Actor {
    Actor::Agent { pane: format!("pane-{role}"), role: Some(role.into()), standing: Some(standing), team_id: Some(team.into()) }
}

/// `team-1`'s lead.
pub fn lead() -> Actor {
    agent("lead", Standing::Leads, "team-1")
}

/// A working role of `team-1`.
pub fn impl1() -> Actor {
    agent("impl-1", Standing::Reports, "team-1")
}

/// An equal on a flat `team-1`.
pub fn peer1() -> Actor {
    agent("peer-1", Standing::Peer, "team-1")
}

/// The same role on another team: the boundary every write is judged against.
pub fn stranger() -> Actor {
    agent("impl-1", Standing::Reports, "team-2")
}

/// A pane on no team, under no role.
pub fn no_team() -> Actor {
    Actor::Agent { pane: "pane-9".into(), role: None, standing: None, team_id: None }
}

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
