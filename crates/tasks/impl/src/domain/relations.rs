//! Every question about how tasks are linked, answered in one place: a
//! board's links are records ([`TaskRelation`]), and nothing else reads or
//! rebuilds them — the rules, the views and the commands all ask here.
//!
//! Reading is tolerant of an end that is not on the board — a copy's source
//! on a disbanded team, tomorrow another workspace: such an end is absent,
//! and each question says what absent means for it.

use std::borrow::Borrow;
use std::collections::BTreeSet;
use std::sync::Arc;

use super::board::Board;
use super::model::{RelationKind, RelationRule, RelationTag, Task, TaskRelation};

/// Where a copy came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source<'a> {
    /// Its source, on the board.
    Task(&'a Arc<Task>),
    /// Its source has left the board.
    Gone,
}

/// The kinds of link whose rule has `column`, read from the table.
fn kinds(column: fn(RelationRule) -> bool) -> impl Iterator<Item = RelationKind> {
    RelationKind::ALL.into_iter().filter(move |kind| column(kind.rule()))
}

impl Board {
    /// The links into `uid` of every kind that gates the start.
    fn gates_into<'a>(&'a self, uid: &'a str) -> impl Iterator<Item = &'a TaskRelation> + 'a {
        kinds(|rule| rule.gates_start).flat_map(move |kind| self.links_to(kind, uid))
    }

    /// The tasks `task` waits on — by every kind that gates the start —
    /// present on the board, in board order: what its `blockedBy` reads as.
    pub fn blockers_of(&self, task: &Task) -> Vec<&Arc<Task>> {
        self.present(self.gates_into(&task.uid).map(|link| link.from.as_str()))
    }

    /// The blockers of `task` that still stand: open, and on the board. A
    /// blocker this board does not hold — a task leaves a board only with its
    /// team — holds nothing: a phantom that blocks for ever is the worse
    /// failure.
    pub fn open_blockers_of(&self, task: &Task) -> Vec<&Arc<Task>> {
        self.blockers_of(task).into_iter().filter(|blocker| !blocker.status.resolves_blocker()).collect()
    }

    /// The tasks waiting on `task` — the other side of every gating link —
    /// present, in board order.
    pub fn unblocks(&self, task: &Task) -> Vec<&Arc<Task>> {
        self.present(kinds(|rule| rule.gates_start).flat_map(|kind| self.links_from(kind, &task.uid)).map(|link| link.to.as_str()))
    }

    /// Where `task` was copied from, or `None` for a task that is no copy.
    pub fn copied_from(&self, task: &Task) -> Option<Source<'_>> {
        let link = self.links_from(RelationKind::CopiedFrom, &task.uid).next()?;
        Some(self.by_uid(&link.to).map_or(Source::Gone, Source::Task))
    }

    /// The copies made of `task` that are still on the board.
    pub fn copies_of(&self, task: &Task) -> Vec<&Arc<Task>> {
        self.present(self.links_to(RelationKind::CopiedFrom, &task.uid).map(|link| link.from.as_str()))
    }

    /// The epic `task` is under, when it is on the board; `None` for a task
    /// under none — or under one that is not here, which holds nothing.
    pub fn epic_of(&self, task: &Task) -> Option<&Arc<Task>> {
        let link = self.links_from(RelationKind::ChildOf, &task.uid).next()?;
        self.by_uid(&link.to)
    }

    /// The tasks under `epic` that are on the board, in board order.
    pub fn tasks_of_epic(&self, epic: &Task) -> Vec<&Arc<Task>> {
        self.present(self.links_to(RelationKind::ChildOf, &epic.uid).map(|link| link.from.as_str()))
    }

    /// Whether any task on the board stands under `task`.
    pub fn has_subtasks(&self, task: &Task) -> bool {
        self.links_to(RelationKind::ChildOf, &task.uid).any(|link| self.by_uid(&link.from).is_some())
    }

    /// Every parent over `task`, the nearest first, up to the top — each once,
    /// and never `task` itself: a loop in a stored file is walked once round.
    pub fn parents_of(&self, task: &Task) -> Vec<&Arc<Task>> {
        let mut parents: Vec<&Arc<Task>> = Vec::new();
        let mut next = self.epic_of(task);
        while let Some(parent) = next.filter(|parent| parent.uid != task.uid && parents.iter().all(|seen| seen.uid != parent.uid)) {
            parents.push(parent);
            next = self.epic_of(parent);
        }
        parents
    }

    /// Every task under `task`, however deep, in board order; not itself. A
    /// loop in a stored file is walked once round.
    pub fn subtree_of(&self, task: &Task) -> Vec<&Arc<Task>> {
        let under = walk(&task.uid, |at| self.links_to(RelationKind::ChildOf, at).map(|link| link.from.as_str()));
        self.present(under.into_iter().filter(|&uid| uid != task.uid))
    }

    /// Every task `uid` waits on, however far down — what it waits on, what
    /// that waits on, and so on, by every kind that orders its ends (a
    /// blocker, an epic's tasks before its close); `uid` itself included. One
    /// walk answers every "would this close a loop?" about it.
    pub fn transitive_blockers<'a>(&'a self, uid: &'a str) -> BTreeSet<&'a str> {
        walk(uid, |at| kinds(|rule| rule.orders_ends).flat_map(move |kind| self.links_to(kind, at)).map(|link| link.from.as_str()))
    }

    /// Every task that waits on `uid`, however far up — by the same order;
    /// `uid` itself included.
    pub fn transitive_waiters<'a>(&'a self, uid: &'a str) -> BTreeSet<&'a str> {
        walk(uid, |at| kinds(|rule| rule.orders_ends).flat_map(move |kind| self.links_from(kind, at)).map(|link| link.to.as_str()))
    }

    /// Where the wait of `task` starts: the open tasks reached from it through
    /// open blockers alone that wait on nothing open themselves, in board
    /// order. None in a loop that no other task holds — an old file may
    /// carry one.
    pub fn chain_starts(&self, task: &Task) -> Vec<&Arc<Task>> {
        let holding = |uid: &str| self.by_uid(uid).map(|task| self.open_blockers_of(task)).unwrap_or_default();
        let reached = walk(&task.uid, |at| holding(at).into_iter().map(|blocker| blocker.uid.as_str()));
        self.present(reached.into_iter().filter(|&uid| uid != task.uid && holding(uid).is_empty()))
    }

    /// Makes `task`'s blockers `blockers` (uids), as a diff: a link that stays
    /// keeps who made it and when, a new one is `by`'s at `at`, a dropped one
    /// goes. A blocker not on this board can't be named here, so it can't be
    /// un-named either: it stays, not this board's to judge. Answers whether
    /// the links changed.
    pub fn set_blockers(&mut self, task: &Task, blockers: &[&str], at: i64, by: Option<&str>) -> bool {
        let stays = |board: &Board, link: &TaskRelation| blockers.contains(&link.from.as_str()) || board.by_uid(&link.from).is_none();
        let current: Vec<&TaskRelation> = self.links_to(RelationKind::Blocks, &task.uid).collect();
        let mut had: BTreeSet<&str> = current.iter().map(|link| link.from.as_str()).collect();
        let added: Vec<TaskRelation> = blockers
            .iter()
            .filter(|&&uid| had.insert(uid))
            .map(|&uid| TaskRelation { kind: RelationTag::Known(RelationKind::Blocks), from: uid.into(), to: task.uid.clone(), at, by: by.map(str::to_owned) })
            .collect();
        if added.is_empty() && current.iter().all(|link| stays(self, link)) {
            return false;
        }
        let dropped = |link: &TaskRelation| link.kind == RelationTag::Known(RelationKind::Blocks) && link.to == task.uid && !stays(self, link);
        let relations = self.relations().iter().filter(|link| !dropped(link)).cloned().chain(added).collect();
        self.relink(relations);
        true
    }

    /// Puts `task` under the epic `epic` (a uid), or under none, as a diff:
    /// the same epic again keeps who put it there and when. One epic per
    /// task: the link to any other goes. Answers whether the links changed.
    pub fn set_epic(&mut self, task: &Task, epic: Option<&str>, at: i64, by: Option<&str>) -> bool {
        let current: Vec<&TaskRelation> = self.links_from(RelationKind::ChildOf, &task.uid).collect();
        let same = match epic {
            None => current.is_empty(),
            Some(epic) => current.len() == 1 && current[0].to == epic,
        };
        if same {
            return false;
        }
        let under = |link: &&TaskRelation| link.kind == RelationTag::Known(RelationKind::ChildOf) && link.from == task.uid;
        let added = epic.map(|epic| TaskRelation {
            kind: RelationTag::Known(RelationKind::ChildOf),
            from: task.uid.clone(),
            to: epic.into(),
            at,
            by: by.map(str::to_owned),
        });
        let relations = self.relations().iter().filter(|link| !under(link)).cloned().chain(added).collect();
        self.relink(relations);
        true
    }

    /// Takes the tasks `moving` (uids) out of every link that gates a start
    /// between one of them and a task on this board that stays — what tasks
    /// leaving their team take with them: a link among them goes with them,
    /// whole. A link whose other end is not here is not this board's to
    /// judge, and a fact (a copy's source) is no gate: both stay. Answers
    /// whether the links changed.
    pub fn without_gates(&mut self, moving: &BTreeSet<impl Borrow<str> + Ord>) -> bool {
        let stays = |board: &Board, other: &str| !moving.contains(other) && board.by_uid(other).is_some();
        self.unlink(|board, link| {
            link.kind.gates_start()
                && ((moving.contains(link.from.as_str()) && stays(board, &link.to)) || (moving.contains(link.to.as_str()) && stays(board, &link.from)))
        })
    }

    /// Adds `relation` — a copy's record of its source.
    pub(super) fn link(&mut self, relation: TaskRelation) {
        let mut relations = self.relations().to_vec();
        relations.push(relation);
        self.relink(relations);
    }

    /// Drops the links `drop` picks. Answers whether it picked any.
    fn unlink(&mut self, drop: impl Fn(&Board, &TaskRelation) -> bool) -> bool {
        let kept: Vec<TaskRelation> = self.relations().iter().filter(|link| !drop(self, link)).cloned().collect();
        if kept.len() == self.relations().len() {
            return false;
        }
        self.relink(kept);
        true
    }
}

/// Every uid reached from `start` by `next`, `start` included — each once,
/// so a loop already on the board is walked once round, not for ever.
fn walk<'a, I: Iterator<Item = &'a str>>(start: &'a str, next: impl Fn(&'a str) -> I) -> BTreeSet<&'a str> {
    let mut seen = BTreeSet::from([start]);
    let mut queue = vec![start];
    while let Some(at) = queue.pop() {
        for uid in next(at) {
            if seen.insert(uid) {
                queue.push(uid);
            }
        }
    }
    seen
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::sync::Arc;

    use super::super::model::{RelationKind, RelationTag, Task, TaskStatus};
    use super::super::support::{blocks, board, epic, in_status, keys, link, relation, task};
    use super::*;

    /// The task at `n`, held apart from the board, so the board can change.
    fn held(board: &Board, n: usize) -> Arc<Task> {
        Arc::clone(&board.tasks()[n])
    }

    #[test]
    fn one_link_reads_both_ways_what_a_task_waits_on_and_what_waits_on_it() {
        let b = board(vec![task("task-1"), task("task-2")], vec![blocks("task-1", "task-2")]);
        assert_eq!(keys(&b.blockers_of(&b.tasks()[1])), ["task-1"]);
        assert_eq!(keys(&b.unblocks(&b.tasks()[0])), ["task-2"]);
        assert!(b.blockers_of(&b.tasks()[0]).is_empty());
    }

    #[test]
    fn a_task_not_on_the_board_is_absent_and_an_absent_blocker_holds_nothing() {
        let b = board(vec![task("task-1")], vec![blocks("task-9", "task-1")]);
        assert_eq!(b.by_uid("uid-task-9"), None);
        assert_eq!(b.by_uid("uid-task-1").map(|task| task.id.as_str()), Some("task-1"));
        assert!(b.open_blockers_of(&b.tasks()[0]).is_empty());
        // Nor is it listed by key: it has none here.
        assert!(b.blockers_of(&b.tasks()[0]).is_empty());
    }

    #[test]
    fn only_open_blockers_hold_done_and_cancelled_ones_hold_nothing() {
        let b = board(
            vec![in_status("task-1", TaskStatus::InProgress), in_status("task-2", TaskStatus::Done), in_status("task-3", TaskStatus::Cancelled), task("task-4")],
            vec![blocks("task-1", "task-4"), blocks("task-2", "task-4"), blocks("task-3", "task-4")],
        );
        assert_eq!(keys(&b.open_blockers_of(&b.tasks()[3])), ["task-1"]);
    }

    #[test]
    fn a_copy_s_source_and_a_source_s_copies_read_from_one_link_a_gone_source_as_gone() {
        let b = board(
            vec![task("task-1"), task("task-2"), task("task-3")],
            vec![relation(RelationKind::CopiedFrom, "task-2", "task-1"), relation(RelationKind::CopiedFrom, "task-3", "task-9")],
        );
        assert_eq!(b.copied_from(&b.tasks()[1]), Some(Source::Task(&b.tasks()[0])));
        assert_eq!(keys(&b.copies_of(&b.tasks()[0])), ["task-2"]);
        assert_eq!(b.copied_from(&b.tasks()[2]), Some(Source::Gone));
        assert_eq!(b.copied_from(&b.tasks()[0]), None);
    }

    #[test]
    fn linked_tasks_list_in_board_order_the_order_they_were_made_whatever_their_uids() {
        let b = board(
            vec![Task { uid: "zz".into(), ..task("task-1") }, Task { uid: "aa".into(), ..task("task-2") }, task("task-3")],
            vec![link(RelationTag::Known(RelationKind::Blocks), "aa", "uid-task-3"), link(RelationTag::Known(RelationKind::Blocks), "zz", "uid-task-3")],
        );
        assert_eq!(keys(&b.blockers_of(&b.tasks()[2])), ["task-1", "task-2"]);
        assert_eq!(keys(&b.open_blockers_of(&b.tasks()[2])), ["task-1", "task-2"]);
    }

    #[test]
    fn a_family_is_read_up_to_the_top_and_down_to_the_last_task() {
        let under = |child: &str, parent: &str| relation(RelationKind::ChildOf, child, parent);
        // task-1 over task-4 over task-2 over task-3; task-5 beside task-2.
        let b = board(
            vec![task("task-1"), task("task-2"), task("task-3"), epic("task-4"), task("task-5"), task("task-6")],
            vec![under("task-4", "task-1"), under("task-2", "task-4"), under("task-3", "task-2"), under("task-5", "task-4"), under("task-9", "task-6")],
        );
        assert_eq!(keys(&b.parents_of(&b.tasks()[2])), ["task-2", "task-4", "task-1"], "the nearest first");
        assert!(b.parents_of(&b.tasks()[0]).is_empty());
        assert_eq!(keys(&b.subtree_of(&b.tasks()[0])), ["task-2", "task-3", "task-4", "task-5"], "in board order, itself not in it");
        assert_eq!(keys(&b.subtree_of(&b.tasks()[3])), ["task-2", "task-3", "task-5"]);
        assert!(b.subtree_of(&b.tasks()[2]).is_empty());
        assert_eq!([0, 1, 2, 3, 4].map(|n| b.has_subtasks(&b.tasks()[n])), [true, true, false, true, false], "whatever kind it was stored as");
        assert!(!b.has_subtasks(&b.tasks()[5]), "one that is not on the board is none");
    }

    #[test]
    fn a_family_stored_in_a_loop_is_walked_once_round() {
        let under = |child: &str, parent: &str| relation(RelationKind::ChildOf, child, parent);
        let b = board(vec![task("task-1"), task("task-2"), task("task-3"), task("task-4")], vec![under("task-1", "task-2"), under("task-2", "task-3"), under("task-3", "task-1"), under("task-4", "task-1")]);
        assert_eq!(keys(&b.parents_of(&b.tasks()[0])), ["task-2", "task-3"]);
        assert_eq!(keys(&b.parents_of(&b.tasks()[3])), ["task-1", "task-2", "task-3"], "from outside the loop");
        assert_eq!(keys(&b.subtree_of(&b.tasks()[0])), ["task-2", "task-3", "task-4"]);
    }

    #[test]
    fn what_a_task_waits_on_is_followed_down_and_up_to_find_a_loop() {
        let b = board(vec![task("task-1"), task("task-2"), task("task-3")], vec![blocks("task-2", "task-1"), blocks("task-3", "task-2")]);
        assert_eq!(b.transitive_blockers("uid-task-1"), BTreeSet::from(["uid-task-1", "uid-task-2", "uid-task-3"]));
        assert_eq!(b.transitive_waiters("uid-task-3"), BTreeSet::from(["uid-task-1", "uid-task-2", "uid-task-3"]));
        assert_eq!(b.transitive_blockers("uid-task-3"), BTreeSet::from(["uid-task-3"]));
        // A loop already on the board (one carried over from an old file) is
        // walked once round, not for ever.
        let looped = board(vec![task("task-1"), task("task-2")], vec![blocks("task-2", "task-1"), blocks("task-1", "task-2")]);
        assert_eq!(looped.transitive_blockers("uid-task-1").len(), 2);
    }

    #[test]
    fn a_wait_starts_at_the_open_tasks_that_wait_on_nothing_open_however_far_down() {
        // task-1 ← task-2 ← task-3 and task-4; task-5, done, holds task-3 no
        // more, whatever it waits on itself.
        let b = board(
            vec![task("task-1"), task("task-2"), task("task-3"), task("task-4"), in_status("task-5", TaskStatus::Done), task("task-6")],
            vec![
                blocks("task-2", "task-1"),
                blocks("task-3", "task-2"),
                blocks("task-4", "task-2"),
                blocks("task-5", "task-3"),
                blocks("task-6", "task-5"),
            ],
        );
        let starts = |b: &Board, n: usize| keys(&b.chain_starts(&b.tasks()[n]));
        assert_eq!(starts(&b, 0), ["task-3", "task-4"], "every branch's end, not what stands between");
        assert_eq!(starts(&b, 1), ["task-3", "task-4"], "its own blockers, when they wait on nothing");
        assert!(starts(&b, 2).is_empty(), "nothing holds it");
        let looped = board(
            vec![task("task-1"), task("task-2"), task("task-3")],
            vec![blocks("task-2", "task-1"), blocks("task-1", "task-2"), blocks("task-3", "task-2")],
        );
        assert_eq!(starts(&looped, 0), ["task-3"], "a loop is walked once round");
        let closed = board(vec![task("task-1"), task("task-2")], vec![blocks("task-2", "task-1"), blocks("task-1", "task-2")]);
        assert!(starts(&closed, 0).is_empty(), "a loop alone starts nowhere");
    }

    #[test]
    fn a_changed_board_answers_afresh_and_the_board_it_came_from_as_it_was() {
        let b = board(vec![task("task-1"), task("task-2")], vec![]);
        let waiting = held(&b,1);
        assert!(b.blockers_of(&waiting).is_empty(), "asked once, so the index is built");
        let mut linked = b.clone();
        assert!(linked.set_blockers(&waiting, &["uid-task-1"], 5, Some("lead")));
        assert_eq!(keys(&linked.blockers_of(&waiting)), ["task-1"]);
        assert!(b.blockers_of(&waiting).is_empty());
    }

    fn written() -> Board {
        board(vec![task("task-1"), task("task-2"), task("task-3")], vec![blocks("task-1", "task-3")])
    }

    #[test]
    fn blockers_are_set_as_a_diff_and_a_link_that_stays_keeps_who_made_it_and_when() {
        let mut b = written();
        let waiting = held(&b,2);
        assert!(b.set_blockers(&waiting, &["uid-task-1", "uid-task-2"], 9, Some("impl-1")));
        let by = |by: &str, at| TaskRelation { at, by: Some(by.into()), ..blocks("task-2", "task-3") };
        assert_eq!(b.relations(), [blocks("task-1", "task-3"), by("impl-1", 9)]);
        assert!(b.set_blockers(&waiting, &["uid-task-2"], 10, Some("x")));
        assert_eq!(b.relations(), [by("impl-1", 9)]);
    }

    #[test]
    fn a_blocker_not_on_this_board_stays_through_a_change_of_the_rest_it_can_be_neither_named_nor_taken_off() {
        let mut b = board(vec![task("task-1"), task("task-2")], vec![blocks("task-9", "task-2")]);
        let waiting = held(&b,1);
        assert!(b.set_blockers(&waiting, &["uid-task-1"], 9, Some("lead")));
        assert_eq!(b.relations().iter().map(|link| link.from.as_str()).collect::<Vec<_>>(), ["uid-task-1", "uid-task-9"]);
    }

    #[test]
    fn setting_what_is_already_set_changes_nothing() {
        let mut b = written();
        let before = b.clone();
        let waiting = held(&b,2);
        assert!(!b.set_blockers(&waiting, &["uid-task-1"], 9, Some("x")));
        assert!(!b.unlink(|_, _| false));
        assert_eq!(b, before);
    }

    #[test]
    fn links_keep_one_order_kind_then_from_then_to() {
        let b = board(
            vec![task("task-1"), task("task-2"), task("task-3")],
            vec![relation(RelationKind::CopiedFrom, "task-1", "task-2"), blocks("task-2", "task-1"), blocks("task-1", "task-3"), blocks("task-1", "task-2")],
        );
        let order: Vec<_> = b.relations().iter().map(|link| (link.kind.name(), link.from.as_str(), link.to.as_str())).collect();
        assert_eq!(
            order,
            [
                ("blocks", "uid-task-1", "uid-task-2"),
                ("blocks", "uid-task-1", "uid-task-3"),
                ("blocks", "uid-task-2", "uid-task-1"),
                ("copied-from", "uid-task-1", "uid-task-2"),
            ]
        );
    }

    #[test]
    fn a_link_of_a_kind_this_build_does_not_know_is_opaque_to_questions_and_changes_alike_even_spelled_as_one_it_knows() {
        // What a caller could build in Rust; the wire never reads it so.
        let opaque = link(RelationTag::Unknown("blocks".into()), "uid-task-1", "uid-task-2");
        let mut b = board(vec![task("task-1"), task("task-2")], vec![opaque.clone()]);
        let waiting = held(&b, 1);
        assert!(b.blockers_of(&waiting).is_empty());
        assert!(b.unblocks(&b.tasks()[0]).is_empty());
        assert!(!b.set_blockers(&waiting, &[], 9, None), "nothing of a blocker's to take off");
        assert!(b.set_blockers(&waiting, &["uid-task-1"], 9, Some("lead")));
        assert_eq!(keys(&b.blockers_of(&waiting)), ["task-1"]);
        assert!(b.set_blockers(&waiting, &[], 10, None));
        assert_eq!(b.relations(), [opaque], "it stays through both changes, as it came");
    }

    fn family() -> Board {
        board(
            vec![epic("task-1"), task("task-2"), task("task-3"), task("task-4")],
            vec![
                relation(RelationKind::ChildOf, "task-3", "task-1"),
                relation(RelationKind::ChildOf, "task-2", "task-1"),
                relation(RelationKind::ChildOf, "task-4", "task-9"),
            ],
        )
    }

    #[test]
    fn a_task_s_epic_and_an_epic_s_tasks_read_from_one_link_the_tasks_in_board_order() {
        let b = family();
        assert_eq!(b.epic_of(&b.tasks()[1]).map(|epic| epic.id.as_str()), Some("task-1"));
        assert_eq!(keys(&b.tasks_of_epic(&b.tasks()[0])), ["task-2", "task-3"]);
        assert_eq!(b.epic_of(&b.tasks()[0]), None);
        // Its tasks come before its close, but hold nothing off its start.
        assert!(b.blockers_of(&b.tasks()[0]).is_empty());
        assert!(b.unblocks(&b.tasks()[1]).is_empty());
    }

    #[test]
    fn a_task_goes_under_one_epic_as_a_diff_the_same_epic_changes_nothing_another_replaces_it() {
        let mut b = family();
        let work = held(&b,1);
        let before = b.clone();
        assert!(!b.set_epic(&work, Some("uid-task-1"), 9_000, Some("impl-1")));
        assert_eq!(b, before);
        assert!(b.set_epic(&work, Some("uid-task-9"), 9_000, Some("impl-1")));
        let under: Vec<_> = b.relations().iter().filter(|link| link.kind == RelationTag::Known(RelationKind::ChildOf) && link.from == work.uid).cloned().collect();
        assert_eq!(under, [TaskRelation { at: 9_000, by: Some("impl-1".into()), ..relation(RelationKind::ChildOf, "task-2", "task-9") }]);
        assert!(b.set_epic(&work, None, 9_500, None));
        assert!(!b.relations().iter().any(|link| link.kind == RelationTag::Known(RelationKind::ChildOf) && link.from == work.uid));
        let mut b = family();
        let the_epic = held(&b,0);
        assert!(!b.set_epic(&the_epic, None, 1, None));
    }

    #[test]
    fn an_epic_s_tasks_come_before_its_close_in_the_loop_order_both_ways_and_blockers_through_it() {
        // task-5 waits on the epic task-1; task-2 and task-3 are under it.
        let mut tasks: Vec<Task> = family().tasks().iter().map(|task| Task::clone(task)).collect();
        tasks.push(task("task-5"));
        let mut relations = family().relations().to_vec();
        relations.push(blocks("task-1", "task-5"));
        let b = board(tasks, relations);
        assert_eq!(b.transitive_waiters("uid-task-2"), BTreeSet::from(["uid-task-1", "uid-task-2", "uid-task-5"]));
        assert_eq!(b.transitive_blockers("uid-task-5"), BTreeSet::from(["uid-task-1", "uid-task-2", "uid-task-3", "uid-task-5"]));
    }

    #[test]
    fn a_task_under_an_epic_not_on_the_board_is_under_none() {
        let b = family();
        assert_eq!(b.epic_of(&b.tasks()[3]), None);
    }

    #[test]
    fn tasks_leaving_take_the_gates_between_them_and_what_stays_and_keep_the_rest() {
        let mut b = board(
            vec![task("task-1"), task("task-2"), task("task-3")],
            vec![blocks("task-1", "task-2"), blocks("task-2", "task-3"), blocks("task-9", "task-2"), relation(RelationKind::CopiedFrom, "task-3", "task-2")],
        );
        let before = b.clone();
        // Nothing between what moves and what stays: nothing changes.
        assert!(!b.without_gates(&BTreeSet::from(["uid-task-1", "uid-task-2", "uid-task-3"])));
        assert_eq!(b, before);
        assert!(b.without_gates(&BTreeSet::from(["uid-task-1", "uid-task-2"])));
        assert_eq!(b.relations(), [blocks("task-1", "task-2"), blocks("task-9", "task-2"), relation(RelationKind::CopiedFrom, "task-3", "task-2")]);
    }
}
