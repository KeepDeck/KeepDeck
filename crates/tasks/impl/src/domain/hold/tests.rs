use super::super::model::{RelationKind, TaskRelation};
use super::super::support::{blocks, board, epic, in_status, keys, relation, task};
use super::*;

fn under(child: &str, parent: &str) -> TaskRelation {
    relation(RelationKind::ChildOf, child, parent)
}

fn at<'a>(board: &'a Board, id: &str) -> &'a Arc<Task> {
    board.find(id).expect("on the board")
}

/// Why the task `id` may not go to `to`, or nothing.
fn problem(board: &Board, id: &str, to: TaskStatus) -> Option<TaskRefusal> {
    Hold::of(board, at(board, id)).problem(to)
}

/// task-1, open and in `parent`, over task-2 over task-3, in `work`; task-9,
/// open, holds those of `held`.
fn line(parent: TaskStatus, work: TaskStatus, held: &[&str]) -> Board {
    board(
        vec![in_status("task-1", parent), in_status("task-2", TaskStatus::InProgress), in_status("task-3", work), task("task-9")],
        [under("task-2", "task-1"), under("task-3", "task-2")].into_iter().chain(held.iter().map(|held| blocks("task-9", held))).collect(),
    )
}

/// Where a task may not go from each status for its own open blocker, and for
/// a parent that waits, both in ladder order.
fn the_table(from: TaskStatus) -> (Vec<TaskStatus>, Vec<TaskStatus>) {
    use TaskStatus::{Backlog, Blocked, Cancelled, Done, InProgress, Review, Todo};
    match from {
        Backlog | Todo | Blocked => (vec![InProgress, Review, Done], vec![InProgress, Review, Done]),
        InProgress => (vec![Done], vec![]),
        Review => (vec![Done], vec![]),
        Done => (vec![InProgress, Review], vec![InProgress, Review]),
        Cancelled => (vec![InProgress, Review, Done], vec![InProgress, Review, Done]),
    }
}

#[test]
fn a_wait_holds_the_start_and_what_says_it_was_begun_and_its_own_blocker_the_close_too() {
    let own = Some(TaskRefusal::BlockedByOpen { blockers: vec!["task-9".into()] });
    let parent_s = Some(TaskRefusal::ParentWaits { id: "task-1".into(), blockers: vec!["task-9".into()], own: vec![] });
    for from in TaskStatus::ALL {
        let (by_own, by_parent) = the_table(from);
        for to in TaskStatus::ALL.into_iter().filter(|&to| to != from) {
            let expected = |held: &[TaskStatus], refusal: &Option<TaskRefusal>| if held.contains(&to) { refusal.clone() } else { None };
            assert_eq!(problem(&line(TaskStatus::Todo, from, &["task-3"]), "task-3", to), expected(&by_own, &own), "{from:?} to {to:?} past its own");
            assert_eq!(problem(&line(TaskStatus::Todo, from, &["task-1"]), "task-3", to), expected(&by_parent, &parent_s), "{from:?} to {to:?} past a parent's");
            assert_eq!(problem(&line(TaskStatus::Todo, from, &[]), "task-3", to), None, "{from:?} to {to:?}, held by nothing");
        }
    }
}

#[test]
fn a_parent_waits_with_an_open_blocker_or_in_blocked_and_the_nearest_is_named() {
    let start = |b: &Board| problem(b, "task-3", TaskStatus::InProgress);
    let waits = |id: &str, blockers: &[&str]| Some(TaskRefusal::ParentWaits { id: id.into(), blockers: blockers.iter().map(|id| id.to_string()).collect(), own: vec![] });
    for open in TaskStatus::ALL.into_iter().filter(|status| status.is_open()) {
        assert_eq!(start(&line(open, TaskStatus::Todo, &["task-1"])), waits("task-1", &["task-9"]), "two over it, {open:?}");
    }
    assert_eq!(start(&line(TaskStatus::Blocked, TaskStatus::Todo, &[])), waits("task-1", &[]), "on nothing the board knows");
    assert_eq!(start(&line(TaskStatus::Blocked, TaskStatus::Todo, &["task-2"])), waits("task-2", &["task-9"]), "the nearest");
    let own = Some(TaskRefusal::BlockedByOpen { blockers: vec!["task-9".into()] });
    assert_eq!(start(&line(TaskStatus::Blocked, TaskStatus::Todo, &["task-3"])), own, "its own before a parent's");
    // Of a parent's own two reasons not to close, the family's is the nearer.
    let open = Some(TaskRefusal::EpicHasOpenWork { id: "task-1".into(), open: vec![OpenWork { id: "task-2".into(), status: TaskStatus::InProgress }] });
    assert_eq!(problem(&line(TaskStatus::Todo, TaskStatus::Todo, &["task-1"]), "task-1", TaskStatus::Done), open);
    // What a parent waited on is closed: nothing waits.
    let mut b = line(TaskStatus::Todo, TaskStatus::Todo, &["task-1", "task-2"]);
    b.replace_task(Arc::new(in_status("task-9", TaskStatus::Done)));
    assert_eq!(start(&b), None);
    // Nor is a parent held by what is under it.
    assert_eq!(problem(&line(TaskStatus::Todo, TaskStatus::Blocked, &["task-3"]), "task-1", TaskStatus::InProgress), None);
    // A closed parent waits on nothing: an old file may have work left under one.
    assert_eq!(start(&line(TaskStatus::Done, TaskStatus::Todo, &["task-1"])), None);
}

#[test]
fn a_parent_that_waits_on_its_own_subtasks_names_them_whichever_task_it_holds() {
    // task-1 over task-2 over task-3, and over task-4; task-9 beside them.
    // task-1 waits on all of `on`, as a board from an older file may.
    let own = |held: &str, on: &[&str], status: TaskStatus| {
        let family = [under("task-2", "task-1"), under("task-3", "task-2"), under("task-4", "task-1")];
        let tasks = vec![task("task-1"), task("task-2"), in_status("task-3", status), task("task-4"), task("task-9")];
        match problem(&board(tasks, family.into_iter().chain(on.iter().map(|on| blocks(on, "task-1"))).collect()), held, TaskStatus::InProgress) {
            Some(TaskRefusal::ParentWaits { id, own, .. }) if id == "task-1" => own,
            other => panic!("held by task-1, not {other:?}"),
        }
    };
    for held in ["task-2", "task-3", "task-4"] {
        assert_eq!(own(held, &["task-3", "task-9"], TaskStatus::Todo), ["task-3"], "{held}");
        assert!(own(held, &["task-9"], TaskStatus::Todo).is_empty(), "on another alone, {held}");
    }
    assert_eq!(own("task-4", &["task-2", "task-3"], TaskStatus::Todo), ["task-2", "task-3"]);
    assert_eq!(own("task-4", &["task-2", "task-3"], TaskStatus::Done), ["task-2"], "a closed one holds nothing");
}

#[test]
fn work_under_a_parent_that_waits_is_nobody_s_to_start() {
    assert!(line(TaskStatus::Todo, TaskStatus::Todo, &[]).issuable(at(&line(TaskStatus::Todo, TaskStatus::Todo, &[]), "task-3")));
    for b in [line(TaskStatus::Todo, TaskStatus::Todo, &["task-1"]), line(TaskStatus::Blocked, TaskStatus::Todo, &[])] {
        assert!(!b.issuable(at(&b, "task-3")));
    }
}

#[test]
fn a_task_is_issuable_in_todo_with_every_blocker_resolved() {
    let b = board(vec![task("task-1")], vec![]);
    assert!(b.issuable(&b.tasks()[0]));
    for status in [TaskStatus::Backlog, TaskStatus::InProgress, TaskStatus::Blocked, TaskStatus::Review, TaskStatus::Done, TaskStatus::Cancelled] {
        let b = board(vec![in_status("task-1", status)], vec![]);
        assert!(!b.issuable(&b.tasks()[0]), "{status:?}");
    }
}

#[test]
fn an_open_blocker_holds_a_todo_task_and_a_done_or_cancelled_one_lets_it_go() {
    for status in [TaskStatus::Backlog, TaskStatus::Todo, TaskStatus::InProgress, TaskStatus::Blocked, TaskStatus::Review] {
        let b = board(vec![in_status("task-1", status), task("task-2")], vec![blocks("task-1", "task-2")]);
        assert!(!b.issuable(&b.tasks()[1]), "{status:?}");
        assert_eq!(keys(&b.open_blockers_of(&b.tasks()[1])), ["task-1"]);
    }
    for status in [TaskStatus::Done, TaskStatus::Cancelled] {
        let b = board(vec![in_status("task-1", status), task("task-2")], vec![blocks("task-1", "task-2")]);
        assert!(b.issuable(&b.tasks()[1]), "{status:?}");
    }
}

#[test]
fn a_blocker_the_board_does_not_hold_is_resolved_so_a_phantom_never_blocks_for_ever() {
    let b = board(vec![task("task-2")], vec![blocks("task-9", "task-2")]);
    assert!(b.issuable(&b.tasks()[0]));
}

#[test]
fn an_epic_closes_only_once_its_work_is_and_its_open_work_is_named() {
    let family = |parent: TaskStatus, work: TaskStatus| board(vec![in_status("task-1", parent), in_status("task-2", work), in_status("task-3", TaskStatus::Done)], vec![under("task-2", "task-1"), under("task-3", "task-1")]);
    let b = family(TaskStatus::Review, TaskStatus::Todo);
    let open = TaskRefusal::EpicHasOpenWork { id: "task-1".into(), open: vec![OpenWork { id: "task-2".into(), status: TaskStatus::Todo }] };
    assert_eq!(problem(&b, "task-1", TaskStatus::Done), Some(open.clone()));
    assert_eq!(problem(&b, "task-1", TaskStatus::Cancelled), Some(open));
    assert_eq!(problem(&b, "task-1", TaskStatus::InProgress), None, "moving between open statuses is never held up");
    let closed = family(TaskStatus::Review, TaskStatus::Cancelled);
    assert_eq!(problem(&closed, "task-1", TaskStatus::Done), None);
    // A parent stored as a task too, and one that is itself under another.
    let b = board(vec![task("task-1"), task("task-2"), task("task-3")], vec![under("task-2", "task-1"), under("task-3", "task-2")]);
    let held = TaskRefusal::EpicHasOpenWork { id: "task-2".into(), open: vec![OpenWork { id: "task-3".into(), status: TaskStatus::Todo }] };
    assert_eq!(problem(&b, "task-2", TaskStatus::Done), Some(held));
}

#[test]
fn no_task_reopens_under_a_closed_epic_and_closed_to_closed_brings_nothing_open() {
    let b = board(vec![Task { status: TaskStatus::Done, ..epic("task-1") }, in_status("task-2", TaskStatus::Done)], vec![under("task-2", "task-1")]);
    assert_eq!(problem(&b, "task-2", TaskStatus::Todo), Some(TaskRefusal::ClosedEpic { id: "task-1".into() }));
    assert_eq!(problem(&b, "task-2", TaskStatus::Cancelled), None);
}

#[test]
fn a_wait_starts_at_the_open_tasks_that_wait_on_nothing_open_however_far_down() {
    // task-1 ← task-2 ← task-3 and task-4; task-5, done, holds task-3 no
    // more, whatever it waits on itself.
    let b = board(
        vec![task("task-1"), task("task-2"), task("task-3"), task("task-4"), in_status("task-5", TaskStatus::Done), task("task-6")],
        vec![
            blocks("task-2", "task-1"),
            blocks("task-3", "task-2"),
            blocks("task-4", "task-2"),
            blocks("task-5", "task-3"),
            blocks("task-6", "task-5"),
        ],
    );
    let starts = |b: &Board, n: usize| keys(&b.chain_starts(&b.tasks()[n]));
    assert_eq!(starts(&b, 0), ["task-3", "task-4"], "every branch's end, not what stands between");
    assert_eq!(starts(&b, 1), ["task-3", "task-4"], "its own blockers, when they wait on nothing");
    assert!(starts(&b, 2).is_empty(), "nothing holds it");
    let looped = board(
        vec![task("task-1"), task("task-2"), task("task-3")],
        vec![blocks("task-2", "task-1"), blocks("task-1", "task-2"), blocks("task-3", "task-2")],
    );
    assert_eq!(starts(&looped, 0), ["task-3"], "a loop is walked once round");
    let closed = board(vec![task("task-1"), task("task-2")], vec![blocks("task-2", "task-1"), blocks("task-1", "task-2")]);
    assert!(starts(&closed, 0).is_empty(), "a loop alone starts nowhere");
}

#[test]
fn a_wait_starts_past_the_parents_too_unless_the_work_goes_on() {
    let starts = |b: &Board, id: &str| keys(&b.chain_starts(at(b, id)));
    // task-9 waits on task-8.
    let line = |parent: TaskStatus, work: TaskStatus, held: &[&str]| {
        let b = line(parent, work, held);
        board(b.tasks().iter().map(|task| Task::clone(task)).chain([task("task-8")]).collect(), b.relations().iter().cloned().chain([blocks("task-8", "task-9")]).collect())
    };
    assert_eq!(starts(&line(TaskStatus::Todo, TaskStatus::Todo, &["task-1"]), "task-3"), ["task-8"]);
    assert_eq!(starts(&line(TaskStatus::Blocked, TaskStatus::Todo, &[]), "task-3"), ["task-1"], "a parent that only stands in blocked is what to look at");
    assert_eq!(starts(&line(TaskStatus::Blocked, TaskStatus::Todo, &["task-2"]), "task-3"), ["task-1", "task-8"], "every parent that waits, not the nearest alone");
    for goes_on in [TaskStatus::InProgress, TaskStatus::Review] {
        assert!(starts(&line(TaskStatus::Todo, goes_on, &["task-1"]), "task-3").is_empty(), "{goes_on:?}: a parent's wait does not hold its close");
        assert_eq!(starts(&line(TaskStatus::Todo, goes_on, &["task-3"]), "task-3"), ["task-8"], "{goes_on:?}: its own does");
    }
    // A blocker held by a parent of its own: the wait starts past that one.
    let b = board(vec![task("task-1"), task("task-2"), task("task-3"), task("task-4")], vec![blocks("task-2", "task-1"), under("task-2", "task-3"), blocks("task-4", "task-3")]);
    assert_eq!(starts(&b, "task-1"), ["task-4"]);
}
