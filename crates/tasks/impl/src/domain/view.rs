//! What the board publishes of each task and each team. A task is published
//! as its head — every field but its brief, its earlier briefs, its thread and
//! its log, which a person reads when they open it — beside the facts the
//! board's rules know about it. Those facts depend on other tasks: a blocker
//! closing changes whether the task waiting on it can start, though that task
//! itself is untouched. So a view is a value, and a publisher compares the
//! views it sent with the ones it has by value.

use serde::Serialize;
use ts_rs::TS;

use super::board::{keys, labels_of, Board, EpicProgress, LabelCount, StatusCounts};
use super::create::CREATE_STATUSES;
use super::family::admits_open_work;
use super::hold::{Hold, WaitingParent};
use super::ladder::reachable_within;
use super::model::{Actor, Task, TaskKind, TaskPriority, TaskStatus, USER_NAME};
use super::moves::Moved;
use super::refusal::TaskRefusal;
use super::relations::Source;
use super::text::{BODY_MAX, COMMENT_MAX, LABELS_MAX, LABEL_MAX, TITLE_MAX};
use super::transfer::transfer_problem;

/// A task as the board shows it until it is opened: [`Task`] without its
/// brief, earlier briefs, thread and log, but for the log's last move.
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
    /// When its status last moved, and by whom.
    pub moved: Moved,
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
            moved: Moved::of(task),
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
    /// The moves refused the person, and why, in ladder order: by what holds
    /// the task whoever asks, all that binds the person — so the picker shows
    /// each greyed, with its reason, and every status is in it.
    pub refused_moves: Vec<RefusedMove>,
    /// The tasks it waits on that are on the board: its `blockedBy`.
    pub blocked_by: Vec<String>,
    /// Those of them still open — what holds it.
    pub open_blockers: Vec<String>,
    /// The nearest parent over it that waits, and on what: work not begun
    /// under it is held with it.
    pub waiting_parent: Option<WaitingParent>,
    /// Whether it can be handed out or taken now.
    pub issuable: bool,
    /// The tasks waiting on it.
    pub unblocks: Vec<String>,
    /// The task it is under.
    pub epic: Option<String>,
    /// Whether a task made now may go under it: a new one has nothing under it
    /// and nothing it holds. One on the board already has loops to reckon with:
    /// what it may go under is a pick's to say.
    pub admits_work: bool,
    /// Whether any task under it, at any depth, is under way.
    pub under_way_below: bool,
    /// How the tasks right under it stand; none with none.
    pub epic_tasks: Option<EpicTasks>,
    /// Where it was copied from; `None` for a task that is no copy.
    pub copied_from: Option<CopySource>,
    /// Its copies on the board.
    pub copies: Vec<String>,
    /// Why the person may not hand it to another team now; none when they
    /// may.
    pub transfer_refusal: Option<TaskRefusal>,
}

/// A move the person may not make, and why.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "tasks/")]
pub struct RefusedMove {
    pub to: TaskStatus,
    pub refusal: TaskRefusal,
}

/// How a parent's tasks stand: how many in each status, and the progress that
/// makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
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
    /// What waits on whoever hands out its work, most urgent first.
    pub awaiting: Vec<String>,
    /// The labels its tasks carry, closed ones too, most used first.
    pub labels: Vec<LabelCount>,
}

/// What every board's rules hold the same (§8 "на доску"): the caps and the
/// words a board is spelled in, read from the snapshot — the page keeps no
/// second copy.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "tasks/")]
pub struct BoardFacts {
    pub caps: Caps,
    /// Every status, in ladder order.
    pub statuses: Vec<TaskStatus>,
    /// The ones on the board's live half.
    pub open: Vec<TaskStatus>,
    /// The ones work is under way in.
    pub under_way: Vec<TaskStatus>,
    /// Every priority, highest first, and the one a task gets unasked.
    pub priorities: Vec<TaskPriority>,
    pub default_priority: TaskPriority,
    /// Every kind, and the ones that may stand under a task: each.
    pub kinds: Vec<TaskKind>,
    pub under_epic: Vec<TaskKind>,
    /// The statuses a task may be made in.
    pub create_statuses: Vec<TaskStatus>,
    /// The name the log and a thread give the person.
    pub person: String,
}

/// The longest each text may be kept, in characters, and the most labels a
/// task carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "tasks/")]
pub struct Caps {
    #[ts(type = "number")]
    pub title: usize,
    #[ts(type = "number")]
    pub body: usize,
    #[ts(type = "number")]
    pub comment: usize,
    #[ts(type = "number")]
    pub labels: usize,
    #[ts(type = "number")]
    pub label: usize,
}

impl BoardFacts {
    /// What this build's rules hold.
    pub fn now() -> BoardFacts {
        BoardFacts {
            caps: Caps { title: TITLE_MAX, body: BODY_MAX, comment: COMMENT_MAX, labels: LABELS_MAX, label: LABEL_MAX },
            statuses: TaskStatus::ALL.to_vec(),
            open: TaskStatus::ALL.into_iter().filter(|status| status.is_open()).collect(),
            under_way: TaskStatus::ALL.into_iter().filter(|status| status.under_way()).collect(),
            priorities: TaskPriority::ALL.to_vec(),
            default_priority: TaskPriority::default(),
            kinds: TaskKind::ALL.to_vec(),
            under_epic: TaskKind::ALL.to_vec(),
            create_statuses: CREATE_STATUSES.to_vec(),
            person: USER_NAME.into(),
        }
    }
}

impl Board {
    /// `task` as the board publishes it.
    pub fn view(&self, task: &Task) -> TaskView {
        TaskView { head: TaskHead::of(task), facts: self.facts(task) }
    }

    /// What the board's rules know about `task`.
    pub fn facts(&self, task: &Task) -> TaskFacts {
        let hold = Hold::of(self, task);
        let refused_moves = TaskStatus::ALL
            .into_iter()
            .filter(|&to| to != task.status)
            .filter_map(|to| hold.problem(to).map(|refusal| RefusedMove { to, refusal }))
            .collect();
        TaskFacts {
            moves: reachable_within(task, &hold, &Actor::User),
            refused_moves,
            blocked_by: keys(self.blockers_of(task)),
            issuable: hold.ready(),
            open_blockers: keys(hold.blockers().to_vec()),
            waiting_parent: hold.waiting_parent().cloned(),
            unblocks: keys(self.unblocks(task)),
            epic: self.epic_of(task).map(|epic| epic.id.clone()),
            admits_work: admits_open_work(task),
            under_way_below: hold.under_way_below(),
            epic_tasks: self.has_subtasks(task).then(|| {
                let counts = self.epic_counts(task);
                EpicTasks { counts, progress: EpicProgress::of(counts) }
            }),
            copied_from: self.copied_from(task).map(|source| match source {
                Source::Task(source) => CopySource::Task { id: source.id.clone() },
                Source::Gone => CopySource::Gone,
            }),
            copies: keys(self.copies_of(task)),
            transfer_refusal: transfer_problem(self, task, &Actor::User),
        }
    }

    /// What the board's rules know about the tasks of `team_id`.
    pub fn team_facts(&self, team_id: &str) -> TeamFacts {
        TeamFacts {
            counts: StatusCounts::of(self.tasks_of_team(team_id).map(|task| task.status)),
            awaiting: keys(self.awaiting_decision(team_id)),
            labels: labels_of(self.tasks_of_team(team_id)),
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
    fn a_head_is_every_field_of_a_task_but_what_is_read_once_it_is_opened_and_its_last_move() {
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
        // Read off the log the head does not carry: never moved, so its making.
        object.insert("moved".into(), json!({ "at": 1_000, "by": { "kind": "role", "address": "lead" }, "created": true }));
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
    fn a_parent_s_wait_is_in_the_view_of_what_is_under_it_and_goes_from_it_with_the_blocker() {
        let family = |blocker: TaskStatus| board(vec![in_status("task-1", blocker), task("task-2"), task("task-3")], vec![blocks("task-1", "task-2"), relation(RelationKind::ChildOf, "task-3", "task-2")]);
        let (held, free) = (family(TaskStatus::Review), family(TaskStatus::Done));
        let (was, now) = (held.view(&held.tasks()[2]), free.view(&free.tasks()[2]));
        assert_eq!(to_value(&was.facts.waiting_parent).unwrap(), json!({ "id": "task-2", "blockers": ["task-1"] }));
        assert_eq!((was.facts.issuable, was.facts.open_blockers.len()), (false, 0), "none of its own");
        let refused: Vec<TaskStatus> = was.facts.refused_moves.iter().map(|refused| refused.to).collect();
        assert_eq!(refused, [TaskStatus::InProgress, TaskStatus::Review, TaskStatus::Done]);
        assert_eq!(refused.len() + was.facts.moves.len(), TaskStatus::ALL.len() - 1, "every status is one or the other");
        assert_eq!((now.facts.waiting_parent, now.facts.issuable, now.facts.refused_moves), (None, true, vec![]));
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
    fn a_parent_s_facts_count_the_tasks_right_under_it_and_each_names_it() {
        let b = board(
            vec![
                task("task-1"),
                in_status("task-2", TaskStatus::Done),
                in_status("task-3", TaskStatus::Blocked),
                in_status("task-4", TaskStatus::Cancelled),
                in_status("task-5", TaskStatus::Review),
                epic("task-6"),
            ],
            [("task-2", "task-1"), ("task-3", "task-1"), ("task-4", "task-1"), ("task-5", "task-3")].map(|(id, parent)| relation(RelationKind::ChildOf, id, parent)).to_vec(),
        );
        let counts = StatusCounts { done: 1, blocked: 1, cancelled: 1, ..StatusCounts::default() };
        let progress = EpicProgress { done: 1, open: 1, cancelled: 1 };
        assert_eq!(b.facts(&b.tasks()[0]).epic_tasks, Some(EpicTasks { counts, progress }));
        assert_eq!(b.facts(&b.tasks()[1]).epic.as_deref(), Some("task-1"));
        assert_eq!(b.facts(&b.tasks()[1]).epic_tasks, None, "none under it to count");
        assert_eq!(b.facts(&b.tasks()[2]).epic_tasks.map(|tasks| tasks.progress), Some(EpicProgress { done: 0, open: 1, cancelled: 0 }), "itself under another");
        assert_eq!(b.facts(&b.tasks()[5]).epic_tasks, None, "nor under one stored as an epic");
        // task-5, in review, is two below task-1.
        assert_eq!([0, 2, 4].map(|n| b.facts(&b.tasks()[n]).under_way_below), [true, true, false], "at any depth, itself not counted");
    }

    #[test]
    fn the_moves_the_family_refuses_the_person_are_named_with_why_and_are_no_moves() {
        let b = board(
            vec![epic("task-1"), task("task-2"), Task { status: TaskStatus::Done, ..epic("task-3") }, in_status("task-4", TaskStatus::Done)],
            vec![relation(RelationKind::ChildOf, "task-2", "task-1"), relation(RelationKind::ChildOf, "task-4", "task-3")],
        );
        let open = TaskRefusal::EpicHasOpenWork { id: "task-1".into(), open: vec![super::super::refusal::OpenWork { id: "task-2".into(), status: TaskStatus::Todo }] };
        let facts = b.facts(&b.tasks()[0]);
        let refused: Vec<(TaskStatus, &TaskRefusal)> = facts.refused_moves.iter().map(|refused| (refused.to, &refused.refusal)).collect();
        assert_eq!(refused, [(TaskStatus::Done, &open), (TaskStatus::Cancelled, &open)], "an epic does not close over open work");
        assert!(!facts.moves.contains(&TaskStatus::Done));
        let reopening = b.facts(&b.tasks()[3]);
        let closed_epic = TaskRefusal::ClosedEpic { id: "task-3".into() };
        assert!(reopening.refused_moves.iter().all(|refused| refused.to.is_open() && refused.refusal == closed_epic), "nor work reopen under a closed one");
        assert_eq!(reopening.refused_moves.len(), 5);
        assert!(b.facts(&b.tasks()[1]).refused_moves.is_empty());
    }

    #[test]
    fn a_task_says_why_it_may_not_be_handed_over() {
        let b = board(
            vec![in_status("task-1", TaskStatus::InProgress), in_status("task-2", TaskStatus::Done), in_status("task-3", TaskStatus::Backlog), task("task-4")],
            vec![blocks("task-4", "task-1")],
        );
        let facts = |at: usize| b.facts(&b.tasks()[at]);
        assert_eq!(facts(1).transfer_refusal, Some(TaskRefusal::TransferClosed { status: TaskStatus::Done }));
        assert!(matches!(facts(0).transfer_refusal, Some(TaskRefusal::TransferLinked { .. })), "a live link ties it to its team");
        assert_eq!(facts(2).transfer_refusal, None);
    }

    #[test]
    fn every_board_is_published_with_this_build_s_caps_and_words() {
        let facts = to_value(BoardFacts::now()).unwrap();
        assert_eq!(facts["caps"], json!({ "title": 120, "body": 8192, "comment": 4000, "labels": 5, "label": 24 }));
        assert_eq!(facts["statuses"], json!(["backlog", "todo", "in-progress", "blocked", "review", "done", "cancelled"]));
        assert_eq!(facts["open"], json!(["backlog", "todo", "in-progress", "blocked", "review"]));
        assert_eq!(facts["underWay"], json!(["in-progress", "blocked", "review"]));
        assert_eq!((facts["priorities"].clone(), facts["defaultPriority"].clone()), (json!(["high", "normal", "low"]), json!("normal")));
        assert_eq!((facts["kinds"].clone(), facts["underEpic"].clone()), (json!(["task", "epic"]), json!(["task", "epic"])));
        assert_eq!((facts["createStatuses"].clone(), facts["person"].clone()), (json!(["todo", "backlog"]), json!("user")));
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
        let open = json!({ "kind": "epic-has-open-work", "id": "task-1", "open": [{ "id": "task-2", "status": "todo" }] });
        assert_eq!(
            facts,
            json!({
                "moves": ["backlog", "in-progress", "blocked", "review"],
                "refusedMoves": [{ "to": "done", "refusal": open }, { "to": "cancelled", "refusal": open }],
                "blockedBy": [], "openBlockers": [], "waitingParent": null, "issuable": true, "unblocks": [], "epic": null, "admitsWork": true, "underWayBelow": false,
                "epicTasks": {
                    "counts": { "backlog": 0, "todo": 1, "in-progress": 0, "blocked": 0, "review": 0, "done": 0, "cancelled": 0 },
                    "progress": { "done": 0, "open": 1, "cancelled": 0 }
                },
                "copiedFrom": null, "copies": [], "transferRefusal": null
            })
        );
        let work = to_value(b.view(&b.tasks()[1])).unwrap();
        assert_eq!(work["facts"]["epic"], json!("task-1"));
        assert_eq!(work["facts"]["copiedFrom"], json!({ "kind": "gone" }));
        assert_eq!(work["head"]["teamId"], json!("team-1"));
        assert_eq!(to_value(CopySource::Task { id: "task-1".into() }).unwrap(), json!({ "kind": "task", "id": "task-1" }));
    }

    #[test]
    fn a_team_s_facts_are_its_own_tasks_counted_awaiting_and_labelled() {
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
        assert_eq!(keys(b.queue()), ["task-2", "task-3", "task-4", "task-1"], "one queue, the teams together");
        assert_eq!(facts.awaiting, ["task-4", "task-1"]);
        assert_eq!(facts.labels, [LabelCount { label: "ui".into(), count: 2 }, LabelCount { label: "bell".into(), count: 1 }]);
        assert_eq!(
            b.team_facts("team-9"),
            TeamFacts { counts: StatusCounts::default(), awaiting: vec![], labels: vec![] }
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
        let transferable = |n: usize| b.facts(&b.tasks()[n]).transfer_refusal.is_none();
        assert_eq!([0, 1, 2, 3].map(transferable), [false, false, true, false]);
    }

    #[test]
    fn a_new_task_may_go_under_any_open_one() {
        let b = board(
            vec![epic("task-1"), task("task-2"), Task { status: TaskStatus::Done, ..epic("task-3") }, Task { team_id: "team-2".into(), ..epic("task-4") }, epic("task-5")],
            vec![],
        );
        assert_eq!([0, 1, 2, 3, 4].map(|n| b.facts(&b.tasks()[n]).admits_work), [true, true, false, true, true]);
        assert_eq!(
            to_value(b.team_facts("team-2")).unwrap(),
            json!({
                "counts": { "backlog": 0, "todo": 1, "in-progress": 0, "blocked": 0, "review": 0, "done": 0, "cancelled": 0 },
                "awaiting": [], "labels": []
            }),
            "spelled for the page"
        );
    }
}
