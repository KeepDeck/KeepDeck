//! What a task is: a work order a team owns, with a status the board shows
//! and an assignee whoever runs the board names. Nothing here reaches an
//! agent on its own:
//! the board is a record, and telling an agent of its work is a letter
//! somebody chooses to send. So the model carries no delivery state.
//!
//! Every name is spelled on the wire as the page reads it: the page's types
//! are generated from these (`src/ipc/generated/tasks`), so the two read one
//! board the same way.

use std::collections::BTreeSet;
use std::ops::Range;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// The status ladder. `backlog` is work parked: on the board, never issuable,
/// until it is moved to `todo`. `review` is the assignee saying "finished —
/// look"; `done` is whoever runs the board agreeing; `cancelled` is a task
/// taken off the board without being done. Both closed states resolve a
/// blocker: a cancelled prerequisite holds nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export, export_to = "tasks/")]
pub enum TaskStatus {
    Backlog,
    Todo,
    InProgress,
    Blocked,
    Review,
    Done,
    Cancelled,
}

impl TaskStatus {
    /// Every status, in ladder order.
    pub const ALL: [TaskStatus; 7] = [
        TaskStatus::Backlog,
        TaskStatus::Todo,
        TaskStatus::InProgress,
        TaskStatus::Blocked,
        TaskStatus::Review,
        TaskStatus::Done,
        TaskStatus::Cancelled,
    ];

    /// The status as the wire and the log spell it.
    pub fn name(self) -> &'static str {
        match self {
            TaskStatus::Backlog => "backlog",
            TaskStatus::Todo => "todo",
            TaskStatus::InProgress => "in-progress",
            TaskStatus::Blocked => "blocked",
            TaskStatus::Review => "review",
            TaskStatus::Done => "done",
            TaskStatus::Cancelled => "cancelled",
        }
    }

    /// The status spelled `name`, if this build knows it.
    pub fn named(name: &str) -> Option<TaskStatus> {
        TaskStatus::ALL.into_iter().find(|status| status.name() == name)
    }

    /// Whether a task in this status is still on the board's live half.
    pub fn is_open(self) -> bool {
        !matches!(self, TaskStatus::Done | TaskStatus::Cancelled)
    }

    /// Whether work on a task in this status is under way: begun, held up,
    /// or in review — what sending it back to the queue, or to another team,
    /// interrupts.
    pub fn under_way(self) -> bool {
        matches!(self, TaskStatus::InProgress | TaskStatus::Blocked | TaskStatus::Review)
    }

    /// Whether a task in this status no longer holds what waits on it.
    pub fn resolves_blocker(self) -> bool {
        !self.is_open()
    }
}

/// Three rungs and no numbers: numbers breed arguments about 7 versus 8.
/// Ordered by urgency, the most urgent first — the queue's first key.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export, export_to = "tasks/")]
pub enum TaskPriority {
    High,
    #[default]
    Normal,
    Low,
}

impl TaskPriority {
    pub const ALL: [TaskPriority; 3] = [TaskPriority::High, TaskPriority::Normal, TaskPriority::Low];

    /// The priority as the wire and the log spell it.
    pub fn name(self) -> &'static str {
        match self {
            TaskPriority::High => "high",
            TaskPriority::Normal => "normal",
            TaskPriority::Low => "low",
        }
    }

    /// The priority spelled `name`, if this build knows it.
    pub fn named(name: &str) -> Option<TaskPriority> {
        TaskPriority::ALL.into_iter().find(|priority| priority.name() == name)
    }
}

/// Work, or an epic — a task that groups others under it, one level deep.
/// Fixed when the task is made; every other fact of an epic is a task's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export, export_to = "tasks/")]
pub enum TaskKind {
    #[default]
    Task,
    Epic,
}

impl TaskKind {
    pub const ALL: [TaskKind; 2] = [TaskKind::Task, TaskKind::Epic];

    /// The kind as the wire spells it.
    pub fn name(self) -> &'static str {
        match self {
            TaskKind::Task => "task",
            TaskKind::Epic => "epic",
        }
    }

    /// The kind spelled `name`, if this build knows it.
    pub fn named(name: &str) -> Option<TaskKind> {
        TaskKind::ALL.into_iter().find(|kind| kind.name() == name)
    }

    /// Whether a task of this kind may stand under an epic — what a
    /// `child-of` link's `from` end must be: work does, an epic does not.
    pub fn can_have_epic(self) -> bool {
        RelationKind::ChildOf.rule().ends.is_some_and(|(from, _)| from == self)
    }
}

/// A field a change can touch, as the log names it and a command reports it
/// changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "tasks/")]
pub enum TaskField {
    Status,
    Assignee,
    Priority,
    Title,
    Body,
    BlockedBy,
    Parent,
    Artifacts,
    Labels,
}

impl TaskField {
    /// Every field, in the order a command reports what changed.
    pub const ALL: [TaskField; 9] = [
        TaskField::Status,
        TaskField::Assignee,
        TaskField::Priority,
        TaskField::Title,
        TaskField::Body,
        TaskField::BlockedBy,
        TaskField::Parent,
        TaskField::Artifacts,
        TaskField::Labels,
    ];

    /// The field as the wire and the log spell it.
    pub fn name(self) -> &'static str {
        match self {
            TaskField::Status => "status",
            TaskField::Assignee => "assignee",
            TaskField::Priority => "priority",
            TaskField::Title => "title",
            TaskField::Body => "body",
            TaskField::BlockedBy => "blockedBy",
            TaskField::Parent => "parent",
            TaskField::Artifacts => "artifacts",
            TaskField::Labels => "labels",
        }
    }
}

/// What one log entry names: a field a change touched; a copy's two ends —
/// `copiedFrom` on the copy, `copiedTo` on the task it was copied from, `now`
/// the other task's key; or a transfer, `was` and `now` the two teams' names
/// (a team id is used again once its team is gone; a name read back is what
/// the board was then).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(untagged)]
#[ts(export, export_to = "tasks/")]
pub enum LogField {
    Field(TaskField),
    Link(LogLink),
}

/// The log's names that are no field of a task.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "tasks/")]
pub enum LogLink {
    CopiedFrom,
    CopiedTo,
    Transferred,
}

impl LogLink {
    pub const ALL: [LogLink; 3] = [LogLink::CopiedFrom, LogLink::CopiedTo, LogLink::Transferred];

    /// The name as the wire and the log spell it.
    pub fn name(self) -> &'static str {
        match self {
            LogLink::CopiedFrom => "copiedFrom",
            LogLink::CopiedTo => "copiedTo",
            LogLink::Transferred => "transferred",
        }
    }
}

impl LogField {
    /// The name as the wire and the log spell it.
    pub fn name(self) -> &'static str {
        match self {
            LogField::Field(field) => field.name(),
            LogField::Link(link) => link.name(),
        }
    }

    /// The field or link a log spells `name`, if this build knows it.
    pub fn named(name: &str) -> Option<LogField> {
        let fields = TaskField::ALL.into_iter().map(LogField::Field);
        let links = LogLink::ALL.into_iter().map(LogField::Link);
        fields.chain(links).find(|field| field.name() == name)
    }
}

impl From<TaskField> for LogField {
    fn from(field: TaskField) -> LogField {
        LogField::Field(field)
    }
}

impl From<LogLink> for LogField {
    fn from(link: LogLink) -> LogField {
        LogField::Link(link)
    }
}

/// One comment on a task's thread.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "tasks/")]
pub struct TaskComment {
    /// Per task, minted on append, never used again.
    #[ts(type = "number")]
    pub n: u64,
    /// Milliseconds since the epoch.
    #[ts(type = "number")]
    pub at: i64,
    /// A role address, or [`USER_NAME`].
    pub from: String,
    pub body: String,
}

/// An earlier version of a task's brief: its number and its text. Who
/// replaced it and when is the log's — said once, there.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "tasks/")]
pub struct TaskBrief {
    #[ts(type = "number")]
    pub v: u32,
    pub body: String,
}

/// One change to one field — the audit trail a person reads under a task.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "tasks/")]
pub struct TaskLogEntry {
    #[ts(type = "number")]
    pub at: i64,
    pub from: String,
    pub field: LogField,
    pub was: Option<String>,
    pub now: Option<String>,
}

/// One task.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "tasks/")]
pub struct Task {
    /// The task's own identity: random, global, never changes — what a link
    /// names, so it survives anything the key does not. Minted by the app and
    /// handed in: the domain draws no random numbers.
    pub uid: String,
    /// `task-N`, the key people and agents read and write: minted per board,
    /// never used again — a cancelled task does not hand its number on.
    pub id: String,
    /// The team whose board this is on. Only a transfer changes it.
    pub team_id: String,
    pub kind: TaskKind,
    pub title: String,
    /// Markdown.
    pub body: String,
    /// The number of the brief's current version, from 1.
    #[ts(type = "number")]
    pub body_v: u32,
    /// The brief's earlier versions, oldest first.
    pub briefs: Vec<TaskBrief>,
    pub status: TaskStatus,
    pub priority: TaskPriority,
    /// A role address (`impl-1`), never a pane: roles are addresses, pane
    /// slots are used again. `None` is the team's pool.
    pub assignee: Option<String>,
    /// Who put it on the board: a role address, or [`USER_NAME`].
    pub author: String,
    /// Artifact ids of this workspace.
    pub artifacts: Vec<String>,
    /// Free words to sort and find tasks by, kept as the text rules keep them.
    pub labels: Vec<String>,
    pub comments: Vec<TaskComment>,
    pub log: Vec<TaskLogEntry>,
    #[ts(type = "number")]
    pub created: i64,
    #[ts(type = "number")]
    pub updated: i64,
}

/// One link between two tasks: one record, both sides read from it. Its ends
/// are task uids, so it does not care where either task is shown or what it
/// is called. Stored in one direction per kind: `blocks` from the blocker to
/// what it holds, `copied-from` from the copy to its source, `child-of` from
/// a task to its epic.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "tasks/")]
pub struct TaskRelation {
    pub kind: RelationTag,
    pub from: String,
    pub to: String,
    #[ts(type = "number")]
    pub at: i64,
    /// Who made the link; `None` when that is not known.
    pub by: Option<String>,
}

/// A link's kind: one this build knows, or a newer build's, kept as read and
/// used by no rule, so an older build is not locked out of the board.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(untagged)]
#[ts(export, export_to = "tasks/")]
pub enum RelationTag {
    Known(RelationKind),
    Unknown(String),
}

/// The kinds of link this build knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export, export_to = "tasks/")]
pub enum RelationKind {
    Blocks,
    CopiedFrom,
    ChildOf,
}

/// What a kind of link is: the one place each rule about it lives. The rules
/// that gate, transfer and keep a board read these columns and state none of
/// them again; a new kind is a new row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RelationRule {
    /// Whether its `from` end, while open, holds its `to` end off the start
    /// of the ladder.
    pub gates_start: bool,
    /// At most one per `from`: a copy has one source, a task one epic.
    pub one_per_from: bool,
    /// Whether it stays when its `to` end leaves the board: a copy still came
    /// from its source, which reads as gone; a blocker that held something
    /// holds nothing now. Its `from` leaving takes any link with it.
    pub outlives_its_to: bool,
    /// What each end must be, `(from, to)`, or `None` when any task may stand
    /// at either: a task's epic is an epic, the task under it is work — so an
    /// epic has no epic, and the family is one level deep by construction.
    pub ends: Option<(TaskKind, TaskKind)>,
    /// Whether its `from` comes before its `to` — a blocker before what it
    /// holds, a task before its epic's close: the order every "would this
    /// close a loop?" walks.
    pub orders_ends: bool,
}

impl RelationKind {
    pub const ALL: [RelationKind; 3] = [RelationKind::Blocks, RelationKind::CopiedFrom, RelationKind::ChildOf];

    /// The kind as the wire spells it — the first key of the links' order.
    pub fn name(self) -> &'static str {
        match self {
            RelationKind::Blocks => "blocks",
            RelationKind::CopiedFrom => "copied-from",
            RelationKind::ChildOf => "child-of",
        }
    }

    pub fn rule(self) -> RelationRule {
        match self {
            RelationKind::Blocks => RelationRule { gates_start: true, one_per_from: false, outlives_its_to: false, ends: None, orders_ends: true },
            RelationKind::CopiedFrom => RelationRule { gates_start: false, one_per_from: true, outlives_its_to: true, ends: None, orders_ends: false },
            // A task under an epic that left the board is under none. An epic
            // closes only after its tasks: the task comes first.
            RelationKind::ChildOf => RelationRule {
                gates_start: false,
                one_per_from: true,
                outlives_its_to: false,
                ends: Some((TaskKind::Task, TaskKind::Epic)),
                orders_ends: true,
            },
        }
    }
}

impl RelationTag {
    /// The kind the wire spells `name`: one this build knows, or another
    /// kept as read.
    pub fn named(name: &str) -> RelationTag {
        RelationKind::ALL.into_iter().find(|kind| kind.name() == name).map_or_else(|| RelationTag::Unknown(name.to_string()), RelationTag::Known)
    }

    /// The kind, when this build knows it.
    pub fn known(&self) -> Option<RelationKind> {
        match self {
            RelationTag::Known(kind) => Some(*kind),
            RelationTag::Unknown(_) => None,
        }
    }

    /// The kind as the wire spells it, known or not.
    pub fn name(&self) -> &str {
        match self {
            RelationTag::Known(kind) => kind.name(),
            RelationTag::Unknown(name) => name,
        }
    }

    /// Whether a link of this kind holds its `to` end off the ladder's start
    /// — the table's column, for every rule that asks; a kind this build does
    /// not know holds nothing.
    pub fn gates_start(&self) -> bool {
        self.known().is_some_and(|kind| kind.rule().gates_start)
    }
}

impl TaskRelation {
    /// Whether this link stays once the tasks in `gone` (uids) have left the
    /// board: a link with no end left goes; one whose `from` left goes (the
    /// copy, or the blocker, is gone); one whose `to` left stays only as a
    /// fact (`outlives_its_to`). A kind this build does not know is carried
    /// while either end is here — it is not this build's to judge.
    pub fn outlives(&self, gone: &BTreeSet<&str>) -> bool {
        let lost_from = gone.contains(self.from.as_str());
        let lost_to = gone.contains(self.to.as_str());
        match (lost_from, lost_to) {
            (false, false) => true,
            (true, true) => false,
            _ => self.kind.known().is_none_or(|kind| !lost_from && kind.rule().outlives_its_to),
        }
    }
}

/// How the board names the person in `author`, `from` and the log. The page
/// says "you"; the board keeps this one word.
pub const USER_NAME: &str = "user";

/// The word an agent writes for nobody: a task held by no member, waiting
/// for whoever starts it — what a list is filtered by and an assignee is
/// cleared with. No role may take it as its id, or that role's tasks would
/// read as nobody's.
pub const POOL: &str = "pool";

/// Who is acting: the person, from the app, or an agent from its seat on its
/// team, with whether its role runs the team's board. Built by the app from
/// what the deck holds and what the role catalog grants — never taken from
/// the page, which says who asks, never what it may do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Actor {
    /// The person, signing as [`USER_NAME`]: it runs every board.
    User,
    Agent {
        /// Its address on its team, as the deck holds it: what it signs
        /// with, and what an assignee is matched against.
        role: String,
        team_id: String,
        /// Whether the role on its seat grants running the team's board:
        /// assigning, reprioritising, accepting, cancelling, the brief.
        manages_board: bool,
    },
}

impl Actor {
    /// The name the actor signs with in `author`, comments and the log.
    pub fn name(&self) -> &str {
        match self {
            Actor::User => USER_NAME,
            Actor::Agent { role, .. } => role,
        }
    }

    /// The team the actor stands on: none for the person, who stands on
    /// every board.
    pub fn team(&self) -> Option<&str> {
        match self {
            Actor::User => None,
            Actor::Agent { team_id, .. } => Some(team_id),
        }
    }
}

/// What a task's key begins with, before its number.
pub const TASK_KEY_PREFIX: &str = "task-";

/// Whether `value` has the shape of a task's key, `task-N`: asserted, so a
/// caller that passed a role or prose is told what it did.
pub fn is_task_key(value: &str) -> bool {
    value.strip_prefix(TASK_KEY_PREFIX).is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// Where `text` names tasks: each key's bytes, in order. A key borders on no
/// ASCII letter, digit, dash or underscore, and a word that is an address is
/// one thing, whatever it has inside. The page's `taskKeysIn` answers the
/// same (`keys_in_text.json`).
pub fn task_keys_in(text: &str) -> Vec<Range<usize>> {
    let glued = |byte: &u8| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_');
    let bytes = text.as_bytes();
    let mut keys = Vec::new();
    for (from, prefix) in text.match_indices(TASK_KEY_PREFIX) {
        let number = from + prefix.len();
        let to = number + bytes[number..].iter().take_while(|byte| byte.is_ascii_digit()).count();
        let starts = !bytes[..from].last().is_some_and(glued);
        let ends = to > number && !bytes[to..].first().is_some_and(glued);
        let before = text[..from].rsplit(char::is_whitespace).next().unwrap_or_default();
        let after = text[to..].split(char::is_whitespace).next().unwrap_or_default();
        let addressed = before.contains("://") || after.contains("://");
        if starts && ends && !addressed {
            keys.push(from..to);
        }
    }
    keys
}

/// Whether `value` has the shape of a task's uid: letters, digits and dashes,
/// 1 to 64 of them — what the app mints, and anything like it.
pub fn is_task_uid(value: &str) -> bool {
    (1..=64).contains(&value.len()) && value.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{from_value, json, to_value};

    #[test]
    fn the_ladder_is_in_order_and_only_done_and_cancelled_are_closed() {
        let spelled: Vec<_> = TaskStatus::ALL.iter().map(|status| to_value(status).unwrap()).collect();
        assert_eq!(spelled, [json!("backlog"), json!("todo"), json!("in-progress"), json!("blocked"), json!("review"), json!("done"), json!("cancelled")]);
        let closed: Vec<_> = TaskStatus::ALL.into_iter().filter(|status| !status.is_open()).collect();
        assert_eq!(closed, [TaskStatus::Done, TaskStatus::Cancelled]);
        assert!(TaskStatus::ALL.into_iter().all(|status| status.resolves_blocker() == !status.is_open()));
    }

    #[test]
    fn the_vocabularies_are_spelled_as_the_page_reads_them() {
        assert_eq!(to_value(TaskPriority::ALL).unwrap(), json!(["high", "normal", "low"]));
        assert_eq!(TaskPriority::default(), TaskPriority::Normal);
        assert_eq!(to_value(TaskKind::ALL).unwrap(), json!(["task", "epic"]));
        assert_eq!(
            to_value(TaskField::ALL).unwrap(),
            json!(["status", "assignee", "priority", "title", "body", "blockedBy", "parent", "artifacts", "labels"])
        );
        assert_eq!(to_value(RelationKind::ALL).unwrap(), json!(["blocks", "copied-from", "child-of"]));
    }

    #[test]
    fn a_log_entry_names_a_field_or_a_link_in_one_vocabulary() {
        let entry: TaskLogEntry = from_value(json!({ "at": 1, "from": "lead", "field": "blockedBy", "was": null, "now": "task-2" })).unwrap();
        assert_eq!(entry.field, LogField::Field(TaskField::BlockedBy));
        let copied: TaskLogEntry = from_value(json!({ "at": 1, "from": "lead", "field": "copiedTo", "was": null, "now": "task-3" })).unwrap();
        assert_eq!(copied.field, LogField::Link(LogLink::CopiedTo));
        assert_eq!(to_value(LogField::Link(LogLink::Transferred)).unwrap(), json!("transferred"));
        assert!(from_value::<LogField>(json!("seen")).is_err(), "a name the log does not know is refused");
    }

    #[test]
    fn a_task_reads_and_writes_the_page_s_spelling() {
        let wire = json!({
            "uid": "u-1", "id": "task-1", "teamId": "team-a", "kind": "epic", "title": "t", "body": "b", "bodyV": 2,
            "briefs": [{ "v": 1, "body": "a" }], "status": "in-progress", "priority": "high", "assignee": null,
            "author": "user", "artifacts": [], "labels": ["ui"],
            "comments": [{ "n": 1, "at": 5, "from": "impl-1", "body": "c" }], "log": [], "created": 1, "updated": 5
        });
        let task: Task = from_value(wire.clone()).unwrap();
        assert_eq!((task.kind, task.status, task.body_v), (TaskKind::Epic, TaskStatus::InProgress, 2));
        assert_eq!(to_value(&task).unwrap(), wire);
    }

    #[test]
    fn a_link_of_a_kind_this_build_does_not_know_is_kept_as_read() {
        let wire = json!({ "kind": "relates-to", "from": "u-1", "to": "u-2", "at": 3, "by": null });
        let relation: TaskRelation = from_value(wire.clone()).unwrap();
        assert_eq!(relation.kind, RelationTag::Unknown("relates-to".into()));
        assert_eq!(relation.kind.known(), None);
        assert_eq!(to_value(&relation).unwrap(), wire);
        let known: TaskRelation = from_value(json!({ "kind": "child-of", "from": "u-1", "to": "u-2", "at": 3, "by": "lead" })).unwrap();
        assert_eq!(known.kind.known(), Some(RelationKind::ChildOf));
    }

    #[test]
    fn each_kind_of_link_is_one_row_of_rules() {
        let blocks = RelationKind::Blocks.rule();
        assert!(blocks.gates_start && blocks.orders_ends && !blocks.one_per_from && !blocks.outlives_its_to && blocks.ends.is_none());
        let copied = RelationKind::CopiedFrom.rule();
        assert!(!copied.gates_start && copied.one_per_from && copied.outlives_its_to && !copied.orders_ends && copied.ends.is_none());
        let child = RelationKind::ChildOf.rule();
        assert!(!child.gates_start && child.one_per_from && !child.outlives_its_to && child.orders_ends);
        assert_eq!(child.ends, Some((TaskKind::Task, TaskKind::Epic)));
        let gates: Vec<_> = RelationKind::ALL.into_iter().filter(|kind| kind.rule().gates_start).collect();
        assert_eq!(gates, [RelationKind::Blocks], "only a blocker holds a task off the start");
        let tags = [RelationTag::Known(RelationKind::Blocks), RelationTag::Known(RelationKind::ChildOf), RelationTag::Unknown("relates".into())];
        assert_eq!(tags.map(|tag| tag.gates_start()), [true, false, false], "the column, read through a tag; an unknown kind holds nothing");
    }

    #[test]
    fn a_status_s_and_a_priority_s_name_is_their_wire_spelling() {
        for status in TaskStatus::ALL {
            assert_eq!(json!(status.name()), to_value(status).unwrap());
        }
        for priority in TaskPriority::ALL {
            assert_eq!(json!(priority.name()), to_value(priority).unwrap());
        }
        for kind in TaskKind::ALL {
            assert_eq!(json!(kind.name()), to_value(kind).unwrap());
        }
    }

    #[test]
    fn a_log_field_s_name_is_its_wire_spelling_and_reads_back() {
        let every = TaskField::ALL.into_iter().map(LogField::Field).chain(LogLink::ALL.into_iter().map(LogField::Link));
        for field in every {
            assert_eq!(json!(field.name()), to_value(field).unwrap());
            assert_eq!(LogField::named(field.name()), Some(field));
        }
        assert_eq!(LogField::named("relatesTo"), None, "a name this build does not know");
    }

    #[test]
    fn a_kind_s_name_is_its_wire_spelling() {
        for kind in RelationKind::ALL {
            assert_eq!(json!(kind.name()), to_value(kind).unwrap());
            assert_eq!(RelationTag::Known(kind).name(), kind.name());
        }
        assert_eq!(RelationTag::Unknown("relates".into()).name(), "relates");
        for kind in RelationKind::ALL {
            assert_eq!(RelationTag::named(kind.name()), RelationTag::Known(kind));
        }
        assert_eq!(RelationTag::named("relates"), RelationTag::Unknown("relates".into()), "a newer build's, kept as read");
    }

    #[test]
    fn work_stands_under_an_epic_and_an_epic_does_not() {
        assert_eq!(TaskKind::ALL.map(TaskKind::can_have_epic), [true, false]);
    }

    #[test]
    fn priorities_order_by_urgency() {
        let mut shuffled = [TaskPriority::Low, TaskPriority::High, TaskPriority::Normal];
        shuffled.sort();
        assert_eq!(shuffled, TaskPriority::ALL);
    }

    fn link(kind: RelationTag, from: &str, to: &str) -> TaskRelation {
        TaskRelation { kind, from: from.into(), to: to.into(), at: 1, by: None }
    }

    #[test]
    fn a_link_that_held_something_goes_with_an_end_a_fact_stays_and_one_with_no_end_left_goes() {
        let blocks = link(RelationTag::Known(RelationKind::Blocks), "uid-a", "uid-b");
        let copy = link(RelationTag::Known(RelationKind::CopiedFrom), "uid-b", "uid-a");
        let child = link(RelationTag::Known(RelationKind::ChildOf), "uid-b", "uid-a");
        let gone = BTreeSet::from(["uid-a"]);
        assert!(!blocks.outlives(&gone));
        assert!(copy.outlives(&gone), "a copy still came from its source");
        assert!(!child.outlives(&gone), "an epic that left holds no task");
        assert!(!child.outlives(&BTreeSet::from(["uid-b"])), "a task that left is none of its epic's");
        // The copy itself gone: the fact about it goes with it.
        assert!(!copy.outlives(&BTreeSet::from(["uid-b"])));
        assert!(!copy.outlives(&BTreeSet::from(["uid-a", "uid-b"])));
        assert!(blocks.outlives(&BTreeSet::new()));
        // A kind this build does not know is not its to judge: kept while an end is here.
        let relates = link(RelationTag::Unknown("relates".into()), "uid-a", "uid-b");
        assert!(relates.outlives(&gone));
        assert!(!relates.outlives(&BTreeSet::from(["uid-a", "uid-b"])));
    }

    #[test]
    fn an_actor_signs_with_its_address_on_its_team_or_as_the_person() {
        assert_eq!(Actor::User.name(), USER_NAME);
        assert_eq!(Actor::User.team(), None);
        let agent = Actor::Agent { role: "impl-1".into(), team_id: "team-a".into(), manages_board: false };
        assert_eq!(agent.name(), "impl-1");
        assert_eq!(agent.team(), Some("team-a"));
    }

    #[test]
    fn a_key_is_task_and_a_number_and_a_uid_is_letters_digits_and_dashes() {
        assert!(is_task_key("task-1") && is_task_key("task-1024"));
        for bad in ["task-", "task-x", "Task-1", "task-1 ", "impl-1", "task--1"] {
            assert!(!is_task_key(bad), "{bad}");
        }
        // The keys the cases of a text name are keys here too.
        let cases: Vec<serde_json::Value> = serde_json::from_str(include_str!("keys_in_text.json")).unwrap();
        let named: Vec<&str> = cases.iter().flat_map(|case| case["keys"].as_array().unwrap()).map(|key| key.as_str().unwrap()).collect();
        assert!(!named.is_empty());
        for key in named {
            assert!(is_task_key(key), "{key}");
        }
        for case in &cases {
            let text = case["text"].as_str().unwrap();
            let found: Vec<&str> = task_keys_in(text).into_iter().map(|key| &text[key]).collect();
            assert_eq!(serde_json::json!(found), case["keys"], "{}", case["name"]);
        }
        assert!(is_task_uid("0b6e-41c2") && is_task_uid(&"a".repeat(64)));
        for bad in ["", "a b", "a_b", "ü", &"a".repeat(65)] {
            assert!(!is_task_uid(bad), "{bad}");
        }
    }
}
