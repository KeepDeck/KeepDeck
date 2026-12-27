//! The board machine's writes and reads through a real store: a frozen
//! write lands as the store's change and reads back as the board it
//! carried, its history appended, never written twice; and a board the
//! store reads that does not hold together is said so, not held.

use std::sync::Arc;

use keepdeck_tasks::domain::board::Board;
use keepdeck_tasks::domain::change::{transition, Context, TaskChange};
use keepdeck_tasks::domain::diff::board_diff;
use keepdeck_tasks::domain::machine::{BoardWrite, LoadFault, LoadedBoard};
use keepdeck_tasks::domain::model::{Actor, RelationKind, RelationTag, Task, TaskComment, TaskField, TaskKind, TaskLogEntry, TaskPriority, TaskRelation, TaskStatus};
use keepdeck_tasks::infrastructure::board::wire::{change_set, loaded};
use keepdeck_tasks::infrastructure::store::{Applied, Store};

fn task(id: &str) -> Task {
    Task {
        uid: format!("uid-{id}"),
        id: id.into(),
        team_id: Some("team-1".into()),
        assignment_v: 0,
        kind: TaskKind::Task,
        title: format!("Task {id}"),
        body: format!("Brief of {id}"),
        body_v: 1,
        briefs: Vec::new(),
        status: TaskStatus::Todo,
        priority: TaskPriority::Normal,
        assignee: None,
        author: "lead".into(),
        author_team_id: Some("team-1".into()),
        artifacts: Vec::new(),
        labels: Vec::new(),
        comments: Vec::new(),
        log: Vec::new(),
        created: 1_000,
        updated: 1_000,
    }
}

/// A store holding no board yet.
fn store(root: &std::path::Path) -> Store {
    Store::open(root).unwrap()
}

/// The write from `confirmed` to `next`, as the machine freezes it.
fn write(id: &str, board: &str, expected_rev: i64, confirmed: &Board, next: &Board) -> BoardWrite {
    let change = board_diff(confirmed, next).unwrap().expect("something to write");
    BoardWrite { id: id.into(), generation: 1, board: board.into(), expected_rev, change, writers: Default::default() }
}

fn read_back(store: &mut Store) -> LoadedBoard {
    loaded(store.load_workspace("ws-1").unwrap().expect("the board's row")).expect("it holds together")
}

#[test]
fn a_board_written_whole_reads_back_as_it_was_written() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = store(dir.path());
    let labelled = Task { labels: vec!["ui".into()], artifacts: vec!["plan".into()], priority: TaskPriority::High, ..task("task-1") };
    let epic = Task { kind: TaskKind::Epic, status: TaskStatus::InProgress, ..task("task-2") };
    let links = vec![
        TaskRelation {
            kind: RelationTag::Known(RelationKind::ChildOf),
            from: "uid-task-1".into(),
            to: "uid-task-2".into(),
            at: 1_000,
            by: Some("lead".into()),
            by_team_id: Some("team-1".into()),
        },
        TaskRelation { kind: RelationTag::Unknown("relates".into()), from: "uid-task-2".into(), to: "uid-task-1".into(), at: 1_000, by: None, by_team_id: None },
    ];
    let board = Board::new(3, vec![Arc::new(labelled), Arc::new(epic)], links);
    let first = write("run-1/ws-1/1/1", "run-1/ws-1/1/1", 0, &Board::new(1, Vec::new(), Vec::new()), &board);
    assert_eq!(store.apply(&change_set("ws-1", &first)).unwrap(), Applied::Applied { rev: 1 });
    let read = read_back(&mut store);
    assert_eq!(read.board, board);
    assert_eq!((read.id.as_deref(), read.store_rev, read.receipt.as_deref()), (Some("run-1/ws-1/1/1"), 1, Some("run-1/ws-1/1/1")));
    assert_eq!(read.landings["uid-task-1"].created, 1);
}

#[test]
fn an_epic_stored_before_goes_under_a_task_and_is_written_back_an_epic() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = store(dir.path());
    let stored = Task { kind: TaskKind::Epic, ..task("task-2") };
    let board = Board::new(4, vec![Arc::new(task("task-1")), Arc::new(stored), Arc::new(task("task-3"))], Vec::new());
    store.apply(&change_set("ws-1", &write("first", "first", 0, &Board::new(1, Vec::new(), Vec::new()), &board))).unwrap();
    let mut next = read_back(&mut store).board;
    for change in [TaskChange::Parent { to: Some("task-1".into()) }, TaskChange::Title { to: "Renamed".into() }] {
        let epic = Arc::clone(next.find("task-2").unwrap());
        transition(&mut next, &epic, &[change], &Actor::User, Context { roster: &[], at: 2_000 }).unwrap();
    }
    let second = write("second", "first", 1, &board, &next);
    let written: Vec<&str> = second.change.tasks.iter().map(|written| written.task.uid.as_str()).collect();
    assert_eq!(written, ["uid-task-2"], "and nothing of the others");
    store.apply(&change_set("ws-1", &second)).unwrap();
    let stored = store.load_workspace("ws-1").unwrap().unwrap();
    assert_eq!(stored.tasks[1].log[0].author_kind.as_deref(), Some("user"));
    let read = loaded(stored).unwrap().board;
    assert_eq!(read, next);
    let epic = read.find("task-2").unwrap();
    assert_eq!((epic.kind, epic.title.as_str(), read.epic_of(epic).map(|parent| parent.id.as_str())), (TaskKind::Epic, "Renamed", Some("task-1")));
}

#[test]
fn a_second_write_appends_its_history_and_a_write_sent_again_is_not_applied_twice() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = store(dir.path());
    let empty = Board::new(1, Vec::new(), Vec::new());
    let one = Board::new(2, vec![Arc::new(task("task-1"))], Vec::new());
    store.apply(&change_set("ws-1", &write("w1", "b-1", 0, &empty, &one))).unwrap();
    let entry = TaskLogEntry {
        at: 2_000,
        from: "lead".into(),
        author_team_id: Some("team-1".into()),
        system: false,
        field: TaskField::Status.into(),
        was: Some("todo".into()),
        now: Some("in-progress".into()),
    };
    let comment = TaskComment { n: 1, at: 2_000, from: "impl-1".into(), author_team_id: Some("team-1".into()), body: "on it".into() };
    let moved = Task {
        status: TaskStatus::InProgress,
        assignee: Some("impl-1".into()),
        assignment_v: 1,
        comments: vec![comment],
        log: vec![entry],
        updated: 2_000,
        ..task("task-1")
    };
    let two = Board::new(2, vec![Arc::new(moved)], Vec::new());
    let second = change_set("ws-1", &write("w2", "b-1", 1, &one, &two));
    store.apply(&second).unwrap();
    assert!(matches!(store.apply(&second).unwrap(), Applied::AlreadyApplied { .. }), "the same id and bytes");
    let read = read_back(&mut store);
    assert_eq!(read.board, two);
    let task = read.board.find("task-1").unwrap();
    assert_eq!((task.comments.len(), task.log.len()), (1, 1), "once each");
    assert_eq!((read.landings["uid-task-1"].comments.clone(), read.landings["uid-task-1"].log.clone()), (vec![2], vec![2]));
    // Clearing both columns must leave the signatures in earlier rows alone.
    let mut released = Task { team_id: None, assignee: None, assignment_v: 2, updated: 3_000, ..Task::clone(task) };
    for (field, was) in [(TaskField::Team, "team-1"), (TaskField::Assignee, "impl-1")] {
        released.log.push(TaskLogEntry {
            at: 3_000,
            from: String::new(),
            author_team_id: None,
            system: true,
            field: field.into(),
            was: Some(was.into()),
            now: None,
        });
    }
    let three = Board::new(2, vec![Arc::new(released)], Vec::new());
    store.apply(&change_set("ws-1", &write("w3", "b-1", 2, &two, &three))).unwrap();
    drop(store);
    let mut reopened = Store::open(dir.path()).unwrap();
    let stored = reopened.load_workspace("ws-1").unwrap().unwrap();
    assert_eq!(stored.tasks[0].log[0].author_kind.as_deref(), Some("role"));
    let read = loaded(stored).unwrap();
    assert_eq!(read.board, three);
    assert_eq!(read.landings["uid-task-1"].log, vec![2, 3, 3]);
}

#[test]
fn a_board_read_that_does_not_hold_together_is_said_so() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = store(dir.path());
    let empty = Board::new(1, Vec::new(), Vec::new());
    let one = Board::new(2, vec![Arc::new(task("task-1"))], Vec::new());
    store.apply(&change_set("ws-1", &write("w1", "b-1", 0, &empty, &one))).unwrap();
    let stored = store.load_workspace("ws-1").unwrap().unwrap();
    let fault = |stored| match loaded(stored) {
        Err(LoadFault::Inconsistent { detail }) => detail,
        other => panic!("held: {other:?}"),
    };
    // Labels a hand edit left are read the way the board keeps them.
    let mut edited = stored.clone();
    edited.tasks[0].labels = vec!["UI".into(), " bug ".into(), "ui".into()];
    let read = loaded(edited).expect("labels a hand edit left are read, not refused");
    assert_eq!(read.board.find("task-1").unwrap().labels, ["bug", "ui"]);
    let mut bad = stored.clone();
    bad.tasks[0].status = "bogus".into();
    assert_eq!(fault(bad), "task-1: status \"bogus\"");
    let mut bad = stored.clone();
    bad.tasks[0].log = vec![keepdeck_tasks::infrastructure::store::StoredLogEntry {
        seq: 3,
        at: 1,
        author: "lead".into(),
        author_team_id: None,
        author_kind: None,
        field: "status".into(),
        was: None,
        now: None,
    }];
    assert_eq!(fault(bad), "task-1: log[0] (out of place)");
    let mut bad = stored.clone();
    bad.next_id = 1;
    assert!(fault(bad).starts_with("the next key's number 1"), "the domain's check runs on what is read");
    for version in [-1, i64::from(u32::MAX) + 1] {
        let mut bad = stored.clone();
        bad.tasks[0].assignment_v = version;
        assert_eq!(fault(bad), "task-1: assignment version");
    }
    let mut bad = stored;
    bad.tasks[0].team_id = None;
    bad.tasks[0].assignee = Some("impl-1".into());
    assert!(fault(bad).starts_with("task-1:"));
}
