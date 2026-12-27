//! The page's `transition.test.ts`, as far as making and copying a task go.

use std::sync::Arc;

use serde_json::{from_value, json};

use super::super::board::Board;
use super::super::model::{Actor, LogField, RelationKind, Task, TaskComment, TaskKind, TaskLogEntry, TaskPriority, TaskRelation, TaskStatus};
use super::super::support::{blocks, board, epic, impl1, in_status, keys, lead, relation, roster, stranger, task};
use super::super::text::{LABEL_MAX, TITLE_MAX};
use super::*;

const AT: i64 = 7_000;

fn make(board: &mut Board, input: NewTask, actor: &Actor) -> Result<Arc<Task>, TaskRefusal> {
    let roster = roster();
    let uid = format!("uid-new-{}", board.next_id());
    create_task(board, &input, actor, Context { roster: &roster, at: AT }, &uid)
}

fn titled(title: &str) -> NewTask {
    NewTask { team_id: Some("team-1".into()), title: title.into(), ..NewTask::default() }
}

fn words(words: &[&str]) -> Option<Vec<String>> {
    Some(words.iter().map(|word| word.to_string()).collect())
}

#[test]
fn a_task_takes_its_key_from_the_board_s_counter_and_moves_it_on() {
    let mut b = board(vec![], vec![]);
    let first = make(&mut b, titled("  Draft the skill "), &lead()).unwrap();
    assert_eq!((first.id.as_str(), first.title.as_str(), first.status, first.priority), ("task-1", "Draft the skill", TaskStatus::Todo, TaskPriority::Normal));
    assert_eq!((first.assignee.as_deref(), first.author.as_str(), first.created, first.updated), (None, "lead", AT, AT));
    assert_eq!(first.uid, "uid-new-1", "its own identity, drawn by the app");
    assert_eq!(b.next_id(), 2);
    assert!(Arc::ptr_eq(b.find("task-1").unwrap(), &first));
    let second = make(&mut b, titled("Next"), &Actor::User).unwrap();
    assert_eq!((second.id.as_str(), second.author.as_str()), ("task-2", "user"));
}

#[test]
fn omitting_assignment_uses_the_agents_team_and_requires_the_person_to_name_one() {
    let mut b = board(vec![], vec![]);
    let unnamed = NewTask { team_id: None, ..titled("Mine") };
    assert_eq!(make(&mut b, unnamed.clone(), &impl1()).unwrap().team_id.as_deref(), Some("team-1"));
    assert_eq!(make(&mut b, unnamed.clone(), &Actor::User), Err(TaskRefusal::NoTeamNamed));
    // A working role is limited to its own team.
    assert_eq!(make(&mut b, NewTask { team_id: Some("team-2".into()), ..unnamed }, &impl1()), Err(TaskRefusal::NotOnTeam));
}

#[test]
fn a_working_role_makes_a_task_for_itself_or_the_pool_at_the_default_priority_only() {
    let mut b = board(vec![], vec![]);
    assert!(make(&mut b, NewTask { assignee: Some("impl-1".into()), ..titled("x") }, &impl1()).is_ok());
    assert!(make(&mut b, titled("x"), &impl1()).is_ok());
    assert_eq!(make(&mut b, NewTask { assignee: Some("impl-2".into()), ..titled("x") }, &impl1()), Err(TaskRefusal::NotYoursToAssign { field: TaskField::Assignee }));
    assert_eq!(make(&mut b, NewTask { priority: Some(TaskPriority::High), ..titled("x") }, &impl1()), Err(TaskRefusal::NotYoursToAssign { field: TaskField::Priority }));
    assert!(make(&mut b, NewTask { assignee: Some("impl-2".into()), priority: Some(TaskPriority::High), ..titled("x") }, &lead()).is_ok());
}

#[test]
fn a_create_checks_the_team_the_roster_and_the_blockers_on_a_board_of_any_size() {
    let mut b = board(vec![], vec![]);
    let before = b.clone();
    assert_eq!(make(&mut b, titled("x"), &stranger()), Err(TaskRefusal::NotOnTeam));
    assert_eq!(make(&mut b, NewTask { assignee: Some("ghost".into()), ..titled("x") }, &lead()), Err(TaskRefusal::AssigneeNotOnTeam { assignee: "ghost".into() }));
    assert_eq!(make(&mut b, NewTask { blocked_by: words(&["task-4"]), ..titled("x") }, &lead()), Err(TaskRefusal::UnknownBlocker { ids: vec!["task-4".into()] }));
    assert_eq!(b, before, "a refused create leaves the board as it was");
    let mut big = board((1..=2001).map(|n| task(&format!("task-{n}"))).collect(), vec![]);
    assert_eq!(make(&mut big, titled("x"), &lead()).unwrap().id, "task-2002");
    let mut edge = Board::new((1 << 53) - 1, vec![], vec![]);
    assert_eq!(make(&mut edge, titled("x"), &lead()), Err(TaskRefusal::CounterExhausted));
    let mut last = Board::new((1 << 53) - 2, vec![], vec![]);
    assert!(make(&mut last, titled("x"), &lead()).is_ok(), "the last exact number is still handed out");
}

#[test]
fn a_task_is_made_in_todo_or_parked_in_the_backlog_and_nowhere_else() {
    let mut b = board(vec![], vec![]);
    assert_eq!(make(&mut b, NewTask { status: Some("backlog".into()), ..titled("Idea") }, &impl1()).unwrap().status, TaskStatus::Backlog);
    assert_eq!(make(&mut b, titled("Work"), &lead()).unwrap().status, TaskStatus::Todo);
    assert_eq!(
        make(&mut b, NewTask { status: Some("done".into()), ..titled("x") }, &lead()),
        Err(TaskRefusal::BadCreateStatus { status: "done".into(), allowed: vec![TaskStatus::Todo, TaskStatus::Backlog] })
    );
    assert_eq!(make(&mut b, titled("Line one\n  line two\r\n"), &lead()).unwrap().title, "Line one line two");
    assert!(matches!(make(&mut b, titled(&"x".repeat(TITLE_MAX + 1)), &lead()), Err(TaskRefusal::FieldCap { .. })));
}

#[test]
fn labels_are_taken_at_creation_by_the_change_s_rule() {
    let mut b = board(vec![], vec![]);
    assert_eq!(make(&mut b, NewTask { labels: words(&["Copy Edit", "ui", "ui"]), ..titled("x") }, &lead()).unwrap().labels, ["copy-edit", "ui"]);
    assert_eq!(make(&mut b, NewTask { labels: words(&["a b/c"]), ..titled("x") }, &lead()), Err(TaskRefusal::BadLabel { label: "a-b/c".into(), max: LABEL_MAX }));
    // A working role labels at creation only what it then holds.
    assert!(make(&mut b, NewTask { assignee: Some("impl-1".into()), labels: words(&["ui"]), ..titled("x") }, &impl1()).is_ok());
    assert_eq!(make(&mut b, NewTask { labels: words(&["ui"]), ..titled("x") }, &impl1()), Err(TaskRefusal::NotYoursToLabel { assignee: None }));
}

/// An epic, two tasks under it, a task under none, another team's epic, a
/// closed epic.
fn family() -> Board {
    board(
        vec![
            Task { status: TaskStatus::InProgress, ..epic("task-1") },
            task("task-2"),
            in_status("task-3", TaskStatus::Done),
            task("task-4"),
            Task { team_id: Some("team-2".into()), ..epic("task-5") },
            Task { status: TaskStatus::Done, ..epic("task-6") },
        ],
        vec![relation(RelationKind::ChildOf, "task-2", "task-1"), relation(RelationKind::ChildOf, "task-3", "task-1")],
    )
}

#[test]
fn a_member_can_make_nested_tasks_under_its_teams_open_work() {
    let mut b = family();
    assert_eq!(make(&mut b, NewTask { kind: Some("epic".into()), ..titled("Plan") }, &impl1()).unwrap().kind, TaskKind::Task, "an epic asked for is a task as any other");
    let under = make(&mut b, NewTask { parent: Some("task-1".into()), ..titled("Step") }, &impl1()).unwrap();
    assert_eq!(under.kind, TaskKind::Task);
    assert_eq!(b.epic_of(&under).map(|epic| epic.id.as_str()), Some("task-1"));
    assert!(b.relations().contains(&TaskRelation { from: under.uid.clone(), at: AT, by: Some("impl-1".into()), by_team_id: Some("team-1".into()), ..relation(RelationKind::ChildOf, "x", "task-1") }));
    let part = NewTask { kind: Some("epic".into()), parent: Some(under.id.clone()), ..titled("Part") };
    let deeper = make(&mut b, part, &impl1()).unwrap();
    assert_eq!(keys(&b.parents_of(&deeper)), [under.id.as_str(), "task-1"]);
    let before = b.clone();
    assert_eq!(
        make(&mut b, NewTask { kind: Some("story".into()), ..titled("x") }, &lead()),
        Err(TaskRefusal::BadCreateKind { value: "story".into(), allowed: vec![TaskKind::Task, TaskKind::Epic] })
    );
    assert_eq!(make(&mut b, NewTask { parent: Some("task-6".into()), ..titled("x") }, &lead()), Err(TaskRefusal::ClosedEpic { id: "task-6".into() }));
    assert_eq!(b, before);
}

#[test]
fn planning_a_project_parent_does_not_expand_delegation_or_copy_rights() {
    let parent = Task { team_id: None, ..task("task-1") };
    let mut b = board(vec![parent], vec![]);
    let own = NewTask { parent: Some("task-1".into()), ..titled("Kernel") };
    assert_eq!(make(&mut b, own.clone(), &impl1()), Err(TaskRefusal::CrossTeamEpic { id: "task-1".into() }));
    let foreign = NewTask { team_id: Some("team-2".into()), ..own.clone() };
    assert_eq!(make(&mut b, foreign, &lead()), Err(TaskRefusal::NotOnTeam));
    let child = make(&mut b, own, &lead()).unwrap();
    assert_eq!(b.epic_of(&child).unwrap().id, "task-1");
    assert_eq!(copy_plan(&b, &child, &lead()).leaves_epic.as_deref(), Some("task-1"));
    let source = Arc::clone(b.find("task-1").unwrap());
    let ctx = Context { roster: &roster(), at: AT };
    assert!(matches!(duplicate_task(&mut b, &source, &lead(), ctx, "uid-copy"), Err(TaskRefusal::NotOnTeam)));
}

#[test]
fn a_manager_can_make_unassigned_work_under_its_own_parent_with_a_foreign_blocker() {
    let mut b = family();
    let input = NewTask {
        title: "Verify both builds".into(),
        assignment: Some(InitialAssignment::None),
        parent: Some("task-1".into()),
        blocked_by: words(&["task-5"]),
        ..NewTask::default()
    };
    let before = b.clone();
    assert_eq!(make(&mut b, input.clone(), &impl1()), Err(TaskRefusal::NotYoursToAssign { field: TaskField::Team }));
    let foreign = NewTask { parent: Some("task-5".into()), blocked_by: None, ..input.clone() };
    assert_eq!(make(&mut b, foreign, &lead()), Err(TaskRefusal::CrossTeamEpic { id: "task-5".into() }));
    let named_team = NewTask { team_id: Some("team-1".into()), ..input.clone() };
    assert_eq!(make(&mut b, named_team, &lead()), Err(TaskRefusal::NotYoursToAssign { field: TaskField::Team }));
    let named_role = NewTask { assignee: Some("impl-1".into()), ..input.clone() };
    assert_eq!(make(&mut b, named_role, &lead()), Err(TaskRefusal::NoTeamNamed));
    assert_eq!(b, before);
    let made = make(&mut b, input, &lead()).unwrap();
    assert_eq!((made.team_id.as_deref(), made.assignee.as_deref(), made.assignment_v), (None, None, 0));
    assert_eq!(made.author_team_id.as_deref(), Some("team-1"));
    assert_eq!(keys(&b.parents_of(&made)), ["task-1"]);
    assert_eq!(keys(&b.blockers_of(&made)), ["task-5"]);
}

#[test]
fn a_task_made_under_an_epic_waits_on_nothing_its_epic_waits_on() {
    // task-3 waits on the epic task-1: a task under the epic waiting on task-3 would loop.
    let mut b = board(vec![epic("task-1"), task("task-2"), task("task-3")], vec![relation(RelationKind::ChildOf, "task-2", "task-1"), blocks("task-1", "task-3")]);
    assert_eq!(
        make(&mut b, NewTask { parent: Some("task-1".into()), blocked_by: words(&["task-3"]), ..titled("x") }, &lead()),
        Err(TaskRefusal::CyclicEpic { id: "task-1".into(), ids: vec!["task-3".into()] })
    );
    let made = make(&mut b, NewTask { parent: Some(" task-1 ".into()), blocked_by: words(&["task-2"]), ..titled("x") }, &lead()).unwrap();
    assert_eq!(keys(&b.blockers_of(&made)), ["task-2"]);
    assert_eq!(b.epic_of(&made).map(|epic| epic.id.as_str()), Some("task-1"));
}

#[test]
fn a_new_task_is_offered_as_blockers_exactly_what_the_create_would_take() {
    use super::super::blockers::new_task_blockers;
    // task-3 waits on the epic task-1, and task-4 on task-3; task-2 is under
    // it. task-5 is over, task-6 another team's, the epic task-7 closed.
    let b = board(
        vec![
            epic("task-1"),
            task("task-2"),
            task("task-3"),
            task("task-4"),
            in_status("task-5", TaskStatus::Done),
            Task { team_id: Some("team-2".into()), ..task("task-6") },
            Task { status: TaskStatus::Done, ..epic("task-7") },
        ],
        vec![relation(RelationKind::ChildOf, "task-2", "task-1"), blocks("task-1", "task-3"), blocks("task-3", "task-4")],
    );
    let offered = |epic: Option<&str>| keys(&new_task_blockers(&b, epic));
    assert_eq!(offered(None), ["task-1", "task-2", "task-3", "task-4", "task-6"]);
    assert_eq!(offered(Some("task-1")), ["task-2", "task-6"], "neither the epic nor what waits on it");
    assert_eq!(offered(Some("task-7")), Vec::<String>::new(), "a closed epic takes no new task, whatever it waits on");
    // Both ways, by the create itself.
    for parent in [None, Some("task-1"), Some("task-7")] {
        let taken = |id: &str| make(&mut b.clone(), NewTask { parent: parent.map(String::from), blocked_by: words(&[id]), ..titled("x") }, &Actor::User).is_ok();
        let open: Vec<String> = b.tasks().iter().filter(|task| task.status.is_open()).map(|task| task.id.clone()).collect();
        let accepted: Vec<String> = open.into_iter().filter(|id| taken(id)).collect();
        assert_eq!(offered(parent), accepted, "under {parent:?}");
    }
}

#[test]
fn a_brief_over_its_cap_is_refused_at_creation_too() {
    let mut b = board(vec![], vec![]);
    let long = NewTask { body: Some("x".repeat(super::super::text::BODY_MAX + 1)), ..titled("x") };
    assert!(matches!(make(&mut b, long, &lead()), Err(TaskRefusal::FieldCap { field: super::super::refusal::CappedField::Body, .. })));
    assert_eq!(b, board(vec![], vec![]));
}

#[test]
fn of_two_faults_the_one_the_page_checks_first_is_named_and_the_board_is_left_as_it_was() {
    let mut b = board(vec![task("task-1")], vec![]);
    let before = b.clone();
    // Blockers are checked before the status, the status before the labels.
    let both = NewTask { blocked_by: words(&["task-9"]), status: Some("done".into()), labels: words(&["a/b"]), ..titled("x") };
    assert_eq!(make(&mut b, both, &lead()), Err(TaskRefusal::UnknownBlocker { ids: vec!["task-9".into()] }));
    let later = NewTask { status: Some("done".into()), labels: words(&["a/b"]), ..titled("x") };
    assert!(matches!(make(&mut b, later, &lead()), Err(TaskRefusal::BadCreateStatus { .. })));
    assert_eq!(b, before);
}

#[test]
fn keys_and_an_epic_are_trimmed_as_the_page_trims_them() {
    let mut b = board(vec![epic("task-1"), task("task-2")], vec![]);
    // U+FEFF is a space to JavaScript, U+0085 is not.
    let made = make(&mut b, NewTask { parent: Some("\u{feff}task-1".into()), blocked_by: words(&["\u{feff}task-2"]), ..titled("x") }, &lead()).unwrap();
    assert_eq!(b.epic_of(&made).map(|epic| epic.id.as_str()), Some("task-1"));
    assert_eq!(keys(&b.blockers_of(&made)), ["task-2"]);
    assert_eq!(make(&mut b, NewTask { parent: Some("\u{85}task-1".into()), ..titled("x") }, &lead()), Err(TaskRefusal::UnknownEpic { id: "\u{85}task-1".into() }));
    assert_eq!(make(&mut b, NewTask { blocked_by: words(&["\u{85}task-2"]), ..titled("x") }, &lead()), Err(TaskRefusal::UnknownBlocker { ids: vec!["\u{85}task-2".into()] }));
}

#[test]
fn a_new_task_is_spelled_as_the_page_sends_it() {
    let read: NewTask = from_value(json!({ "teamId": "team-1", "title": "x", "blockedBy": ["task-1"], "status": "backlog", "assignee": null })).unwrap();
    assert_eq!(read, NewTask { blocked_by: words(&["task-1"]), status: Some("backlog".into()), ..titled("x") });
}

/// A task in review, held, labelled, waiting on an open and a done blocker,
/// with a thread and a log.
fn source_board() -> Board {
    let source = Task {
        title: "Draft the copy".into(),
        body: "the brief".into(),
        priority: TaskPriority::High,
        assignee: Some("impl-1".into()),
        status: TaskStatus::Review,
        labels: vec!["copy".into(), "ui".into()],
        artifacts: vec!["kd-a".into()],
        comments: vec![TaskComment { author_team_id: None, n: 1, at: 1, from: "lead".into(), body: "go".into() }],
        log: vec![TaskLogEntry { author_team_id: None, system: false, at: 1, from: "lead".into(), field: LogField::Field(TaskField::Status), was: Some("todo".into()), now: Some("in-progress".into()) }],
        ..task("task-1")
    };
    board(vec![source, in_status("task-2", TaskStatus::InProgress), in_status("task-3", TaskStatus::Done)], vec![blocks("task-2", "task-1"), blocks("task-3", "task-1")])
}

fn copy(board: &mut Board, id: &str, actor: &Actor, uid: &str) -> Copied {
    let source = Arc::clone(board.find(id).unwrap());
    let roster = roster();
    duplicate_task(board, &source, actor, Context { roster: &roster, at: 9_000 }, uid).expect("copied")
}

#[test]
fn a_copy_is_the_work_and_none_of_its_history_held_by_no_one_in_todo() {
    let mut b = source_board();
    let before = Arc::clone(b.find("task-1").unwrap());
    let made = copy(&mut b, "task-1", &lead(), "uid-copy");
    let c = &made.copy;
    assert_eq!((c.title.as_str(), c.body.as_str(), c.priority, c.assignee.as_deref(), c.status), ("Draft the copy", "the brief", TaskPriority::High, None, TaskStatus::Todo));
    assert_eq!((c.labels.clone(), c.artifacts.clone(), c.comments.len(), c.team_id.as_deref().unwrap()), (vec!["copy".into(), "ui".into()], vec!["kd-a".into()], 0, "team-1"));
    assert_eq!(c.id, "task-4");
    // Only the blockers that still hold: a done one holds nothing.
    assert_eq!(keys(&b.blockers_of(c)), ["task-2"]);
    assert!(b.relations().contains(&TaskRelation { by_team_id: Some("team-1".into()), kind: RelationTag::Known(RelationKind::CopiedFrom), from: "uid-copy".into(), to: "uid-task-1".into(), at: 9_000, by: Some("lead".into()) }));
    assert_eq!(b.copied_from(c), Some(super::super::relations::Source::Task(&made.source)));
    assert_eq!(keys(&b.copies_of(&made.source)), ["task-4"]);
    // Each end says so: the copy where it came from, the source where it went.
    assert_eq!(c.log, [entry(9_000, &lead(), LogLink::CopiedFrom, None, Some("task-1".into()))]);
    assert_eq!(made.source.log.last(), Some(&entry(9_000, &lead(), LogLink::CopiedTo, None, Some("task-4".into()))));
    assert!(Arc::ptr_eq(b.find("task-1").unwrap(), &made.source));
    assert_eq!(made.source.updated, before.updated, "nearly a read: an old task is not lifted");
    assert!(made.not_carried.is_empty());
}

#[test]
fn a_copy_of_a_copy_keeps_the_title_and_links_to_the_copy_it_was_made_from() {
    let mut b = source_board();
    let long = Task { title: "x".repeat(TITLE_MAX), ..Task::clone(b.find("task-1").unwrap()) };
    b.replace_task(Arc::new(long));
    let first = copy(&mut b, "task-1", &lead(), "uid-first");
    let second = copy(&mut b, &first.copy.id, &lead(), "uid-second");
    assert_eq!(second.copy.title, "x".repeat(TITLE_MAX));
    assert_eq!(b.copied_from(&second.copy).map(|source| matches!(source, super::super::relations::Source::Task(task) if task.id == first.copy.id)), Some(true));
}

#[test]
fn the_copy_of_a_parked_task_is_parked() {
    let mut b = source_board();
    let parked = Task { status: TaskStatus::Backlog, ..Task::clone(b.find("task-1").unwrap()) };
    b.replace_task(Arc::new(parked));
    assert_eq!(copy(&mut b, "task-1", &lead(), "uid-copy").copy.status, TaskStatus::Backlog);
}

/// The plan says where a copy would stand, and a copy stands there: from
/// every status, under an open epic, a closed one or none.
#[test]
fn a_copy_stands_where_its_plan_says_it_would() {
    let under = vec![relation(RelationKind::ChildOf, "task-2", "task-1")];
    for status in TaskStatus::ALL {
        let lands = if status == TaskStatus::Backlog { TaskStatus::Backlog } else { TaskStatus::Todo };
        for (epic_status, links) in [(TaskStatus::Backlog, under.clone()), (TaskStatus::Done, under.clone()), (TaskStatus::Todo, vec![])] {
            let mut b = board(vec![Task { status: epic_status, ..epic("task-1") }, in_status("task-2", status)], links.clone());
            let plan = copy_plan(&b, b.find("task-2").unwrap(), &lead());
            let its = (!links.is_empty()).then(|| "task-1".to_string());
            let (kept, left) = if epic_status.is_open() { (its, None) } else { (None, its) };
            assert_eq!(plan, CopyPlan { lands, epic: kept, leaves_epic: left }, "{status:?} under {epic_status:?}");
            let made = copy(&mut b, "task-2", &lead(), "uid-copy");
            assert_eq!((made.copy.status, b.epic_of(&made.copy).map(|epic| epic.id.clone())), (plan.lands, plan.epic), "{status:?} under {epic_status:?}");
        }
    }
}

#[test]
fn a_working_role_s_copy_keeps_within_what_it_may_set_and_says_what_it_left() {
    let mut b = source_board();
    let made = copy(&mut b, "task-1", &impl1(), "uid-copy");
    assert_eq!((made.copy.priority, made.copy.labels.len()), (TaskPriority::Normal, 0));
    assert_eq!(
        made.not_carried,
        [NotCarried { field: NotCarriedField::Priority, was: "high".into() }, NotCarried { field: NotCarriedField::Labels, was: "copy,ui".into() }]
    );
}

#[test]
fn a_parent_is_copied_with_no_tasks_and_a_task_into_its_open_parent_a_closed_one_left_behind_and_said() {
    let mut b = family();
    let epic_copy = copy(&mut b, "task-1", &lead(), "uid-epic-copy");
    assert_eq!(epic_copy.copy.kind, TaskKind::Task, "of a stored epic too");
    assert!(b.tasks_of_epic(&epic_copy.copy).is_empty());
    let work_copy = copy(&mut b, "task-2", &impl1(), "uid-work-copy");
    assert_eq!(b.epic_of(&work_copy.copy).map(|epic| epic.id.as_str()), Some("task-1"));
    assert!(work_copy.not_carried.is_empty());
    let mut delegated = board(vec![Task { team_id: Some("team-2".into()), ..epic("task-1") }, task("task-2")], vec![relation(RelationKind::ChildOf, "task-2", "task-1")]);
    let separate = copy(&mut delegated, "task-2", &lead(), "uid-separate");
    assert!(delegated.epic_of(&separate.copy).is_none());
    assert_eq!(separate.not_carried, [NotCarried { field: NotCarriedField::Parent, was: "task-1".into() }]);
    assert_eq!(keys(&delegated.tasks_of_epic(delegated.find("task-1").unwrap())), ["task-2"]);
    let mut closed = board(vec![Task { status: TaskStatus::Done, ..epic("task-1") }, in_status("task-2", TaskStatus::Done)], vec![relation(RelationKind::ChildOf, "task-2", "task-1")]);
    let left = copy(&mut closed, "task-2", &lead(), "uid-left");
    assert_eq!(closed.epic_of(&left.copy), None);
    assert_eq!(left.not_carried, [NotCarried { field: NotCarriedField::Parent, was: "task-1".into() }]);
}
