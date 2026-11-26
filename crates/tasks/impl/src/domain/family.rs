//! An epic's family: the tasks under an epic, one level deep, and the rules
//! that keep it whole — work stands under an epic of its own team, open work
//! only under an open epic, and no loop runs through an epic's close
//! (`src/domain/tasks/transition.ts`, `board.ts`). These rules bind the person
//! as they bind every agent.

use std::sync::Arc;

use super::board::Board;
use super::model::{RelationKind, Task, TaskKind, TaskStatus};
use super::refusal::{OpenWork, TaskRefusal};

/// What the family rule reads of a task to put under an epic: its kind, team
/// and status, and its uid once it is on the board — a task being made has
/// none yet.
#[derive(Clone, Copy, Debug)]
pub struct Joining<'a> {
    pub kind: TaskKind,
    pub team_id: &'a str,
    pub status: TaskStatus,
    pub uid: Option<&'a str>,
}

impl<'a> From<&'a Task> for Joining<'a> {
    fn from(task: &'a Task) -> Joining<'a> {
        Joining { kind: task.kind, team_id: &task.team_id, status: task.status, uid: Some(&task.uid) }
    }
}

/// Whether open work may stand under `epic`: it is open itself. The one test
/// behind "a closed epic holds no open work", from whichever side it is asked.
pub fn admits_open_work(epic: &Task) -> bool {
    epic.status.is_open()
}

impl Board {
    /// The tasks under `epic` still open, in board order — what the epic's
    /// closing waits on.
    pub fn open_work_under(&self, epic: &Task) -> Vec<&Arc<Task>> {
        self.tasks_of_epic(epic).into_iter().filter(|task| task.status.is_open()).collect()
    }
}

/// What is wrong with putting `task` under the epic `id`, or nothing — the
/// rule the create, the `parent` change and every picker ask. The epic is on
/// the board and is an epic, of the task's team; the task is work (what each
/// end of the link must be is the table's); open work enters no closed epic;
/// and no loop forms. An epic closes only after its tasks, so the epic must
/// wait on nothing the task comes after: the task itself, and `blockers` —
/// the uids a task being made will wait on.
pub fn parent_problem(board: &Board, task: Joining<'_>, id: &str, blockers: &[&str]) -> Option<TaskRefusal> {
    if !task.kind.can_have_epic() {
        return Some(TaskRefusal::EpicUnderEpic);
    }
    let Some(epic) = board.find(id) else { return Some(TaskRefusal::UnknownEpic { id: id.into() }) };
    if RelationKind::ChildOf.rule().ends.map(|(_, to)| to) != Some(epic.kind) {
        return Some(TaskRefusal::NotAnEpic { id: id.into() });
    }
    if epic.team_id != task.team_id {
        return Some(TaskRefusal::CrossTeamEpic { id: id.into() });
    }
    if task.status.is_open() && !admits_open_work(epic) {
        return Some(TaskRefusal::ClosedEpic { id: id.into() });
    }
    let after = board.transitive_waiters(&epic.uid);
    let looped: Vec<String> = task
        .uid
        .into_iter()
        .chain(blockers.iter().copied())
        .filter(|uid| after.contains(uid))
        .map(|uid| board.by_uid(uid).map_or_else(|| uid.to_string(), |task| task.id.clone()))
        .collect();
    (!looped.is_empty()).then(|| TaskRefusal::CyclicEpic { id: id.into(), ids: looped })
}

/// The epics `task` could be put under now — its team's, open (or any, for
/// a closed task), not the one it is under — in board order: what a picker
/// offers, so it never offers what the change refuses.
pub fn epic_candidates<'a>(board: &'a Board, task: Joining<'_>) -> Vec<&'a Arc<Task>> {
    let current = task.uid.and_then(|uid| board.by_uid(uid)).and_then(|task| board.epic_of(task)).map(|epic| epic.uid.as_str());
    board
        .tasks_of_team(task.team_id)
        .filter(|epic| Some(epic.uid.as_str()) != current && parent_problem(board, task, &epic.id, &[]).is_none())
        .collect()
}

/// The tasks that could be put under `epic` now — its team's, under no epic,
/// that the parent rule admits — in board order: what the epic's "add a
/// task" offers, so it never offers what the change refuses.
pub fn epic_task_candidates<'a>(board: &'a Board, epic: &Task) -> Vec<&'a Arc<Task>> {
    board.tasks_of_team(&epic.team_id).filter(|task| joins(board, task, epic)).collect()
}

/// Whether any task could be put under `epic` now — stopping at the first.
pub fn has_epic_task_candidate(board: &Board, epic: &Task) -> bool {
    board.tasks_of_team(&epic.team_id).any(|task| joins(board, task, epic))
}

fn joins(board: &Board, task: &Task, epic: &Task) -> bool {
    board.epic_of(task).is_none() && parent_problem(board, Joining::from(task), &epic.id, &[]).is_none()
}

/// What a status move breaks of the family, or nothing: an epic does not
/// close while work under it is open, and a closed task does not reopen
/// under a closed epic.
pub fn epic_move_problem(board: &Board, task: &Task, to: TaskStatus) -> Option<TaskRefusal> {
    if task.kind == TaskKind::Epic && !to.is_open() {
        let open = board.open_work_under(task);
        if !open.is_empty() {
            return Some(TaskRefusal::EpicHasOpenWork { open: open.into_iter().map(|work| OpenWork { id: work.id.clone(), status: work.status }).collect() });
        }
    }
    if !task.status.is_open() && to.is_open() {
        if let Some(epic) = board.epic_of(task).filter(|epic| !admits_open_work(epic)) {
            return Some(TaskRefusal::ClosedEpic { id: epic.id.clone() });
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::super::model::{RelationKind, Task, TaskStatus};
    use super::super::support::{blocks, board, epic, in_status, relation, task};
    use super::*;

    /// An epic, two tasks under it, a task under none, another team's epic,
    /// a closed epic.
    fn family(epic_status: TaskStatus, under_status: TaskStatus) -> Board {
        board(
            vec![
                Task { status: epic_status, ..epic("task-1") },
                in_status("task-2", under_status),
                in_status("task-3", TaskStatus::Done),
                task("task-4"),
                Task { team_id: "team-2".into(), ..epic("task-5") },
                Task { status: TaskStatus::Done, ..epic("task-6") },
            ],
            vec![relation(RelationKind::ChildOf, "task-2", "task-1"), relation(RelationKind::ChildOf, "task-3", "task-1")],
        )
    }

    fn at<'a>(board: &'a Board, id: &str) -> &'a Task {
        board.find(id).expect("on the board")
    }

    #[test]
    fn work_goes_under_an_open_epic_of_its_team_and_nothing_else_does() {
        let b = family(TaskStatus::InProgress, TaskStatus::Todo);
        let work = Joining::from(at(&b, "task-4"));
        assert_eq!(parent_problem(&b, work, "task-1", &[]), None);
        assert_eq!(parent_problem(&b, work, "task-9", &[]), Some(TaskRefusal::UnknownEpic { id: "task-9".into() }));
        assert_eq!(parent_problem(&b, work, "task-2", &[]), Some(TaskRefusal::NotAnEpic { id: "task-2".into() }));
        assert_eq!(parent_problem(&b, work, "task-5", &[]), Some(TaskRefusal::CrossTeamEpic { id: "task-5".into() }));
        assert_eq!(parent_problem(&b, work, "task-6", &[]), Some(TaskRefusal::ClosedEpic { id: "task-6".into() }));
        // Closed work may go under a closed epic: it brings nothing open.
        assert_eq!(parent_problem(&b, Joining::from(at(&b, "task-3")), "task-6", &[]), None);
        assert_eq!(parent_problem(&b, Joining::from(at(&b, "task-6")), "task-1", &[]), Some(TaskRefusal::EpicUnderEpic));
    }

    #[test]
    fn a_picker_offers_the_epics_a_task_could_go_under_now() {
        let b = family(TaskStatus::InProgress, TaskStatus::Todo);
        let ids = |id: &str| epic_candidates(&b, Joining::from(at(&b, id))).iter().map(|epic| epic.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids("task-4"), ["task-1"]);
        assert!(ids("task-2").is_empty(), "not the one it is under");
        assert_eq!(ids("task-3"), ["task-6"]);
        assert!(ids("task-1").is_empty(), "an epic goes under none");
        // A task being made is under none yet.
        let made = Joining { kind: TaskKind::Task, team_id: "team-1", status: TaskStatus::Todo, uid: None };
        assert_eq!(epic_candidates(&b, made).iter().map(|epic| epic.id.as_str()).collect::<Vec<_>>(), ["task-1"]);
    }

    #[test]
    fn an_epic_s_picker_offers_the_tasks_that_could_go_under_it_now() {
        let b = family(TaskStatus::InProgress, TaskStatus::Todo);
        let ids = |id: &str| keys_of(epic_task_candidates(&b, at(&b, id)));
        // Not task-2 or task-3, already under it; not task-1, an epic; not
        // another team's.
        assert_eq!(ids("task-1"), ["task-4"]);
        assert!(has_epic_task_candidate(&b, at(&b, "task-1")));
        // Open work enters no closed epic.
        assert!(ids("task-6").is_empty());
        assert!(!has_epic_task_candidate(&b, at(&b, "task-6")));
        // Closed work under no epic may.
        let closed = board(vec![Task { status: TaskStatus::Done, ..epic("task-1") }, in_status("task-2", TaskStatus::Done), task("task-3")], vec![]);
        assert_eq!(keys_of(epic_task_candidates(&closed, at(&closed, "task-1"))), ["task-2"]);
        // A task already under another epic is not offered.
        let other = board(vec![epic("task-1"), epic("task-2"), task("task-3")], vec![relation(RelationKind::ChildOf, "task-3", "task-2")]);
        assert!(epic_task_candidates(&other, at(&other, "task-1")).is_empty());
        assert!(!has_epic_task_candidate(&other, at(&other, "task-1")));
    }

    #[test]
    fn an_epic_closes_only_once_its_work_is_and_its_open_work_is_named() {
        let b = family(TaskStatus::Review, TaskStatus::Todo);
        let open = TaskRefusal::EpicHasOpenWork { open: vec![OpenWork { id: "task-2".into(), status: TaskStatus::Todo }] };
        assert_eq!(epic_move_problem(&b, at(&b, "task-1"), TaskStatus::Done), Some(open.clone()));
        assert_eq!(epic_move_problem(&b, at(&b, "task-1"), TaskStatus::Cancelled), Some(open));
        assert_eq!(epic_move_problem(&b, at(&b, "task-1"), TaskStatus::InProgress), None, "moving between open statuses is never held up");
        let closed = family(TaskStatus::Review, TaskStatus::Cancelled);
        assert_eq!(epic_move_problem(&closed, at(&closed, "task-1"), TaskStatus::Done), None);
        assert_eq!(keys_of(closed.open_work_under(at(&closed, "task-1"))), Vec::<String>::new());
        assert_eq!(keys_of(b.open_work_under(at(&b, "task-1"))), ["task-2"]);
    }

    fn keys_of(tasks: Vec<&Arc<Task>>) -> Vec<String> {
        tasks.into_iter().map(|task| task.id.clone()).collect()
    }

    #[test]
    fn no_task_reopens_under_a_closed_epic_and_closed_to_closed_brings_nothing_open() {
        let b = board(vec![Task { status: TaskStatus::Done, ..epic("task-1") }, in_status("task-2", TaskStatus::Done)], vec![relation(RelationKind::ChildOf, "task-2", "task-1")]);
        assert_eq!(epic_move_problem(&b, at(&b, "task-2"), TaskStatus::Todo), Some(TaskRefusal::ClosedEpic { id: "task-1".into() }));
        assert_eq!(epic_move_problem(&b, at(&b, "task-2"), TaskStatus::Cancelled), None);
    }

    #[test]
    fn no_loop_forms_through_an_epic_s_close() {
        // task-2 under the epic task-1; task-3 waits on the epic.
        let b = board(vec![epic("task-1"), task("task-2"), task("task-3"), task("task-4")], vec![relation(RelationKind::ChildOf, "task-2", "task-1"), blocks("task-1", "task-3")]);
        let cyclic = Some(TaskRefusal::CyclicEpic { id: "task-1".into(), ids: vec!["task-3".into()] });
        assert_eq!(parent_problem(&b, Joining::from(at(&b, "task-3")), "task-1", &[]), cyclic);
        assert!(epic_candidates(&b, Joining::from(at(&b, "task-3"))).is_empty());
        // A task being made that will wait on task-3 is under the same rule.
        let made = Joining { kind: TaskKind::Task, team_id: "team-1", status: TaskStatus::Todo, uid: None };
        assert_eq!(parent_problem(&b, made, "task-1", &["uid-task-3"]), cyclic);
        // Work waiting on an epic it is not under is no loop.
        assert_eq!(parent_problem(&b, Joining::from(at(&b, "task-4")), "task-1", &[]), None);
    }

    #[test]
    fn open_work_stands_under_an_open_epic_only() {
        let statuses = [TaskStatus::Todo, TaskStatus::InProgress, TaskStatus::Review, TaskStatus::Done, TaskStatus::Cancelled];
        assert_eq!(statuses.map(|status| admits_open_work(&Task { status, ..epic("task-1") })), [true, true, true, false, false]);
    }
}
