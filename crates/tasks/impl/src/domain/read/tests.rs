use serde_json::to_value;

use super::super::model::{RelationKind, RelationTag, TaskField};
use super::super::support::{blocks, board, epic, impl1, in_status, lead, link, peer1, relation, roster, stranger, task};
use super::super::transfer::assign;
use super::*;

fn comment(n: u64, at: i64) -> TaskComment {
    TaskComment { author_team_id: None, n, at, from: "lead".into(), body: format!("comment {n}") }
}

fn entry(at: i64, field: TaskField) -> TaskLogEntry {
    TaskLogEntry { author_team_id: None, system: false, at, from: "lead".into(), field: LogField::Field(field), was: None, now: None }
}

fn another_team(id: &str) -> Task {
    Task { team_id: Some("team-2".into()), ..task(id) }
}

fn any() -> Filters {
    Filters::default()
}

#[test]
fn a_task_is_read_by_key_across_the_project() {
    let b = board(vec![task("task-1"), another_team("task-2")], vec![]);
    assert_eq!(visible(&b, "task-1").map(|task| task.id.as_str()), Ok("task-1"));
    assert_eq!(visible(&b, "task-9").unwrap_err(), ReadRefusal::UnknownTask { id: "task-9".into() });
    assert!(visible(&b, "task-2").is_ok());
}

#[test]
fn a_row_shows_a_task_s_standing_and_says_what_only_some_tasks_have_only_where_they_have_it() {
    let busy = Task {
        assignee: Some("impl-1".into()),
        body: "the brief".into(),
        labels: vec!["ui".into()],
        artifacts: vec!["a".into(), "b".into()],
        comments: vec![comment(1, 2_000)],
        ..task("task-2")
    };
    let b = board(
        vec![epic("task-1"), busy, in_status("task-3", TaskStatus::Done), task("task-4")],
        vec![relation(RelationKind::ChildOf, "task-2", "task-1"), relation(RelationKind::ChildOf, "task-3", "task-1"), blocks("task-4", "task-2")],
    );
    let work = row(&b, &impl1(), b.find("task-2").unwrap());
    assert_eq!((work.subtasks, work.parent.as_deref()), (None, Some("task-1")));
    assert_eq!((work.blocked_by.as_slice(), work.issuable, work.artifacts), (["task-4".to_string()].as_slice(), false, 2));
    assert_eq!((work.assignee.as_deref(), work.labels.as_slice()), (Some("impl-1"), ["ui".to_string()].as_slice()));
    assert_eq!(work.more, More { comments: 1, history: 0, brief_versions: 0 });
    let wire = to_value(&work).unwrap();
    for hidden in ["uid", "body", "comments", "kind", "subtasks"] {
        assert!(wire.get(hidden).is_none(), "{hidden} is not a work task's row's");
    }
    let whole = row(&b, &impl1(), b.find("task-1").unwrap());
    assert_eq!(whole.subtasks, Some(EpicProgress { done: 1, open: 1, cancelled: 0 }));
    assert!(to_value(&whole).unwrap().get("parent").is_none(), "under none, it names none");
}

#[test]
fn a_task_is_issuable_to_whoever_may_start_it_now() {
    let held = |id: &str, by: &str| Task { assignee: Some(by.into()), ..task(id) };
    let b = board(vec![held("task-1", "impl-1"), held("task-2", "impl-2"), task("task-3"), task("task-4"), in_status("task-5", TaskStatus::Backlog)], vec![blocks("task-3", "task-4")]);
    let issuable = |actor: &Actor| b.tasks().iter().filter(|task| row(&b, actor, task).issuable).map(|task| task.id.as_str()).collect::<Vec<_>>();
    assert_eq!(issuable(&impl1()), ["task-1", "task-3"], "its own and the pool's, never another's");
    assert_eq!(issuable(&lead()), ["task-1", "task-2", "task-3"], "whoever runs the board starts any that is ready");
    for actor in [impl1(), lead()] {
        for task in b.tasks() {
            assert_eq!(full(&b, &actor, task).issuable, row(&b, &actor, task).issuable, "a task whole says the same");
        }
    }
}

#[test]
fn a_task_whole_shows_its_thread_only_while_it_is_open_and_never_its_uid() {
    let open = Task {
        body: "new".into(),
        body_v: 2,
        briefs: vec![TaskBrief { v: 1, body: "old".into() }],
        comments: vec![comment(1, 2_000)],
        log: vec![entry(2_000, TaskField::Body)],
        ..task("task-2")
    };
    let b = board(
        vec![
            Task { title: "The epic".into(), ..epic("task-1") },
            open,
            in_status("task-3", TaskStatus::Done),
            Task { comments: vec![comment(1, 2_000)], ..in_status("task-4", TaskStatus::Done) },
            task("task-5"),
        ],
        vec![
            relation(RelationKind::ChildOf, "task-2", "task-1"),
            blocks("task-3", "task-2"),
            blocks("task-2", "task-5"),
            relation(RelationKind::CopiedFrom, "task-5", "task-2"),
            link(RelationTag::Known(RelationKind::CopiedFrom), "uid-task-4", "uid-gone"),
        ],
    );
    let whole = full(&b, &impl1(), b.find("task-2").unwrap());
    assert_eq!(whole.parent, Some(Parent { id: "task-1".into(), title: "The epic".into() }));
    assert_eq!(whole.blockers, [Blocker { id: "task-3".into(), status: TaskStatus::Done }]);
    assert_eq!(whole.blocked_by, ["task-3"]);
    assert!(whole.issuable, "its one blocker is done");
    assert_eq!((whole.unblocks.as_slice(), whole.copies.as_slice(), &whole.copied_from), (["task-5".to_string()].as_slice(), ["task-5".to_string()].as_slice(), &None));
    assert_eq!(whole.comments.as_ref().map(Vec::len), Some(1), "open: its thread is there");
    assert_eq!(whole.more, More { comments: 1, history: 1, brief_versions: 1 });
    let wire = to_value(&whole).unwrap();
    for hidden in ["uid", "kind", "log", "briefs", "subtasks", "waitingParent"] {
        assert!(wire.get(hidden).is_none(), "{hidden} is not a task whole's");
    }
    assert_eq!((wire["body"].as_str(), wire["bodyV"].as_u64()), (Some("new"), Some(2)));
    let closed = full(&b, &impl1(), b.find("task-4").unwrap());
    assert_eq!(closed.comments, None, "a closed task's thread is its past's");
    assert!(to_value(&closed).unwrap().get("comments").is_none());
    assert_eq!(closed.copied_from, Some(CopySource::Gone));
    assert_eq!(full(&b, &impl1(), b.find("task-5").unwrap()).copied_from, Some(CopySource::Task { id: "task-2".into() }));
    assert_eq!(full(&b, &impl1(), b.find("task-1").unwrap()).subtasks, Some(EpicProgress { done: 0, open: 1, cancelled: 0 }));
}

/// It says why it is not issuable though nothing blocks it itself. What goes
/// on, or is closed, is held by no parent.
#[test]
fn a_task_whole_names_the_parent_that_holds_it_and_what_that_one_waits_on() {
    let held_by = |work: TaskStatus| {
        let b = board(vec![task("task-1"), task("task-2"), in_status("task-3", work)], vec![blocks("task-1", "task-2"), relation(RelationKind::ChildOf, "task-3", "task-2")]);
        full(&b, &impl1(), b.find("task-3").unwrap()).waiting_parent
    };
    let waits = Some(WaitingParent { id: "task-2".into(), blockers: vec!["task-1".into()] });
    for held in [TaskStatus::Backlog, TaskStatus::Todo, TaskStatus::Blocked] {
        assert_eq!(held_by(held), waits, "{held:?}");
    }
    for free in [TaskStatus::InProgress, TaskStatus::Review, TaskStatus::Done, TaskStatus::Cancelled] {
        assert_eq!(held_by(free), None, "{free:?}");
    }
}

/// The word an agent writes for nobody is the one a list's holder of nobody
/// goes by on the wire: the page maps the one onto the other.
#[test]
fn the_pool_is_named_by_one_word() {
    assert_eq!(serde_json::from_value::<Holder>(serde_json::json!({ "kind": crate::domain::model::POOL })).unwrap(), Holder::Pool);
}

#[test]
fn a_list_holds_the_team_s_tasks_to_every_filter_given() {
    let held = Task { assignee: Some("impl-1".into()), priority: TaskPriority::High, labels: vec!["copy-edit".into()], ..task("task-2") };
    let b = board(vec![epic("task-1"), held, in_status("task-3", TaskStatus::Done), another_team("task-4")], vec![relation(RelationKind::ChildOf, "task-2", "task-1")]);
    let ids = |filters: Filters| list(&b, &impl1(), &roster(), "team-1", &filters, Scope::Team).unwrap().into_iter().map(|row| row.id).collect::<Vec<_>>();
    assert_eq!(ids(any()), ["task-1", "task-2", "task-3"], "its team's, in board order");
    assert_eq!(ids(Filters { statuses: Some(vec![TaskStatus::Done]), ..any() }), ["task-3"]);
    assert_eq!(ids(Filters { assignee: Some(Holder::Role("impl-1".into())), ..any() }), ["task-2"]);
    assert_eq!(ids(Filters { assignee: Some(Holder::Pool), ..any() }), ["task-1", "task-3"]);
    assert_eq!(ids(Filters { priority: Some(TaskPriority::High), ..any() }), ["task-2"]);
    assert_eq!(ids(Filters { label: Some(" Copy Edit".into()), ..any() }), ["task-2"], "a label is matched as the board keeps it");
    assert_eq!(ids(Filters { kind: Some(TaskKind::Epic), ..any() }), ["task-1"]);
    let nested = board(vec![epic("task-1"), task("task-2"), task("task-3"), task("task-4")], vec![relation(RelationKind::ChildOf, "task-3", "task-2"), relation(RelationKind::ChildOf, "task-4", "task-3")]);
    let of_kind = |kind| list(&nested, &impl1(), &roster(), "team-1", &Filters { kind: Some(kind), ..any() }, Scope::Team).unwrap().into_iter().map(|row| row.id).collect::<Vec<_>>();
    let middle = row(&nested, &impl1(), nested.find("task-3").unwrap());
    assert_eq!(middle.subtasks, Some(EpicProgress { done: 0, open: 1, cancelled: 0 }));
    assert_eq!((of_kind(TaskKind::Epic), of_kind(TaskKind::Task)), (vec!["task-2".into(), "task-3".into()], vec!["task-1".into(), "task-4".into()]), "an epic has subtasks, whatever it was stored as");
    assert_eq!(ids(Filters { parent: Some(Under::Epic("task-1".into())), ..any() }), ["task-2"]);
    assert_eq!(ids(Filters { parent: Some(Under::NoEpic), ..any() }), ["task-1", "task-3"]);
    assert_eq!(ids(Filters { statuses: Some(vec![TaskStatus::Todo]), assignee: Some(Holder::Pool), ..any() }), ["task-1"], "every filter at once");
    assert_eq!(list(&b, &impl1(), &roster(), "team-1", &Filters { label: Some(" _ ".into()), ..any() }, Scope::Team), Err(ReadRefusal::NotALabel { label: " _ ".into() }));
    assert_eq!(list(&b, &stranger(), &roster(), "team-1", &any(), Scope::Team), Err(TaskRefusal::NotOnTeam.into()));
    assert_eq!(list(&b, &Actor::User, &roster(), "team-2", &any(), Scope::Team).unwrap().len(), 1, "the person names the team");
}

#[test]
fn the_project_list_includes_unassigned_work_but_a_role_names_only_the_callers_team() {
    let own = Task { assignee: Some("impl-1".into()), ..task("task-1") };
    let other = Task { assignee: Some("impl-1".into()), ..another_team("task-2") };
    let unassigned = Task { team_id: None, assignment_v: 3, ..task("task-3") };
    let b = board(vec![own, other, unassigned], vec![]);
    let project = |assignee| list(&b, &impl1(), &roster(), "team-1", &Filters { assignee, ..any() }, Scope::Project).unwrap();
    let rows = project(None);
    assert_eq!(rows.iter().map(|row| row.issuable).collect::<Vec<_>>(), [true, false, false]);
    assert_eq!(project(Some(Holder::Role("impl-1".into()))), rows[..1]);
    let whole = full(&b, &impl1(), b.find("task-3").unwrap());
    for wire in [to_value(&rows[2]).unwrap(), to_value(&whole).unwrap()] {
        assert_eq!(wire.get("teamId"), Some(&serde_json::Value::Null));
        assert!(wire.get("assignmentV").is_none());
        assert_eq!(wire["authorTeamId"], "team-1");
    }
}

#[test]
fn a_filter_naming_what_is_not_there_is_refused_not_answered_empty() {
    let left = Task { assignee: Some("impl-7".into()), ..in_status("task-2", TaskStatus::Done) };
    let theirs = Task { assignee: Some("impl-8".into()), ..another_team("task-4") };
    let b = board(vec![epic("task-1"), left, task("task-3"), theirs], vec![]);
    let asked = |filters: Filters| list(&b, &impl1(), &roster(), "team-1", &filters, Scope::Team).map(|rows| rows.into_iter().map(|row| row.id).collect::<Vec<_>>());
    let by = |role: &str| asked(Filters { assignee: Some(Holder::Role(role.into())), ..any() });
    assert_eq!(by("impl-2"), Ok(vec![]), "on the roster, holding nothing");
    assert_eq!(by("impl-7"), Ok(vec!["task-2".into()]), "gone from the team, its task still read");
    assert_eq!(by("impl-9"), Err(ReadRefusal::UnknownRole { role: "impl-9".into() }));
    assert_eq!(by("impl-8"), Err(ReadRefusal::UnknownRole { role: "impl-8".into() }), "another team's holder is not this one's");
    let under = |id: &str| asked(Filters { parent: Some(Under::Epic(id.into())), ..any() });
    assert_eq!(under("task-1"), Ok(vec![]), "nothing under it");
    assert_eq!(under("task-3"), Ok(vec![]), "whatever kind it is");
    assert_eq!(under("task-9"), Err(ReadRefusal::UnknownTask { id: "task-9".into() }));
    assert_eq!(under("task-4"), Ok(vec![]), "a parent can be on another team");
    let searched = hits(&b, &impl1(), &roster(), "team-1", &Filters { assignee: Some(Holder::Role("impl-9".into())), ..any() }, &[], 5);
    assert_eq!(searched, Err(ReadRefusal::UnknownRole { role: "impl-9".into() }), "a search is held to the same");
}

#[test]
fn a_brief_counts_the_open_work_in_ladder_order_and_lists_what_waits_on_a_decision() {
    let b = board(
        vec![
            in_status("task-1", TaskStatus::Blocked),
            Task { priority: TaskPriority::High, ..in_status("task-2", TaskStatus::Review) },
            in_status("task-3", TaskStatus::Done),
            task("task-4"),
            Task { team_id: Some("team-2".into()), ..in_status("task-5", TaskStatus::Review) },
        ],
        vec![],
    );
    let told = brief(&b, &lead(), "team-1").unwrap();
    assert_eq!(serde_json::to_string(&told.board).unwrap(), r#"{"backlog":0,"todo":1,"in-progress":0,"blocked":1,"review":1}"#);
    assert_eq!(told.waiting_on_you.iter().map(|row| row.id.as_str()).collect::<Vec<_>>(), ["task-2", "task-1"], "most urgent first");
    assert!(brief(&b, &peer1(), "team-1").is_ok(), "a peer whose role runs the board");
    assert!(brief(&b, &Actor::User, "team-1").is_ok());
    assert_eq!(brief(&b, &impl1(), "team-1"), Err(ReadRefusal::ManagesNoBoard));
    assert_eq!(brief(&b, &stranger(), "team-1"), Err(TaskRefusal::NotOnTeam.into()), "the team is asked first");
}

#[test]
fn a_brief_names_the_labels_the_team_uses_most_with_how_many_tasks_carry_each() {
    let labelled = |id: &str, labels: &[&str]| Task { labels: labels.iter().map(|label| label.to_string()).collect(), ..task(id) };
    let told = |tasks: Vec<Task>| brief(&board(tasks, vec![]), &lead(), "team-1").unwrap().labels.into_iter().map(|label| (label.label, label.count)).collect::<Vec<_>>();
    let closed = Task { status: TaskStatus::Done, ..labelled("task-2", &["ui"]) };
    let theirs = Task { team_id: Some("team-2".into()), ..labelled("task-3", &["theirs"]) };
    assert_eq!(told(vec![labelled("task-1", &["docs", "ui"]), closed, theirs]), [("ui".to_string(), 2), ("docs".to_string(), 1)], "closed work counted, another team's not");
    let many = (0..50).map(|n| labelled(&format!("task-{n}"), &[&format!("label-{n:02}")])).collect();
    let told = told(many);
    assert_eq!((told.len(), told[39].0.as_str()), (40, "label-39"), "no more than the cap, the first of them");
}

#[test]
fn a_task_s_past_is_read_one_part_at_a_time_and_its_log_by_a_field() {
    let past = Task {
        log: vec![entry(1, TaskField::Status), entry(2, TaskField::Title), entry(3, TaskField::Status)],
        comments: vec![comment(1, 2_000)],
        briefs: vec![TaskBrief { v: 1, body: "old".into() }],
        body_v: 2,
        ..in_status("task-1", TaskStatus::Done)
    };
    let b = board(vec![past, another_team("task-2")], vec![]);
    let read = |past: Past| history(&b, "task-1", past).unwrap();
    let TaskPast::Log { log, .. } = read(Past::Log { field: Some("status".into()) }) else { panic!("a log") };
    assert_eq!(log.iter().map(|entry| entry.at).collect::<Vec<_>>(), [1, 3]);
    let TaskPast::Log { log, .. } = read(Past::Log { field: Some("copiedFrom".into()) }) else { panic!("a log") };
    assert!(log.is_empty(), "a link is a log's field too");
    assert_eq!(
        history(&b, "task-1", Past::Log { field: Some("colour".into()) }),
        Err(ReadRefusal::UnknownField { field: "colour".into() }),
        "a field no log could hold is refused, not answered empty"
    );
    let TaskPast::Log { log, more, .. } = read(Past::Log { field: None }) else { panic!("a log") };
    assert_eq!((log.len(), more), (3, More { comments: 1, history: 3, brief_versions: 1 }));
    let TaskPast::Comments { comments, .. } = read(Past::Comments { after: None }) else { panic!("comments") };
    assert_eq!(comments.len(), 1, "a closed task's thread is read here");
    assert_eq!(serde_json::from_value::<Past>(serde_json::json!({ "kind": "comments" })).unwrap(), Past::Comments { after: None }, "asked with no mark: the whole thread");
    assert_eq!(read(Past::Briefs), TaskPast::Briefs { id: "task-1".into(), current: 2, briefs: vec![TaskBrief { v: 1, body: "old".into() }], more });
    assert!(history(&b, "task-2", Past::Comments { after: None }).is_ok());
    assert_eq!(history(&b, "task-9", Past::Comments { after: None }), Err(ReadRefusal::UnknownTask { id: "task-9".into() }));
}

#[test]
fn a_thread_is_read_from_a_comment_on_and_still_counted_whole() {
    let b = board(vec![Task { comments: vec![comment(1, 10), comment(2, 20), comment(4, 40)], ..task("task-1") }], vec![]);
    let after = |after| match history(&b, "task-1", Past::Comments { after: Some(after) }).unwrap() {
        TaskPast::Comments { comments, more, .. } => (comments.iter().map(|comment| comment.n).collect::<Vec<_>>(), more.comments),
        _ => panic!("comments"),
    };
    assert_eq!(after(0), (vec![1, 2, 4], 3));
    assert_eq!(after(1), (vec![2, 4], 3), "the one named is not read again");
    assert_eq!(after(4), (vec![], 3));
}

#[test]
fn what_changed_since_a_revision_is_read_off_where_each_part_landed() {
    let log = vec![entry(1, TaskField::Status), entry(2, TaskField::Status), entry(3, TaskField::Title), entry(4, TaskField::Status), entry(5, TaskField::Labels)];
    let changed = Task { comments: vec![comment(1, 10), comment(2, 20)], log, ..task("task-1") };
    // The last log entry has no landing known: it is not counted.
    let landing = Landing { created: 3, rev: 9, comments: vec![4, 8], log: vec![4, 6, 8, 9], team_changes: vec![] };
    let fields = |fields: &[TaskField]| fields.iter().map(|field| LogField::Field(*field)).collect::<Vec<_>>();
    assert_eq!(
        change_since(&changed, Boundary::Rev(5), Some(&landing), None),
        Some(ChangedSince { transitions: None, new: false, comments: 1, fields: fields(&[TaskField::Status, TaskField::Title]) }),
        "each field once, in order"
    );
    assert_eq!(change_since(&changed, Boundary::Rev(2), Some(&landing), None).map(|since| since.new), Some(true));
    assert_eq!(change_since(&changed, Boundary::Rev(3), Some(&landing), None).map(|since| since.new), Some(false), "made at the mark is not since it");
    assert_eq!(change_since(&changed, Boundary::Rev(9), Some(&landing), None), None, "nothing after its last landing");
    assert_eq!(change_since(&changed, Boundary::Rev(0), None, None), None, "nothing known to have landed");
}

#[test]
fn what_changed_since_a_moment_counts_that_moment_and_reads_every_entry() {
    // The clock stepped back: the last entry is older than the one before.
    let changed = Task { comments: vec![comment(1, 3_000)], log: vec![entry(5_000, TaskField::Status), entry(2_000, TaskField::Title)], ..task("task-1") };
    assert_eq!(changed_at(&changed), 5_000, "the latest entry, not the last");
    assert_eq!(changed_at(&Task { updated: 9_000, ..changed.clone() }), 9_000);
    assert_eq!(changed_at(&task("task-2")), 1_000, "its making");
    let status = vec![LogField::Field(TaskField::Status)];
    assert_eq!(change_since(&changed, Boundary::At(5_000), None, None), Some(ChangedSince { transitions: None, new: false, comments: 0, fields: status.clone() }), "the moment itself counts");
    assert_eq!(change_since(&changed, Boundary::At(5_001), None, None), None);
    assert_eq!(change_since(&changed, Boundary::At(2_500), None, None), Some(ChangedSince { transitions: None, new: false, comments: 1, fields: status }));
    assert_eq!(change_since(&changed, Boundary::At(1_000), None, None).map(|since| since.new), Some(true), "made at the moment, made since it");
}

fn confirmed(board: Board, store_rev: i64, landings: BTreeMap<String, Landing>) -> Confirmed {
    Confirmed { board, id: Some("run/ws/1/1".into()), store_rev, landings, receipt: None }
}

#[test]
fn the_team_s_tasks_changed_since_a_mark_are_listed_with_what_changed() {
    let b = board(vec![task("task-1"), task("task-2"), another_team("task-3")], vec![]);
    let landing = |rev| Landing { created: 1, rev, comments: vec![], log: vec![], team_changes: vec![] };
    let landings = BTreeMap::from([("uid-task-1".to_string(), landing(3)), ("uid-task-2".to_string(), landing(9)), ("uid-task-3".to_string(), landing(9))]);
    let saved = confirmed(b, 9, landings);
    let changed = since(&saved, &impl1(), "team-1", &Mark::Rev(5), Scope::Team).unwrap();
    assert_eq!(changed.iter().map(|since| since.row.id.as_str()).collect::<Vec<_>>(), ["task-2"]);
    let wire = to_value(&changed[0]).unwrap();
    assert!(wire["changed"].get("transitions").is_none());
    assert_eq!((wire["id"].as_str(), wire["changed"]["new"].as_bool()), (Some("task-2"), Some(false)), "a row, with what changed");
    assert_eq!(since(&saved, &stranger(), "team-1", &Mark::Rev(5), Scope::Team), Err(TaskRefusal::NotOnTeam.into()));
}

#[test]
fn a_round_trip_in_one_revision_reaches_both_teams_even_after_the_task_leaves() {
    let mut moved = task("task-1");
    assign(&mut moved, Some("team-2".into()), Some(&Actor::User), 2_000);
    assign(&mut moved, Some("team-1".into()), Some(&Actor::User), 3_000);
    assign(&mut moved, None, None, 4_000);
    let b = board(vec![moved], vec![]);
    let mut landing = Landing { created: 1, rev: 5, comments: vec![], log: vec![4, 4, 5], team_changes: vec![] };
    landing.index_team_changes(&b.tasks()[0], 0);
    let landings = BTreeMap::from([("uid-task-1".into(), landing)]);
    let saved = confirmed(b, 5, landings);
    let read = |actor: &Actor, mark, scope| since(&saved, actor, actor.team().unwrap(), &mark, scope).unwrap();
    let project = read(&stranger(), Mark::Rev(3), Scope::Project);
    let wire = to_value(&project[0]).unwrap();
    assert_eq!(wire["id"], "task-1");
    assert!(wire.get("uid").is_none());
    assert_eq!(wire["changed"]["fields"], serde_json::json!(["team"]));
    assert_eq!(wire["changed"]["transitions"], serde_json::json!([
        {"seq": 0, "rev": 4, "fromTeamId": "team-1", "toTeamId": "team-2"},
        {"seq": 1, "rev": 4, "fromTeamId": "team-2", "toTeamId": "team-1"},
        {"seq": 2, "rev": 5, "fromTeamId": "team-1", "toTeamId": null}
    ]));
    assert_eq!(read(&impl1(), Mark::Rev(3), Scope::Team), project);
    let seqs = |mark| read(&stranger(), mark, Scope::Team).into_iter()
        .flat_map(|task| task.changed.transitions.unwrap()).map(|step| step.seq).collect::<Vec<_>>();
    assert_eq!(seqs(Mark::Rev(3)), [0, 1]);
    assert!(seqs(Mark::Rev(4)).is_empty());
    assert_eq!(seqs(Mark::At(3_000)), [1]);
    assert!(seqs(Mark::At(3_001)).is_empty());
    assert!(list(&saved.board, &stranger(), &roster(), "team-2", &any(), Scope::Team).unwrap().is_empty());
}

#[test]
fn a_revision_mark_above_the_store_s_count_is_of_another_file_and_refused() {
    let b = board(vec![task("task-1")], vec![]);
    let landings = BTreeMap::from([("uid-task-1".to_string(), Landing { created: 1, rev: 3, comments: vec![], log: vec![], team_changes: vec![] })]);
    let mut saved = confirmed(b, 3, landings);
    let read = |saved: &Confirmed, mark| since(saved, &impl1(), "team-1", &mark, Scope::Team);
    assert_eq!(read(&saved, Mark::Rev(3)), Ok(vec![]), "at the count: nothing since");
    assert_eq!(read(&saved, Mark::Rev(40)), Err(ReadRefusal::MarkAhead { mark: 40, count: 3 }), "a mark of a file restored over");
    saved.store_rev = 0;
    saved.id = None;
    assert_eq!(read(&saved, Mark::Rev(1)), Err(ReadRefusal::MarkAhead { mark: 1, count: 0 }), "or started empty");
    assert!(read(&saved, Mark::At(5)).is_ok(), "a time mark knows no count");
}

#[test]
fn cursors_bind_the_exact_scope_and_board_even_with_no_changed_tasks() {
    let mut saved = confirmed(board(vec![], vec![]), 4, BTreeMap::new());
    let team = Scope::Team.cursor(&saved, "team-1").unwrap();
    let project = Scope::Project.cursor(&saved, "team-1").unwrap();
    assert_eq!(team, "board/4/team:team-1/run/ws/1/1");
    assert_eq!(project, "board/4/project/run/ws/1/1");
    let resume = |saved: &Confirmed, actor: &Actor, scope, value: &str| since(saved, actor, actor.team().unwrap(), &Mark::Cursor(value.into()), scope);
    let mismatch = Err(ReadRefusal::CursorMismatch);
    assert_eq!(resume(&saved, &impl1(), Scope::Team, &team), Ok(vec![]));
    assert_eq!(resume(&saved, &stranger(), Scope::Team, &team), mismatch);
    assert_eq!(resume(&saved, &impl1(), Scope::Project, &team), mismatch);
    assert_eq!(resume(&saved, &stranger(), Scope::Project, &project), Ok(vec![]));
    for malformed in ["board/", "board/x/project/run/ws/1/1", "board/-1/project/run/ws/1/1", "board/5/project/run/ws/1/1", "board/4/project/run/ws/1/1/extra"] {
        assert_eq!(resume(&saved, &impl1(), Scope::Project, malformed), mismatch, "{malformed}");
    }
    saved.id = Some("run/ws/2/1".into());
    assert_eq!(resume(&saved, &impl1(), Scope::Project, &project), mismatch, "a recreated board at the same revision");
    for id in [None, Some("/private/board".into()), Some("run//private/board/1/1".into())] {
        saved.id = id;
        assert_eq!(Scope::Project.cursor(&saved, "team-1"), None);
        assert_eq!(resume(&saved, &impl1(), Scope::Project, &project), mismatch);
    }
}

#[test]
fn a_project_search_keeps_the_store_s_ranking_after_filters_and_the_limit() {
    let b = board(vec![task("task-1"), in_status("task-2", TaskStatus::Done), another_team("task-3"), task("task-4")], vec![]);
    let found = |uid: &str, comment| Found { uid: uid.into(), comment, snippet: format!("[{uid}]") };
    let ranked = [found("uid-task-4", Some(2)), found("uid-task-3", None), found("uid-gone", None), found("uid-task-2", None), found("uid-task-1", None)];
    let ids = |filters: &Filters, limit| hits(&b, &impl1(), &roster(), "team-1", filters, &ranked, limit).unwrap().into_iter().map(|hit| (hit.row.id, hit.matched)).collect::<Vec<_>>();
    let hit = |id: &str, matched| (id.to_string(), matched);
    assert_eq!(ids(&any(), 10), [hit("task-4", Matched::Comment { n: 2 }), hit("task-3", Matched::Brief), hit("task-2", Matched::Brief), hit("task-1", Matched::Brief)]);
    assert_eq!(ids(&Filters { statuses: Some(vec![TaskStatus::Todo]), ..any() }, 10), [hit("task-4", Matched::Comment { n: 2 }), hit("task-3", Matched::Brief), hit("task-1", Matched::Brief)]);
    assert_eq!(ids(&any(), 2), [hit("task-4", Matched::Comment { n: 2 }), hit("task-3", Matched::Brief)], "the limit counts what is kept");
    // A task found in several of its texts is one hit, the best of them, and
    // the limit counts tasks.
    let twice = [found("uid-task-4", Some(2)), found("uid-task-4", None), found("uid-task-4", Some(1)), found("uid-task-1", Some(3)), found("uid-task-1", None)];
    let folded = hits(&b, &impl1(), &roster(), "team-1", &any(), &twice, 2).unwrap().into_iter().map(|hit| (hit.row.id, hit.matched)).collect::<Vec<_>>();
    assert_eq!(folded, [hit("task-4", Matched::Comment { n: 2 }), hit("task-1", Matched::Comment { n: 3 })]);
    let first = &hits(&b, &impl1(), &roster(), "team-1", &any(), &ranked, 1).unwrap()[0];
    assert_eq!(first.snippet, "[uid-task-4]");
    assert_eq!(hits(&b, &stranger(), &roster(), "team-1", &any(), &ranked, 10), Err(TaskRefusal::NotOnTeam.into()));
}

#[test]
fn the_task_a_person_has_open_is_read_with_its_details_and_what_it_could_be_linked_to() {
    // task-3 → task-1 → task-2: each waits on the one before.
    let b = board(vec![task("task-1"), task("task-2"), task("task-3")], vec![blocks("task-3", "task-1"), blocks("task-1", "task-2")]);
    let at = |id: &str| b.find(id).unwrap();
    let details = TaskDetails::of(&b, at("task-2"));
    assert_eq!((details.uid.as_str(), details.id.as_str()), ("uid-task-2", "task-2"), "the page follows it by uid");
    // task-2 may still wait on task-3 directly; nothing may wait on it
    // without a loop.
    let last = Links::of(&b, at("task-2"));
    let offered = |id: &str, pick: Pick| candidates(&b, at(id), pick).offered;
    assert!(!last.can_add_dependant);
    assert_eq!(offered("task-2", Pick::Blockers(BlockerSide::BlockedBy)), ["task-3"]);
    assert!(offered("task-2", Pick::Blockers(BlockerSide::Blocks)).is_empty());
    let first = Links::of(&b, at("task-3"));
    assert!(first.can_add_dependant);
    assert_eq!(offered("task-3", Pick::Blockers(BlockerSide::Blocks)), ["task-2"]);
    assert_eq!(last.chain_starts, ["task-3"], "past task-1, which waits itself");
    assert!(first.chain_starts.is_empty(), "nothing holds it");
    // Under a task that waits on it, it would wait on itself.
    assert!(offered("task-3", Pick::Parents).is_empty());
    assert!(offered("task-2", Pick::EpicTasks).is_empty());
    let refused = |id: &str, by: &str| RefusedCandidate { id: by.into(), refusal: TaskRefusal::CyclicEpic { id: by.into(), ids: vec![id.into()] } };
    assert_eq!(candidates(&b, at("task-2"), Pick::Parents), Candidates { offered: vec![], refused: vec![refused("task-2", "task-1"), refused("task-2", "task-3")] });

    let b = board(vec![task("task-1"), task("task-2"), epic("task-3"), Task { status: TaskStatus::Done, ..epic("task-4") }], vec![relation(RelationKind::ChildOf, "task-2", "task-3")]);
    let at = |id: &str| b.find(id).unwrap();
    let offered = |id: &str, pick: Pick| candidates(&b, at(id), pick).offered;
    assert_eq!(offered("task-1", Pick::Parents), ["task-2", "task-3"], "open work: not the closed one");
    assert_eq!(offered("task-2", Pick::Parents), ["task-1"], "not the one it is under");
    assert_eq!(offered("task-4", Pick::Parents), ["task-1", "task-2", "task-3"], "a closed task goes under any");
    assert_eq!(offered("task-3", Pick::EpicTasks), ["task-1"], "nor a closed one under it");
    assert!(offered("task-4", Pick::EpicTasks).is_empty(), "a closed one takes no open work");
}
