//! The page's `transition.test.ts`, as far as changing a task goes: making,
//! copying and handing a task over are the create's.

use std::sync::Arc;

use super::super::blockers::{blocker_candidates, BlockerSide};
use super::super::board::Board;
use super::super::family::{epic_candidates, Joining};
use super::super::ladder::reachable_statuses;
use super::super::model::{Actor, RelationKind, Task, TaskBrief, TaskPriority, TaskRelation, TaskStatus};
use super::super::support::{agent, blocks, board, epic, impl1, in_status, keys, lead, peer1, relation, roster, stranger, task};
use super::super::text::{BODY_MAX, COMMENT_MAX, LABEL_MAX, LABELS_MAX, TITLE_MAX};
use super::*;

use TaskStatus::{Backlog, Blocked, Cancelled, Done, InProgress, Review, Todo};

const AT: i64 = 5_000;

/// `id` held by `assignee`, in `status`.
fn held(id: &str, status: TaskStatus, assignee: &str) -> Task {
    Task { status, assignee: Some(assignee.into()), ..task(id) }
}

/// `change` made by `actor` to the task `id` on `board`, at 5 000.
fn apply(board: &mut Board, id: &str, change: TaskChange, actor: &Actor) -> Result<Arc<Task>, TaskRefusal> {
    let task = Arc::clone(board.find(id).expect("on the board"));
    let roster = roster();
    transition(board, &task, &[change], actor, Context { roster: &roster, at: AT })
}

/// `change` made to `t` alone on its board.
fn alone(t: Task, change: TaskChange, actor: &Actor) -> Result<Arc<Task>, TaskRefusal> {
    let id = t.id.clone();
    apply(&mut board(vec![t], vec![]), &id, change, actor)
}

/// Why `change` to `t` alone is refused — it must be.
fn refused(t: Task, change: TaskChange, actor: &Actor) -> TaskRefusal {
    alone(t, change, actor).expect_err("refused")
}

/// `t` alone moved to `to` — it must move.
fn moved(t: Task, to: TaskStatus, actor: &Actor) -> Arc<Task> {
    alone(t, TaskChange::Status { to }, actor).expect("moved")
}

fn status(to: TaskStatus) -> TaskChange {
    TaskChange::Status { to }
}

fn ids(ids: &[&str]) -> Vec<String> {
    ids.iter().map(|id| id.to_string()).collect()
}

fn reach(b: &Board, id: &str, actor: &Actor) -> Vec<TaskStatus> {
    reachable_statuses(b, b.find(id).expect("on the board"), actor)
}

#[test]
fn planning_a_project_task_grants_no_execution_or_assignment_rights() {
    let free = Task { team_id: None, ..task("task-1") };
    let b = board(vec![free.clone()], vec![]);
    let manager = agent("planner", true, "team-2");
    assert_eq!(reach(&b, &free.id, &manager), [Backlog, Cancelled]);
    assert!(!super::super::ladder::may_start(&b, &free, &manager));
    for action in [
        TaskChange::Claim, TaskChange::Assign { assignee: Some("impl-1".into()) },
        TaskChange::Assign { assignee: None }, status(InProgress), status(Review), status(Blocked), status(Done),
    ] {
        assert_eq!(refused(free.clone(), action, &manager), TaskRefusal::TeamRequired);
    }
    let comment = TaskChange::Comment { body: "Planning".into() };
    assert!(reach(&b, &free.id, &impl1()).is_empty());
    assert_eq!(refused(free.clone(), comment.clone(), &impl1()), TaskRefusal::TeamRequired);
    assert_eq!(refused(task("task-1"), comment.clone(), &manager), TaskRefusal::NotOnTeam);
    assert!(alone(free.clone(), comment, &manager).is_ok());
    let released = Task { status: Review, ..free.clone() };
    assert_eq!(reach(&board(vec![released], vec![]), &free.id, &manager), [Cancelled]);
    let closed = Task { status: Cancelled, ..free };
    assert_eq!(refused(closed, status(Todo), &manager), TaskRefusal::NotOnTeam);
}

#[test]
fn a_project_parent_accepts_only_own_or_unassigned_children_from_a_manager() {
    let free = |id| Task { team_id: None, ..task(id) };
    let foreign = Task { team_id: Some("team-2".into()), ..task("task-4") };
    let mut b = board(vec![free("task-1"), task("task-2"), free("task-3"), foreign], vec![]);
    let attach = || TaskChange::Parent { to: Some("task-1".into()) };
    assert_eq!(apply(&mut b, "task-2", attach(), &impl1()), Err(TaskRefusal::NotYoursToAssign { field: TaskField::Parent }));
    assert_eq!(apply(&mut b, "task-4", attach(), &lead()), Err(TaskRefusal::NotOnTeam));
    for id in ["task-2", "task-3"] {
        let linked = apply(&mut b, id, attach(), &lead()).unwrap();
        assert_eq!(b.epic_of(&linked).unwrap().id, "task-1");
        assert!(matches!(apply(&mut b, "task-1", status(Cancelled), &lead()), Err(TaskRefusal::EpicHasOpenWork { .. })));
        let detached = apply(&mut b, id, TaskChange::Parent { to: None }, &lead()).unwrap();
        assert!(b.epic_of(&detached).is_none());
    }
}

#[test]
fn an_agent_of_another_team_is_refused_and_the_person_passes() {
    let t = held("task-1", Todo, "impl-1");
    let comment = || TaskChange::Comment { body: "hi".into() };
    assert_eq!(refused(t.clone(), comment(), &stranger()), TaskRefusal::NotOnTeam);
    assert!(alone(t, comment(), &Actor::User).is_ok());
}

#[test]
fn a_call_is_of_the_team_it_names_else_the_caller_s_own_and_the_person_names_one() {
    assert_eq!(team_of(&impl1(), Some("team-2")), Ok("team-2"), "named: whose it is is on_team's to say");
    assert_eq!(team_of(&impl1(), None), Ok("team-1"));
    assert_eq!(team_of(&Actor::User, Some("team-1")), Ok("team-1"));
    assert_eq!(team_of(&Actor::User, None), Err(TaskRefusal::NoTeamNamed));
}

#[test]
fn the_assignee_walks_todo_in_progress_blocked_in_progress_review() {
    let mut b = board(vec![held("task-1", Todo, "impl-1")], vec![]);
    for to in [InProgress, Blocked, InProgress, Review] {
        apply(&mut b, "task-1", status(to), &impl1()).expect("moved");
    }
    let t = b.find("task-1").unwrap();
    assert_eq!(t.status, Review);
    let steps: Vec<_> = t.log.iter().map(|e| format!("{}→{}", e.was.as_deref().unwrap(), e.now.as_deref().unwrap())).collect();
    assert_eq!(steps, ["todo→in-progress", "in-progress→blocked", "blocked→in-progress", "in-progress→review"]);
    assert_eq!(t.updated, AT);
}

#[test]
fn acceptance_reopening_and_cancelling_are_whoever_hands_out_work_s() {
    let in_review = held("task-1", Review, "impl-1");
    assert_eq!(refused(in_review.clone(), status(Done), &impl1()), TaskRefusal::NotYoursToMove);
    assert_eq!(moved(in_review.clone(), Done, &lead()).status, Done);
    assert_eq!(moved(in_review.clone(), InProgress, &peer1()).status, InProgress);
    assert_eq!(moved(in_review, Done, &Actor::User).status, Done);
    let done = held("task-1", Done, "impl-1");
    assert_eq!(refused(done.clone(), status(Todo), &impl1()), TaskRefusal::NotYoursToMove);
    assert_eq!(moved(done.clone(), Todo, &lead()).status, Todo);
    assert_eq!(moved(done, Backlog, &lead()).status, Backlog);
    assert_eq!(moved(in_status("task-1", Cancelled), Backlog, &lead()).status, Backlog);
    let doing = held("task-1", InProgress, "impl-1");
    assert_eq!(refused(doing.clone(), status(Cancelled), &impl1()), TaskRefusal::NotYoursToMove);
    assert_eq!(moved(doing, Cancelled, &lead()).status, Cancelled);
}

#[test]
fn the_assignee_withdraws_its_own_task_from_review_and_no_one_else_s() {
    assert_eq!(moved(held("task-1", Review, "impl-1"), InProgress, &impl1()).status, InProgress);
    assert_eq!(refused(held("task-1", Review, "impl-2"), status(InProgress), &impl1()), TaskRefusal::NotYourTask { assignee: Some("impl-2".into()) });
}

#[test]
fn a_working_role_stays_on_its_ladder_no_requeue_no_pause_no_self_block() {
    for (from, to) in [(InProgress, Todo), (Review, Backlog), (Blocked, Todo), (Todo, Blocked)] {
        assert_eq!(refused(held("task-1", from, "impl-1"), status(to), &impl1()), TaskRefusal::NotYoursToMove, "{from:?} → {to:?}");
    }
}

#[test]
fn an_edge_the_table_does_not_name_is_refused_with_where_the_task_can_go_and_no_move_is_no_change() {
    for (from, to) in [(Todo, Done), (InProgress, Done), (Blocked, Done), (Backlog, Done), (Done, InProgress), (Done, Review), (Cancelled, Blocked), (Cancelled, Done), (Done, Cancelled)] {
        let t = held("task-1", from, "lead");
        let b = board(vec![t.clone()], vec![]);
        let reachable = Some(reach(&b, "task-1", &lead()));
        assert_eq!(refused(t, status(to), &lead()), TaskRefusal::IllegalTransition { from, to, reachable }, "{from:?} → {to:?}");
    }
    let mut b = board(vec![held("task-1", InProgress, "lead")], vec![]);
    let before = b.clone();
    let same = apply(&mut b, "task-1", status(InProgress), &lead()).unwrap();
    assert!(Arc::ptr_eq(&same, b.find("task-1").unwrap()));
    assert_eq!(b, before);
}

#[test]
fn an_illegal_move_names_where_the_task_can_go_for_this_actor() {
    let reachable = |refusal: TaskRefusal| match refusal {
        TaskRefusal::IllegalTransition { reachable, .. } => reachable,
        other => panic!("{other:?}"),
    };
    let t = held("task-2", Todo, "impl-1");
    assert_eq!(reachable(refused(t.clone(), status(Done), &lead())), Some(vec![Backlog, InProgress, Blocked, Review, Cancelled]));
    assert_eq!(reachable(refused(t, status(Done), &impl1())), Some(vec![Backlog, InProgress]));
    // A claim is no move along the ladder: no list rides on it.
    assert_eq!(reachable(refused(in_status("task-1", Review), TaskChange::Claim, &impl1())), None);
}

#[test]
fn a_working_role_moves_only_its_own_task_and_the_lead_anyone_s() {
    let theirs = held("task-1", Todo, "impl-2");
    assert_eq!(refused(theirs.clone(), status(InProgress), &impl1()), TaskRefusal::NotYourTask { assignee: Some("impl-2".into()) });
    assert_eq!(refused(held("task-1", InProgress, "impl-2"), status(Review), &impl1()), TaskRefusal::NotYourTask { assignee: Some("impl-2".into()) });
    assert_eq!(moved(theirs, InProgress, &lead()).status, InProgress);
}

#[test]
fn starting_a_pool_task_takes_it_and_says_so_and_only_from_todo() {
    let started = moved(task("task-1"), InProgress, &impl1());
    assert_eq!(started.assignee.as_deref(), Some("impl-1"));
    assert_eq!(started.log[0], entry(AT, &impl1(), TaskField::Assignee, None, Some("impl-1".into())));
    assert_eq!(started.log[1].field, LogField::Field(TaskField::Status));
    assert_eq!(refused(in_status("task-1", InProgress), status(Review), &impl1()), TaskRefusal::NotYourTask { assignee: None });
}

#[test]
fn the_person_walks_no_ladder_any_status_from_any_but_past_an_open_blocker() {
    for from in TaskStatus::ALL {
        let others: Vec<TaskStatus> = TaskStatus::ALL.into_iter().filter(|&to| to != from).collect();
        assert_eq!(reach(&board(vec![held("task-1", from, "impl-2")], vec![]), "task-1", &Actor::User), others, "{from:?}");
    }
    let mut b = board(vec![held("task-1", InProgress, "impl-2"), held("task-2", Todo, "impl-1")], vec![blocks("task-1", "task-2")]);
    assert_eq!(reach(&b, "task-2", &Actor::User), [Backlog, Blocked, Cancelled]);
    let open = Err(TaskRefusal::BlockedByOpen { blockers: ids(&["task-1"]) });
    for to in [InProgress, Review, Done] {
        assert_eq!(apply(&mut b, "task-2", status(to), &Actor::User), open, "{to:?}");
    }
    // The link off, the task is theirs to put anywhere.
    apply(&mut b, "task-2", TaskChange::RemoveBlocker { id: "task-1".into() }, &Actor::User).unwrap();
    assert_eq!(apply(&mut b, "task-2", status(Done), &Actor::User).unwrap().status, Done);
    let reopened = moved(in_status("task-1", Done), InProgress, &Actor::User);
    assert_eq!(reopened.log, [entry(AT, &Actor::User, TaskField::Status, Some("done".into()), Some("in-progress".into()))]);
}

#[test]
fn a_start_waits_for_every_blocker_the_lead_s_and_the_person_s_too() {
    let open = TaskRefusal::BlockedByOpen { blockers: ids(&["task-1"]) };
    let waiting = |status| board(vec![held("task-1", InProgress, "impl-2"), held("task-2", status, "impl-1")], vec![blocks("task-1", "task-2")]);
    // Another's task: of the blocker it hears before it hears whose it is.
    for actor in [impl1(), lead(), agent("impl-2", false, "team-1"), Actor::User] {
        assert_eq!(apply(&mut waiting(Todo), "task-2", status(InProgress), &actor), Err(open.clone()));
    }
    assert_eq!(apply(&mut waiting(Blocked), "task-2", status(InProgress), &impl1()), Err(open));
    let mut resolved = board(vec![in_status("task-1", Cancelled), held("task-2", Todo, "impl-1")], vec![blocks("task-1", "task-2")]);
    assert_eq!(apply(&mut resolved, "task-2", status(InProgress), &impl1()).unwrap().status, InProgress);
}

#[test]
fn acceptance_waits_for_every_blocker_and_every_other_move_steps_away_unheld() {
    let waiting = |status| board(vec![held("task-1", InProgress, "impl-2"), held("task-2", status, "impl-1")], vec![blocks("task-1", "task-2")]);
    for actor in [lead(), Actor::User] {
        assert_eq!(apply(&mut waiting(Review), "task-2", status(Done), &actor), Err(TaskRefusal::BlockedByOpen { blockers: ids(&["task-1"]) }));
    }
    for to in [Backlog, Todo, Blocked, Cancelled] {
        assert_eq!(apply(&mut waiting(Review), "task-2", status(to), &lead()).unwrap().status, to);
    }
    // Handing in is not held up either: acceptance is where it waits.
    assert_eq!(apply(&mut waiting(InProgress), "task-2", status(Review), &impl1()).unwrap().status, Review);
    let mut resolved = board(vec![in_status("task-1", Done), held("task-2", Review, "impl-1")], vec![blocks("task-1", "task-2")]);
    assert_eq!(apply(&mut resolved, "task-2", status(Done), &lead()).unwrap().status, Done);
}

/// Where whoever runs the board, and the assignee on its own task, may move
/// a task from each status.
fn the_table(from: TaskStatus) -> (Vec<TaskStatus>, Vec<TaskStatus>) {
    match from {
        Backlog => (vec![Todo, InProgress, Blocked, Review, Cancelled], vec![Todo]),
        Todo => (vec![Backlog, InProgress, Blocked, Review, Cancelled], vec![Backlog, InProgress]),
        InProgress => (vec![Backlog, Todo, Blocked, Review, Cancelled], vec![Blocked, Review]),
        Blocked => (vec![Backlog, Todo, InProgress, Review, Cancelled], vec![InProgress]),
        Review => (vec![Backlog, Todo, InProgress, Blocked, Done, Cancelled], vec![InProgress]),
        Done | Cancelled => (vec![Backlog, Todo], vec![]),
    }
}

fn reach_from(from: TaskStatus, actor: &Actor, blocked: bool) -> Vec<TaskStatus> {
    let b = if blocked {
        board(vec![held("task-9", InProgress, "impl-2"), held("task-1", from, "impl-1")], vec![blocks("task-9", "task-1")])
    } else {
        board(vec![held("task-1", from, "impl-1")], vec![])
    };
    reach(&b, "task-1", actor)
}

#[test]
fn whoever_hands_out_work_has_every_move_between_open_statuses_acceptance_cancelling_and_reopening() {
    for from in TaskStatus::ALL {
        assert_eq!(reach_from(from, &lead(), false), the_table(from).0, "{from:?}");
        assert_eq!(reach_from(from, &peer1(), false), the_table(from).0, "{from:?}");
    }
}

#[test]
fn the_assignee_has_its_ladder_on_its_own_task_and_nothing_on_a_closed_one() {
    for from in TaskStatus::ALL {
        assert_eq!(reach_from(from, &impl1(), false), the_table(from).1, "{from:?}");
    }
}

#[test]
fn an_open_blocker_holds_every_agent_entering_work_past_it_and_at_acceptance() {
    let gated = |from: TaskStatus, to: TaskStatus| (to == InProgress && from != Review) || (to == Review && from != InProgress) || to == Done;
    for from in TaskStatus::ALL {
        let (leads, own) = the_table(from);
        let open = |moves: Vec<TaskStatus>| moves.into_iter().filter(|&to| !gated(from, to)).collect::<Vec<_>>();
        assert_eq!(reach_from(from, &lead(), true), open(leads.clone()), "{from:?}");
        assert_eq!(reach_from(from, &peer1(), true), open(leads), "{from:?}");
        assert_eq!(reach_from(from, &impl1(), true), open(own), "{from:?}");
    }
}

#[test]
fn a_pool_task_is_taken_by_whoever_starts_it_and_only_by_a_start() {
    for (actor, role) in [(impl1(), "impl-1"), (lead(), "lead"), (peer1(), "peer-1")] {
        let started = moved(task("task-1"), InProgress, &actor);
        assert_eq!(started.assignee.as_deref(), Some(role));
        assert_eq!(started.log[0], entry(AT, &actor, TaskField::Assignee, None, Some(role.into())));
    }
    assert_eq!(moved(in_status("task-1", Backlog), InProgress, &lead()).assignee.as_deref(), Some("lead"));
    // A working role takes a pool task waiting in todo, not one resumed from a block.
    assert_eq!(refused(in_status("task-1", Blocked), status(InProgress), &impl1()), TaskRefusal::NotYourTask { assignee: None });
    // Parking a pool task is no way to take it — nor is it the worker's to park.
    assert_eq!(refused(task("task-1"), status(Backlog), &impl1()), TaskRefusal::NotYourTask { assignee: None });
    assert_eq!(moved(task("task-1"), Backlog, &lead()).assignee, None);
    assert_eq!(moved(task("task-1"), InProgress, &Actor::User).assignee, None, "the person takes nothing");
    assert_eq!(moved(in_status("task-1", Review), InProgress, &lead()).assignee, None, "a send-back is no start");
}

#[test]
fn work_sent_back_to_the_queue_goes_back_to_the_pool_and_the_log_says_who_held_it() {
    for (actor, who) in [(lead(), "lead"), (peer1(), "peer-1")] {
        for from in [InProgress, Blocked, Review] {
            for to in [Todo, Backlog] {
                let sent = moved(held("task-1", from, "impl-1"), to, &actor);
                assert_eq!(sent.assignee, None, "{who} {from:?} → {to:?}");
                assert_eq!(
                    sent.log,
                    [
                        entry(AT, &actor, TaskField::Assignee, Some("impl-1".into()), None),
                        entry(AT, &actor, TaskField::Status, Some(from.name().into()), Some(to.name().into())),
                    ]
                );
            }
        }
    }
}

#[test]
fn every_other_move_keeps_the_holder() {
    let keeps = |from, to, actor: &Actor| moved(held("task-1", from, "impl-1"), to, actor).assignee.as_deref() == Some("impl-1");
    assert!(keeps(Todo, Backlog, &impl1()));
    assert!(keeps(Backlog, Todo, &lead()));
    assert!(keeps(Done, Todo, &lead()));
    assert!(keeps(Cancelled, Backlog, &lead()));
    assert!(keeps(InProgress, Blocked, &lead()));
    assert!(keeps(Review, InProgress, &lead()));
}

#[test]
fn a_send_back_or_a_withdrawal_from_review_is_never_held_up_by_a_blocker() {
    let waiting = || board(vec![held("task-9", InProgress, "impl-2"), held("task-1", Review, "impl-1")], vec![blocks("task-9", "task-1")]);
    assert_eq!(apply(&mut waiting(), "task-1", status(InProgress), &lead()).unwrap().status, InProgress);
    assert_eq!(apply(&mut waiting(), "task-1", status(InProgress), &impl1()).unwrap().status, InProgress);
}

#[test]
fn the_backlog_is_parked_and_unparked_by_the_assignee_on_its_own_task_and_by_the_lead_on_any() {
    assert_eq!(moved(held("task-1", Todo, "impl-1"), Backlog, &impl1()).status, Backlog);
    let parked = held("task-1", Backlog, "impl-1");
    assert_eq!(moved(parked.clone(), Todo, &impl1()).status, Todo);
    let b = board(vec![parked.clone()], vec![]);
    assert_eq!(reach(&b, "task-1", &impl1()), [Todo]);
    assert_eq!(reach(&b, "task-1", &lead()), [Todo, InProgress, Blocked, Review, Cancelled]);
    // Not another worker's task, nor a pool one: no one holds it to move.
    assert!(matches!(refused(held("task-1", Backlog, "impl-2"), status(Todo), &impl1()), TaskRefusal::NotYourTask { .. }));
    assert!(matches!(refused(in_status("task-1", Backlog), status(Todo), &impl1()), TaskRefusal::NotYourTask { .. }));
    // Its assignee never starts it from the backlog: straight into work is a move for whoever runs the board.
    assert_eq!(refused(parked.clone(), status(InProgress), &impl1()), TaskRefusal::NotYoursToMove);
    assert_eq!(moved(parked, InProgress, &lead()).status, InProgress);
}

#[test]
fn a_parked_task_may_be_meant_for_someone_and_its_assignee_unparks_it() {
    let mut b = board(vec![in_status("task-1", Backlog)], vec![]);
    let theirs = apply(&mut b, "task-1", TaskChange::Assign { assignee: Some("impl-1".into()) }, &lead()).unwrap();
    assert_eq!(theirs.assignee.as_deref(), Some("impl-1"));
    assert_eq!(apply(&mut b, "task-1", status(Todo), &impl1()).unwrap().status, Todo);
}

#[test]
fn reachable_lists_in_ladder_order_exactly_the_rungs_the_actor_may_move_to() {
    let b = board(vec![held("task-1", Todo, "impl-1")], vec![]);
    assert_eq!(reach(&b, "task-1", &impl1()), [Backlog, InProgress]);
    assert_eq!(reach(&b, "task-1", &lead()), [Backlog, InProgress, Blocked, Review, Cancelled]);
    let b = board(vec![held("task-1", Review, "impl-1")], vec![]);
    assert_eq!(reach(&b, "task-1", &lead()), [Backlog, Todo, InProgress, Blocked, Done, Cancelled]);
    assert_eq!(reach(&b, "task-1", &impl1()), [InProgress]);
    let b = board(vec![held("task-1", Done, "impl-1")], vec![]);
    assert_eq!(reach(&b, "task-1", &lead()), [Backlog, Todo]);
    assert!(reach(&b, "task-1", &impl1()).is_empty());
    assert!(reach(&b, "task-1", &stranger()).is_empty(), "nothing for another team's agent");
}

#[test]
fn a_claim_gives_a_pool_task_to_the_agent_without_starting_it() {
    let claimed = alone(task("task-1"), TaskChange::Claim, &impl1()).unwrap();
    assert_eq!((claimed.assignee.as_deref(), claimed.status), (Some("impl-1"), Todo));
    assert_eq!(claimed.log, [entry(AT, &impl1(), TaskField::Assignee, None, Some("impl-1".into()))]);
}

#[test]
fn a_claim_is_refused_on_a_held_task_a_task_behind_a_blocker_a_started_one_and_to_the_person() {
    assert_eq!(refused(held("task-1", Todo, "impl-2"), TaskChange::Claim, &impl1()), TaskRefusal::AlreadyClaimed { assignee: "impl-2".into() });
    let mut b = board(vec![task("task-1"), task("task-2")], vec![blocks("task-1", "task-2")]);
    assert_eq!(apply(&mut b, "task-2", TaskChange::Claim, &impl1()), Err(TaskRefusal::BlockedByOpen { blockers: ids(&["task-1"]) }));
    // Nor of a task it could not start for a parent's wait.
    let mut b = board(vec![task("task-1"), task("task-2"), task("task-3")], vec![blocks("task-1", "task-2"), under("task-3", "task-2")]);
    assert_eq!(apply(&mut b, "task-3", TaskChange::Claim, &impl1()), Err(TaskRefusal::ParentWaits { id: "task-2".into(), blockers: ids(&["task-1"]), own: vec![] }));
    assert_eq!(refused(task("task-1"), TaskChange::Claim, &Actor::User), TaskRefusal::ClaimNeedsAnAgent);
    assert_eq!(refused(in_status("task-1", Review), TaskChange::Claim, &impl1()), TaskRefusal::IllegalTransition { from: Review, to: InProgress, reachable: None });
}

#[test]
fn a_claim_of_a_task_the_agent_holds_changes_nothing() {
    let mut b = board(vec![held("task-1", Todo, "impl-1")], vec![]);
    let before = b.clone();
    let same = apply(&mut b, "task-1", TaskChange::Claim, &impl1()).unwrap();
    assert!(Arc::ptr_eq(&same, b.find("task-1").unwrap()));
    assert_eq!(b, before);
}

#[test]
fn a_working_role_is_refused_the_fields_only_the_lead_sets_by_name() {
    let t = held("task-1", Todo, "impl-1");
    let cases = [
        (TaskChange::Assign { assignee: Some("impl-2".into()) }, TaskField::Assignee),
        (TaskChange::Priority { to: TaskPriority::High }, TaskField::Priority),
        (TaskChange::Title { to: "x".into() }, TaskField::Title),
        (TaskChange::Body { to: "x".into() }, TaskField::Body),
        (TaskChange::BlockedBy { to: vec![] }, TaskField::BlockedBy),
        (TaskChange::Parent { to: None }, TaskField::Parent),
    ];
    for (change, field) in cases {
        assert_eq!(refused(t.clone(), change, &impl1()), TaskRefusal::NotYoursToAssign { field });
    }
}

#[test]
fn an_assignee_is_one_of_the_roster_or_the_pool_and_the_move_is_logged() {
    let t = held("task-1", Todo, "impl-1");
    assert_eq!(refused(t.clone(), TaskChange::Assign { assignee: Some("ghost-1".into()) }, &lead()), TaskRefusal::AssigneeNotOnTeam { assignee: "ghost-1".into() });
    let pooled = alone(t, TaskChange::Assign { assignee: None }, &lead()).unwrap();
    assert_eq!(pooled.assignee, None);
    assert_eq!(pooled.log, [entry(AT, &lead(), TaskField::Assignee, Some("impl-1".into()), None)]);
}

#[test]
fn a_title_and_a_comment_refuse_blank_and_over_cap_text_and_a_brief_over_cap_text() {
    let t = held("task-1", Todo, "impl-1");
    let title = |to: String| alone(t.clone(), TaskChange::Title { to }, &lead());
    assert_eq!(title("   ".into()), Err(TaskRefusal::Blank { field: super::super::refusal::BlankField::Title }));
    assert_eq!(title("x".repeat(TITLE_MAX + 1)), Err(TaskRefusal::FieldCap { field: CappedField::Title, max: TITLE_MAX, length: TITLE_MAX + 1 }));
    assert!(title("👍".repeat(TITLE_MAX)).is_ok(), "characters, not UTF-16 units");
    assert_eq!(title(format!("  {}  ", "x".repeat(TITLE_MAX))).unwrap().title, "x".repeat(TITLE_MAX), "measured and kept trimmed");
    assert_eq!(
        alone(t.clone(), TaskChange::Body { to: "x".repeat(BODY_MAX + 1) }, &lead()),
        Err(TaskRefusal::FieldCap { field: CappedField::Body, max: BODY_MAX, length: BODY_MAX + 1 })
    );
    assert_eq!(refused(t.clone(), TaskChange::Comment { body: " ".into() }, &impl1()), TaskRefusal::Blank { field: super::super::refusal::BlankField::Comment });
    assert_eq!(
        refused(t, TaskChange::Comment { body: "x".repeat(COMMENT_MAX + 1) }, &impl1()),
        TaskRefusal::FieldCap { field: CappedField::Comment, max: COMMENT_MAX, length: COMMENT_MAX + 1 }
    );
}

fn blocker_board() -> Board {
    board(vec![held("task-1", Todo, "impl-1"), task("task-2"), Task { team_id: Some("team-2".into()), ..task("task-3") }], vec![blocks("task-1", "task-2")])
}

#[test]
fn a_dependency_requires_control_of_the_waiting_task_and_may_cross_teams() {
    let blocked_by = |to: &[&str]| TaskChange::BlockedBy { to: ids(to) };
    assert_eq!(apply(&mut blocker_board(), "task-1", blocked_by(&["task-9"]), &lead()), Err(TaskRefusal::UnknownBlocker { ids: ids(&["task-9"]) }));
    let mut cross_team = blocker_board();
    let waiting = apply(&mut cross_team, "task-1", blocked_by(&["task-3"]), &lead()).unwrap();
    assert_eq!(keys(&cross_team.blockers_of(&waiting)), ["task-3"]);
    assert_eq!(apply(&mut cross_team, "task-1", status(InProgress), &impl1()), Err(TaskRefusal::BlockedByOpen { blockers: ids(&["task-3"]) }));
    let other_lead = agent("lead", true, "team-2");
    let remove = TaskChange::RemoveBlocker { id: "task-3".into() };
    assert_eq!(apply(&mut cross_team, "task-1", remove, &other_lead), Err(TaskRefusal::NotOnTeam));
    assert_eq!(keys(&cross_team.blockers_of(&waiting)), ["task-3"], "owning the blocker gives no rights over the waiting task");
    assert_eq!(apply(&mut blocker_board(), "task-1", blocked_by(&["task-1"]), &lead()), Err(TaskRefusal::SelfBlocker));
    // task-2 waits on task-1; making task-1 wait on task-2 closes the loop.
    let mut b = blocker_board();
    let before = b.clone();
    assert_eq!(apply(&mut b, "task-1", blocked_by(&["task-2"]), &lead()), Err(TaskRefusal::CyclicBlocker { ids: ids(&["task-2"]) }));
    assert_eq!(b, before, "a refused change leaves the board as it was");
    // Named as it already is, however spelled: no change.
    let same = apply(&mut b, "task-2", blocked_by(&[" task-1 ", "task-1"]), &lead()).unwrap();
    assert!(Arc::ptr_eq(&same, b.find("task-2").unwrap()));
    assert_eq!(b, before);
}

#[test]
fn one_blocker_is_added_and_taken_off_on_the_blockers_as_they_stand() {
    let mut b = board(vec![task("task-1"), task("task-2"), task("task-3")], vec![]);
    apply(&mut b, "task-3", TaskChange::AddBlocker { id: "task-1".into() }, &lead()).unwrap();
    let both = apply(&mut b, "task-3", TaskChange::AddBlocker { id: "task-2".into() }, &lead()).unwrap();
    assert_eq!(keys(&b.blockers_of(&both)), ["task-1", "task-2"]);
    let link = |id| TaskRelation { at: AT, by_team_id: Some("team-1".into()), ..blocks(id, "task-3") };
    assert_eq!(b.relations(), [link("task-1"), link("task-2")]);
    let off = apply(&mut b, "task-3", TaskChange::RemoveBlocker { id: "task-1".into() }, &lead()).unwrap();
    assert_eq!(keys(&b.blockers_of(&off)), ["task-2"]);
    // By the change's own rules: a working role may not.
    assert_eq!(apply(&mut b, "task-3", TaskChange::AddBlocker { id: "task-1".into() }, &impl1()), Err(TaskRefusal::NotYoursToAssign { field: TaskField::BlockedBy }));
}

#[test]
fn keys_and_an_epic_are_trimmed_as_the_page_trims_them() {
    // U+FEFF is a space to JavaScript, U+0085 is not.
    let mut b = board(vec![epic("task-1"), task("task-2"), task("task-3")], vec![]);
    let set = apply(&mut b, "task-3", TaskChange::BlockedBy { to: ids(&["\u{feff}task-2"]) }, &lead()).unwrap();
    assert_eq!(keys(&b.blockers_of(&set)), ["task-2"]);
    let under = apply(&mut b, "task-3", TaskChange::Parent { to: Some("\u{feff}task-1".into()) }, &lead()).unwrap();
    assert_eq!(b.epic_of(&under).map(|epic| epic.id.as_str()), Some("task-1"));
    assert_eq!(apply(&mut b, "task-2", TaskChange::BlockedBy { to: ids(&["\u{85}task-3"]) }, &lead()), Err(TaskRefusal::UnknownBlocker { ids: ids(&["\u{85}task-3"]) }));
    assert_eq!(apply(&mut b, "task-2", TaskChange::Parent { to: Some("\u{85}task-1".into()) }, &lead()), Err(TaskRefusal::UnknownEpic { id: "\u{85}task-1".into() }));
}

#[test]
fn a_set_of_blockers_is_logged_in_board_order_whatever_order_it_was_named_in() {
    let mut b = board(vec![task("task-1"), task("task-2"), task("task-3")], vec![]);
    let set = apply(&mut b, "task-3", TaskChange::BlockedBy { to: ids(&["task-2", "task-1"]) }, &lead()).unwrap();
    assert_eq!(set.log.last(), Some(&entry(AT, &lead(), TaskField::BlockedBy, None, Some("task-1,task-2".into()))));
}

#[test]
fn every_comment_is_kept_with_ordinals_that_never_repeat() {
    let mut b = board(vec![held("task-1", Todo, "impl-2")], vec![]);
    for i in 0..250 {
        apply(&mut b, "task-1", TaskChange::Comment { body: format!(" note {i} ") }, &impl1()).unwrap();
    }
    let t = b.find("task-1").unwrap();
    assert_eq!(t.comments.iter().map(|comment| comment.n).collect::<Vec<_>>(), (1..=250).collect::<Vec<_>>());
    assert_eq!(t.comments[0], TaskComment { author_team_id: Some("team-1".into()), n: 1, at: AT, from: "impl-1".into(), body: "note 0".into() });
    assert!(t.log.is_empty(), "a comment is the thread's, not the log's");
    let gapped = Task { comments: vec![TaskComment { author_team_id: None, n: 7, at: 1, from: "lead".into(), body: "c".into() }], ..task("task-1") };
    assert_eq!(alone(gapped, TaskChange::Comment { body: "next".into() }, &Actor::User).unwrap().comments[1].n, 8);
}

#[test]
fn any_member_attaches_artifacts_and_the_person_signs_as_user() {
    let t = held("task-1", Todo, "impl-2");
    let attached = alone(t.clone(), TaskChange::Artifacts { to: ids(&["kd-tasks", "", "kd-tasks"]) }, &impl1()).unwrap();
    assert_eq!(attached.artifacts, ["kd-tasks"]);
    assert_eq!(attached.log, [entry(AT, &impl1(), TaskField::Artifacts, None, Some("kd-tasks".into()))]);
    assert_eq!(alone(t, TaskChange::Comment { body: "looks right".into() }, &Actor::User).unwrap().comments[0].from, "user");
}

#[test]
fn a_brief_edit_keeps_the_previous_brief_as_a_version_and_the_log_says_which_replaced_which() {
    let mut b = board(vec![Task { body: "first".into(), ..held("task-1", Todo, "lead") }], vec![]);
    let once = apply(&mut b, "task-1", TaskChange::Body { to: "second".into() }, &lead()).unwrap();
    assert_eq!((once.body.as_str(), once.body_v), ("second", 2));
    assert_eq!(once.briefs, [TaskBrief { v: 1, body: "first".into() }]);
    assert_eq!(once.log, [entry(AT, &lead(), TaskField::Body, Some("1".into()), Some("2".into()))]);
    let twice = apply(&mut b, "task-1", TaskChange::Body { to: "third".into() }, &lead()).unwrap();
    assert_eq!(twice.briefs, [TaskBrief { v: 1, body: "first".into() }, TaskBrief { v: 2, body: "second".into() }]);
    assert_eq!(twice.body_v, 3);
    let same = apply(&mut b, "task-1", TaskChange::Body { to: "third".into() }, &lead()).unwrap();
    assert!(Arc::ptr_eq(&same, &twice), "the same brief again is no edit");
}

#[test]
fn the_whole_log_is_kept_oldest_first() {
    let mut b = board(vec![held("task-1", Todo, "lead")], vec![]);
    for i in 0..520 {
        let to = if i % 2 == 1 { TaskPriority::High } else { TaskPriority::Low };
        apply(&mut b, "task-1", TaskChange::Priority { to }, &lead()).unwrap();
    }
    let t = b.find("task-1").unwrap();
    assert_eq!(t.log.len(), 520);
    assert_eq!(t.log[0], entry(AT, &lead(), TaskField::Priority, Some("normal".into()), Some("low".into())));
}

fn labelled(t: Task, to: &[&str], actor: &Actor) -> Result<Arc<Task>, TaskRefusal> {
    alone(t, TaskChange::Labels { to: ids(to) }, actor)
}

#[test]
fn labels_are_kept_as_words_and_a_bad_one_or_too_many_are_refused() {
    assert_eq!(labelled(task("task-1"), &["  Copy Edit ", "ui", "UI", "big__deal", "-dash-"], &lead()).unwrap().labels, ["big-deal", "copy-edit", "dash", "ui"]);
    assert_eq!(labelled(task("task-1"), &["ok", "a/b"], &lead()), Err(TaskRefusal::BadLabel { label: "a/b".into(), max: LABEL_MAX }));
    let five = ["a", "b", "c", "d", "e"];
    assert!(labelled(task("task-1"), &[&five[..], &["A"]].concat(), &lead()).is_ok());
    assert_eq!(labelled(task("task-1"), &[&five[..], &["f"]].concat(), &lead()), Err(TaskRefusal::TooManyLabels { max: LABELS_MAX }));
}

#[test]
fn labels_are_the_lead_s_and_the_person_s_on_any_task_and_the_assignee_s_on_its_own() {
    let theirs = held("task-1", Todo, "impl-2");
    assert!(labelled(held("task-1", Todo, "impl-1"), &["ui"], &impl1()).is_ok());
    assert_eq!(labelled(theirs.clone(), &["ui"], &impl1()), Err(TaskRefusal::NotYoursToLabel { assignee: Some("impl-2".into()) }));
    assert_eq!(labelled(task("task-1"), &["ui"], &impl1()), Err(TaskRefusal::NotYoursToLabel { assignee: None }));
    assert!(labelled(theirs.clone(), &["ui"], &lead()).is_ok());
    assert!(labelled(theirs, &["ui"], &Actor::User).is_ok());
}

#[test]
fn labels_are_logged_as_they_were_and_are_and_a_reordering_or_a_repeat_is_no_edit() {
    let t = Task { labels: ids(&["design", "ui"]), ..task("task-1") };
    let edited = labelled(t.clone(), &["ui"], &lead()).unwrap();
    assert_eq!(edited.log, [entry(AT, &lead(), TaskField::Labels, Some("design,ui".into()), Some("ui".into()))]);
    let mut b = board(vec![t], vec![]);
    let same = apply(&mut b, "task-1", TaskChange::Labels { to: ids(&["UI", "design"]) }, &lead()).unwrap();
    assert!(Arc::ptr_eq(&same, b.find("task-1").unwrap()));
    assert_eq!(labelled(task("task-1"), &["ui"], &lead()).unwrap().log[0].was, None);
}

#[test]
fn artifacts_attached_and_taken_off_one_at_a_time_leave_the_rest_as_they_stand() {
    let mut b = board(vec![Task { artifacts: ids(&["kd-a"]), ..task("task-1") }], vec![]);
    let mut change = |change: TaskChange| apply(&mut b, "task-1", change, &impl1()).unwrap();
    // Two asked one after the other, neither having seen the other land.
    change(TaskChange::AddArtifact { id: "kd-b".into() });
    let both = change(TaskChange::AddArtifact { id: "kd-c".into() });
    assert_eq!(both.artifacts, ["kd-a", "kd-b", "kd-c"]);
    assert_eq!(both.log.last(), Some(&entry(AT, &impl1(), TaskField::Artifacts, Some("kd-a,kd-b".into()), Some("kd-a,kd-b,kd-c".into()))));
    let same = change(TaskChange::AddArtifact { id: "kd-a".into() });
    assert!(Arc::ptr_eq(&same, &both), "one attached already changes nothing");
    assert_eq!(change(TaskChange::RemoveArtifact { id: "kd-b".into() }).artifacts, ["kd-a", "kd-c"]);
    let left = change(TaskChange::RemoveArtifact { id: "kd-gone".into() });
    assert_eq!((left.artifacts.clone(), left.log.len()), (ids(&["kd-a", "kd-c"]), 3));
}

#[test]
fn one_label_is_added_by_the_set_s_rule_to_the_labels_as_they_stand() {
    let t = Task { labels: ids(&["design", "ui"]), ..task("task-1") };
    let add = |on: Task, label: &str, actor: &Actor| alone(on, TaskChange::AddLabel { label: label.into() }, actor);
    assert_eq!(add(t.clone(), "Copy Edit", &lead()).unwrap().labels, ["copy-edit", "design", "ui"]);
    let mut b = board(vec![t.clone()], vec![]);
    let same = apply(&mut b, "task-1", TaskChange::AddLabel { label: "UI".into() }, &lead()).unwrap();
    assert!(Arc::ptr_eq(&same, b.find("task-1").unwrap()));
    let meanwhile = Task { labels: ids(&["design", "ui", "urgent"]), ..task("task-1") };
    assert_eq!(add(meanwhile, "copy", &lead()).unwrap().labels, ["copy", "design", "ui", "urgent"]);
    assert!(matches!(add(t.clone(), "a/b", &lead()), Err(TaskRefusal::BadLabel { .. })));
    assert!(matches!(add(t, "ui", &impl1()), Err(TaskRefusal::NotYoursToLabel { .. })));
}

#[test]
fn one_label_is_taken_off_by_name_however_spelled_leaving_the_rest() {
    let remove = |labels: &[&str], label: &str| alone(Task { labels: ids(labels), ..task("task-1") }, TaskChange::RemoveLabel { label: label.into() }, &lead()).unwrap().labels.clone();
    assert_eq!(remove(&["design", "ui"], "design"), ["ui"]);
    assert_eq!(remove(&["design", "ui"], " Design "), ["ui"]);
    assert_eq!(remove(&["design", "ui", "urgent"], "design"), ["ui", "urgent"]);
}

/// An epic, two tasks under it, a task under none, another team's epic, a
/// closed epic.
fn family(epic_status: TaskStatus, under_status: TaskStatus) -> Board {
    board(
        vec![
            Task { status: epic_status, ..epic("task-1") },
            in_status("task-2", under_status),
            in_status("task-3", Done),
            task("task-4"),
            Task { team_id: Some("team-2".into()), ..epic("task-5") },
            Task { status: Done, ..epic("task-6") },
            epic("task-7"),
        ],
        vec![relation(RelationKind::ChildOf, "task-2", "task-1"), relation(RelationKind::ChildOf, "task-3", "task-1")],
    )
}

#[test]
fn a_task_moves_between_epics_and_out_by_whoever_hands_out_work_one_epic_at_a_time_logged() {
    let mut b = family(InProgress, Todo);
    assert_eq!(apply(&mut b, "task-2", TaskChange::Parent { to: None }, &impl1()), Err(TaskRefusal::NotYoursToAssign { field: TaskField::Parent }));
    let moved = apply(&mut b, "task-2", TaskChange::Parent { to: Some("task-7".into()) }, &lead()).unwrap();
    assert_eq!(b.epic_of(&moved).map(|epic| epic.id.as_str()), Some("task-7"));
    assert_eq!(keys(&b.tasks_of_epic(b.find("task-1").unwrap())), ["task-3"]);
    assert_eq!(moved.log.last(), Some(&entry(AT, &lead(), TaskField::Parent, Some("task-1".into()), Some("task-7".into()))));
    let out = apply(&mut b, "task-2", TaskChange::Parent { to: None }, &Actor::User).unwrap();
    assert_eq!(b.epic_of(&out), None);
    assert_eq!(out.log.last(), Some(&entry(AT, &Actor::User, TaskField::Parent, Some("task-7".into()), None)));
    // The epic it is under already: nothing changes.
    let mut b = family(InProgress, Todo);
    let before = b.clone();
    assert!(apply(&mut b, "task-2", TaskChange::Parent { to: Some("task-1".into()) }, &lead()).is_ok());
    assert_eq!(b, before);
    // Under a task that is no epic, and an epic under that one, which keeps the
    // kind it was stored with.
    let under = apply(&mut b, "task-2", TaskChange::Parent { to: Some("task-4".into()) }, &lead()).unwrap();
    assert_eq!(b.epic_of(&under).map(|parent| parent.id.as_str()), Some("task-4"));
    let nested = apply(&mut b, "task-7", TaskChange::Parent { to: Some("task-2".into()) }, &lead()).unwrap();
    assert_eq!((nested.kind, keys(&b.parents_of(&nested))), (super::super::model::TaskKind::Epic, vec!["task-2".to_string(), "task-4".to_string()]));
    let before = b.clone();
    assert_eq!(
        apply(&mut b, "task-4", TaskChange::Parent { to: Some("task-7".into()) }, &lead()),
        Err(TaskRefusal::EpicWithinTask { id: "task-7".into(), task: "task-4".into() })
    );
    assert_eq!(b, before);
}

#[test]
fn reparenting_checks_the_child_and_both_parents_even_when_detaching() {
    let mut b = family(Todo, Todo);
    let put = |parent: &str| TaskChange::Parent { to: Some(parent.into()) };
    let other_lead = agent("lead", true, "team-2");
    assert_eq!(apply(&mut b, "task-2", put("task-5"), &lead()), Err(TaskRefusal::CrossTeamEpic { id: "task-5".into() }));
    let moved = apply(&mut b, "task-2", put("task-5"), &Actor::User).unwrap();
    assert_eq!(keys(&b.parents_of(&moved)), ["task-5"]);
    let before = b.clone();
    assert_eq!(apply(&mut b, "task-2", put("task-1"), &lead()), Err(TaskRefusal::CrossTeamEpic { id: "task-5".into() }));
    let detach = TaskChange::Parent { to: None };
    assert_eq!(apply(&mut b, "task-2", detach.clone(), &lead()), Err(TaskRefusal::CrossTeamEpic { id: "task-5".into() }));
    assert_eq!(apply(&mut b, "task-2", detach, &other_lead), Err(TaskRefusal::NotOnTeam));
    assert_eq!(b, before);
    apply(&mut b, "task-2", status(InProgress), &impl1()).unwrap();
    let raised = b.find("task-5").unwrap();
    assert_eq!(raised.status, InProgress);
    assert_eq!(raised.log.last().unwrap().author_team_id.as_deref(), Some("team-1"));
    assert_eq!(raised.team_id.as_deref(), Some("team-2"));
    let detached = apply(&mut b, "task-2", TaskChange::Parent { to: None }, &Actor::User).unwrap();
    assert_eq!(b.epic_of(&detached), None);
}

fn under(child: &str, parent: &str) -> TaskRelation {
    relation(RelationKind::ChildOf, child, parent)
}

/// task-1, in the backlog, over task-2, in progress, over task-3, to do, over
/// task-4, in `status` and impl-1's.
fn line(status: TaskStatus) -> Board {
    board(
        vec![held("task-1", Backlog, "lead"), in_status("task-2", InProgress), task("task-3"), held("task-4", status, "impl-1")],
        vec![under("task-2", "task-1"), under("task-3", "task-2"), under("task-4", "task-3")],
    )
}

fn statuses(b: &Board) -> Vec<TaskStatus> {
    b.tasks().iter().map(|task| task.status).collect()
}

#[test]
fn work_begun_puts_every_parent_not_begun_in_progress_up_to_the_top_with_it() {
    let mut b = line(Todo);
    let before = b.clone();
    apply(&mut b, "task-4", status(InProgress), &impl1()).unwrap();
    assert_eq!(statuses(&b), [InProgress; 4]);
    let raised = |id: &str| b.find(id).unwrap();
    let start = |was: &str| entry(AT, &impl1(), TaskField::Status, Some(was.into()), Some("in-progress".into()));
    assert_eq!((raised("task-1").log.as_slice(), raised("task-3").log.as_slice()), ([start("backlog")].as_slice(), [start("todo")].as_slice()));
    assert_eq!((raised("task-1").assignee.as_deref(), raised("task-3").assignee.as_deref()), (Some("lead"), None), "whoever began the work takes no parent");
    assert_eq!(raised("task-3").updated, AT);
    assert!(Arc::ptr_eq(raised("task-2"), before.find("task-2").unwrap()), "one in progress is left as it was, and does not end the way up");
    // Every status of work begun or done, whatever the ladder skipped.
    for to in [Review, Done] {
        let mut b = line(Todo);
        apply(&mut b, "task-4", status(to), &Actor::User).unwrap();
        assert_eq!(statuses(&b), [InProgress, InProgress, InProgress, to]);
    }
    for (from, to) in [(Todo, Backlog), (Todo, Cancelled), (Todo, Blocked), (Backlog, Blocked), (InProgress, Blocked), (Review, Blocked)] {
        let mut b = line(from);
        apply(&mut b, "task-4", status(to), &Actor::User).unwrap();
        assert_eq!(statuses(&b), [Backlog, InProgress, Todo, to], "no work begun");
    }
    // Marked as blocked before it was begun, it begins once it goes on.
    let mut b = line(Blocked);
    apply(&mut b, "task-4", status(InProgress), &impl1()).unwrap();
    assert_eq!(statuses(&b), [InProgress; 4]);
    // A parent held up, or handed in, says so still. Under one held up no work
    // begins, but what was begun goes on.
    for (parent, from) in [(Blocked, Review), (Review, Review), (Review, Todo)] {
        let mut b = board(vec![in_status("task-1", parent), held("task-2", from, "impl-1")], vec![under("task-2", "task-1")]);
        apply(&mut b, "task-2", status(InProgress), &impl1()).unwrap();
        assert_eq!(statuses(&b), [parent, InProgress]);
    }
    // Nor does any other change of work under way right a parent out of step.
    let mut b = line(Review);
    apply(&mut b, "task-4", TaskChange::Title { to: "Renamed".into() }, &lead()).unwrap();
    assert_eq!(statuses(&b), [Backlog, InProgress, Todo, Review]);
}

#[test]
fn a_parent_is_put_in_progress_whatever_holds_it_and_a_refused_start_puts_none() {
    // task-1 waits on task-5; task-4 on nothing.
    let waiting = |blocker: TaskRelation| {
        let b = line(Todo);
        board(b.tasks().iter().map(|task| (**task).clone()).chain([task("task-5")]).collect(), b.relations().iter().cloned().chain([blocker]).collect())
    };
    let mut b = waiting(blocks("task-5", "task-1"));
    b.replace_task(Arc::new(held("task-4", Review, "impl-1")));
    apply(&mut b, "task-4", status(InProgress), &impl1()).unwrap();
    assert_eq!(b.find("task-1").unwrap().status, InProgress, "work begun before goes on, and it is under way");
    for (blocker, refusal) in [
        (blocks("task-5", "task-1"), TaskRefusal::ParentWaits { id: "task-1".into(), blockers: ids(&["task-5"]), own: vec![] }),
        (blocks("task-5", "task-4"), TaskRefusal::BlockedByOpen { blockers: ids(&["task-5"]) }),
    ] {
        let mut b = waiting(blocker);
        let before = b.clone();
        assert_eq!(apply(&mut b, "task-4", status(InProgress), &impl1()), Err(refusal));
        assert_eq!(b, before);
    }
    // What waits with its parent is marked so, and the parent stays where it is.
    let mut b = waiting(blocks("task-5", "task-1"));
    apply(&mut b, "task-4", status(Blocked), &lead()).unwrap();
    assert_eq!(b.find("task-1").unwrap().status, Backlog);
}

#[test]
fn work_begun_put_under_a_parent_not_begun_puts_it_in_progress_too() {
    // task-2 over task-3; task-1 over none yet, itself under task-4.
    let put = |moved: TaskStatus, below: TaskStatus| {
        let mut b = board(vec![task("task-1"), in_status("task-2", moved), in_status("task-3", below), in_status("task-4", Backlog)], vec![under("task-3", "task-2"), under("task-1", "task-4")]);
        apply(&mut b, "task-2", TaskChange::Parent { to: Some("task-1".into()) }, &lead()).unwrap();
        let of = |id: &str| b.find(id).unwrap().status;
        (of("task-4"), of("task-1"), of("task-2"))
    };
    for begun in [InProgress, Review, Done] {
        assert_eq!(put(begun, Todo), (InProgress, InProgress, begun), "its own");
        assert_eq!(put(Todo, begun), (InProgress, InProgress, Todo), "that under it");
    }
    // Blocked says nothing of work begun, its own or under it.
    for (moved, below) in [(Todo, Todo), (Todo, Blocked), (Blocked, Todo), (Blocked, Blocked), (Cancelled, Cancelled)] {
        assert_eq!(put(moved, below), (Backlog, Todo, moved), "{moved:?} over {below:?}");
    }
}

#[test]
fn a_call_raises_the_parents_by_what_it_left_of_the_task_and_not_by_the_way_there() {
    // task-2 is under way, task-1 waits in the backlog and has none under it.
    let call = |asked: &[TaskChange]| {
        let mut b = board(vec![in_status("task-1", Backlog), held("task-2", InProgress, "impl-1")], vec![]);
        let task = Arc::clone(b.find("task-2").unwrap());
        transition(&mut b, &task, asked, &lead(), Context { roster: &roster(), at: AT }).unwrap();
        (statuses(&b), b.epic_of(b.find("task-2").unwrap()).map(|parent| parent.id.clone()))
    };
    let put = TaskChange::Parent { to: Some("task-1".into()) };
    let under = Some("task-1".to_string());
    assert_eq!(call(&[put.clone(), status(Todo)]), (vec![Backlog, Todo], under.clone()), "live work put there and sent back began nothing there");
    assert_eq!(call(&[status(Todo), put.clone()]), (vec![Backlog, Todo], under.clone()), "in whatever order it was asked");
    assert_eq!(call(&[put.clone(), status(Review)]), (vec![InProgress, Review], under.clone()));
    assert_eq!(call(&[put.clone(), status(Blocked)]), (vec![Backlog, Blocked], under.clone()), "held up there, it says of no work begun");
    assert_eq!(call(&[put.clone(), TaskChange::Priority { to: TaskPriority::High }]), (vec![InProgress, InProgress], under));
}

#[test]
fn a_parent_goes_back_only_once_nothing_under_it_is_under_way_the_person_too() {
    let under_way = |work: &[(&str, TaskStatus)]| {
        let named = work.iter().map(|(id, status)| super::super::refusal::OpenWork { id: (*id).into(), status: *status }).collect();
        Err(TaskRefusal::EpicHasWorkUnderWay { id: "task-1".into(), work: named })
    };
    // task-1 over task-2 over task-3 and task-4.
    let family = |second: TaskStatus, third: TaskStatus, fourth: TaskStatus| {
        board(vec![in_status("task-1", InProgress), in_status("task-2", second), in_status("task-3", third), in_status("task-4", fourth)], vec![under("task-2", "task-1"), under("task-3", "task-2"), under("task-4", "task-2")])
    };
    for actor in [lead(), Actor::User] {
        for to in [Todo, Backlog] {
            assert_eq!(apply(&mut family(Todo, Blocked, Done), "task-1", status(to), &actor), under_way(&[("task-3", Blocked)]));
            assert_eq!(apply(&mut family(InProgress, Review, Todo), "task-1", status(to), &actor), under_way(&[("task-2", InProgress), ("task-3", Review)]));
            assert_eq!(apply(&mut family(Todo, Done, Cancelled), "task-1", status(to), &actor).unwrap().status, to, "done work hinders nothing");
        }
        assert_eq!(reach(&family(Todo, Blocked, Done), "task-1", &actor), [Blocked, Review], "held up and handed in it may be");
    }
    for from in [InProgress, Blocked, Review] {
        let mut b = board(vec![in_status("task-1", from), in_status("task-2", Blocked)], vec![under("task-2", "task-1")]);
        assert_eq!(apply(&mut b, "task-1", status(Todo), &lead()), under_way(&[("task-2", Blocked)]), "{from:?}");
    }
    // One not begun itself is sent back from nothing: it goes between the queue
    // and the backlog with work marked as blocked under it.
    for (from, to) in [(Todo, Backlog), (Backlog, Todo)] {
        for actor in [lead(), Actor::User] {
            let mut b = board(vec![in_status("task-1", from), in_status("task-2", Blocked)], vec![under("task-2", "task-1")]);
            assert_eq!(apply(&mut b, "task-1", status(to), &actor).unwrap().status, to);
        }
    }
    // Work sent back leaves its parents where they are.
    let mut b = family(InProgress, InProgress, Todo);
    apply(&mut b, "task-3", status(Todo), &lead()).unwrap();
    apply(&mut b, "task-2", status(Backlog), &lead()).unwrap();
    assert_eq!(statuses(&b), [InProgress, Backlog, Todo, Todo]);
}

#[test]
fn an_epic_closes_only_once_its_work_is_the_person_held_to_it_as_every_agent_is() {
    let open = TaskRefusal::EpicHasOpenWork { id: "task-1".into(), open: vec![super::super::refusal::OpenWork { id: "task-2".into(), status: Todo }] };
    for actor in [lead(), Actor::User] {
        for to in [Done, Cancelled] {
            assert_eq!(apply(&mut family(Review, Todo), "task-1", status(to), &actor), Err(open.clone()));
        }
    }
    assert!(!reach(&family(Review, Todo), "task-1", &Actor::User).contains(&Done));
    assert_eq!(apply(&mut family(Review, Cancelled), "task-1", status(Done), &lead()).unwrap().status, Done);
    assert_eq!(apply(&mut family(Review, Todo), "task-1", status(InProgress), &lead()).unwrap().status, InProgress);
}

#[test]
fn no_loop_forms_between_an_epic_and_its_work_however_far() {
    // task-2 under the epic task-1; task-3 waits on the epic.
    let b = board(vec![epic("task-1"), task("task-2"), task("task-3"), task("task-4")], vec![relation(RelationKind::ChildOf, "task-2", "task-1"), blocks("task-1", "task-3")]);
    for blocker in ["task-1", "task-3"] {
        assert_eq!(apply(&mut b.clone(), "task-2", TaskChange::AddBlocker { id: blocker.into() }, &lead()), Err(TaskRefusal::CyclicBlocker { ids: ids(&[blocker]) }));
    }
    assert_eq!(keys(&blocker_candidates(&b, b.find("task-2").unwrap(), BlockerSide::BlockedBy).taken), ["task-4"]);
    // The other way: a task the epic already waits on goes under it in no way.
    assert_eq!(
        apply(&mut b.clone(), "task-3", TaskChange::Parent { to: Some("task-1".into()) }, &lead()),
        Err(TaskRefusal::CyclicEpic { id: "task-1".into(), ids: ids(&["task-3"]) })
    );
    assert_eq!(keys(&epic_candidates(&b, Joining::from(&**b.find("task-3").unwrap())).taken), ["task-4"], "nor under one that closes before it");
    assert!(apply(&mut b.clone(), "task-4", TaskChange::Parent { to: Some("task-1".into()) }, &lead()).is_ok());
}

#[test]
fn no_task_reopens_under_a_closed_epic_the_epic_first_the_person_too() {
    let closed = || board(vec![Task { status: Done, ..epic("task-1") }, in_status("task-2", Done)], vec![relation(RelationKind::ChildOf, "task-2", "task-1")]);
    let refused = Err(TaskRefusal::ClosedEpic { id: "task-1".into() });
    assert_eq!(apply(&mut closed(), "task-2", status(Todo), &lead()), refused);
    assert_eq!(apply(&mut closed(), "task-2", status(InProgress), &Actor::User), refused);
    let mut b = closed();
    apply(&mut b, "task-1", status(Todo), &lead()).unwrap();
    assert_eq!(apply(&mut b, "task-2", status(Todo), &lead()).unwrap().status, Todo);
}

#[test]
fn a_change_is_spelled_as_the_page_sends_it() {
    use serde_json::{from_value, json};
    assert_eq!(from_value::<TaskChange>(json!({ "kind": "claim" })).unwrap(), TaskChange::Claim);
    assert_eq!(from_value::<TaskChange>(json!({ "kind": "assign", "assignee": null })).unwrap(), TaskChange::Assign { assignee: None });
    assert_eq!(from_value::<TaskChange>(json!({ "kind": "status", "to": "in-progress" })).unwrap(), TaskChange::Status { to: InProgress });
    assert_eq!(from_value::<TaskChange>(json!({ "kind": "blockedBy", "to": ["task-1"] })).unwrap(), TaskChange::BlockedBy { to: ids(&["task-1"]) });
    assert_eq!(from_value::<TaskChange>(json!({ "kind": "parent", "to": null })).unwrap(), TaskChange::Parent { to: None });
    assert_eq!(from_value::<TaskChange>(json!({ "kind": "addBlocker", "id": "task-2" })).unwrap(), TaskChange::AddBlocker { id: "task-2".into() });
    assert_eq!(from_value::<TaskChange>(json!({ "kind": "removeLabel", "label": "ui" })).unwrap(), TaskChange::RemoveLabel { label: "ui".into() });
    assert_eq!(from_value::<TaskChange>(json!({ "kind": "comment", "body": "hi" })).unwrap(), TaskChange::Comment { body: "hi".into() });
    assert!(from_value::<TaskChange>(json!({ "kind": "rename", "to": "x" })).is_err());
}

#[test]
fn what_a_change_changed_is_read_off_the_task_and_its_links_as_a_command_reports_it() {
    use super::super::model::TaskField;
    let before = board(vec![task("task-1"), task("task-2"), epic("task-3")], vec![]);
    let changed = Task {
        team_id: Some("team-2".into()),
        assignment_v: 2,
        status: InProgress,
        assignee: Some("impl-1".into()),
        priority: TaskPriority::High,
        title: "Renamed".into(),
        body: "a brief".into(),
        artifacts: vec!["a".into()],
        labels: vec!["ui".into()],
        ..task("task-1")
    };
    let links = vec![blocks("task-2", "task-1"), relation(RelationKind::ChildOf, "task-1", "task-3")];
    let after = board(vec![changed.clone(), task("task-2"), epic("task-3")], links);
    assert_eq!(changed_fields(&before, &after, &changed), TaskField::ALL, "every field, in the order a command reports them");
    assert!(changed_fields(&before, &before, &before.tasks()[0]).is_empty(), "nothing changed, nothing said");
    let made = board(vec![task("task-1"), task("task-2"), epic("task-3"), task("task-4")], vec![]);
    assert!(changed_fields(&before, &made, &made.tasks()[3]).is_empty(), "a task made is new, not changed");
    let rekeyed = Task { id: "task-9".into(), ..task("task-1") };
    let renamed = board(vec![rekeyed.clone(), task("task-2"), epic("task-3")], vec![]);
    assert!(changed_fields(&before, &renamed, &rekeyed).is_empty(), "a key is no field of it");
}
