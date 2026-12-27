//! What to write, against the confirmed board.

use std::collections::BTreeSet;
use std::sync::Arc;

use super::super::board::Board;
use super::super::change::{transition, Context, TaskChange};
use super::super::create::{create_task, NewTask};
use super::super::model::{RelationKind, Task, TaskKind, TaskPriority};
use super::super::support::{board, lead, relation, roster, task};
use super::*;

const AT: i64 = 9_000;

/// `b` with the task `id` changed by `change`, as the board would hold it.
fn changed(b: &Board, id: &str, change: TaskChange) -> Board {
    let mut next = b.clone();
    let task = Arc::clone(next.find(id).unwrap());
    let roster = roster();
    transition(&mut next, &task, &[change], &lead(), Context { roster: &roster, at: AT }).expect("applied");
    next
}

/// `b` with the task `id` put back as `edit` makes it — what no change
/// would do, for the invariants.
fn edited(b: &Board, id: &str, edit: impl FnOnce(&mut Task)) -> Board {
    let mut next = b.clone();
    let mut task = Task::clone(next.find(id).unwrap());
    edit(&mut task);
    next.replace_task(Arc::new(task));
    next
}

fn confirmed() -> Board {
    Board::new(3, vec![Arc::new(Task { assignee: Some("lead".into()), ..task("task-1") }), Arc::new(task("task-2"))], vec![])
}

fn uids(diff: &BoardDiff) -> Vec<&str> {
    diff.tasks.iter().map(|write| write.task.uid.as_str()).collect()
}

#[test]
fn nothing_changed_is_nothing_to_write() {
    assert_eq!(board_diff(&confirmed(), &confirmed()), Ok(None));
}

#[test]
fn only_the_task_a_change_touched_is_written_with_what_the_store_does_not_hold() {
    let next = changed(&confirmed(), "task-1", TaskChange::Priority { to: TaskPriority::High });
    let diff = board_diff(&confirmed(), &next).unwrap().unwrap();
    assert_eq!((diff.next_id, diff.removed.len()), (3, 0));
    assert_eq!(uids(&diff), ["uid-task-1"]);
    let write = &diff.tasks[0];
    assert!(Arc::ptr_eq(&write.task, next.find("task-1").unwrap()));
    assert_eq!((write.log_from, write.task.log.len()), (0, 1), "the log line appended, from its place in the whole log");
    assert_eq!((write.arrives, write.labels, write.artifacts, write.comments_from, write.briefs_from), (false, false, false, 0, 0));
    // What the task is goes with every write: the whole task is in it.
    let epic = edited(&confirmed(), "task-1", |task| task.kind = TaskKind::Epic);
    assert_eq!(board_diff(&confirmed(), &epic).unwrap().unwrap().tasks[0].task.kind, TaskKind::Epic);
}

#[test]
fn an_appended_log_line_starts_at_its_place_in_the_whole_log() {
    let once = changed(&confirmed(), "task-1", TaskChange::Priority { to: TaskPriority::High });
    let twice = changed(&once, "task-1", TaskChange::Priority { to: TaskPriority::Low });
    assert_eq!(board_diff(&once, &twice).unwrap().unwrap().tasks[0].log_from, 1);
}

#[test]
fn a_failed_write_s_change_rides_in_the_next_one_the_diff_is_from_the_confirmed_board() {
    let after_b = changed(&confirmed(), "task-1", TaskChange::Comment { body: "B".into() });
    // B's write failed: the confirmed board is still `confirmed`. C comes next.
    let after_c = changed(&after_b, "task-2", TaskChange::Comment { body: "C".into() });
    let diff = board_diff(&confirmed(), &after_c).unwrap().unwrap();
    let said: Vec<(&str, Vec<&str>)> =
        diff.tasks.iter().map(|write| (write.task.uid.as_str(), write.task.comments[write.comments_from..].iter().map(|c| c.body.as_str()).collect())).collect();
    assert_eq!(said, [("uid-task-1", vec!["B"]), ("uid-task-2", vec!["C"])]);
}

#[test]
fn a_new_task_is_written_whole_with_its_key() {
    let mut next = confirmed();
    let roster = roster();
    let input = NewTask { team_id: Some("team-1".into()), title: "new".into(), labels: Some(vec!["ui".into()]), ..NewTask::default() };
    create_task(&mut next, &input, &lead(), Context { roster: &roster, at: AT }, "uid-n-1").unwrap();
    let diff = board_diff(&confirmed(), &next).unwrap().unwrap();
    assert_eq!(diff.next_id, 4);
    assert_eq!(diff.tasks.len(), 1);
    let write = &diff.tasks[0];
    assert_eq!((write.task.uid.as_str(), write.task.id.as_str(), write.pos), ("uid-n-1", "task-3", 2));
    assert_eq!((write.arrives, write.labels, write.artifacts), (true, true, true));
}

#[test]
fn only_the_released_task_is_written_on_disband() {
    let mixed = board(vec![task("task-1"), Task { team_id: Some("team-2".into()), ..task("task-2") }], vec![]);
    let mut kept = mixed.clone();
    kept.reconcile_assignments(&BTreeSet::from(["team-1"]), 3_000);
    let diff = board_diff(&mixed, &kept).unwrap().unwrap();
    assert!(diff.removed.is_empty());
    assert_eq!(uids(&diff), ["uid-task-2"]);
    assert_eq!(diff.tasks[0].task.team_id, None);
}

#[test]
fn a_reorder_of_artifacts_is_written_and_of_labels_is_not() {
    let with_two = changed(&confirmed(), "task-1", TaskChange::Artifacts { to: vec!["a".into(), "b".into()] });
    let reordered = changed(&with_two, "task-1", TaskChange::Artifacts { to: vec!["b".into(), "a".into()] });
    assert!(board_diff(&with_two, &reordered).unwrap().unwrap().tasks[0].artifacts);
    let labelled = edited(&with_two, "task-1", |task| task.labels = vec!["x".into(), "y".into()]);
    let relabelled = edited(&labelled, "task-1", |task| task.labels = vec!["y".into(), "x".into()]);
    assert!(!board_diff(&labelled, &relabelled).unwrap().unwrap().tasks[0].labels);
}

fn linked(at: i64, by: &str) -> Board {
    let link = TaskRelation { at, by: Some(by.into()), ..relation(RelationKind::Blocks, "task-1", "task-2") };
    board(vec![task("task-1"), task("task-2")], vec![link])
}

#[test]
fn a_link_put_back_with_new_metadata_is_written_and_one_taken_away_is_removed() {
    let reput = linked(500, "user");
    assert_eq!(board_diff(&linked(100, "lead"), &reput).unwrap().unwrap().relations_put, reput.relations());
    let unlinked = Board::new(linked(100, "lead").next_id(), linked(100, "lead").tasks().to_vec(), vec![]);
    assert_eq!(board_diff(&linked(100, "lead"), &unlinked).unwrap().unwrap().relations_removed, linked(100, "lead").relations());
}

#[test]
fn a_link_whose_time_alone_or_author_alone_changed_is_written() {
    let original = linked(100, "lead");
    let new_author = TaskRelation { by_team_id: Some("other-team".into()), ..original.relations()[0].clone() };
    let changed = Board::new(original.next_id(), original.tasks().to_vec(), vec![new_author]);
    assert_eq!(board_diff(&original, &changed).unwrap().unwrap().relations_put, changed.relations());
    assert_eq!(board_diff(&linked(100, "lead"), &linked(500, "lead")).unwrap().unwrap().relations_put[0].at, 500);
    assert_eq!(board_diff(&linked(100, "lead"), &linked(100, "user")).unwrap().unwrap().relations_put[0].by.as_deref(), Some("user"));
}

#[test]
fn the_same_tasks_moved_to_other_places_are_written_there() {
    let swapped = Board::new(3, vec![Arc::clone(&confirmed().tasks()[1]), Arc::clone(&confirmed().tasks()[0])], vec![]);
    let diff = board_diff(&confirmed(), &swapped).unwrap().unwrap();
    assert_eq!(diff.tasks.iter().map(|write| (write.task.uid.as_str(), write.pos)).collect::<Vec<_>>(), [("uid-task-2", 0), ("uid-task-1", 1)]);
}

#[test]
fn the_counter_moved_on_alone_is_written_a_key_handed_out_is_never_handed_out_again() {
    let moved_on = Board::new(9, confirmed().tasks().to_vec(), vec![]);
    let diff = board_diff(&confirmed(), &moved_on).unwrap().unwrap();
    assert_eq!((diff.next_id, diff.tasks.len(), diff.relations_put.len()), (9, 0, 0));
}

#[test]
fn a_board_read_again_whole_is_no_change_where_nothing_changed() {
    let rebuilt = Board::new(3, confirmed().tasks().iter().map(|task| Arc::new(Task::clone(task))).collect(), vec![]);
    assert_eq!(board_diff(&confirmed(), &rebuilt), Ok(None));
}

#[test]
fn a_brief_edit_is_written_as_a_version_and_a_log_line() {
    let next = changed(&confirmed(), "task-1", TaskChange::Body { to: "new brief".into() });
    let write = &board_diff(&confirmed(), &next).unwrap().unwrap().tasks[0];
    assert_eq!((write.task.body.as_str(), write.task.body_v, write.briefs_from, write.task.briefs.len()), ("new brief", 2, 0, 1));
    assert_eq!(write.log_from, 0);
}

#[test]
fn a_board_that_rewrote_history_the_store_holds_is_refused() {
    let talked = changed(&confirmed(), "task-1", TaskChange::Comment { body: "said".into() });
    let unsaid = edited(&talked, "task-1", |task| task.comments[0].body = "unsaid".into());
    let refused = |part| Err(HistoryRewritten { task: "task-1".into(), part });
    assert_eq!(board_diff(&talked, &unsaid), refused(History::Comments));
    let shortened = edited(&talked, "task-1", |task| task.comments.clear());
    assert_eq!(board_diff(&talked, &shortened), refused(History::Comments));
}

#[test]
fn a_log_or_a_brief_rewritten_under_what_the_store_holds_is_refused_even_with_more_appended() {
    let edited_twice = changed(&changed(&confirmed(), "task-1", TaskChange::Priority { to: TaskPriority::High }), "task-1", TaskChange::Body { to: "second".into() });
    let relogged = edited(&edited_twice, "task-1", |task| {
        let mut first = task.log[0].clone();
        task.log[0].now = Some("low".into());
        first.at += 1;
        task.log.push(first);
    });
    assert_eq!(board_diff(&edited_twice, &relogged), Err(HistoryRewritten { task: "task-1".into(), part: History::Log }));
    let rebriefed = edited(&edited_twice, "task-1", |task| {
        task.briefs[0].body = "not what it was".into();
        task.briefs.push(super::super::model::TaskBrief { v: 2, body: "second".into() });
    });
    assert_eq!(board_diff(&edited_twice, &rebriefed), Err(HistoryRewritten { task: "task-1".into(), part: History::Briefs }));
}
