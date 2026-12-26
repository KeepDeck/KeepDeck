//! What the domain's tests build boards from: a task with every field
//! defaulted, so a test names only what it asserts,
//! and links named by the tasks' keys — a task's uid is `uid-<key>`.

use std::sync::Arc;

use super::board::Board;
use super::change::{transition, Context, TaskChange};
use super::model::{Actor, RelationKind, RelationTag, Task, TaskKind, TaskPriority, TaskRelation, TaskStatus};
use super::transfer::{transfer_task, TeamName, TransferTeams};

/// The role addresses on `team-1`.
pub fn roster() -> Vec<String> {
    ["lead", "impl-1", "impl-2"].map(String::from).to_vec()
}

/// An agent at `role` on `team`, running its board or not.
pub fn agent(role: &str, manages_board: bool, team: &str) -> Actor {
    Actor::Agent { role: role.into(), team_id: team.into(), manages_board }
}

/// `team-1`'s lead, whose role runs the board.
pub fn lead() -> Actor {
    agent("lead", true, "team-1")
}

/// A working role of `team-1`, which runs nothing.
pub fn impl1() -> Actor {
    agent("impl-1", false, "team-1")
}

/// An equal on a flat `team-1`, whose role runs the board.
pub fn peer1() -> Actor {
    agent("peer-1", true, "team-1")
}

/// The same role on another team: the boundary every write is judged against.
pub fn stranger() -> Actor {
    agent("impl-1", false, "team-2")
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

/// `child` is under `parent`, by their keys.
pub fn under(child: &str, parent: &str) -> TaskRelation {
    relation(RelationKind::ChildOf, child, parent)
}

/// `from` blocks `to`, by their keys.
pub fn blocks(from: &str, to: &str) -> TaskRelation {
    relation(RelationKind::Blocks, from, to)
}

/// Families that wait, with no loop among them:
/// - task-1 over task-2 over task-3 over task-4; task-5 waits on task-2 and
///   holds task-6;
/// - task-7 is closed, task-8 another team's;
/// - task-2 waits on task-9, itself under task-10;
/// - task-11 over task-12 over task-13, and task-11 waits on task-14;
/// - task-15 waits on task-13 and holds task-16.
pub fn families() -> Board {
    let tasks = (1..=16).map(|n| {
        let one = task(&format!("task-{n}"));
        match n {
            2 => Task { kind: TaskKind::Epic, ..one },
            7 => Task { status: TaskStatus::Done, ..one },
            8 => Task { team_id: "team-2".into(), ..one },
            _ => one,
        }
    });
    board(
        tasks.collect(),
        vec![
            under("task-2", "task-1"),
            under("task-3", "task-2"),
            under("task-4", "task-3"),
            blocks("task-2", "task-5"),
            blocks("task-5", "task-6"),
            blocks("task-9", "task-2"),
            under("task-9", "task-10"),
            under("task-12", "task-11"),
            under("task-13", "task-12"),
            blocks("task-14", "task-11"),
            blocks("task-13", "task-15"),
            blocks("task-15", "task-16"),
        ],
    )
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

/// A board of task-1 alone, in `status`, held by `assignee`.
pub fn held(status: TaskStatus, assignee: Option<&str>) -> Board {
    board(vec![Task { status, assignee: assignee.map(str::to_owned), ..task("task-1") }], vec![])
}

/// task-1 changed by `actor` at `at`, by the board's own transition.
pub fn apply(board: &mut Board, at: i64, actor: &Actor, change: TaskChange) {
    let roster = roster();
    let task = Arc::clone(board.find("task-1").unwrap());
    transition(board, &task, &[change], actor, Context { roster: &roster, at }).expect("changed");
}

pub fn moves(board: &mut Board, at: i64, actor: &Actor, to: TaskStatus) {
    apply(board, at, actor, TaskChange::Status { to });
}

pub fn assigns(board: &mut Board, at: i64, assignee: &str) {
    apply(board, at, &lead(), TaskChange::Assign { assignee: Some(assignee.into()) });
}

/// task-1 handed to team-2 by the lead, by the board's own handover.
pub fn hands_over(board: &mut Board, at: i64) {
    let teams = TransferTeams { from: TeamName { id: "team-1".into(), name: "api".into() }, to: TeamName { id: "team-2".into(), name: "web".into() } };
    let task = Arc::clone(board.find("task-1").unwrap());
    transfer_task(board, &task, &teams, None, &lead(), at).expect("handed over");
}
