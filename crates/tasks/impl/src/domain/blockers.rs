//! What a task may wait on: a task of its own team that exists, is neither the
//! task itself nor under it, and does not come after it however far down
//! ([`Order`]) — one rule, asked by the change, the create and every picker
//! alike.

use std::collections::BTreeSet;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::board::{keys, Board};
use super::family::{parent_problem, Joining};
use super::model::{Task, TaskStatus};
use super::offer::Offer;
use super::order::Order;
use super::refusal::TaskRefusal;

/// Why one task cannot be a blocker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fault {
    /// It is the waiting task itself.
    Itself,
    Unknown,
    /// It is another team's.
    Foreign,
    /// It stands under the waiting task, which closes only after it, and holds
    /// all under it while it waits.
    Under,
    /// It already waits on the waiting task, or on work under it: the link
    /// would close a loop, a deadlock the board would never surface but as
    /// "nothing is issuable".
    Cyclic,
}

impl Fault {
    /// Every fault, in the order they are named in.
    const ALL: [Fault; 5] = [Fault::Itself, Fault::Unknown, Fault::Foreign, Fault::Under, Fault::Cyclic];

    /// The refusal of the blockers `ids`, each at this fault.
    fn refusal(self, ids: Vec<String>) -> TaskRefusal {
        match self {
            Fault::Itself => TaskRefusal::SelfBlocker,
            Fault::Unknown => TaskRefusal::UnknownBlocker { ids },
            Fault::Foreign => TaskRefusal::CrossTeamBlocker { ids },
            Fault::Under => TaskRefusal::SubtaskBlocker { ids },
            Fault::Cyclic => TaskRefusal::CyclicBlocker { ids },
        }
    }
}

/// What is wrong with `id` as a blocker of `waiting` (none for a task being
/// made, which nothing waits on yet), or nothing. `loops` says how the link
/// would close a loop, if it would: the caller walks the board once for all it
/// asks.
fn fault(board: &Board, waiting: Option<&Task>, team_id: &str, id: &str, loops: impl Fn(&Task) -> Option<Fault>) -> Option<Fault> {
    if waiting.is_some_and(|waiting| waiting.id == id) {
        return Some(Fault::Itself);
    }
    let Some(blocker) = board.find(id) else { return Some(Fault::Unknown) };
    if blocker.team_id != team_id {
        return Some(Fault::Foreign);
    }
    loops(blocker)
}

/// Whether `task` (none for a task being made, of `team_id`) may wait on
/// every one of `ids`; refused naming every one of the first kind of fault
/// found, in this order: itself, unknown, another team's, under it, a loop. A
/// loop is asked of a new link alone: one an older file brought stays till it
/// is taken off, and stands in the way of no other change.
pub fn validate_blockers(board: &Board, task: Option<&Task>, team_id: &str, ids: &[String]) -> Result<(), TaskRefusal> {
    let linker = task.map(|task| Linker::new(board, task, BlockerSide::BlockedBy));
    let loops = |blocker: &Task| linker.as_ref().filter(|linker| !linker.current.contains(&blocker.id))?.loops(blocker);
    let faults: Vec<(&String, Option<Fault>)> = ids.iter().map(|id| (id, fault(board, task, team_id, id, loops))).collect();
    let of = |kind: Fault| -> Vec<String> { faults.iter().filter(|(_, found)| *found == Some(kind)).map(|(id, _)| (*id).clone()).collect() };
    let first = Fault::ALL.into_iter().map(|kind| (kind, of(kind))).find(|(_, ids)| !ids.is_empty());
    first.map_or(Ok(()), |(kind, ids)| Err(kind.refusal(ids)))
}

/// Which side of a blocker link a task is to stand on: it waits on the other
/// (`blocked-by`), or the other waits on it (`blocks`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export, export_to = "tasks/")]
pub enum BlockerSide {
    BlockedBy,
    Blocks,
}

/// The tasks a picker shows of those `task` could be linked to as `side` says:
/// its team's open ones but itself and those linked so already, in board order,
/// each as the `blockedBy` change on the waiting end would take it or not.
pub fn blocker_candidates<'a>(board: &'a Board, task: &Task, side: BlockerSide) -> Offer<'a> {
    let linker = Linker::new(board, task, side);
    Offer::of(board.tasks_of_team(&task.team_id).filter(|other| linker.shows(other)), |other| linker.problem(other))
}

/// Whether any task could be linked to `task` as `side` says — stopping at
/// the first.
pub fn has_blocker_candidate(board: &Board, task: &Task, side: BlockerSide) -> bool {
    let linker = Linker::new(board, task, side);
    board.tasks_of_team(&task.team_id).any(|other| linker.shows(other) && linker.problem(other).is_none())
}

/// The team's open tasks a task made now under `epic` (none for one under no
/// epic) could wait on, in board order. By the rules the create asks: an epic
/// closes after its tasks, so its new task waits on neither the epic nor what
/// waits on it — and one the epic would not take at all waits on nothing.
pub fn new_task_blockers<'a>(board: &'a Board, team_id: &str, epic: Option<&str>) -> Vec<&'a Arc<Task>> {
    let mut offered: Vec<&Arc<Task>> =
        board.tasks_of_team(team_id).filter(|task| task.status.is_open() && fault(board, None, team_id, &task.id, |_| None).is_none()).collect();
    let Some(epic) = epic else { return offered };
    let uids: Vec<&str> = offered.iter().map(|task| task.uid.as_str()).collect();
    // The create names every blocker that would close a loop: asked once of
    // them all, the board is walked once.
    match parent_problem(board, Joining { team_id, status: TaskStatus::Todo, uid: None }, epic, &uids) {
        None => offered,
        Some(TaskRefusal::CyclicEpic { ids, .. }) => {
            let looped: BTreeSet<String> = ids.into_iter().collect();
            offered.retain(|task| !looped.contains(&task.id));
            offered
        }
        Some(_) => Vec::new(),
    }
}

/// The rule the links of a task on the board ask of each other task, with the
/// board walked once for the loop check — from `task`, whichever side it
/// stands on — not once per task offered: a team of two thousand would
/// otherwise take seconds.
struct Linker<'a> {
    board: &'a Board,
    task: &'a Task,
    side: BlockerSide,
    /// The tasks a link of `task` with which would have one wait on its own
    /// subtask: those under it when it is to wait, those over it when it is to
    /// be waited on. Itself too, which no caller asks of.
    family: BTreeSet<&'a str>,
    /// Those a link with which would close any other loop: what comes after
    /// `task`, or after work under it, when it is to wait; when it is to be
    /// waited on, what comes before it, and all over that.
    looped: BTreeSet<&'a str>,
    /// What `task` already waits on, by key.
    current: Vec<String>,
}

impl<'a> Linker<'a> {
    fn new(board: &'a Board, task: &'a Task, side: BlockerSide) -> Linker<'a> {
        let order = Order::of(board);
        let uid = task.uid.as_str();
        let (family, looped) = match side {
            BlockerSide::BlockedBy => (order.family(uid), order.after(order.family(uid))),
            BlockerSide::Blocks => (order.with_parents([uid]), order.with_parents(order.before([uid]))),
        };
        Linker { board, task, side, family, looped, current: keys(board.blockers_of(task)) }
    }

    /// Whether a picker has anything to say of `other`: a closed task holds
    /// nothing and waits on nothing, and a link is not made twice.
    fn shows(&self, other: &Task) -> bool {
        let linked = match self.side {
            BlockerSide::BlockedBy => self.current.contains(&other.id),
            BlockerSide::Blocks => self.board.blockers_of(other).iter().any(|blocker| blocker.id == self.task.id),
        };
        other.status.is_open() && other.uid != self.task.uid && !linked
    }

    /// The loop a link with `other` would close, or none.
    fn loops(&self, other: &Task) -> Option<Fault> {
        let uid = other.uid.as_str();
        if self.family.contains(uid) {
            return Some(Fault::Under);
        }
        self.looped.contains(uid).then_some(Fault::Cyclic)
    }

    /// Why the change would not link `other`, or nothing.
    fn problem(&self, other: &Task) -> Option<TaskRefusal> {
        let (blocker, found) = match self.side {
            BlockerSide::BlockedBy => (other, fault(self.board, Some(self.task), &self.task.team_id, &other.id, |_| self.loops(other))),
            BlockerSide::Blocks => (self.task, fault(self.board, Some(other), &other.team_id, &self.task.id, |_| self.loops(other))),
        };
        found.map(|fault| fault.refusal(vec![blocker.id.clone()]))
    }
}

#[cfg(test)]
mod tests {
    use super::super::model::{Task, TaskStatus};
    use super::super::support::{blocks, board, families, in_status, keys, task, under};
    use super::*;

    #[test]
    fn a_blocker_is_a_task_of_the_team_on_the_board_not_the_task_itself_and_no_loop() {
        let b = board(vec![task("task-1"), task("task-2"), Task { team_id: "team-2".into(), ..task("task-3") }], vec![blocks("task-1", "task-2")]);
        let a = &b.tasks()[0];
        let ids = |ids: &[&str]| ids.iter().map(|id| id.to_string()).collect::<Vec<_>>();
        assert_eq!(validate_blockers(&b, Some(a), "team-1", &ids(&["task-9"])), Err(TaskRefusal::UnknownBlocker { ids: ids(&["task-9"]) }));
        assert_eq!(validate_blockers(&b, Some(a), "team-1", &ids(&["task-3"])), Err(TaskRefusal::CrossTeamBlocker { ids: ids(&["task-3"]) }));
        assert_eq!(validate_blockers(&b, Some(a), "team-1", &ids(&["task-1"])), Err(TaskRefusal::SelfBlocker));
        // task-2 waits on task-1; task-1 waiting on task-2 closes the loop.
        assert_eq!(validate_blockers(&b, Some(a), "team-1", &ids(&["task-2"])), Err(TaskRefusal::CyclicBlocker { ids: ids(&["task-2"]) }));
        // The first kind found is named, every one of it.
        assert_eq!(
            validate_blockers(&b, Some(a), "team-1", &ids(&["task-3", "task-8", "task-9", "task-1"])),
            Err(TaskRefusal::SelfBlocker)
        );
        assert_eq!(
            validate_blockers(&b, Some(a), "team-1", &ids(&["task-3", "task-8", "task-9"])),
            Err(TaskRefusal::UnknownBlocker { ids: ids(&["task-8", "task-9"]) })
        );
        // A task being made is waited on by nothing: no loop to close.
        assert_eq!(validate_blockers(&b, None, "team-1", &ids(&["task-1", "task-2"])), Ok(()));
    }

    #[test]
    fn a_picker_offers_as_blockers_exactly_what_the_change_would_take() {
        let b = board(
            vec![
                task("task-1"),
                task("task-2"),
                task("task-3"),
                in_status("task-4", TaskStatus::Done),
                Task { team_id: "team-2".into(), ..task("task-5") },
                task("task-6"),
                // task-7 waits on task-8, which waits on task-1: task-1 waiting
                // on task-7 would close a loop, task-7 waiting on task-1 would not.
                task("task-7"),
                task("task-8"),
            ],
            vec![blocks("task-2", "task-1"), blocks("task-1", "task-6"), blocks("task-8", "task-7"), blocks("task-1", "task-8")],
        );
        let one = &b.tasks()[0];
        let shown = blocker_candidates(&b, one, BlockerSide::BlockedBy);
        assert_eq!(keys(&shown.taken), ["task-3"]);
        // Those that wait on it already, however far down, with the change's
        // own words; the closed one and another team's are not shown.
        let loops = |id: &str| validate_blockers(&b, Some(one), "team-1", &[id.to_string()]).expect_err("a loop");
        let refused: Vec<_> = shown.refused.iter().map(|(task, refusal)| (task.id.as_str(), refusal.clone())).collect();
        assert_eq!(refused, ["task-6", "task-7", "task-8"].map(|id| (id, loops(id))));
        // What could wait on task-1: not task-2, which it waits on, nor task-6
        // and task-8, which already do.
        let shown = blocker_candidates(&b, one, BlockerSide::Blocks);
        assert_eq!(keys(&shown.taken), ["task-3", "task-7"]);
        assert_eq!(keys(&shown.refused.iter().map(|(task, _)| *task).collect::<Vec<_>>()), ["task-2"]);
        assert_eq!(shown.refused[0].1, TaskRefusal::CyclicBlocker { ids: vec!["task-1".into()] }, "it is the blocker there");
        assert!(has_blocker_candidate(&b, one, BlockerSide::BlockedBy));
        let alone = board(vec![task("task-1"), in_status("task-2", TaskStatus::Done)], vec![]);
        assert!(!has_blocker_candidate(&alone, &alone.tasks()[0], BlockerSide::Blocks));
    }

    #[test]
    fn a_parent_waits_on_no_work_under_it_nor_on_what_waits_on_that_work() {
        let b = families();
        let says = |waiting: &str, on: &str| validate_blockers(&b, b.find(waiting).map(|task| &**task), "team-1", &[on.to_string()]).err();
        let own = |id: &str| Some(TaskRefusal::SubtaskBlocker { ids: vec![id.into()] });
        let cyclic = |id: &str| Some(TaskRefusal::CyclicBlocker { ids: vec![id.into()] });
        assert_eq!([says("task-1", "task-2"), says("task-1", "task-4")], [own("task-2"), own("task-4")], "at any depth");
        assert_eq!([says("task-11", "task-15"), says("task-11", "task-16")], [cyclic("task-15"), cyclic("task-16")], "it waits on task-13, two under");
        assert_eq!([says("task-4", "task-1"), says("task-4", "task-5"), says("task-9", "task-4")], [cyclic("task-1"), cyclic("task-5"), cyclic("task-4")], "by way of a parent");
        assert_eq!([says("task-4", "task-9"), says("task-3", "task-16"), says("task-12", "task-14")], [None, None, None]);
        // Seen from the other end, by the picker: the parents may not wait on it.
        let shown = blocker_candidates(&b, b.find("task-4").unwrap(), BlockerSide::Blocks);
        let refused: Vec<_> = shown.refused.into_iter().map(|(task, refusal)| (task.id.as_str(), Some(refusal))).collect();
        assert_eq!(refused, [("task-1", own("task-4")), ("task-2", own("task-4")), ("task-3", own("task-4")), ("task-9", cyclic("task-4")), ("task-10", cyclic("task-4"))]);
    }

    #[test]
    fn a_loop_already_stored_stands_in_the_way_of_no_other_link() {
        // task-1 waits on its own task-2, from an older file.
        let b = board(vec![task("task-1"), task("task-2"), task("task-3")], vec![under("task-2", "task-1"), blocks("task-2", "task-1")]);
        let says = |ids: &[&str]| validate_blockers(&b, Some(&b.tasks()[0]), "team-1", &ids.iter().map(ToString::to_string).collect::<Vec<_>>());
        assert_eq!([says(&["task-2", "task-3"]), says(&["task-3"]), says(&["task-2"])], [Ok(()), Ok(()), Ok(())]);
        let without = board(b.tasks().iter().map(|task| Task::clone(task)).collect(), vec![under("task-2", "task-1")]);
        assert!(validate_blockers(&without, Some(&without.tasks()[0]), "team-1", &["task-2".to_string()]).is_err(), "nor is it made again");
    }

    #[test]
    fn a_long_chain_is_answered_at_once_by_one_walk() {
        // task-1 waits on task-2, which waits on task-3, … down to task-2000.
        let length = 2000;
        let tasks = (1..=length).map(|n| task(&format!("task-{n}"))).collect();
        let links = (1..length).map(|n| blocks(&format!("task-{}", n + 1), &format!("task-{n}"))).collect();
        let b = board(tasks, links);
        let middle = &b.tasks()[1000];
        let waits_on = blocker_candidates(&b, middle, BlockerSide::BlockedBy).taken;
        let waited_by = blocker_candidates(&b, middle, BlockerSide::Blocks).taken;
        // It may wait on nothing above it (they wait on it), and on everything
        // below but the one it already waits on.
        assert!(!keys(&waits_on).contains(&"task-1".to_string()));
        assert_eq!(waits_on.len(), length - 1001 - 1);
        // Anything above may wait on it but the one that already does; nothing below may.
        assert_eq!(waited_by.len(), 1000 - 1);
        assert!(!keys(&waited_by).contains(&"task-2000".to_string()));
    }
}
