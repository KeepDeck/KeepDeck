//! What the board publishes of each task and each team. A task is published
//! as its head — every field but its brief, its earlier briefs, its thread and
//! its log, which a person reads when they open it — beside the facts the
//! board's rules know about it. Those facts depend on other tasks: a blocker
//! closing changes whether the task waiting on it can start, though that task
//! itself is untouched. So a view is a value, and a publisher compares the
//! views it sent with the ones it has by value.

use std::sync::Arc;

use serde::Serialize;
use ts_rs::TS;

use super::board::{keys, labels_of, queue_order, ready, Board, EpicProgress, StatusCounts};
use super::family::{epic_candidates, Joining};
use super::ladder::reachable_statuses;
use super::model::{Actor, Task, TaskKind, TaskPriority, TaskStatus};
use super::relations::Source;
use super::transfer::transfer_problem;

/// A task as the board shows it until it is opened: [`Task`] without its
/// brief, earlier briefs, thread and log.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "tasks/")]
pub struct TaskHead {
    pub uid: String,
    pub id: String,
    pub team_id: String,
    pub kind: TaskKind,
    pub title: String,
    /// The number of the brief's current version.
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
}

impl TaskHead {
    pub fn of(task: &Task) -> TaskHead {
        TaskHead {
            uid: task.uid.clone(),
            id: task.id.clone(),
            team_id: task.team_id.clone(),
            kind: task.kind,
            title: task.title.clone(),
            body_v: task.body_v,
            status: task.status,
            priority: task.priority,
            assignee: task.assignee.clone(),
            author: task.author.clone(),
            artifacts: task.artifacts.clone(),
            labels: task.labels.clone(),
            created: task.created,
            updated: task.updated,
        }
    }
}

/// What the board's rules know about a task beyond its own fields. Tasks are
/// named by their keys, in board order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "tasks/")]
pub struct TaskFacts {
    /// Where the person may move it, in ladder order — the picker's options
    /// and the board's drop targets.
    pub moves: Vec<TaskStatus>,
    /// The tasks it waits on that are on the board: its `blockedBy`.
    pub blocked_by: Vec<String>,
    /// Those of them still open — what holds it.
    pub open_blockers: Vec<String>,
    /// Whether it can be handed out or taken now.
    pub issuable: bool,
    /// The tasks waiting on it.
    pub unblocks: Vec<String>,
    /// The epic it is under.
    pub epic: Option<String>,
    /// An epic's own: how its tasks stand.
    pub epic_tasks: Option<EpicTasks>,
    /// Where it was copied from; `None` for a task that is no copy.
    pub copied_from: Option<CopySource>,
    /// Its copies on the board.
    pub copies: Vec<String>,
    /// Whether the person may hand it to another team now.
    pub transferable: bool,
}

/// How an epic's tasks stand: how many in each status, and the progress that
/// makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "tasks/")]
pub struct EpicTasks {
    pub counts: StatusCounts,
    pub progress: EpicProgress,
}

/// Where a copy came from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase", tag = "kind")]
#[ts(export, export_to = "tasks/")]
pub enum CopySource {
    /// Its source, on the board, by key.
    Task { id: String },
    /// Its source has left the board.
    Gone,
}

/// A task as the board publishes it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "tasks/")]
pub struct TaskView {
    pub head: TaskHead,
    pub facts: TaskFacts,
}

/// What the board's rules know about a team's tasks taken together. Tasks
/// are named by their keys.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "tasks/")]
pub struct TeamFacts {
    /// How many of its tasks stand in each status.
    pub counts: StatusCounts,
    /// Its tasks in the order work is handed out in.
    pub queue: Vec<String>,
    /// What waits on whoever hands out its work, most urgent first.
    pub awaiting: Vec<String>,
    /// The labels its tasks carry, most used first.
    pub labels: Vec<String>,
    /// The epics a task it makes now could go under, in board order.
    pub new_task_epics: Vec<String>,
}

impl Board {
    /// `task` as the board publishes it.
    pub fn view(&self, task: &Task) -> TaskView {
        TaskView { head: TaskHead::of(task), facts: self.facts(task) }
    }

    /// What the board's rules know about `task`.
    pub fn facts(&self, task: &Task) -> TaskFacts {
        let open_blockers = self.open_blockers_of(task);
        TaskFacts {
            moves: reachable_statuses(self, task, &Actor::User),
            blocked_by: keys(self.blockers_of(task)),
            issuable: ready(task, &open_blockers),
            open_blockers: keys(open_blockers),
            unblocks: keys(self.unblocks(task)),
            epic: self.epic_of(task).map(|epic| epic.id.clone()),
            epic_tasks: (task.kind == TaskKind::Epic).then(|| {
                let counts = self.epic_counts(task);
                EpicTasks { counts, progress: EpicProgress::of(counts) }
            }),
            copied_from: self.copied_from(task).map(|source| match source {
                Source::Task(source) => CopySource::Task { id: source.id.clone() },
                Source::Gone => CopySource::Gone,
            }),
            copies: keys(self.copies_of(task)),
            transferable: transfer_problem(self, task, &Actor::User).is_none(),
        }
    }

    /// What the board's rules know about the tasks of `team_id`.
    pub fn team_facts(&self, team_id: &str) -> TeamFacts {
        let mut queue: Vec<&Arc<Task>> = self.tasks_of_team(team_id).collect();
        queue.sort_by(|a, b| queue_order(a, b));
        TeamFacts {
            counts: StatusCounts::of(self.tasks_of_team(team_id).map(|task| task.status)),
            queue: keys(queue),
            awaiting: keys(self.awaiting_decision(team_id)),
            labels: labels_of(self.tasks_of_team(team_id)),
            new_task_epics: keys(epic_candidates(self, Joining { kind: TaskKind::Task, team_id, status: TaskStatus::Todo, uid: None })),
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{json, to_value};

    use super::super::model::{LogField, RelationKind, Task, TaskBrief, TaskComment, TaskField, TaskLogEntry, TaskPriority, TaskStatus};
    use super::super::support::{blocks, board, epic, in_status, relation, task};
    use super::*;

    #[test]
    fn a_head_is_every_field_of_a_task_but_its_brief_its_earlier_briefs_its_thread_and_its_log() {
        let full = Task {
            body: "the brief".into(),
            body_v: 2,
            briefs: vec![TaskBrief { v: 1, body: "first".into() }],
            comments: vec![TaskComment { n: 1, at: 5, from: "impl-1".into(), body: "c".into() }],
            log: vec![TaskLogEntry { at: 5, from: "lead".into(), field: LogField::Field(TaskField::Title), was: None, now: None }],
            labels: vec!["ui".into()],
            ..task("task-1")
        };
        let mut wire = to_value(&full).unwrap();
        let object = wire.as_object_mut().unwrap();
        for field in ["body", "briefs", "comments", "log"] {
            assert!(object.remove(field).is_some(), "{field}");
        }
        assert_eq!(to_value(TaskHead::of(&full)).unwrap(), wire);
    }

    #[test]
    fn a_task_s_facts_name_what_it_waits_on_what_holds_it_and_what_waits_on_it() {
        let b = board(
            vec![in_status("task-1", TaskStatus::Done), in_status("task-2", TaskStatus::InProgress), task("task-3"), task("task-4")],
            vec![blocks("task-1", "task-3"), blocks("task-2", "task-3"), blocks("task-3", "task-4")],
        );
        let facts = b.facts(&b.tasks()[2]);
        assert_eq!(facts.blocked_by, ["task-1", "task-2"]);
        assert_eq!(facts.open_blockers, ["task-2"]);
        assert!(!facts.issuable);
        assert_eq!(facts.unblocks, ["task-4"]);
        assert_eq!((facts.epic, facts.epic_tasks, facts.copied_from), (None, None, None));
        assert!(facts.copies.is_empty());
        // Nothing holds task-2, but it is in work: there is nothing to start.
        assert!(!b.facts(&b.tasks()[1]).issuable);
    }

    #[test]
    fn a_blocker_closing_changes_the_waiting_task_s_view_though_the_task_is_untouched() {
        let before = board(vec![in_status("task-1", TaskStatus::Review), task("task-2")], vec![blocks("task-1", "task-2")]);
        let after = board(vec![in_status("task-1", TaskStatus::Done), task("task-2")], vec![blocks("task-1", "task-2")]);
        let (was, now) = (before.view(&before.tasks()[1]), after.view(&after.tasks()[1]));
        assert_eq!(was.head, now.head);
        assert_ne!(was, now);
        assert_eq!((was.facts.issuable, now.facts.issuable), (false, true));
        assert!(now.facts.open_blockers.is_empty());
    }

    #[test]
    fn an_epic_s_facts_count_its_tasks_and_work_names_its_epic() {
        let b = board(
            vec![epic("task-1"), in_status("task-2", TaskStatus::Done), in_status("task-3", TaskStatus::Blocked), in_status("task-4", TaskStatus::Cancelled)],
            ["task-2", "task-3", "task-4"].map(|id| relation(RelationKind::ChildOf, id, "task-1")).to_vec(),
        );
        let counts = StatusCounts { done: 1, blocked: 1, cancelled: 1, ..StatusCounts::default() };
        let progress = EpicProgress { done: 1, open: 1, cancelled: 1 };
        assert_eq!(b.facts(&b.tasks()[0]).epic_tasks, Some(EpicTasks { counts, progress }));
        assert_eq!(b.facts(&b.tasks()[1]).epic.as_deref(), Some("task-1"));
        assert_eq!(b.facts(&b.tasks()[1]).epic_tasks, None, "work has no tasks of its own to count");
    }

    #[test]
    fn a_copy_names_its_source_or_says_it_is_gone_and_a_source_names_its_copies() {
        let b = board(
            vec![task("task-1"), task("task-2"), task("task-3")],
            vec![relation(RelationKind::CopiedFrom, "task-2", "task-1"), relation(RelationKind::CopiedFrom, "task-3", "task-9")],
        );
        assert_eq!(b.facts(&b.tasks()[1]).copied_from, Some(CopySource::Task { id: "task-1".into() }));
        assert_eq!(b.facts(&b.tasks()[2]).copied_from, Some(CopySource::Gone));
        assert_eq!(b.facts(&b.tasks()[0]).copies, ["task-2"]);
    }

    #[test]
    fn a_view_is_spelled_for_the_page() {
        let b = board(vec![epic("task-1"), task("task-2")], vec![relation(RelationKind::ChildOf, "task-2", "task-1"), relation(RelationKind::CopiedFrom, "task-2", "task-9")]);
        let facts = to_value(b.facts(&b.tasks()[0])).unwrap();
        assert_eq!(
            facts,
            json!({
                "moves": ["backlog", "in-progress", "blocked", "review"],
                "blockedBy": [], "openBlockers": [], "issuable": true, "unblocks": [], "epic": null,
                "epicTasks": {
                    "counts": { "backlog": 0, "todo": 1, "in-progress": 0, "blocked": 0, "review": 0, "done": 0, "cancelled": 0 },
                    "progress": { "done": 0, "open": 1, "cancelled": 0 }
                },
                "copiedFrom": null, "copies": [], "transferable": true
            })
        );
        let work = to_value(b.view(&b.tasks()[1])).unwrap();
        assert_eq!(work["facts"]["epic"], json!("task-1"));
        assert_eq!(work["facts"]["copiedFrom"], json!({ "kind": "gone" }));
        assert_eq!(work["head"]["teamId"], json!("team-1"));
        assert_eq!(to_value(CopySource::Task { id: "task-1".into() }).unwrap(), json!({ "kind": "task", "id": "task-1" }));
    }

    #[test]
    fn a_team_s_facts_are_its_own_tasks_counted_queued_awaiting_and_labelled() {
        let b = board(
            vec![
                Task { priority: TaskPriority::Low, labels: vec!["ui".into()], ..in_status("task-1", TaskStatus::Review) },
                Task { priority: TaskPriority::High, labels: vec!["ui".into(), "bell".into()], ..task("task-2") },
                Task { team_id: "team-2".into(), labels: vec!["other".into()], ..in_status("task-3", TaskStatus::Blocked) },
                in_status("task-4", TaskStatus::Blocked),
            ],
            vec![],
        );
        let facts = b.team_facts("team-1");
        assert_eq!(facts.counts, StatusCounts { todo: 1, blocked: 1, review: 1, ..StatusCounts::default() });
        assert_eq!(facts.queue, ["task-2", "task-4", "task-1"]);
        assert_eq!(facts.awaiting, ["task-4", "task-1"]);
        assert_eq!(facts.labels, ["ui", "bell"]);
        assert_eq!(
            b.team_facts("team-9"),
            TeamFacts { counts: StatusCounts::default(), queue: vec![], awaiting: vec![], labels: vec![], new_task_epics: vec![] }
        );
    }

    #[test]
    fn a_task_s_moves_are_where_the_person_may_take_it_its_family_s_rule_counted() {
        let b = board(
            vec![epic("task-1"), task("task-2"), Task { status: TaskStatus::Done, ..epic("task-3") }],
            vec![relation(RelationKind::ChildOf, "task-2", "task-1")],
        );
        use TaskStatus::{Backlog, Blocked, Cancelled, Done, InProgress, Review, Todo};
        assert_eq!(b.facts(&b.tasks()[1]).moves, [Backlog, InProgress, Blocked, Review, Done, Cancelled]);
        assert_eq!(b.facts(&b.tasks()[0]).moves, [Backlog, InProgress, Blocked, Review], "an epic with open work does not close");
        assert_eq!(b.facts(&b.tasks()[2]).moves, [Backlog, Todo, InProgress, Blocked, Review, Cancelled]);
    }

    #[test]
    fn a_task_is_transferable_while_it_is_open_and_nothing_live_ties_it_to_its_team() {
        let b = board(vec![task("task-1"), task("task-2"), task("task-3"), Task { status: TaskStatus::Done, ..task("task-4") }], vec![blocks("task-1", "task-2")]);
        let transferable = |n: usize| b.facts(&b.tasks()[n]).transferable;
        assert_eq!([0, 1, 2, 3].map(transferable), [false, false, true, false]);
    }

    #[test]
    fn a_team_s_new_task_may_go_under_its_open_epics() {
        let b = board(
            vec![epic("task-1"), task("task-2"), Task { status: TaskStatus::Done, ..epic("task-3") }, Task { team_id: "team-2".into(), ..epic("task-4") }, epic("task-5")],
            vec![],
        );
        assert_eq!(b.team_facts("team-1").new_task_epics, ["task-1", "task-5"]);
        assert_eq!(b.team_facts("team-2").new_task_epics, ["task-4"]);
        assert_eq!(
            to_value(b.team_facts("team-2")).unwrap(),
            json!({
                "counts": { "backlog": 0, "todo": 1, "in-progress": 0, "blocked": 0, "review": 0, "done": 0, "cancelled": 0 },
                "queue": ["task-4"], "awaiting": [], "labels": [], "newTaskEpics": ["task-4"]
            }),
            "spelled for the page"
        );
    }
}
