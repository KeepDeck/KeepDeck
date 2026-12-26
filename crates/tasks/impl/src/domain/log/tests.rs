//! Each change is made by the board's own transition and its entry read
//! back: what is written is what is read. Only an older build's entries,
//! which no transition writes any more, are made by hand.

use std::sync::Arc;

use super::super::board::Board;
use super::super::change::{transition, Context, TaskChange};
use super::super::create::duplicate_task;
use super::super::model::{Actor, Task};
use super::super::support::{board, epic, lead, roster, task};
use super::*;

const AT: i64 = 5_000;

/// A board with the task under test, two to wait on and two epics.
fn desk(t: Task) -> Board {
    board(vec![t, task("task-2"), task("task-3"), epic("task-4"), epic("task-5")], vec![])
}

/// What the last entry of task-1's log says, once `changes` are made to it
/// by `actor`.
fn said_by(actor: &Actor, t: Task, changes: &[TaskChange]) -> LogChange {
    let mut board = desk(t);
    let roster = roster();
    for change in changes {
        let task = Arc::clone(board.find("task-1").unwrap());
        transition(&mut board, &task, std::slice::from_ref(change), actor, Context { roster: &roster, at: AT }).expect("changed");
    }
    LogChange::of(board.find("task-1").unwrap().log.last().expect("logged"))
}

fn said(changes: &[TaskChange]) -> Change {
    said_by(&lead(), task("task-1"), changes).change
}

fn words(words: &[&str]) -> Vec<String> {
    words.iter().map(|word| word.to_string()).collect()
}

fn old(field: impl Into<LogField>, was: Option<&str>, now: Option<&str>) -> TaskLogEntry {
    TaskLogEntry { author_team_id: None, system: false, at: AT, from: "lead".into(), field: field.into(), was: was.map(str::to_owned), now: now.map(str::to_owned) }
}

#[test]
fn a_move_and_a_priority_are_read_as_the_values_they_are() {
    assert_eq!(said(&[TaskChange::Status { to: TaskStatus::InProgress }]), Change::Status { was: TaskStatus::Todo, now: TaskStatus::InProgress });
    assert_eq!(said(&[TaskChange::Priority { to: TaskPriority::High }]), Change::Priority { was: TaskPriority::Normal, now: TaskPriority::High });
}

#[test]
fn a_holder_and_an_epic_are_named_or_none() {
    let assign = |to: Option<&str>| TaskChange::Assign { assignee: to.map(str::to_owned) };
    assert_eq!(said(&[assign(Some("impl-1"))]), Change::Assignee { was: None, now: Some("impl-1".into()) });
    assert_eq!(said(&[assign(Some("impl-1")), assign(None)]), Change::Assignee { was: Some("impl-1".into()), now: None });
    let under = |to: Option<&str>| TaskChange::Parent { to: to.map(str::to_owned) };
    assert_eq!(said(&[under(Some("task-4"))]), Change::Parent { was: None, now: Some("task-4".into()) });
    assert_eq!(said(&[under(Some("task-4")), under(Some("task-5"))]), Change::Parent { was: Some("task-4".into()), now: Some("task-5".into()) });
}

#[test]
fn a_title_is_whole_commas_and_all() {
    let to = "Copy, paste, and undo".to_string();
    assert_eq!(said(&[TaskChange::Title { to: to.clone() }]), Change::Title { was: "Task task-1".into(), now: to });
}

#[test]
fn a_list_of_none_of_one_and_of_several_is_read_as_that_list() {
    let labels = |to: &[&str]| TaskChange::Labels { to: words(to) };
    assert_eq!(said(&[labels(&["ui"])]), Change::Labels { was: vec![], now: words(&["ui"]) });
    assert_eq!(said(&[labels(&["ui"]), labels(&["bug", "ui"])]), Change::Labels { was: words(&["ui"]), now: words(&["bug", "ui"]) });
    assert_eq!(said(&[labels(&["ui"]), labels(&[])]), Change::Labels { was: words(&["ui"]), now: vec![] });
    let artifacts = |to: &[&str]| TaskChange::Artifacts { to: words(to) };
    assert_eq!(said(&[artifacts(&["kd-a", "kd-b"]), artifacts(&["kd-b", "kd-a"])]), Change::Artifacts { was: words(&["kd-a", "kd-b"]), now: words(&["kd-b", "kd-a"]) }, "in their order");
    let waits = |to: &[&str]| TaskChange::BlockedBy { to: words(to) };
    assert_eq!(said(&[waits(&["task-2", "task-3"])]), Change::BlockedBy { was: vec![], now: words(&["task-2", "task-3"]) });
}

#[test]
fn a_brief_s_edit_names_its_versions() {
    let body = |to: &str| TaskChange::Body { to: to.into() };
    assert_eq!(said(&[body("one"), body("two")]), Change::Body { versions: Some(BriefVersions { was: 2, now: 3 }) });
}

#[test]
fn a_copy_and_a_handover_name_their_two_ends() {
    let mut desk = desk(task("task-1"));
    let roster = roster();
    let source = Arc::clone(desk.find("task-1").unwrap());
    let copied = duplicate_task(&mut desk, &source, &lead(), Context { roster: &roster, at: AT }, "uid-copy").expect("copied");
    let last = |board: &Board, id: &str| LogChange::of(board.find(id).unwrap().log.last().unwrap()).change;
    assert_eq!(last(&desk, &copied.copy.id), Change::CopiedFrom { id: "task-1".into() });
    assert_eq!(last(&desk, "task-1"), Change::CopiedTo { id: copied.copy.id.clone() });
    let legacy = old(LogLink::Transferred, Some("api, core"), Some("web"));
    assert_eq!(LogChange::of(&legacy).change, Change::Transferred { from: "api, core".into(), to: "web".into() });
}

#[test]
fn the_person_is_told_from_every_role() {
    let by = |actor: &Actor| said_by(actor, task("task-1"), &[TaskChange::Priority { to: TaskPriority::Low }]).by;
    assert_eq!(by(&Actor::User), LogAuthor::Person);
    assert_eq!(by(&lead()), LogAuthor::Role { address: "lead".into(), team_id: Some("team-1".into()) });
    for role in ["user-1", "User"] {
        assert_eq!(LogAuthor::of(role, None), LogAuthor::Role { address: role.into(), team_id: None });
    }
}

#[test]
fn a_release_by_the_system_and_a_legacy_role_have_distinct_authors() {
    let entry = TaskLogEntry { from: String::new(), system: true, ..old(TaskField::Team, Some("team-1"), None) };
    let release = LogChange::of(&entry);
    assert_eq!(release.by, LogAuthor::System);
    assert_eq!(release.change, Change::Team { was: Some("team-1".into()), now: None });
    let legacy = LogChange::of(&old(TaskField::Title, Some("a"), Some("b")));
    assert_eq!(serde_json::to_value(legacy.by).unwrap(), serde_json::json!({ "kind": "role", "address": "lead" }));
}

#[test]
fn an_older_build_s_entry_is_read_as_far_as_it_fits_and_kept_as_it_is_where_not() {
    assert_eq!(LogChange::of(&old(TaskField::Body, None, None)).change, Change::Body { versions: None }, "a brief's edit that kept no text");
    let unread = |field: TaskField, was: Option<&str>, now: Option<&str>| Change::Unread { field: field.into(), was: was.map(str::to_owned), now: now.map(str::to_owned) };
    let kept = [
        (TaskField::Status, Some("doing"), Some("in-progress")),
        (TaskField::Status, None, Some("todo")),
        (TaskField::Priority, Some("urgent"), Some("high")),
        (TaskField::Title, None, Some("Named")),
        (TaskField::Body, Some("The whole old brief"), None),
    ];
    for (field, was, now) in kept {
        assert_eq!(LogChange::of(&old(field, was, now)).change, unread(field, was, now));
    }
}

#[test]
fn each_kind_is_spelled_as_the_log_spells_its_field() {
    let every = TaskField::ALL.into_iter().map(LogField::Field).chain(LogLink::ALL.into_iter().map(LogField::Link));
    for field in every {
        let value = match field {
            LogField::Field(TaskField::Status) => "todo",
            LogField::Field(TaskField::Priority) => "high",
            _ => "1",
        };
        let read = LogChange::of(&TaskLogEntry { author_team_id: None, system: false, at: AT, from: "lead".into(), field, was: Some(value.into()), now: Some(value.into()) });
        assert_eq!(serde_json::to_value(&read.change).unwrap()["kind"], field.name());
    }
}
