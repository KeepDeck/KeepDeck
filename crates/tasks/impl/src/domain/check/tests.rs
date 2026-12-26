use std::sync::Arc;

use super::super::model::{RelationKind, RelationTag, Task, TaskBrief, TaskComment, TaskLogEntry, TaskField, TaskRelation, TaskStatus};
use super::super::support::{epic, link, relation, task};
use super::*;

fn read(next_id: u64, tasks: Vec<Task>, relations: Vec<TaskRelation>) -> Result<Board, String> {
    board(next_id, tasks.into_iter().map(Arc::new).collect(), relations)
}

#[test]
fn a_board_that_holds_together_is_read_with_its_links_in_their_order() {
    let links = vec![relation(RelationKind::ChildOf, "task-1", "task-2"), relation(RelationKind::Blocks, "task-3", "task-1")];
    let read = read(4, vec![task("task-1"), epic("task-2"), task("task-3")], links).expect("it holds together");
    assert_eq!(read.relations().iter().map(|link| link.kind.name()).collect::<Vec<_>>(), ["blocks", "child-of"]);
    // A kind this build does not know, and an end no longer on the board, are carried.
    let carried = vec![link(RelationTag::Unknown("relates".into()), "uid-task-1", "uid-gone"), relation(RelationKind::CopiedFrom, "task-1", "gone")];
    assert!(read_ok(2, vec![task("task-1")], carried));
}

fn read_ok(next_id: u64, tasks: Vec<Task>, relations: Vec<TaskRelation>) -> bool {
    read(next_id, tasks, relations).is_ok()
}

#[test]
fn a_task_whose_field_does_not_fit_is_named_by_its_key_and_field() {
    let entry = TaskLogEntry { author_team_id: None, system: false, at: -1, from: "lead".into(), field: TaskField::Status.into(), was: None, now: None };
    let cases = [
        (Task { id: "Task-1".into(), ..task("task-1") }, "Task-1: key"),
        (Task { uid: "not a uid".into(), ..task("task-1") }, "task-1: uid"),
        (Task { team_id: None, assignee: Some("impl-1".into()), ..task("task-1") }, "task-1: team"),
        (Task { assignee: Some(String::new()), ..task("task-1") }, "task-1: team"),
        (Task { team_id: Some(String::new()), ..task("task-1") }, "task-1: team"),
        (Task { updated: -1, ..task("task-1") }, "task-1: created/updated"),
        (Task { body_v: 0, ..task("task-1") }, "task-1: brief versions"),
        (Task { body_v: 2, ..task("task-1") }, "task-1: brief versions"),
        (Task { body_v: 2, briefs: vec![TaskBrief { v: 2, body: "b".into() }], ..task("task-1") }, "task-1: brief versions"),
        (Task { comments: vec![TaskComment { author_team_id: None, n: 1, at: -1, from: "lead".into(), body: "c".into() }], ..task("task-1") }, "task-1: comments"),
        (Task { log: vec![entry], ..task("task-1") }, "task-1: log"),
    ];
    for (task, said) in cases {
        assert_eq!(read(2, vec![task], vec![]).unwrap_err(), said);
    }
    // Past what the page reads exactly is no count or time either.
    let past = COUNTER_MAX as i64 + 1;
    let beyond = [
        (Task { created: past, ..task("task-1") }, "task-1: created/updated"),
        (Task { comments: vec![TaskComment { author_team_id: None, n: COUNTER_MAX + 1, at: 1, from: "lead".into(), body: "c".into() }], ..task("task-1") }, "task-1: comments"),
        (Task { comments: vec![TaskComment { author_team_id: None, n: 1, at: past, from: "lead".into(), body: "c".into() }], ..task("task-1") }, "task-1: comments"),
        (Task { log: vec![TaskLogEntry { author_team_id: None, system: false, at: past, from: "lead".into(), field: TaskField::Status.into(), was: None, now: None }], ..task("task-1") }, "task-1: log"),
    ];
    for (task, said) in beyond {
        assert_eq!(read(2, vec![task], vec![]).unwrap_err(), said);
    }
    let at_the_edge = Task { created: COUNTER_MAX as i64, updated: COUNTER_MAX as i64, ..task("task-1") };
    assert!(read_ok(2, vec![at_the_edge], vec![]), "2^53 − 1 itself is read exactly");
    let versions = Task { body_v: 3, briefs: vec![TaskBrief { v: 1, body: "a".into() }, TaskBrief { v: 2, body: "b".into() }], ..task("task-1") };
    assert!(read_ok(2, vec![versions], vec![]), "every version before the current one");
}

#[test]
fn two_tasks_under_one_key_or_with_one_uid_do_not_hold_together() {
    assert_eq!(read(3, vec![task("task-1"), Task { uid: "uid-other".into(), ..task("task-1") }], vec![]).unwrap_err(), "task-1: a second task under the key");
    assert_eq!(read(3, vec![task("task-1"), Task { uid: "uid-task-1".into(), ..task("task-2") }], vec![]).unwrap_err(), "task-2: a second task with uid uid-task-1");
}

#[test]
fn the_counter_is_above_every_key_and_inside_what_the_page_reads_exactly() {
    assert!(read(3, vec![task("task-1"), task("task-2")], vec![]).is_ok());
    assert!(read(2, vec![task("task-1"), task("task-2")], vec![]).unwrap_err().contains("above 2"), "it would mint task-2 again");
    assert!(read(COUNTER_MAX + 1, vec![], vec![]).is_err());
    assert!(read(COUNTER_MAX, vec![task("task-99999999999999999999")], vec![]).is_err(), "a key past any counter");
}

#[test]
fn a_link_that_cannot_be_is_named_by_its_kind_and_ends() {
    let tasks = || vec![task("task-1"), task("task-2"), epic("task-3")];
    let fault = |relations: Vec<TaskRelation>| read(4, tasks(), relations).unwrap_err();
    assert!(fault(vec![link(RelationTag::Unknown(String::new()), "uid-task-1", "uid-task-2")]).ends_with("no kind"));
    assert!(fault(vec![link(RelationTag::Known(RelationKind::Blocks), "uid-task-1", "not a uid")]).ends_with("its ends"));
    assert!(fault(vec![relation(RelationKind::Blocks, "task-1", "task-1")]).ends_with("its ends"));
    assert!(fault(vec![TaskRelation { at: -1, ..relation(RelationKind::Blocks, "task-1", "task-2") }]).ends_with("its time"));
    assert!(fault(vec![TaskRelation { at: COUNTER_MAX as i64 + 1, ..relation(RelationKind::Blocks, "task-1", "task-2") }]).ends_with("its time"));
    let twice = relation(RelationKind::Blocks, "task-1", "task-2");
    assert!(fault(vec![twice.clone(), twice]).ends_with("a repeat of another link"));
    let two_epics = vec![relation(RelationKind::ChildOf, "task-1", "task-3"), relation(RelationKind::ChildOf, "task-1", "task-2")];
    assert!(fault(two_epics).ends_with("a second link where one is the most"));
}

#[test]
fn what_no_change_would_make_of_the_family_is_no_fault_of_a_stored_board() {
    let read_in = |tasks: Vec<Task>, relations: Vec<TaskRelation>| read(5, tasks, relations).map(|_| ());
    let under = |child: &str, parent: &str| relation(RelationKind::ChildOf, child, parent);
    // Under a task, and an epic under one, at three levels.
    assert_eq!(read_in(vec![task("task-1"), epic("task-2"), task("task-3")], vec![under("task-2", "task-1"), under("task-3", "task-2")]), Ok(()));
    // A done task that waited on its own subtask.
    let done = |id: &str| Task { status: TaskStatus::Done, ..task(id) };
    assert_eq!(read_in(vec![done("task-1"), done("task-2")], vec![under("task-2", "task-1"), relation(RelationKind::Blocks, "task-2", "task-1")]), Ok(()));
    // Two tasks each under the other.
    assert_eq!(read_in(vec![task("task-1"), task("task-2")], vec![under("task-2", "task-1"), under("task-1", "task-2")]), Ok(()));
}
