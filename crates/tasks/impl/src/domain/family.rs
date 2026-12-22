//! A parent's family: the tasks under a task, at any depth, and the rules
//! that keep it whole — a task stands under one of its own team, open work
//! only under an open parent, and no loop runs through a parent's close: none
//! stands under its own descendant. Each of these asks of the direct link
//! alone, and so holds at every depth. And a parent is under way while work
//! under it is: it is put in progress with the first, and not sent back while
//! any is. These rules bind the person as they bind every agent.

use std::sync::Arc;

use super::board::Board;
use super::change::{entry, logged, TaskChange};
use super::model::{Task, TaskField, TaskStatus};
use super::refusal::{OpenWork, TaskRefusal};

/// What the family rule reads of a task to put under a parent: its team and
/// status, and its uid once it is on the board — a task being made has
/// none yet.
#[derive(Clone, Copy, Debug)]
pub struct Joining<'a> {
    pub team_id: &'a str,
    pub status: TaskStatus,
    pub uid: Option<&'a str>,
}

impl<'a> From<&'a Task> for Joining<'a> {
    fn from(task: &'a Task) -> Joining<'a> {
        Joining { team_id: &task.team_id, status: task.status, uid: Some(&task.uid) }
    }
}

/// Whether open work may stand under `epic`: it is open itself. The one test
/// behind "a closed parent holds no open work", from whichever side it is asked.
pub fn admits_open_work(epic: &Task) -> bool {
    epic.status.is_open()
}

impl Board {
    /// The tasks right under `epic` still open, in board order — what its
    /// closing waits on. Those deeper are each held by the one over them.
    pub fn open_work_under(&self, epic: &Task) -> Vec<&Arc<Task>> {
        self.tasks_of_epic(epic).into_iter().filter(|task| task.status.is_open()).collect()
    }
}

/// What is wrong with putting `task` under the task `id`, or nothing — the
/// rule the create, the `parent` change and every picker ask. The parent is on
/// the board, of the task's team; open work enters no closed one; and no loop
/// forms. A parent closes only after its tasks, so it must wait on nothing the
/// task comes after: the task itself — a task under its own descendant is such
/// a loop — and `blockers`, the uids a task being made will wait on.
pub fn parent_problem(board: &Board, task: Joining<'_>, id: &str, blockers: &[&str]) -> Option<TaskRefusal> {
    let Some(epic) = board.find(id) else { return Some(TaskRefusal::UnknownEpic { id: id.into() }) };
    if let Some(problem) = unfit(task, epic) {
        return Some(problem);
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

/// What is wrong with `epic` as the parent of `task`, loops aside: the part of
/// the rule that reads the two tasks alone. A picker asks it of each task and
/// walks the board once for the loops of them all.
fn unfit(task: Joining<'_>, epic: &Task) -> Option<TaskRefusal> {
    if epic.team_id != task.team_id {
        return Some(TaskRefusal::CrossTeamEpic { id: epic.id.clone() });
    }
    (task.status.is_open() && !admits_open_work(epic)).then(|| TaskRefusal::ClosedEpic { id: epic.id.clone() })
}

/// The tasks `task` could be put under now — its team's, open (or any, for
/// a closed task), not the one it is under — in board order: what a picker
/// offers, so it never offers what the change refuses.
pub fn epic_candidates<'a>(board: &'a Board, task: Joining<'_>) -> Vec<&'a Arc<Task>> {
    let current = task.uid.and_then(|uid| board.by_uid(uid)).and_then(|task| board.epic_of(task)).map(|epic| epic.uid.as_str());
    // A parent that already waits on the task, seen from the task's own end.
    // One being made has nothing after it.
    let before = task.uid.map(|uid| board.transitive_blockers(uid)).unwrap_or_default();
    board
        .tasks_of_team(task.team_id)
        .filter(|epic| Some(epic.uid.as_str()) != current && !before.contains(epic.uid.as_str()) && unfit(task, epic).is_none())
        .collect()
}

/// The tasks that could be put under `epic` now — its team's, under no other,
/// that the parent rule admits — in board order: what its "add a task" offers,
/// so it never offers what the change refuses.
pub fn epic_task_candidates<'a>(board: &'a Board, epic: &'a Task) -> Vec<&'a Arc<Task>> {
    joining(board, epic).collect()
}

/// Whether any task could be put under `epic` now — stopping at the first.
pub fn has_epic_task_candidate(board: &Board, epic: &Task) -> bool {
    joining(board, epic).next().is_some()
}

fn joining<'a>(board: &'a Board, epic: &'a Task) -> impl Iterator<Item = &'a Arc<Task>> {
    let after = board.transitive_waiters(&epic.uid);
    board
        .tasks_of_team(&epic.team_id)
        .filter(move |task| !after.contains(task.uid.as_str()) && unfit(Joining::from(&***task), epic).is_none() && board.epic_of(task).is_none())
}

/// What `task`'s family holds it to: read off the board once, and asked of
/// every status it could go to.
pub struct FamilyHold<'a> {
    task: &'a Task,
    /// The parent it is under, when that one is closed.
    closed_epic: Option<&'a Arc<Task>>,
    /// The tasks right under it still open.
    open: Vec<&'a Arc<Task>>,
    /// The tasks under it, at any depth, that are under way.
    under_way: Vec<&'a Arc<Task>>,
}

impl<'a> FamilyHold<'a> {
    pub fn of(board: &'a Board, task: &'a Task) -> FamilyHold<'a> {
        FamilyHold {
            task,
            closed_epic: board.epic_of(task).filter(|epic| !admits_open_work(epic)),
            open: board.open_work_under(task),
            under_way: board.subtree_of(task).into_iter().filter(|under| under.status.under_way()).collect(),
        }
    }

    /// Whether any work under the task, at any depth, is under way.
    pub fn under_way_below(&self) -> bool {
        !self.under_way.is_empty()
    }

    /// What the move to `to` breaks of the family, or nothing: a parent does
    /// not close while a task right under it is open, a closed task does not
    /// reopen under a closed parent, and a parent is not sent back to where
    /// work has not begun while any under it is under way.
    pub fn problem(&self, to: TaskStatus) -> Option<TaskRefusal> {
        let named = |work: &[&Arc<Task>]| work.iter().map(|work| OpenWork { id: work.id.clone(), status: work.status }).collect();
        if !to.is_open() && !self.open.is_empty() {
            return Some(TaskRefusal::EpicHasOpenWork { id: self.task.id.clone(), open: named(&self.open) });
        }
        if !self.task.status.is_open() && to.is_open() {
            if let Some(epic) = self.closed_epic {
                return Some(TaskRefusal::ClosedEpic { id: epic.id.clone() });
            }
        }
        if to.not_begun() && self.under_way_below() {
            return Some(TaskRefusal::EpicHasWorkUnderWay { id: self.task.id.clone(), work: named(&self.under_way) });
        }
        None
    }
}

/// Whether `change`, which left the task as `next`, brought work under way, or
/// done, to where it stands now: a move to such a status, or live work — its
/// own or any under it — put under another parent.
fn brings_work(board: &Board, change: &TaskChange, next: &Task) -> bool {
    match change {
        TaskChange::Status { to } => to.under_way() || *to == TaskStatus::Done,
        TaskChange::Parent { .. } => next.status.under_way() || FamilyHold::of(board, next).under_way_below(),
        _ => false,
    }
}

/// Puts in progress every parent over `task` whose work has not begun, up to
/// the top, when `change` brought work under it: signed as the change is, by
/// `by` at `at`, which is how the log tells what raised them
/// ([`super::moves::raised_by`]). It is nobody's own move, so it asks nothing
/// of the parents and leaves their holders. A parent in progress does not end
/// the way up: a stored board may have one not begun over it.
pub(super) fn raise_parents(board: &mut Board, change: &TaskChange, task: &Task, by: &str, at: i64) {
    if !brings_work(board, change, task) {
        return;
    }
    let raised: Vec<Task> = board
        .parents_of(task)
        .into_iter()
        .filter(|parent| parent.status.not_begun())
        .map(|parent| {
            let start = entry(at, by, TaskField::Status, Some(parent.status.name().into()), Some(TaskStatus::InProgress.name().into()));
            Task { status: TaskStatus::InProgress, ..logged(parent, [start], at) }
        })
        .collect();
    for parent in raised {
        board.replace_task(Arc::new(parent));
    }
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
    fn a_task_goes_under_any_open_task_of_its_team_an_epic_under_one_too() {
        let b = family(TaskStatus::InProgress, TaskStatus::Todo);
        let work = Joining::from(at(&b, "task-4"));
        assert_eq!(parent_problem(&b, work, "task-1", &[]), None);
        assert_eq!(parent_problem(&b, work, "task-9", &[]), Some(TaskRefusal::UnknownEpic { id: "task-9".into() }));
        assert_eq!(parent_problem(&b, work, "task-2", &[]), None, "one that is under another");
        assert_eq!(parent_problem(&b, work, "task-5", &[]), Some(TaskRefusal::CrossTeamEpic { id: "task-5".into() }));
        assert_eq!(parent_problem(&b, work, "task-6", &[]), Some(TaskRefusal::ClosedEpic { id: "task-6".into() }));
        // Closed work may go under a closed epic: it brings nothing open.
        assert_eq!(parent_problem(&b, Joining::from(at(&b, "task-3")), "task-6", &[]), None);
        assert_eq!(parent_problem(&b, Joining::from(at(&b, "task-1")), "task-4", &[]), None, "with all under it");
    }

    #[test]
    fn a_picker_offers_the_tasks_a_task_could_go_under_now() {
        let b = family(TaskStatus::InProgress, TaskStatus::Todo);
        let ids = |id: &str| epic_candidates(&b, Joining::from(at(&b, id))).iter().map(|epic| epic.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids("task-4"), ["task-1", "task-2"]);
        assert_eq!(ids("task-2"), ["task-4"], "not the one it is under");
        assert_eq!(ids("task-3"), ["task-2", "task-4", "task-6"], "a closed task under a closed one too");
        assert_eq!(ids("task-1"), ["task-4"], "not one under itself");
        // A task being made is under none yet.
        let made = Joining { team_id: "team-1", status: TaskStatus::Todo, uid: None };
        assert_eq!(keys_of(epic_candidates(&b, made)), ["task-1", "task-2", "task-4"]);
    }

    /// task-1 over task-2 over task-3 over task-4; task-5 waits on task-2 and
    /// holds task-6; task-7 is closed, task-8 another team's.
    fn deep() -> Board {
        let under = |child: &str, parent: &str| relation(RelationKind::ChildOf, child, parent);
        board(
            vec![
                task("task-1"),
                epic("task-2"),
                task("task-3"),
                task("task-4"),
                task("task-5"),
                task("task-6"),
                in_status("task-7", TaskStatus::Done),
                Task { team_id: "team-2".into(), ..task("task-8") },
            ],
            vec![under("task-2", "task-1"), under("task-3", "task-2"), under("task-4", "task-3"), blocks("task-2", "task-5"), blocks("task-5", "task-6")],
        )
    }

    #[test]
    fn no_task_goes_under_itself_or_one_under_it_however_deep() {
        let b = deep();
        for (task, parent) in [("task-1", "task-1"), ("task-1", "task-2"), ("task-1", "task-3"), ("task-1", "task-4"), ("task-2", "task-4")] {
            let refused = Some(TaskRefusal::CyclicEpic { id: parent.into(), ids: vec![task.into()] });
            assert_eq!(parent_problem(&b, Joining::from(at(&b, task)), parent, &[]), refused, "{task} under {parent}");
        }
        // Up the same line, or to another place in it, is no loop.
        assert_eq!(parent_problem(&b, Joining::from(at(&b, "task-4")), "task-1", &[]), None);
        assert_eq!(parent_problem(&b, Joining::from(at(&b, "task-3")), "task-1", &[]), None);
    }

    /// Both pickers walk the board once for all they offer; the change walks it
    /// for the one asked. They say the same of every two tasks.
    #[test]
    fn the_pickers_offer_what_the_change_takes_and_no_more() {
        let b = deep();
        for task in b.tasks() {
            let takes = |parent: &Task, task: &Task| parent_problem(&b, Joining::from(task), &parent.id, &[]).is_none();
            let over: Vec<_> = b.tasks().iter().filter(|other| b.epic_of(task).is_none_or(|epic| epic.uid != other.uid) && takes(other, task)).collect();
            assert_eq!(keys_of(epic_candidates(&b, Joining::from(&**task))), keys_of(over), "over {}", task.id);
            let under: Vec<_> = b.tasks().iter().filter(|other| b.epic_of(other).is_none() && takes(task, other)).collect();
            assert_eq!(keys_of(epic_task_candidates(&b, task)), keys_of(under), "under {}", task.id);
        }
    }

    #[test]
    fn an_epic_s_picker_offers_the_tasks_that_could_go_under_it_now() {
        let b = family(TaskStatus::InProgress, TaskStatus::Todo);
        let ids = |id: &str| keys_of(epic_task_candidates(&b, at(&b, id)));
        // Not task-2 or task-3, already under it; not task-1 itself; not
        // another team's.
        assert_eq!(ids("task-1"), ["task-4", "task-6"], "a closed task too: it brings nothing open");
        assert!(has_epic_task_candidate(&b, at(&b, "task-1")));
        // Open work enters no closed epic.
        assert!(ids("task-6").is_empty());
        assert!(!has_epic_task_candidate(&b, at(&b, "task-6")));
        // Closed work under no epic may.
        let closed = board(vec![Task { status: TaskStatus::Done, ..epic("task-1") }, in_status("task-2", TaskStatus::Done), task("task-3")], vec![]);
        assert_eq!(keys_of(epic_task_candidates(&closed, at(&closed, "task-1"))), ["task-2"]);
        // A task already under another is not offered; that one is.
        let other = board(vec![task("task-1"), task("task-2"), task("task-3")], vec![relation(RelationKind::ChildOf, "task-3", "task-2")]);
        assert_eq!(keys_of(epic_task_candidates(&other, at(&other, "task-1"))), ["task-2"]);
        assert_eq!(keys_of(epic_task_candidates(&other, at(&other, "task-3"))), ["task-1"], "nor its own parent");
    }

    #[test]
    fn an_epic_closes_only_once_its_work_is_and_its_open_work_is_named() {
        let b = family(TaskStatus::Review, TaskStatus::Todo);
        let open = TaskRefusal::EpicHasOpenWork { id: "task-1".into(), open: vec![OpenWork { id: "task-2".into(), status: TaskStatus::Todo }] };
        assert_eq!(FamilyHold::of(&b, at(&b, "task-1")).problem(TaskStatus::Done), Some(open.clone()));
        assert_eq!(FamilyHold::of(&b, at(&b, "task-1")).problem(TaskStatus::Cancelled), Some(open));
        assert_eq!(FamilyHold::of(&b, at(&b, "task-1")).problem(TaskStatus::InProgress), None, "moving between open statuses is never held up");
        let closed = family(TaskStatus::Review, TaskStatus::Cancelled);
        assert_eq!(FamilyHold::of(&closed, at(&closed, "task-1")).problem(TaskStatus::Done), None);
        assert_eq!(keys_of(closed.open_work_under(at(&closed, "task-1"))), Vec::<String>::new());
        assert_eq!(keys_of(b.open_work_under(at(&b, "task-1"))), ["task-2"]);
        // Only those right under it, each held by its own.
        let b = deep();
        assert_eq!(keys_of(b.open_work_under(at(&b, "task-1"))), ["task-2"]);
        let held = TaskRefusal::EpicHasOpenWork { id: "task-3".into(), open: vec![OpenWork { id: "task-4".into(), status: TaskStatus::Todo }] };
        assert_eq!(FamilyHold::of(&b, at(&b, "task-3")).problem(TaskStatus::Done), Some(held), "a parent stored as a task too");
    }

    fn keys_of(tasks: Vec<&Arc<Task>>) -> Vec<String> {
        tasks.into_iter().map(|task| task.id.clone()).collect()
    }

    #[test]
    fn no_task_reopens_under_a_closed_epic_and_closed_to_closed_brings_nothing_open() {
        let b = board(vec![Task { status: TaskStatus::Done, ..epic("task-1") }, in_status("task-2", TaskStatus::Done)], vec![relation(RelationKind::ChildOf, "task-2", "task-1")]);
        assert_eq!(FamilyHold::of(&b, at(&b, "task-2")).problem(TaskStatus::Todo), Some(TaskRefusal::ClosedEpic { id: "task-1".into() }));
        assert_eq!(FamilyHold::of(&b, at(&b, "task-2")).problem(TaskStatus::Cancelled), None);
    }

    #[test]
    fn no_loop_forms_through_an_epic_s_close() {
        // task-2 under the epic task-1; task-3 waits on the epic.
        let b = board(vec![epic("task-1"), task("task-2"), task("task-3"), task("task-4")], vec![relation(RelationKind::ChildOf, "task-2", "task-1"), blocks("task-1", "task-3")]);
        let cyclic = Some(TaskRefusal::CyclicEpic { id: "task-1".into(), ids: vec!["task-3".into()] });
        assert_eq!(parent_problem(&b, Joining::from(at(&b, "task-3")), "task-1", &[]), cyclic);
        assert_eq!(keys_of(epic_candidates(&b, Joining::from(at(&b, "task-3")))), ["task-4"], "task-2 closes before it too");
        // A task being made that will wait on task-3 is under the same rule.
        let made = Joining { team_id: "team-1", status: TaskStatus::Todo, uid: None };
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
