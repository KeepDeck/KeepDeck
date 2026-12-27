//! Why the board did not do what was asked: a code and its data, never a
//! sentence. The words for each are the page's, said by one function in
//! presentation for every surface — a dialog, a notice, a command's answer to
//! an agent, from the types generated from these
//! (`src/ipc/generated/tasks`).

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::model::{TaskField, TaskKind, TaskStatus};

/// A text field held to a cap.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export, export_to = "tasks/")]
pub enum CappedField {
    Title,
    Body,
    Comment,
}

/// A text field that may not be blank.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export, export_to = "tasks/")]
pub enum BlankField {
    Title,
    Comment,
}

/// Open work under an epic, where it stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "tasks/")]
pub struct OpenWork {
    pub id: String,
    pub status: TaskStatus,
}

/// A blocker link that ties what is handed over to its team.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "tasks/")]
pub struct TeamTie {
    /// The epic's own task at this end; none for the task handed over itself.
    pub member: Option<String>,
    /// The task at the other end, which stays.
    pub other: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case", tag = "kind")]
#[ts(export, export_to = "tasks/")]
pub enum TaskRefusal {
    AssignmentChanged {
        #[serde(rename = "teamId")]
        team_id: Option<String>,
        #[serde(rename = "assignmentV")]
        assignment_v: u32,
    },
    ParentChanged,
    BlockersChanged,
    VersionRequired,
    TransferReplaced,
    /// The asker names no team and stands on none: the person, who stands on
    /// every board, asking without saying whose.
    NoTeamNamed,
    /// An agent must take project work for its team before assigning or executing it.
    TeamRequired,
    /// The agent's team is not the task's.
    NotOnTeam,
    /// A member that does not run the board moving a task that is somebody
    /// else's.
    NotYourTask { assignee: Option<String> },
    /// A member that does not run the board editing what only whoever runs
    /// it sets.
    NotYoursToAssign { field: TaskField },
    /// A member that does not run the board making a move only whoever runs
    /// it makes: accepting, reopening, cancelling, or moving a task off its
    /// ladder.
    NotYoursToMove,
    IllegalTransition {
        from: TaskStatus,
        to: TaskStatus,
        /// Where this actor may move the task from `from` — on a status
        /// move, so a refusal teaches the ladder. Absent for a claim.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        reachable: Option<Vec<TaskStatus>>,
    },
    BlockedByOpen { blockers: Vec<String> },
    /// Work under a parent, `id`, that waits is not to be begun: the parent
    /// waits on these — or, with none, stands in `blocked`. Those of them that
    /// are its `own` subtasks, at any depth, wait for it as it does for them:
    /// one not begun never will be until the link is taken off.
    ParentWaits { id: String, blockers: Vec<String>, own: Vec<String> },
    AlreadyClaimed { assignee: String },
    ClaimNeedsAnAgent,
    AssigneeNotOnTeam { assignee: String },
    UnknownBlocker { ids: Vec<String> },
    CrossTeamBlocker { ids: Vec<String> },
    SelfBlocker,
    /// A task under the waiting one, which closes only after it.
    SubtaskBlocker { ids: Vec<String> },
    /// Each already waits on the task, or on work under it.
    CyclicBlocker { ids: Vec<String> },
    /// A parent named that the board does not hold.
    UnknownEpic { id: String },
    CrossTeamEpic { id: String },
    /// Open work entering a parent that is closed — made in it, put under it,
    /// or reopened under it. The parent is reopened first.
    ClosedEpic { id: String },
    /// The parent named, `id`, is the task to go under it, `task`, or stands
    /// under that one.
    EpicWithinTask { id: String, task: String },
    /// The task to go under `id`, or what one being made is to wait on: each
    /// already waits on `id`, which closes only after its tasks.
    CyclicEpic { id: String, ids: Vec<String> },
    /// `waits` — the parent named, `id`, or one over it — waits on these, and
    /// so would all under it: but each is `task`, the one to go there, or
    /// under it, or closes only after work there.
    EpicWaitsOnTask { id: String, task: String, waits: String, blockers: Vec<String> },
    /// A parent, `id`, closed while a task right under it is open.
    EpicHasOpenWork { id: String, open: Vec<OpenWork> },
    /// A parent, `id`, whose work has begun, sent back to todo or the backlog
    /// while work under it, at any depth, is under way.
    EpicHasWorkUnderWay { id: String, work: Vec<OpenWork> },
    /// A task asked to be made as a kind the board does not know.
    BadCreateKind { value: String, allowed: Vec<TaskKind> },
    /// A field past its cap, measured as it would be kept.
    FieldCap {
        field: CappedField,
        #[ts(type = "number")]
        max: usize,
        #[ts(type = "number")]
        length: usize,
    },
    TransferClosed { status: TaskStatus },
    TransferSameTeam,
    NotYoursToTransfer,
    /// A task still linked by blockers to its team: what it waits on, and
    /// what waits on it — a link across teams is not kept.
    TransferLinked { blockers: Vec<TeamTie>, dependants: Vec<TeamTie> },
    /// A task asked to start anywhere but where a task may be made.
    BadCreateStatus { status: String, allowed: Vec<TaskStatus> },
    /// A label that is not a word: empty, too long, or with a character a
    /// word does not hold.
    BadLabel {
        label: String,
        #[ts(type = "number")]
        max: usize,
    },
    TooManyLabels {
        #[ts(type = "number")]
        max: usize,
    },
    /// A member that does not run the board labelling a task that is not
    /// its own.
    NotYoursToLabel { assignee: Option<String> },
    Blank { field: BlankField },
    /// The key counter cannot mint another safe integer. Unreachable by
    /// honest use; refused rather than overflowed.
    CounterExhausted,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{from_value, json, to_value};

    /// The kind every refusal goes by on the wire, one of each, as the page
    /// reads them.
    #[test]
    fn every_refusal_goes_by_the_kind_the_page_reads() {
        let all = [
            TaskRefusal::NoTeamNamed,
            TaskRefusal::TeamRequired,
            TaskRefusal::NotOnTeam,
            TaskRefusal::NotYourTask { assignee: None },
            TaskRefusal::NotYoursToAssign { field: TaskField::Priority },
            TaskRefusal::NotYoursToMove,
            TaskRefusal::IllegalTransition { from: TaskStatus::Todo, to: TaskStatus::Done, reachable: None },
            TaskRefusal::BlockedByOpen { blockers: vec![] },
            TaskRefusal::ParentWaits { id: "task-1".into(), blockers: vec![], own: vec![] },
            TaskRefusal::AlreadyClaimed { assignee: "impl-1".into() },
            TaskRefusal::ClaimNeedsAnAgent,
            TaskRefusal::AssigneeNotOnTeam { assignee: "x".into() },
            TaskRefusal::UnknownBlocker { ids: vec![] },
            TaskRefusal::CrossTeamBlocker { ids: vec![] },
            TaskRefusal::SelfBlocker,
            TaskRefusal::SubtaskBlocker { ids: vec![] },
            TaskRefusal::CyclicBlocker { ids: vec![] },
            TaskRefusal::UnknownEpic { id: "task-1".into() },
            TaskRefusal::CrossTeamEpic { id: "task-1".into() },
            TaskRefusal::ClosedEpic { id: "task-1".into() },
            TaskRefusal::EpicWithinTask { id: "task-1".into(), task: "task-2".into() },
            TaskRefusal::CyclicEpic { id: "task-1".into(), ids: vec![] },
            TaskRefusal::EpicWaitsOnTask { id: "task-1".into(), task: "task-2".into(), waits: "task-1".into(), blockers: vec![] },
            TaskRefusal::EpicHasOpenWork { id: "task-1".into(), open: vec![] },
            TaskRefusal::EpicHasWorkUnderWay { id: "task-1".into(), work: vec![] },
            TaskRefusal::BadCreateKind { value: "x".into(), allowed: vec![] },
            TaskRefusal::FieldCap { field: CappedField::Title, max: 1, length: 2 },
            TaskRefusal::TransferClosed { status: TaskStatus::Done },
            TaskRefusal::TransferSameTeam,
            TaskRefusal::NotYoursToTransfer,
            TaskRefusal::TransferLinked { blockers: vec![], dependants: vec![] },
            TaskRefusal::BadCreateStatus { status: "done".into(), allowed: vec![] },
            TaskRefusal::BadLabel { label: "a/b".into(), max: 24 },
            TaskRefusal::TooManyLabels { max: 5 },
            TaskRefusal::NotYoursToLabel { assignee: None },
            TaskRefusal::Blank { field: BlankField::Comment },
            TaskRefusal::CounterExhausted,
        ];
        let kinds: Vec<_> = all.iter().map(|refusal| to_value(refusal).unwrap()["kind"].clone()).collect();
        let page = [
            "no-team-named", "team-required", "not-on-team", "not-your-task", "not-yours-to-assign", "not-yours-to-move", "illegal-transition",
            "blocked-by-open", "parent-waits", "already-claimed", "claim-needs-an-agent", "assignee-not-on-team", "unknown-blocker", "cross-team-blocker",
            "self-blocker", "subtask-blocker", "cyclic-blocker", "unknown-epic", "cross-team-epic", "closed-epic", "epic-within-task", "cyclic-epic", "epic-waits-on-task",
            "epic-has-open-work", "epic-has-work-under-way", "bad-create-kind", "field-cap", "transfer-closed", "transfer-same-team", "not-yours-to-transfer",
            "transfer-linked", "bad-create-status", "bad-label", "too-many-labels", "not-yours-to-label", "blank", "counter-exhausted",
        ];
        assert_eq!(kinds, page.map(|kind| json!(kind)));
    }

    #[test]
    fn a_refusal_carries_its_data_as_the_page_reads_it() {
        let cap = TaskRefusal::FieldCap { field: CappedField::Comment, max: 4000, length: 4001 };
        assert_eq!(to_value(&cap).unwrap(), json!({ "kind": "field-cap", "field": "comment", "max": 4000, "length": 4001 }));
        let tied = TaskRefusal::TransferLinked { blockers: vec![TeamTie { member: Some("task-14".into()), other: "task-7".into() }], dependants: vec![TeamTie { member: None, other: "task-3".into() }] };
        assert_eq!(
            to_value(&tied).unwrap(),
            json!({ "kind": "transfer-linked", "blockers": [{ "member": "task-14", "other": "task-7" }], "dependants": [{ "member": null, "other": "task-3" }] })
        );
        let field = TaskRefusal::NotYoursToAssign { field: TaskField::BlockedBy };
        assert_eq!(to_value(&field).unwrap(), json!({ "kind": "not-yours-to-assign", "field": "blockedBy" }));
        let open = TaskRefusal::EpicHasOpenWork { id: "task-1".into(), open: vec![OpenWork { id: "task-2".into(), status: TaskStatus::InProgress }] };
        assert_eq!(to_value(&open).unwrap(), json!({ "kind": "epic-has-open-work", "id": "task-1", "open": [{ "id": "task-2", "status": "in-progress" }] }));
    }

    #[test]
    fn a_move_says_where_the_task_can_go_and_a_claim_says_nothing_of_it() {
        let claim = TaskRefusal::IllegalTransition { from: TaskStatus::Review, to: TaskStatus::InProgress, reachable: None };
        assert_eq!(to_value(&claim).unwrap(), json!({ "kind": "illegal-transition", "from": "review", "to": "in-progress" }));
        let moved: TaskRefusal = from_value(json!({ "kind": "illegal-transition", "from": "todo", "to": "done", "reachable": ["backlog"] })).unwrap();
        assert_eq!(moved, TaskRefusal::IllegalTransition { from: TaskStatus::Todo, to: TaskStatus::Done, reachable: Some(vec![TaskStatus::Backlog]) });
    }
}
