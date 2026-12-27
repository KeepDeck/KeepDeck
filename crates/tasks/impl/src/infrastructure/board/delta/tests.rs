//! §11 "Дельта": a board's changes applied to the view it was shown carry
//! that view to the next board — through boards the publisher skipped too —
//! and a task's view changes when other tasks do.

use std::collections::BTreeMap;

use super::*;
use crate::domain::change::TaskChange;
use crate::domain::machine::{Condition, NotSaved};
use crate::domain::model::{Actor, RelationKind, RelationTag, TaskLogEntry, TaskPriority, TaskStatus};
use crate::domain::ladder::MoveKind;
use crate::domain::news::What;
use crate::domain::support::{apply, blocks, board, epic, held, impl1, in_status, lead, link, moves, relation, task};

/// What the page holds of a held board, applied to as the page applies.
#[derive(Debug, PartialEq)]
struct Page {
    rev: u64,
    tasks: BTreeMap<String, TaskView>,
    queue: Vec<String>,
    teams: BTreeMap<String, TeamFacts>,
    saving: Saving,
    logs: BTreeMap<String, Vec<LogChange>>,
    comments: BTreeMap<String, Vec<TaskComment>>,
    briefs: BTreeMap<String, Vec<TaskBrief>>,
    bodies: BTreeMap<String, String>,
    hand_ins: BTreeMap<String, Option<HandIn>>,
}

impl Page {
    /// The page's view started from `shown`, its histories read with it.
    fn of(shown: &Shown) -> Page {
        let snapshot = shown.snapshot();
        let mut page = Page {
            rev: snapshot.rev,
            tasks: snapshot.tasks.into_iter().map(|view| (view.head.uid.clone(), view)).collect(),
            queue: snapshot.queue,
            teams: snapshot.teams,
            saving: snapshot.saving,
            logs: BTreeMap::new(),
            comments: BTreeMap::new(),
            briefs: BTreeMap::new(),
            bodies: BTreeMap::new(),
            hand_ins: BTreeMap::new(),
        };
        for task in shown.board.tasks() {
            page.logs.insert(task.uid.clone(), log_from(&shown.board, task, 0));
            page.comments.insert(task.uid.clone(), task.comments.clone());
            page.briefs.insert(task.uid.clone(), task.briefs.clone());
            page.bodies.insert(task.uid.clone(), task.body.clone());
            page.hand_ins.insert(task.uid.clone(), hand_in_of(task));
        }
        page
    }

    fn apply(&mut self, rev: u64, changes: &Changes) {
        self.rev = rev;
        for uid in &changes.removed {
            self.tasks.remove(uid);
            self.logs.remove(uid);
            self.comments.remove(uid);
            self.briefs.remove(uid);
            self.bodies.remove(uid);
            self.hand_ins.remove(uid);
        }
        for view in &changes.changed {
            self.tasks.insert(view.head.uid.clone(), view.clone());
        }
        // A task new to the board has its history from nothing: what its
        // tails say.
        for view in &changes.born {
            let uid = view.head.uid.clone();
            self.tasks.insert(uid.clone(), view.clone());
            self.logs.insert(uid.clone(), Vec::new());
            self.comments.insert(uid.clone(), Vec::new());
            self.briefs.insert(uid.clone(), Vec::new());
            self.bodies.insert(uid.clone(), String::new());
            self.hand_ins.insert(uid, None);
        }
        if let Some(queue) = &changes.queue {
            self.queue = queue.clone();
        }
        for team in &changes.teams_gone {
            self.teams.remove(team);
        }
        self.teams.extend(changes.teams.clone());
        if let Some(saving) = &changes.saving {
            self.saving = saving.clone();
        }
        for log in &changes.log {
            splice(self.logs.entry(log.task.clone()).or_default(), log);
        }
        for details in &changes.details {
            self.hand_ins.insert(details.task.clone(), details.hand_in.clone());
            if let Some(body) = &details.body {
                self.bodies.insert(details.task.clone(), body.clone());
            }
            if let Some(comments) = &details.comments {
                splice(self.comments.entry(details.task.clone()).or_default(), comments);
            }
            if let Some(briefs) = &details.briefs {
                splice(self.briefs.entry(details.task.clone()).or_default(), briefs);
            }
        }
    }
}

/// `tail` put in place: everything from its place on is its entries.
fn splice<T: Clone>(history: &mut Vec<T>, tail: &Tail<T>) {
    history.truncate(tail.from);
    history.extend(tail.entries.iter().cloned());
}

fn shown(board: Board, rev: u64, before: Option<&Shown>) -> Shown {
    Shown::of(board, rev, Saving::Saved, before)
}

/// The page shown `boards[0]`, carried by the changes to each board in
/// `steps` — some boards skipped between them — ends as the page started
/// from the last.
fn carried(boards: &[Board], steps: &[usize]) {
    let mut last = shown(boards[0].clone(), 0, None);
    let mut page = Page::of(&last);
    for &at in steps {
        let next = shown(boards[at].clone(), at as u64, Some(&last));
        page.apply(next.rev(), &last.changes(&next));
        last = next;
    }
    assert_eq!(page, Page::of(&last));
}

fn comment(n: u64, body: &str) -> TaskComment {
    TaskComment { author_team_id: None, n, at: n as i64, from: "lead".into(), body: body.into() }
}

/// A sequence of boards a life goes through: work made, moved, commented
/// on, blocked and unblocked, an epic made and closed, a task gone.
fn life() -> Vec<Board> {
    let one = board(vec![task("task-1")], vec![]);
    let two = board(vec![task("task-1"), in_status("task-2", TaskStatus::InProgress)], vec![]);
    let commented = board(vec![Task { comments: vec![comment(1, "a")], ..task("task-1") }, in_status("task-2", TaskStatus::InProgress)], vec![]);
    let blocked = board(
        vec![Task { comments: vec![comment(1, "a"), comment(2, "b")], ..task("task-1") }, in_status("task-2", TaskStatus::InProgress)],
        vec![blocks("task-2", "task-1")],
    );
    let unblocked = board(
        vec![Task { comments: vec![comment(1, "a"), comment(2, "b")], ..task("task-1") }, in_status("task-2", TaskStatus::Done)],
        vec![blocks("task-2", "task-1")],
    );
    let epic_made = board(
        vec![Task { comments: vec![comment(1, "a"), comment(2, "b")], ..task("task-1") }, in_status("task-2", TaskStatus::Done), epic("task-3")],
        vec![blocks("task-2", "task-1"), relation(RelationKind::ChildOf, "task-1", "task-3")],
    );
    let gone = board(vec![Task { team_id: Some("team-2".into()), ..epic("task-3") }], vec![]);
    vec![one, two, commented, blocked, unblocked, epic_made, gone]
}

#[test]
fn the_changes_applied_to_the_view_shown_carry_it_to_the_next_board_however_many_were_skipped() {
    let boards = life();
    carried(&boards, &[1, 2, 3, 4, 5, 6]);
    carried(&boards, &[2, 5]);
    carried(&boards, &[6]);
    carried(&boards, &[3, 1, 6]);
}

#[test]
fn a_blocker_closing_changes_the_waiting_task_s_view_though_the_task_is_untouched() {
    let before = board(vec![in_status("task-1", TaskStatus::Review), task("task-2")], vec![blocks("task-1", "task-2")]);
    let waiting = Arc::clone(&before.tasks()[1]);
    let after = Board::new(3, vec![Arc::new(in_status("task-1", TaskStatus::Done)), waiting], before.relations().to_vec());
    let was = shown(before, 1, None);
    let changes = was.changes(&shown(after, 2, Some(&was)));
    let changed: Vec<&str> = changes.changed.iter().map(|view| view.head.id.as_str()).collect();
    assert_eq!(changed, ["task-1", "task-2"], "the waiting task's facts changed");
    assert!(changes.log.is_empty() && changes.details.is_empty(), "the untouched task's history is not sent");
}

/// One queue of both teams' work, sent when its order changed alone.
#[test]
fn the_board_s_queue_is_sent_for_a_new_urgency_and_not_for_a_move() {
    let of = |status, priority| {
        let theirs = Task { team_id: Some("team-2".into()), created: 2_000, priority, ..in_status("task-2", status) };
        board(vec![Task { created: 3_000, ..task("task-1") }, theirs], vec![])
    };
    let before = shown(of(TaskStatus::Todo, TaskPriority::Normal), 1, None);
    assert_eq!(before.snapshot().queue, ["task-2", "task-1"]);
    let moved = shown(of(TaskStatus::InProgress, TaskPriority::Normal), 2, Some(&before));
    let changes = before.changes(&moved);
    assert_eq!((changes.queue, changes.teams.len()), (None, 1), "its team's counts alone");
    let lowered = shown(of(TaskStatus::InProgress, TaskPriority::Low), 3, Some(&moved));
    assert_eq!(moved.changes(&lowered).queue, Some(vec!["task-1".to_string(), "task-2".to_string()]));
}

#[test]
fn a_task_whose_key_changes_moves_every_view_that_names_it() {
    let blocking = link(RelationTag::Known(RelationKind::Blocks), "uid-new", "uid-task-9");
    let shown_with = |key: &str| board(vec![Task { uid: "uid-new".into(), ..task(key) }, task("task-9")], vec![blocking.clone()]);
    let was = shown(shown_with("task-2"), 1, None);
    let changes = was.changes(&shown(shown_with("task-3"), 2, Some(&was)));
    let changed: Vec<&str> = changes.changed.iter().map(|view| view.head.uid.as_str()).collect();
    assert_eq!(changed, ["uid-new", "uid-task-9"], "by uid: the task itself, and the one whose facts name it by key");
    assert!(changes.born.is_empty() && changes.removed.is_empty(), "the same task, under another key");
}

#[test]
fn history_is_sent_from_where_it_starts_to_differ_from_what_was_shown() {
    let with = |comments: Vec<TaskComment>| board(vec![Task { comments, ..task("task-1") }], vec![]);
    let was = shown(with(vec![comment(1, "a"), comment(2, "b")]), 1, None);
    let appended = was.changes(&shown(with(vec![comment(1, "a"), comment(2, "b"), comment(3, "c")]), 2, Some(&was)));
    let tail = appended.details[0].comments.clone().expect("the thread changed");
    assert_eq!((tail.from, tail.entries), (2, vec![comment(3, "c")]));
    // Decided again on another's board: what the page was shown can go.
    let rewritten = was.changes(&shown(with(vec![comment(1, "a"), comment(2, "z")]), 2, Some(&was)));
    let tail = rewritten.details[0].comments.clone().expect("the thread changed");
    assert_eq!((tail.from, tail.entries), (1, vec![comment(2, "z")]), "from the place it differs, and all after");
    let dropped = was.changes(&shown(with(vec![comment(1, "a")]), 2, Some(&was)));
    let tail = dropped.details[0].comments.clone().expect("the thread changed");
    assert_eq!((tail.from, tail.entries), (1, vec![]), "a comment the page was shown, gone");
}

#[test]
fn a_move_that_changes_only_the_last_hand_in_sends_it_and_a_new_title_does_not() {
    let mut review = held(TaskStatus::InProgress, Some("impl-1"));
    moves(&mut review, 20, &impl1(), TaskStatus::Review);
    let mut accepted = review.clone();
    moves(&mut accepted, 30, &lead(), TaskStatus::Done);
    let mut renamed = review.clone();
    apply(&mut renamed, 30, &lead(), TaskChange::Title { to: "Renamed".into() });

    let was = shown(review.clone(), 1, None);
    let details = was.changes(&shown(accepted.clone(), 2, Some(&was))).details;
    let hand_in = hand_in_of(accepted.find("task-1").unwrap());
    assert!(hand_in.as_ref().is_some_and(|it| it.then.is_some()), "accepted");
    assert_eq!(details, [Details { task: "uid-task-1".into(), body: None, comments: None, briefs: None, hand_in }]);
    assert!(was.changes(&shown(renamed, 2, Some(&was))).details.is_empty());
    carried(&[held(TaskStatus::InProgress, Some("impl-1")), review, accepted], &[1, 2]);
}

#[test]
fn a_start_is_sent_with_the_parent_it_raised_which_calls_nobody_and_names_it() {
    let before = board(vec![task("task-1"), task("task-2")], vec![relation(RelationKind::ChildOf, "task-1", "task-2")]);
    let mut after = before.clone();
    moves(&mut after, 5, &impl1(), TaskStatus::InProgress);
    let was = shown(before, 1, None);
    let changes = was.changes(&shown(after, 2, Some(&was)));
    let changed: Vec<(&str, TaskStatus, bool)> = changes.changed.iter().map(|view| (view.head.id.as_str(), view.head.status, view.facts.under_way_below)).collect();
    assert_eq!(changed, [("task-1", TaskStatus::InProgress, false), ("task-2", TaskStatus::InProgress, true)]);
    let raise = changes.log.iter().find(|log| log.task == "uid-task-2").unwrap();
    assert_eq!(raise.entries.iter().map(|entry| entry.raised_by.as_deref()).collect::<Vec<_>>(), [Some("task-1")]);
    assert!(changes.news.iter().all(|news| news.weight == crate::domain::news::Weight::History), "{:?}", changes.news);
}

#[test]
fn what_an_agent_did_is_told_as_news_and_once_what_the_person_did_is_not() {
    let start = held(TaskStatus::InProgress, Some("impl-1"));
    let mut handed_in = start.clone();
    moves(&mut handed_in, 20, &impl1(), TaskStatus::Review);
    let mut sent_back = handed_in.clone();
    moves(&mut sent_back, 30, &lead(), TaskStatus::InProgress);
    let mut accepted = handed_in.clone();
    moves(&mut accepted, 30, &Actor::User, TaskStatus::Done);
    let steps = |changes: Changes| changes.news.into_iter().map(|news| news.what).collect::<Vec<_>>();
    let was = shown(start.clone(), 1, None);
    let next = shown(handed_in.clone(), 2, Some(&was));
    assert_eq!(steps(was.changes(&next)), [What::Moved { step: MoveKind::HandIn }]);
    // Only what is new since: the hand-in was told.
    assert_eq!(steps(next.changes(&shown(sent_back, 3, Some(&next)))), [What::Moved { step: MoveKind::SendBack }]);
    assert_eq!(steps(next.changes(&shown(accepted, 3, Some(&next)))), []);
    // Made and moved before it was shown: made, and no more.
    let empty = shown(board(vec![], vec![]), 0, None);
    assert_eq!(steps(empty.changes(&shown(handed_in, 1, Some(&empty)))), [What::Created]);
}

#[test]
fn a_task_born_brings_its_history_and_one_that_leaves_takes_its_team_if_it_was_the_last() {
    let was = shown(board(vec![task("task-1")], vec![]), 1, None);
    let log = TaskLogEntry { author_team_id: None, system: false, at: 5, from: "lead".into(), field: crate::domain::model::LogField::Field(crate::domain::model::TaskField::Status), was: None, now: None };
    let born = Task { team_id: Some("team-2".into()), body: "the brief".into(), log: vec![log.clone()], ..task("task-2") };
    let next = shown(board(vec![born], vec![]), 2, Some(&was));
    let changes = was.changes(&next);
    assert_eq!(changes.born.iter().map(|view| view.head.id.as_str()).collect::<Vec<_>>(), ["task-2"]);
    assert_eq!(changes.removed, ["uid-task-1"]);
    assert_eq!(changes.log, [Tail { task: "uid-task-2".into(), from: 0, entries: vec![LogChange::of(&log)] }], "a move made at once is told");
    assert_eq!(changes.details[0].body.as_deref(), Some("the brief"));
    assert_eq!(changes.teams.keys().map(String::as_str).collect::<Vec<_>>(), ["team-2"]);
    assert_eq!(changes.teams_gone, ["team-1"]);
}

#[test]
fn releasing_the_last_task_changes_its_head_and_moves_the_counts_to_no_team() {
    let was = shown(board(vec![task("task-1")], vec![]), 1, None);
    let released = Task { team_id: None, assignment_v: 1, ..task("task-1") };
    let next = shown(board(vec![released], vec![]), 2, Some(&was));
    let changes = was.changes(&next);
    assert!(changes.born.is_empty() && changes.removed.is_empty());
    let head = &changes.changed[0].head;
    assert_eq!((head.uid.as_str(), head.team_id.as_deref(), head.assignment_v), ("uid-task-1", None, 1));
    assert_eq!(changes.teams_gone, ["team-1"]);
    assert_eq!(changes.teams[""].counts.todo, 1);
}

#[test]
fn how_the_board_stands_with_its_store_is_told_when_it_changes() {
    let was = Shown::of(board(vec![task("task-1")], vec![]), 1, Saving::Saved, None);
    let owed = Saving::Owed { fault: Some(NotSaved::Busy), store: Some(Condition::Pending), retrying: true };
    let next = Shown::of(board(vec![task("task-1")], vec![]), 1, owed.clone(), Some(&was));
    assert_eq!(was.changes(&next).saving, Some(owed));
    assert!(next.changes(&Shown::of(board(vec![task("task-1")], vec![]), 1, next.saving.clone(), Some(&next))).is_empty(), "nothing new, nothing to say");
}

#[test]
fn a_snapshot_is_the_board_whole_in_its_order_with_this_build_s_facts() {
    let shown = shown(board(vec![task("task-2"), task("task-1")], vec![]), 4, None);
    let snapshot = shown.snapshot();
    assert_eq!(snapshot.tasks.iter().map(|view| view.head.id.as_str()).collect::<Vec<_>>(), ["task-2", "task-1"]);
    assert_eq!((snapshot.rev, snapshot.board.clone()), (4, BoardFacts::now()));
    assert_eq!(snapshot.teams.keys().collect::<Vec<_>>(), ["team-1"]);
    let json = serde_json::to_value(&snapshot).unwrap();
    assert_eq!(json["saving"], serde_json::json!({ "kind": "saved" }));
    let owed = Saving::Owed { fault: Some(NotSaved::Io { detail: "eio".into() }), store: None, retrying: true };
    assert_eq!(
        serde_json::to_value(owed).unwrap(),
        serde_json::json!({ "kind": "owed", "fault": { "code": "io", "detail": "eio" }, "store": null, "retrying": true })
    );
}
