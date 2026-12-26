//! The page's `transition.test.ts`, as far as handing a task over goes.

use std::sync::Arc;

use super::super::board::Board;
use super::super::model::{Actor, LogField, RelationKind, RelationTag, Task, TaskComment, TaskPriority, TaskStatus};
use super::super::support::{blocks, board, epic, impl1, in_status, keys, lead, link, relation, task};
use super::*;

const AT: i64 = 9_000;

fn teams() -> TransferTeams {
    TransferTeams { from: TeamName { id: "team-1".into(), name: "api".into() }, to: TeamName { id: "team-2".into(), name: "web".into() } }
}

fn hand(board: &mut Board, id: &str, actor: &Actor) -> Result<Arc<Task>, TaskRefusal> {
    let task = Arc::clone(board.find(id).expect("on the board"));
    transfer_task(board, &task, &teams(), None, actor, AT)
}

/// The person hands `id` over, having agreed to drop these links.
fn hand_agreed(board: &mut Board, id: &str, blockers: Vec<TeamTie>, dependants: Vec<TeamTie>) -> Result<Arc<Task>, TaskRefusal> {
    let task = Arc::clone(board.find(id).expect("on the board"));
    transfer_task(board, &task, &teams(), Some(&AgreedLinks { blockers, dependants }), &Actor::User, AT)
}

/// Each log line as (field, was, now).
fn lines(task: &Task) -> Vec<(LogField, Option<String>, Option<String>)> {
    task.log.iter().map(|line| (line.field, line.was.clone(), line.now.clone())).collect()
}

fn line(field: impl Into<LogField>, was: Option<&str>, now: Option<&str>) -> (LogField, Option<String>, Option<String>) {
    (field.into(), was.map(str::to_owned), now.map(str::to_owned))
}

/// A link of the task handed over, or of its `member`, with `other`.
fn tie(member: Option<&str>, other: &str) -> TeamTie {
    TeamTie { member: member.map(Into::into), other: other.into() }
}

#[test]
fn the_task_keeps_its_key_words_and_history_and_is_handed_over_unheld_back_at_todo() {
    let t = Task {
        status: TaskStatus::Review,
        assignee: Some("impl-1".into()),
        priority: TaskPriority::High,
        labels: vec!["ui".into()],
        comments: vec![TaskComment { n: 1, at: 1, from: "lead".into(), body: "go".into() }],
        ..task("task-1")
    };
    let mut b = board(vec![t], vec![]);
    let moved = hand(&mut b, "task-1", &lead()).unwrap();
    assert_eq!((moved.id.as_str(), moved.team_id.as_str(), moved.assignee.as_deref(), moved.status), ("task-1", "team-2", None, TaskStatus::Todo));
    assert_eq!((moved.priority, moved.labels.clone(), moved.comments.len()), (TaskPriority::High, vec!["ui".into()], 1));
    assert_eq!(moved.log.last(), Some(&entry(AT, "lead", LogLink::Transferred, Some("api".into()), Some("web".into()))));
    assert_eq!(moved.updated, AT);
    assert!(Arc::ptr_eq(b.find("task-1").unwrap(), &moved));
}

#[test]
fn the_log_says_what_the_move_reset_before_the_move_itself() {
    let mut b = board(vec![in_status("task-2", TaskStatus::Done), Task { status: TaskStatus::InProgress, assignee: Some("impl-1".into()), ..task("task-1") }], vec![blocks("task-2", "task-1")]);
    let moved = hand(&mut b, "task-1", &lead()).unwrap();
    assert_eq!(
        lines(&moved),
        [
            line(TaskField::Assignee, Some("impl-1"), None),
            line(TaskField::Status, Some("in-progress"), Some("todo")),
            line(TaskField::BlockedBy, Some("task-2"), None),
            line(LogLink::Transferred, Some("api"), Some("web")),
        ]
    );
}

#[test]
fn its_key_leaves_the_closed_tasks_that_named_it_so_none_waits_across_teams_if_reopened() {
    let closed = Task { status: TaskStatus::Cancelled, updated: 5, ..task("task-3") };
    let mut b = board(vec![task("task-1"), closed, in_status("task-4", TaskStatus::Done)], vec![blocks("task-1", "task-3"), blocks("task-4", "task-3")]);
    hand(&mut b, "task-1", &lead()).unwrap();
    let after = b.find("task-3").unwrap();
    assert_eq!(keys(&b.blockers_of(after)), ["task-4"]);
    assert_eq!(after.updated, 5, "nobody touched it");
}

#[test]
fn a_copy_s_links_stay_through_the_move_a_fact_crosses_teams() {
    let links = vec![relation(RelationKind::CopiedFrom, "task-2", "task-1"), relation(RelationKind::CopiedFrom, "task-3", "task-2")];
    let mut b = board(vec![task("task-1"), task("task-2"), task("task-3")], links.clone());
    let moved = hand(&mut b, "task-2", &lead()).unwrap();
    assert_eq!(b.relations(), Board::new(4, vec![], links).relations());
    assert!(matches!(b.copied_from(&moved), Some(super::super::relations::Source::Task(source)) if source.id == "task-1"));
    assert_eq!(keys(&b.copies_of(&moved)), ["task-3"]);
}

#[test]
fn a_blocker_link_whose_other_end_is_not_on_this_board_is_left_alone() {
    let mut b = board(vec![task("task-1")], vec![blocks("task-9", "task-1")]);
    hand(&mut b, "task-1", &lead()).unwrap();
    assert_eq!(b.relations(), [blocks("task-9", "task-1")]);
}

#[test]
fn parked_work_stays_parked() {
    let mut b = board(vec![in_status("task-1", TaskStatus::Backlog)], vec![]);
    assert_eq!(hand(&mut b, "task-1", &lead()).unwrap().status, TaskStatus::Backlog);
}

#[test]
fn a_closed_task_its_own_team_and_an_actor_who_does_not_hand_out_work_are_refused() {
    let mut b = board(vec![in_status("task-1", TaskStatus::Done)], vec![]);
    let before = b.clone();
    assert_eq!(hand(&mut b, "task-1", &lead()), Err(TaskRefusal::TransferClosed { status: TaskStatus::Done }));
    assert_eq!(b, before);
    let mut b = board(vec![task("task-1")], vec![]);
    let same = TransferTeams { to: teams().from, ..teams() };
    let t = Arc::clone(b.find("task-1").unwrap());
    assert_eq!(transfer_task(&mut b, &t, &same, None, &lead(), AT), Err(TaskRefusal::TransferSameTeam));
    let mut held = board(vec![Task { assignee: Some("impl-1".into()), ..task("task-1") }], vec![]);
    assert_eq!(hand(&mut held, "task-1", &impl1()), Err(TaskRefusal::NotYoursToTransfer));
    assert!(hand(&mut b, "task-1", &Actor::User).is_ok());
}

#[test]
fn a_transfer_that_names_another_team_than_the_task_s_own_is_refused_and_writes_nothing() {
    let mut b = board(vec![task("task-1")], vec![]);
    let before = b.clone();
    let elsewhere = TransferTeams { from: TeamName { id: "team-3".into(), name: "ops".into() }, ..teams() };
    let t = Arc::clone(b.find("task-1").unwrap());
    assert_eq!(transfer_task(&mut b, &t, &elsewhere, None, &Actor::User, AT), Err(TaskRefusal::NotOnTeam));
    assert_eq!(b, before, "no line of a move that never was");
}

#[test]
fn live_blocker_links_tie_it_to_its_team_and_the_ones_that_hold_nothing_go() {
    let mut b = board(vec![task("task-1"), in_status("task-2", TaskStatus::InProgress)], vec![blocks("task-2", "task-1")]);
    let before = b.clone();
    assert_eq!(hand(&mut b, "task-1", &lead()), Err(TaskRefusal::TransferLinked { blockers: vec![tie(None, "task-2")], dependants: vec![] }));
    assert_eq!(b, before, "a refused transfer leaves the board as it was");
    let mut b = board(vec![task("task-1"), task("task-3")], vec![blocks("task-1", "task-3")]);
    assert_eq!(hand(&mut b, "task-1", &lead()), Err(TaskRefusal::TransferLinked { blockers: vec![], dependants: vec![tie(None, "task-3")] }));
    // A done blocker and a cancelled dependant hold nothing: it goes, the stale links with it.
    let closed_dependant = Task { status: TaskStatus::Cancelled, updated: 5, ..task("task-3") };
    let mut b = board(vec![task("task-1"), in_status("task-2", TaskStatus::Done), closed_dependant], vec![blocks("task-2", "task-1"), blocks("task-1", "task-3")]);
    let moved = hand(&mut b, "task-1", &lead()).unwrap();
    assert!(b.blockers_of(&moved).is_empty());
    let left = b.find("task-3").unwrap();
    assert!(b.blockers_of(left).is_empty());
    assert!(!b.relations().iter().any(|link| link.kind == RelationTag::Known(RelationKind::Blocks)));
    assert_eq!(left.log.last(), Some(&entry(AT, "lead", TaskField::BlockedBy, Some("task-1".into()), None)));
    assert_eq!(left.updated, 5);
}

/// An epic in work, a task under it in work, a done task under it waiting on
/// that one, and a cancelled task beside it waiting on the done one.
fn family() -> Board {
    board(
        vec![
            Task { status: TaskStatus::InProgress, assignee: Some("lead".into()), ..epic("task-1") },
            Task { status: TaskStatus::InProgress, assignee: Some("impl-1".into()), ..task("task-2") },
            Task { status: TaskStatus::Done, assignee: Some("impl-2".into()), ..task("task-3") },
            in_status("task-4", TaskStatus::Cancelled),
        ],
        vec![relation(RelationKind::ChildOf, "task-2", "task-1"), relation(RelationKind::ChildOf, "task-3", "task-1"), blocks("task-2", "task-3"), blocks("task-3", "task-4")],
    )
}

#[test]
fn an_epic_moves_with_every_task_under_it_open_work_back_to_the_start_closed_work_closed() {
    let mut b = family();
    let moved = hand(&mut b, "task-1", &lead()).unwrap();
    assert_eq!((moved.team_id.as_str(), moved.status, moved.assignee.as_deref()), ("team-2", TaskStatus::Todo, None));
    let where_ = |id: &str| {
        let task = b.find(id).unwrap();
        (task.team_id.clone(), task.status)
    };
    assert_eq!(
        ["task-1", "task-2", "task-3", "task-4"].map(where_),
        [
            ("team-2".into(), TaskStatus::Todo),
            ("team-2".into(), TaskStatus::Todo),
            ("team-2".into(), TaskStatus::Done),
            ("team-1".into(), TaskStatus::Cancelled),
        ]
    );
    assert_eq!(keys(&b.tasks_of_epic(&moved)), ["task-2", "task-3"]);
    // A link inside the family moves with it; one to what stays goes, logged once on the task left.
    assert_eq!(keys(&b.blockers_of(b.find("task-3").unwrap())), ["task-2"]);
    assert!(b.blockers_of(b.find("task-4").unwrap()).is_empty());
    assert_eq!(lines(b.find("task-4").unwrap()), [line(TaskField::BlockedBy, Some("task-3"), None)]);
    assert_eq!(lines(b.find("task-3").unwrap()), [line(TaskField::Assignee, Some("impl-2"), None), line(LogLink::Transferred, Some("api"), Some("web"))]);
}

#[test]
fn a_subtree_moves_whole_each_task_in_its_place_and_its_root_alone_leaves_its_parent() {
    let under = |child: &str, parent: &str| relation(RelationKind::ChildOf, child, parent);
    // task-1 over task-2 over task-3 over task-4; task-5 stays under task-1.
    let tasks = || vec![task("task-1"), task("task-2"), epic("task-3"), in_status("task-4", TaskStatus::InProgress), task("task-5"), task("task-6")];
    let links = vec![under("task-2", "task-1"), under("task-3", "task-2"), under("task-4", "task-3"), under("task-5", "task-1"), blocks("task-5", "task-6")];
    let mut b = board(tasks(), links.clone());
    let plan = transfer_plan(&b, b.find("task-2").unwrap());
    assert_eq!(plan.movers.iter().map(|mover| mover.id.as_str()).collect::<Vec<_>>(), ["task-2", "task-3", "task-4"]);
    assert_eq!(plan.leaves_epic.as_deref(), Some("task-1"));
    let moved = hand(&mut b, "task-2", &lead()).unwrap();
    let teams: Vec<&str> = b.tasks().iter().map(|task| task.team_id.as_str()).collect();
    assert_eq!(teams, ["team-1", "team-2", "team-2", "team-2", "team-1", "team-1"]);
    assert_eq!(keys(&b.parents_of(b.find("task-4").unwrap())), ["task-3", "task-2"]);
    assert_eq!((b.epic_of(&moved), b.find("task-3").unwrap().kind), (None, super::super::model::TaskKind::Epic));
    assert!(!lines(b.find("task-3").unwrap()).iter().any(|(field, ..)| *field == TaskField::Parent.into()), "only the root left its parent");
    // Work at the bottom tied to what stays holds the whole subtree here.
    let mut tied = board(tasks(), [links, vec![blocks("task-6", "task-4")]].concat());
    let before = tied.clone();
    assert_eq!(hand(&mut tied, "task-2", &lead()), Err(TaskRefusal::TransferLinked { blockers: vec![tie(Some("task-4"), "task-6")], dependants: vec![] }));
    assert_eq!(tied, before);
}

#[test]
fn an_epic_whose_family_is_tied_by_live_links_to_what_stays_is_refused_naming_them() {
    let mut b = board(vec![epic("task-1"), task("task-2"), in_status("task-3", TaskStatus::InProgress)], vec![relation(RelationKind::ChildOf, "task-2", "task-1"), blocks("task-3", "task-2")]);
    assert_eq!(hand(&mut b, "task-1", &lead()), Err(TaskRefusal::TransferLinked { blockers: vec![tie(Some("task-2"), "task-3")], dependants: vec![] }));
    // Both ends inside the family: nothing ties it to what stays.
    let mut inside = board(
        vec![epic("task-1"), task("task-2"), in_status("task-3", TaskStatus::InProgress)],
        vec![relation(RelationKind::ChildOf, "task-2", "task-1"), relation(RelationKind::ChildOf, "task-3", "task-1"), blocks("task-3", "task-2")],
    );
    hand(&mut inside, "task-1", &lead()).unwrap();
    assert_eq!(keys(&inside.blockers_of(inside.find("task-2").unwrap())), ["task-3"]);
}

#[test]
fn a_closed_task_of_the_family_goes_whatever_it_was_linked_to() {
    for status in [TaskStatus::Done, TaskStatus::Cancelled] {
        // The closed child waits on outside work, or outside work waits on it.
        for outside in [blocks("task-3", "task-2"), blocks("task-2", "task-3")] {
            let mut b = board(vec![epic("task-1"), in_status("task-2", status), task("task-3")], vec![relation(RelationKind::ChildOf, "task-2", "task-1"), outside]);
            hand(&mut b, "task-1", &lead()).unwrap();
            assert_eq!(b.find("task-2").unwrap().team_id, "team-2");
            assert!(!b.relations().iter().any(|link| link.kind == RelationTag::Known(RelationKind::Blocks)));
        }
    }
}

#[test]
fn a_task_moved_alone_leaves_its_epic_and_says_so() {
    let mut b = family();
    let moved = hand(&mut b, "task-2", &lead()).unwrap_or_else(|refusal| panic!("{refusal:?}"));
    assert_eq!(b.epic_of(&moved), None);
    assert!(!b.relations().iter().any(|link| link.kind == RelationTag::Known(RelationKind::ChildOf) && link.from == "uid-task-2"));
    assert!(lines(&moved).contains(&line(TaskField::Parent, Some("task-1"), None)));
}

#[test]
fn a_task_is_transferable_by_the_person_when_nothing_live_ties_it() {
    let b = board(vec![task("task-1"), task("task-2"), in_status("task-3", TaskStatus::Done)], vec![blocks("task-1", "task-2")]);
    let at = |id: &str| Arc::clone(b.find(id).unwrap());
    assert_eq!(transfer_problem(&b, &at("task-1"), &Actor::User), Some(TaskRefusal::TransferLinked { blockers: vec![], dependants: vec![tie(None, "task-2")] }));
    assert_eq!(transfer_problem(&b, &at("task-3"), &Actor::User), Some(TaskRefusal::TransferClosed { status: TaskStatus::Done }));
    let free = board(vec![task("task-1")], vec![link(RelationTag::Unknown("relates".into()), "uid-task-1", "uid-task-9")]);
    assert_eq!(transfer_problem(&free, &Arc::clone(free.find("task-1").unwrap()), &Actor::User), None);
}

/// task-1 with task-2 and task-3 under it, the second waiting on the first;
/// task-1 waits on task-4, task-2 on task-5, and task-6, in work, on both
/// task-1 and task-3.
fn tied_family() -> Board {
    let under = |child: &str| relation(RelationKind::ChildOf, child, "task-1");
    let working = Task { status: TaskStatus::InProgress, assignee: Some("impl-1".into()), updated: 5, ..task("task-6") };
    board(
        vec![task("task-1"), task("task-2"), task("task-3"), task("task-4"), task("task-5"), working],
        vec![
            under("task-2"),
            under("task-3"),
            blocks("task-2", "task-3"),
            blocks("task-4", "task-1"),
            blocks("task-5", "task-2"),
            blocks("task-1", "task-6"),
            blocks("task-3", "task-6"),
        ],
    )
}

#[test]
fn the_links_the_person_agreed_to_go_with_the_move_and_those_inside_stay() {
    let mut b = tied_family();
    let (blockers, dependants) = (vec![tie(None, "task-4"), tie(Some("task-2"), "task-5")], vec![tie(None, "task-6"), tie(Some("task-3"), "task-6")]);
    let linked = TaskRefusal::TransferLinked { blockers: blockers.clone(), dependants: dependants.clone() };
    assert_eq!(transfer_problem(&b, &Arc::clone(b.find("task-1").unwrap()), &Actor::User), Some(linked), "what the window shows");
    let moved = hand_agreed(&mut b, "task-1", blockers, dependants).unwrap();
    let waits = |id: &str| keys(&b.blockers_of(b.find(id).unwrap()));
    assert_eq!((moved.team_id.as_str(), waits("task-1"), waits("task-2"), waits("task-3")), ("team-2", vec![], vec![], vec!["task-2".to_string()]));
    assert!(lines(&moved).contains(&line(TaskField::BlockedBy, Some("task-4"), None)));
    assert!(lines(b.find("task-2").unwrap()).contains(&line(TaskField::BlockedBy, Some("task-5"), None)));
    // The one left waited on two that went: one entry, and it is as it was.
    let left = b.find("task-6").unwrap();
    assert_eq!((left.team_id.as_str(), left.status, left.assignee.as_deref(), left.updated), ("team-1", TaskStatus::InProgress, Some("impl-1"), 5));
    assert!(waits("task-6").is_empty());
    assert_eq!(left.log, [entry(AT, Actor::User.name(), TaskField::BlockedBy, Some("task-1,task-3".into()), None)]);
    assert!(b.find("task-4").unwrap().log.is_empty(), "a blocker left behind lost nothing");
}

#[test]
fn a_link_the_person_was_not_shown_refuses_the_whole_move() {
    let tasks = || vec![task("task-1"), task("task-2"), task("task-3"), task("task-4"), task("task-5")];
    let under = |child: &str| relation(RelationKind::ChildOf, child, "task-1");
    let family = |links: Vec<_>| board(tasks(), [vec![under("task-2"), under("task-3")], links].concat());
    let blocked = |member: Option<&str>, others: &[&str]| others.iter().map(|other| tie(member, other)).collect::<Vec<_>>();
    let cases = [
        // One agreed to, a second there: both are named.
        (vec![blocks("task-4", "task-1"), blocks("task-5", "task-1")], (blocked(None, &["task-4"]), vec![]), (blocked(None, &["task-4", "task-5"]), vec![])),
        // The same two the other way round.
        (vec![blocks("task-1", "task-4")], (blocked(None, &["task-4"]), vec![]), (vec![], blocked(None, &["task-4"]))),
        // The same one through another task under it.
        (vec![blocks("task-4", "task-3")], (blocked(Some("task-2"), &["task-4"]), vec![]), (blocked(Some("task-3"), &["task-4"]), vec![])),
    ];
    for (links, agreed, said) in cases {
        let mut b = family(links);
        let before = b.clone();
        assert_eq!(hand_agreed(&mut b, "task-1", agreed.0, agreed.1), Err(TaskRefusal::TransferLinked { blockers: said.0, dependants: said.1 }));
        assert_eq!(b, before);
    }
    // Agreed to more than there is: what is gone since is no matter.
    let mut b = family(vec![blocks("task-4", "task-1")]);
    assert!(hand_agreed(&mut b, "task-1", blocked(None, &["task-4", "task-5"]), blocked(Some("task-2"), &["task-4"])).is_ok());
}

#[test]
fn an_agent_s_agreement_counts_for_nothing() {
    let agreed = AgreedLinks { blockers: vec![tie(None, "task-2")], dependants: vec![] };
    let mut b = board(vec![task("task-1"), task("task-2")], vec![blocks("task-2", "task-1")]);
    let handed = |b: &mut Board| {
        let task = Arc::clone(b.find("task-1").unwrap());
        transfer_task(b, &task, &teams(), Some(&agreed), &lead(), AT)
    };
    assert_eq!(handed(&mut b), Err(TaskRefusal::TransferLinked { blockers: vec![tie(None, "task-2")], dependants: vec![] }));
    let mut free = board(vec![task("task-1"), task("task-2")], vec![]);
    assert!(handed(&mut free).is_ok());
}

/// Every kind of transfer there is: after it, each task the plan named stands
/// where it said, held by no one, and nothing else has moved.
#[test]
fn a_transfer_does_what_its_plan_said() {
    let held = |id: &str, status| Task { status, assignee: Some("impl-1".into()), ..task(id) };
    let mover = |id: &str, was, lands, holder: Option<&str>, stops| TransferMover { id: id.into(), was, lands, holder: holder.map(str::to_owned), stops };
    let all = || {
        board(
            vec![
                Task { assignee: Some("lead".into()), ..epic("task-1") },
                in_status("task-2", TaskStatus::Backlog),
                held("task-3", TaskStatus::Blocked),
                held("task-4", TaskStatus::InProgress),
                held("task-5", TaskStatus::Done),
                held("task-6", TaskStatus::Review),
            ],
            ["task-2", "task-3", "task-4", "task-5"].map(|id| relation(RelationKind::ChildOf, id, "task-1")).to_vec(),
        )
    };
    let whole = TransferPlan {
        movers: vec![
            mover("task-1", TaskStatus::Todo, TaskStatus::Todo, Some("lead"), false),
            mover("task-2", TaskStatus::Backlog, TaskStatus::Backlog, None, false),
            mover("task-3", TaskStatus::Blocked, TaskStatus::Todo, Some("impl-1"), true),
            mover("task-4", TaskStatus::InProgress, TaskStatus::Todo, Some("impl-1"), true),
            mover("task-5", TaskStatus::Done, TaskStatus::Done, Some("impl-1"), false),
        ],
        leaves_epic: None,
    };
    let under = TransferPlan { movers: vec![mover("task-4", TaskStatus::InProgress, TaskStatus::Todo, Some("impl-1"), true)], leaves_epic: Some("task-1".into()) };
    let alone = TransferPlan { movers: vec![mover("task-6", TaskStatus::Review, TaskStatus::Todo, Some("impl-1"), true)], leaves_epic: None };
    for (id, said) in [("task-1", whole), ("task-4", under), ("task-6", alone)] {
        let before = all();
        assert_eq!(transfer_plan(&before, before.find(id).unwrap()), said, "{id}");
        let mut after = all();
        hand(&mut after, id, &lead()).unwrap();
        for task in before.tasks() {
            let now = after.find(&task.id).unwrap();
            match said.movers.iter().find(|mover| mover.id == task.id) {
                Some(mover) => assert_eq!((now.team_id.as_str(), now.status, now.assignee.as_deref()), ("team-2", mover.lands, None), "{id}: {}", task.id),
                None => assert_eq!(now, task, "{id}: {} stays", task.id),
            }
            let epic_was = before.epic_of(task).map(|epic| epic.id.clone());
            let left = task.id == id && said.leaves_epic.is_some();
            assert_eq!(after.epic_of(now).map(|epic| epic.id.clone()), if left { None } else { epic_was }, "{id}: the epic of {}", task.id);
        }
    }
}
