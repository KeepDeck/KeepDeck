//! What closes before what: the order every "would this link close a loop?"
//! is asked in, by the change and by every picker alike.
//!
//! A blocker closes before what waits on it, and a task before the parent it
//! is under. A parent's wait is its whole family's: work under it does not
//! begin before what the parent waits on is closed, so a blocker of a parent
//! comes before everything under it too, at any depth.
//!
//! The order judges a NEW link only. A board may carry a loop from an older
//! file: a walk goes once round it, and it is nobody's to refuse.

use std::collections::BTreeSet;

use super::board::Board;
use super::model::{RelationKind, Task};
use super::relations::{kinds, walk};

/// The order of a board's tasks, all by uid.
#[derive(Clone, Copy)]
pub struct Order<'a> {
    board: &'a Board,
    /// The task whose link to its own parent is left out.
    apart: Option<&'a str>,
}

impl<'a> Order<'a> {
    pub fn of(board: &'a Board) -> Order<'a> {
        Order { board, apart: None }
    }

    /// The order as it is once `task` has left its parent: what a move to
    /// another one is judged by, or it is refused for a loop that the move
    /// itself takes away.
    pub fn without_parent_of(board: &'a Board, task: &'a Task) -> Order<'a> {
        Order { board, apart: Some(&task.uid) }
    }

    /// Every task that closes after any of `uids`, those included.
    pub fn after(self, uids: impl IntoIterator<Item = &'a str>) -> BTreeSet<&'a str> {
        walk(uids, |at| {
            let mut next: BTreeSet<&str> = BTreeSet::new();
            for link in kinds(|rule| rule.orders_ends).flat_map(|kind| self.board.links_from(kind, at)) {
                if link.kind.gates_start() {
                    next.append(&mut self.family(&link.to));
                } else if self.apart != Some(at) {
                    next.insert(&link.to);
                }
            }
            next
        })
    }

    /// Every task that closes before any of `uids`, those included.
    pub fn before(self, uids: impl IntoIterator<Item = &'a str>) -> BTreeSet<&'a str> {
        walk(uids, |at| {
            let blockers = self.line(at).into_iter().flat_map(|uid| kinds(|rule| rule.gates_start).flat_map(move |kind| self.board.links_to(kind, uid)));
            self.children(at).chain(blockers.map(|link| link.from.as_str())).collect::<Vec<_>>()
        })
    }

    /// The task `uid` and every one under it.
    pub fn family(self, uid: &'a str) -> BTreeSet<&'a str> {
        walk([uid], |at| self.children(at))
    }

    /// Those of `uids` and every parent over them.
    pub fn with_parents(self, uids: impl IntoIterator<Item = &'a str>) -> BTreeSet<&'a str> {
        walk(uids, |at| self.parent(at))
    }

    fn line(self, uid: &'a str) -> BTreeSet<&'a str> {
        self.with_parents([uid])
    }

    fn parent(self, uid: &'a str) -> Option<&'a str> {
        self.board.links_from(RelationKind::ChildOf, uid).map(|link| link.to.as_str()).next().filter(|_| self.apart != Some(uid))
    }

    fn children(self, uid: &'a str) -> impl Iterator<Item = &'a str> {
        self.board.links_to(RelationKind::ChildOf, uid).map(|link| link.from.as_str()).filter(move |&child| self.apart != Some(child))
    }
}

#[cfg(test)]
mod tests {
    use super::super::blockers::{blocker_candidates, validate_blockers, BlockerSide};
    use super::super::family::{parent_problem, Joining};
    use super::super::support::{blocks, board, families, task, under};
    use super::*;

    fn uids(ids: &[usize]) -> BTreeSet<String> {
        ids.iter().map(|n| format!("uid-task-{n}")).collect()
    }

    fn owned(uids: BTreeSet<&str>) -> BTreeSet<String> {
        uids.into_iter().map(str::to_owned).collect()
    }

    #[test]
    fn a_wait_is_followed_both_ways_through_parents_and_all_under_them() {
        let b = families();
        let after = |n: usize| owned(Order::of(&b).after([format!("uid-task-{n}").as_str()].map(|uid| &*b.by_uid(uid).unwrap().uid)));
        let before = |n: usize| owned(Order::of(&b).before([format!("uid-task-{n}").as_str()].map(|uid| &*b.by_uid(uid).unwrap().uid)));
        assert_eq!(after(4), uids(&[1, 2, 3, 4, 5, 6]), "its parents, and what waits on them");
        assert_eq!(after(9), uids(&[1, 2, 3, 4, 5, 6, 9, 10]), "all under what waits on it");
        assert_eq!(before(4), uids(&[4, 9]), "what a parent waits on");
        assert_eq!(before(16), uids(&[13, 14, 15, 16]));
        assert_eq!(before(5), uids(&[2, 3, 4, 5, 9]), "all under what it waits on");
    }

    #[test]
    fn a_task_apart_from_its_parent_is_seen_from_neither_end_of_that_link() {
        let b = families();
        let apart = Order::without_parent_of(&b, b.find("task-3").unwrap());
        assert_eq!(owned(apart.family("uid-task-1")), uids(&[1, 2]));
        assert_eq!(owned(apart.before(["uid-task-1"])), uids(&[1, 2, 9]));
        assert_eq!(owned(apart.after(["uid-task-4"])), uids(&[3, 4]));
        assert_eq!(owned(apart.with_parents(["uid-task-4"])), uids(&[3, 4]));
    }

    #[test]
    fn a_loop_already_stored_is_walked_once_round() {
        let b = board(vec![task("task-1"), task("task-2"), task("task-3")], vec![blocks("task-2", "task-1"), blocks("task-1", "task-2"), under("task-3", "task-1"), blocks("task-3", "task-1")]);
        assert_eq!(owned(Order::of(&b).after(["uid-task-1"])), uids(&[1, 2, 3]));
        assert_eq!(owned(Order::of(&b).before(["uid-task-1"])), uids(&[1, 2, 3]));
    }

    /// Whether some task of the board would wait for itself, found the long
    /// way: every task's direct steps, joined until nothing is added.
    fn has_loop(b: &Board) -> bool {
        let place = |task: &Task| b.tasks().iter().position(|one| one.uid == task.uid).unwrap();
        let mut later: Vec<BTreeSet<usize>> = b.tasks().iter().map(|task| b.epic_of(task).map(|parent| place(parent)).into_iter().collect()).collect();
        for waiting in b.tasks() {
            let held: Vec<usize> = std::iter::once(waiting).chain(b.subtree_of(waiting)).map(|task| place(task)).collect();
            for blocker in b.blockers_of(waiting) {
                later[place(blocker)].extend(&held);
            }
        }
        loop {
            let joined: Vec<BTreeSet<usize>> = later.iter().map(|next| next.iter().flat_map(|&at| &later[at]).chain(next).copied().collect()).collect();
            if joined == later {
                return later.iter().enumerate().any(|(at, next)| next.contains(&at));
            }
            later = joined;
        }
    }

    /// The rules refuse a link for its loop just when the board with it would
    /// have one: no loop gets in, and no honest link is kept out.
    #[test]
    fn a_link_is_refused_just_when_the_board_with_it_has_a_loop() {
        let b = families();
        assert!(!has_loop(&b));
        let mates: Vec<_> = b.tasks_of_team("team-1").filter(|task| task.status.is_open()).collect();
        let mut refused = 0;
        for one in &mates {
            for other in mates.iter().filter(|other| other.uid != one.uid) {
                let mut moved = b.clone();
                moved.set_epic(one, Some(&other.uid), 2_000, None);
                assert_eq!(parent_problem(&b, Joining::from(&***one), &other.id, &[]).is_some(), has_loop(&moved), "{} under {}", one.id, other.id);
                let blockers: Vec<&str> = b.blockers_of(one).into_iter().chain([*other]).map(|task| task.uid.as_str()).collect();
                let mut waits = b.clone();
                waits.set_blockers(one, &blockers, 2_000, None);
                let looped = has_loop(&waits);
                assert_eq!(validate_blockers(&b, Some(one), "team-1", std::slice::from_ref(&other.id)).is_err(), looped, "{} waits on {}", one.id, other.id);
                let from_there = blocker_candidates(&b, other, BlockerSide::Blocks);
                assert_eq!(from_there.refused.iter().any(|(task, _)| task.uid == one.uid), looped, "{} blocks {}", other.id, one.id);
                refused += usize::from(looped) + usize::from(has_loop(&moved));
            }
        }
        assert!(refused > 50, "the board tries the rules: {refused}");
    }
}
