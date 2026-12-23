//! A parent's family: the tasks under a task, at any depth, and the rules
//! that keep it whole — a task stands under one of its own team, open work
//! only under an open parent, and no loop runs through a parent's close: none
//! stands under its own descendant. Each of these asks of the direct link
//! alone, and so holds at every depth. And a parent is under way while work
//! under it is: it is put in progress with the first, and not sent back while
//! any is. These rules bind the person as they bind every agent.

use std::sync::Arc;

use super::board::Board;
use super::change::{entry, logged};
use super::model::{Task, TaskField, TaskStatus};
use super::offer::Offer;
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

/// The tasks a picker shows of those `task` could be put under: its team's but
/// the task itself and the one it is under, in board order, each as the parent
/// rule takes it or not. A closed task takes no open one, so of an open task
/// they are the open ones; a closed one refused is left out too.
pub fn epic_candidates<'a>(board: &'a Board, task: Joining<'_>) -> Offer<'a> {
    let own = task.uid.and_then(|uid| board.by_uid(uid));
    let current = own.and_then(|task| board.epic_of(task));
    // A parent that already waits on the task, seen from the task's own end.
    // One being made has nothing after it.
    let before = task.uid.map(|uid| board.transitive_blockers(uid)).unwrap_or_default();
    let problem = |epic: &Task| unfit(task, epic).or_else(|| looped(own?, epic, before.contains(epic.uid.as_str())));
    let shown = board.tasks_of_team(task.team_id).filter(|epic| {
        Some(epic.uid.as_str()) != task.uid && current.is_none_or(|current| current.uid != epic.uid) && (epic.status.is_open() || problem(epic).is_none())
    });
    Offer::of(shown, problem)
}

/// The tasks a picker shows of those that could be put under `epic`: its team's
/// open ones but itself and those right under it, in board order, each as the
/// parent rule takes it or not — one under another parent too, which it leaves.
pub fn epic_task_candidates<'a>(board: &'a Board, epic: &Task) -> Offer<'a> {
    let after = board.transitive_waiters(&epic.uid);
    let shown = board
        .tasks_of_team(&epic.team_id)
        .filter(|task| task.status.is_open() && task.uid != epic.uid && board.epic_of(task).is_none_or(|parent| parent.uid != epic.uid));
    Offer::of(shown, |task| unfit(Joining::from(task), epic).or_else(|| looped(task, epic, after.contains(task.uid.as_str()))))
}

/// The refusal of `task` under `epic` for the loop it would close, when it
/// `closes` one: what [`parent_problem`] says, by a walk made once for many.
fn looped(task: &Task, epic: &Task, closes: bool) -> Option<TaskRefusal> {
    closes.then(|| TaskRefusal::CyclicEpic { id: epic.id.clone(), ids: vec![task.id.clone()] })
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

/// Where a task stood before a call: its status, and the parent it was under,
/// by uid.
pub(super) struct Stood {
    status: TaskStatus,
    parent: Option<String>,
}

impl Stood {
    pub fn of(board: &Board, task: &Task) -> Stood {
        Stood { status: task.status, parent: board.epic_of(task).map(|parent| parent.uid.clone()) }
    }
}

/// Whether a call that found the task as it `stood` and left it as `now`
/// brought work under way, or done, to where it stands: it moved to such a
/// status, or is live work — its own or any under it — under another parent.
fn brings_work(board: &Board, stood: &Stood, now: &Task) -> bool {
    let begun = now.status != stood.status && (now.status.under_way() || now.status == TaskStatus::Done);
    let live = || now.status.under_way() || FamilyHold::of(board, now).under_way_below();
    begun || (Stood::of(board, now).parent != stood.parent && live())
}

/// Puts in progress every parent over `task` whose work has not begun, up to
/// the top, when the call that found it as it `stood` brought work under it:
/// signed as the call is, by `by` at `at`, which is how the log tells what
/// raised them
/// ([`super::moves::raised_by`]). It is nobody's own move, so it asks nothing
/// of the parents and leaves their holders. A parent in progress does not end
/// the way up: a stored board may have one not begun over it.
pub(super) fn raise_parents(board: &mut Board, stood: &Stood, task: &Task, by: &str, at: i64) {
    if !brings_work(board, stood, task) {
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
        let ids = |id: &str| epic_candidates(&b, Joining::from(at(&b, id))).taken.iter().map(|epic| epic.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids("task-4"), ["task-1", "task-2"]);
        assert_eq!(ids("task-2"), ["task-4"], "not the one it is under");
        assert_eq!(ids("task-3"), ["task-2", "task-4", "task-6"], "a closed task under a closed one too");
        assert_eq!(ids("task-1"), ["task-4"], "not one under itself");
        // A task being made is under none yet.
        let made = Joining { team_id: "team-1", status: TaskStatus::Todo, uid: None };
        assert_eq!(keys_of(epic_candidates(&b, made).taken), ["task-1", "task-2", "task-4"]);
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

    /// Both pickers walk the board once for all they show; the change walks it
    /// for the one asked. They say the same of every two tasks.
    #[test]
    fn the_pickers_say_of_every_task_what_the_change_would() {
        let b = deep();
        let says = |offer: Offer<'_>| {
            let taken = offer.taken.into_iter().map(|task| (task.id.clone(), None));
            let mut said: Vec<_> = taken.chain(offer.refused.into_iter().map(|(task, refusal)| (task.id.clone(), Some(refusal)))).collect();
            said.sort_by(|a, b| a.0.cmp(&b.0));
            said
        };
        for task in b.tasks() {
            let mates = || b.tasks_of_team(&task.team_id).filter(|other| other.uid != task.uid);
            let is_under = |child: &Task, parent: &Task| b.epic_of(child).is_some_and(|epic| epic.uid == parent.uid);
            let over = mates().filter(|other| !is_under(task, other)).map(|other| (other.id.clone(), parent_problem(&b, Joining::from(&**task), &other.id, &[])));
            // A closed parent is said nothing of.
            let over: Vec<_> = over.filter(|(id, problem)| at(&b, id).status.is_open() || problem.is_none()).collect();
            assert_eq!(says(epic_candidates(&b, Joining::from(&**task))), over, "over {}", task.id);
            let under = mates().filter(|other| other.status.is_open() && !is_under(other, task));
            let under: Vec<_> = under.map(|other| (other.id.clone(), parent_problem(&b, Joining::from(&**other), &task.id, &[]))).collect();
            assert_eq!(says(epic_task_candidates(&b, task)), under, "under {}", task.id);
        }
    }

    #[test]
    fn a_parent_s_picker_offers_the_open_tasks_that_could_go_under_it_now() {
        let b = family(TaskStatus::InProgress, TaskStatus::Todo);
        // Not task-2 or task-3, already under it; not the closed task-6; not
        // another team's; nor itself.
        let shown = epic_task_candidates(&b, at(&b, "task-1"));
        assert_eq!((keys_of(shown.taken), shown.refused), (vec!["task-4".to_string()], vec![]));
        // Open work enters no closed one: each says so.
        let shown = epic_task_candidates(&b, at(&b, "task-6"));
        assert!(shown.taken.is_empty() && shown.refused.iter().all(|(_, refusal)| *refusal == TaskRefusal::ClosedEpic { id: "task-6".into() }));
        assert_eq!(shown.refused.len(), 3);
        // A task under another parent may leave it; one over the parent is refused.
        let other = board(vec![task("task-1"), task("task-2"), task("task-3")], vec![relation(RelationKind::ChildOf, "task-3", "task-2")]);
        assert_eq!(keys_of(epic_task_candidates(&other, at(&other, "task-1")).taken), ["task-2", "task-3"]);
        let shown = epic_task_candidates(&other, at(&other, "task-3"));
        assert_eq!(keys_of(shown.taken), ["task-1"]);
        assert_eq!(shown.refused, [(other.find("task-2").unwrap(), TaskRefusal::CyclicEpic { id: "task-3".into(), ids: vec!["task-2".into()] })]);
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
        assert_eq!(keys_of(epic_candidates(&b, Joining::from(at(&b, "task-3"))).taken), ["task-4"], "task-2 closes before it too");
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
