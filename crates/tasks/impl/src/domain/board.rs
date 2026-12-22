//! A board as a value, and the questions asked of it whole: what can start,
//! what waits on a decision, what a card's footer counts — one answer each,
//! so the rules, the views and the commands cannot disagree. The questions
//! about its links are
//! [`super::relations`]'.

use std::borrow::Borrow;
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::OnceLock;

use serde::Serialize;
use ts_rs::TS;

use super::model::{RelationKind, Task, TaskRelation, TaskStatus};
use super::text::label_order;

/// The largest key number the page reads exactly: a JavaScript number is
/// exact up to 2^53 − 1, and a board's counter must stay inside it.
pub const COUNTER_MAX: u64 = (1 << 53) - 1;

/// One board: the next key to mint; its tasks in board order — the order
/// they were made, which every list of them reads in; and its links in one
/// order — kind, then `from`, then `to`, by their bytes, as the store reads
/// them back — so the same links are the same board however they were put.
///
/// A change is made in place and answers whether it changed anything; it
/// drops the index, which the first question after it builds again, once.
#[derive(Clone, Debug)]
pub struct Board {
    next_id: u64,
    tasks: Vec<Arc<Task>>,
    relations: Vec<TaskRelation>,
    index: OnceLock<Index>,
}

/// Where the board's tasks and links stand, by what its questions look them
/// up by: places on the board, never copies of what they name.
#[derive(Clone, Debug)]
struct Index {
    /// The tasks' places, ordered by uid.
    by_uid: Vec<usize>,
    /// The tasks' places, ordered by key.
    by_key: Vec<usize>,
    /// The links' places, ordered by kind, then `to`, then `from`. The links
    /// themselves stand by their `from`, so the other way needs no index.
    by_to: Vec<usize>,
}

impl Index {
    fn of(tasks: &[Arc<Task>], relations: &[TaskRelation]) -> Index {
        let mut by_uid: Vec<usize> = (0..tasks.len()).collect();
        by_uid.sort_by(|&a, &b| tasks[a].uid.cmp(&tasks[b].uid));
        let mut by_key: Vec<usize> = (0..tasks.len()).collect();
        by_key.sort_by(|&a, &b| tasks[a].id.cmp(&tasks[b].id));
        let mut by_to: Vec<usize> = (0..relations.len()).collect();
        by_to.sort_by(|&a, &b| (to_end(&relations[a]), relations[a].from.as_str()).cmp(&(to_end(&relations[b]), relations[b].from.as_str())));
        Index { by_uid, by_key, by_to }
    }
}

/// The board's order of links.
fn link_order(a: &TaskRelation, b: &TaskRelation) -> Ordering {
    (a.kind.name(), a.from.as_str(), a.to.as_str()).cmp(&(b.kind.name(), b.from.as_str(), b.to.as_str()))
}

/// A link by its kind and its `from` end — how the links stand. The kind is
/// read by its wire name, so a kind this build does not know but spelled as
/// one it knows would stand among them; the questions take only the links
/// whose tag is the known kind, as every change does, so such a link is as
/// opaque to the one as to the other.
fn from_end(link: &TaskRelation) -> (&str, &str) {
    (link.kind.name(), link.from.as_str())
}

/// A link by its kind and its `to` end — how the index stands them.
fn to_end(link: &TaskRelation) -> (&str, &str) {
    (link.kind.name(), link.to.as_str())
}

/// The same board is the same tasks and links under the same next key; the
/// index is only how it is read.
impl PartialEq for Board {
    fn eq(&self, other: &Board) -> bool {
        self.next_id == other.next_id && self.tasks == other.tasks && self.relations == other.relations
    }
}

impl Eq for Board {}

impl Board {
    pub fn new(next_id: u64, tasks: Vec<Arc<Task>>, relations: Vec<TaskRelation>) -> Board {
        let mut board = Board { next_id, tasks, relations: Vec::new(), index: OnceLock::new() };
        board.relink(relations);
        board
    }

    /// The number the next `task-N` is minted with. Never handed out twice:
    /// a task that left took its number with it.
    pub fn next_id(&self) -> u64 {
        self.next_id
    }

    /// The tasks, in board order.
    pub fn tasks(&self) -> &[Arc<Task>] {
        &self.tasks
    }

    /// The links, in the board's order.
    pub fn relations(&self) -> &[TaskRelation] {
        &self.relations
    }

    /// The task with key `id` (`task-N`), if the board holds it.
    pub fn find(&self, id: &str) -> Option<&Arc<Task>> {
        let order = &self.index().by_key;
        let at = order.binary_search_by(|&at| self.tasks[at].id.as_str().cmp(id)).ok()?;
        Some(&self.tasks[order[at]])
    }

    /// The task with `uid`, if the board holds it.
    pub fn by_uid(&self, uid: &str) -> Option<&Arc<Task>> {
        self.place(uid).map(|at| &self.tasks[at])
    }

    /// Where on the board the task `uid` stands.
    pub(super) fn place(&self, uid: &str) -> Option<usize> {
        let order = &self.index().by_uid;
        let at = order.binary_search_by(|&at| self.tasks[at].uid.as_str().cmp(uid)).ok()?;
        Some(order[at])
    }

    /// The tasks of `uids` this board holds, each once, in board order: their
    /// places, sorted, read back off it — a uid the board does not hold has
    /// no place and drops out.
    pub(super) fn present<'u>(&self, uids: impl IntoIterator<Item = &'u str>) -> Vec<&Arc<Task>> {
        let mut places: Vec<usize> = uids.into_iter().filter_map(|uid| self.place(uid)).collect();
        places.sort_unstable();
        places.dedup();
        places.into_iter().map(|at| &self.tasks[at]).collect()
    }

    /// The links of `kind` going out of `uid` — it is their `from`.
    pub(super) fn links_from<'a>(&'a self, kind: RelationKind, uid: &str) -> impl Iterator<Item = &'a TaskRelation> + 'a {
        let key = (kind.name(), uid);
        let start = self.relations.partition_point(|link| from_end(link) < key);
        let len = self.relations[start..].partition_point(|link| from_end(link) == key);
        self.relations[start..start + len].iter().filter(move |link| link.kind.known() == Some(kind))
    }

    /// The links of `kind` coming into `uid` — it is their `to`.
    pub(super) fn links_to<'a>(&'a self, kind: RelationKind, uid: &str) -> impl Iterator<Item = &'a TaskRelation> + 'a {
        let order = &self.index().by_to;
        let key = (kind.name(), uid);
        let start = order.partition_point(|&at| to_end(&self.relations[at]) < key);
        let len = order[start..].partition_point(|&at| to_end(&self.relations[at]) == key);
        order[start..start + len].iter().map(move |&at| &self.relations[at]).filter(move |link| link.kind.known() == Some(kind))
    }

    /// Puts a task just made at the end of the board, under the key the
    /// counter gave it, and moves the counter on: no key is minted twice.
    pub(super) fn add(&mut self, task: Arc<Task>) {
        self.tasks.push(task);
        self.next_id += 1;
        self.index = OnceLock::new();
    }

    /// Puts `task` in place of the task that shares its uid; a uid the board
    /// does not hold changes nothing. A task keeps its uid and its key on
    /// its board, so the index stands — unless the key is not the one it
    /// had.
    pub fn replace_task(&mut self, task: Arc<Task>) {
        let Some(at) = self.place(&task.uid) else { return };
        if self.tasks[at].id != task.id {
            self.index = OnceLock::new();
        }
        self.tasks[at] = task;
    }

    /// Puts `relations` in place of the board's own, in the board's order.
    pub(super) fn relink(&mut self, mut relations: Vec<TaskRelation>) {
        relations.sort_by(link_order);
        self.relations = relations;
        self.index = OnceLock::new();
    }

    fn index(&self) -> &Index {
        self.index.get_or_init(|| Index::of(&self.tasks, &self.relations))
    }

    /// Whether a task may be handed out or taken: waiting in `todo` with every
    /// blocker resolved. The rule the page's `issuable` and the start of a
    /// task both ask, whoever starts it — a todo task with an open blocker stays in its column
    /// with a mark, which is not the `blocked` status (that one is the
    /// assignee saying "I am waiting").
    pub fn issuable(&self, task: &Task) -> bool {
        ready(task, &self.open_blockers_of(task))
    }

    /// A team's tasks, in board order.
    pub fn tasks_of_team<'a, 't>(&'a self, team_id: &'t str) -> impl Iterator<Item = &'a Arc<Task>> + use<'a, 't> {
        self.tasks.iter().filter(move |task| task.team_id == team_id)
    }

    /// Every task in the order work is handed out in (`queue_order`), all
    /// teams together: a team's own queue is its tasks out of this one.
    pub fn queue(&self) -> Vec<&Arc<Task>> {
        let mut queue: Vec<&Arc<Task>> = self.tasks.iter().collect();
        queue.sort_by(|a, b| queue_order(a, b));
        queue
    }

    /// What waits on whoever runs the board, most urgent first: the team's
    /// tasks in review (to accept or send back) and the ones blocked (to
    /// unblock or rethink). Nothing else on the board needs that decision.
    pub fn awaiting_decision(&self, team_id: &str) -> Vec<&Arc<Task>> {
        let mut waiting: Vec<&Arc<Task>> =
            self.tasks_of_team(team_id).filter(|task| matches!(task.status, TaskStatus::Review | TaskStatus::Blocked)).collect();
        waiting.sort_by(|a, b| queue_order(a, b));
        waiting
    }

    /// Keeps only the tasks of `teams`: a team the deck no longer has takes
    /// its tasks with it (a disbanded team's board is deleted, not archived),
    /// and their links go too, each kind as its rule says
    /// ([`TaskRelation::outlives`]). Keys are never handed out again: the
    /// next one stays where it is. Answers whether anything went.
    pub fn keep_teams(&mut self, teams: &BTreeSet<impl Borrow<str> + Ord>) -> bool {
        let kept = |task: &Arc<Task>| teams.contains(task.team_id.as_str());
        if self.tasks.iter().all(kept) {
            return false;
        }
        let gone: BTreeSet<&str> = self.tasks.iter().filter(|task| !kept(task)).map(|task| task.uid.as_str()).collect();
        let relations: Vec<TaskRelation> = self.relations.iter().filter(|link| link.outlives(&gone)).cloned().collect();
        self.tasks.retain(kept);
        self.relink(relations);
        true
    }

    /// How many of an epic's tasks stand in each status — its own status no
    /// part of it. Read from the board each time, never stored.
    pub fn epic_counts(&self, epic: &Task) -> StatusCounts {
        StatusCounts::of(self.tasks_of_epic(epic).into_iter().map(|task| task.status))
    }
}

/// The keys of `tasks`, in their order — how a fact or a refusal names them.
pub(crate) fn keys(tasks: Vec<&Arc<Task>>) -> Vec<String> {
    tasks.into_iter().map(|task| task.id.clone()).collect()
}

/// [`Board::issuable`] for a caller that already holds `task`'s open
/// blockers, so it does not ask for them twice.
pub(super) fn ready(task: &Task, open_blockers: &[&Arc<Task>]) -> bool {
    task.status == TaskStatus::Todo && open_blockers.is_empty()
}

/// The order work is handed out in: the more urgent first, then the older,
/// then the key — a total order, so two tasks made in one millisecond never
/// swap places between two reads. Keys compare by their bytes, which for
/// `task-N` is the order the page's `localeCompare` gives.
pub fn queue_order(a: &Task, b: &Task) -> Ordering {
    a.priority.cmp(&b.priority).then(a.created.cmp(&b.created)).then_with(|| a.id.cmp(&b.id))
}

/// A label of a team's vocabulary, and how many of its tasks carry it,
/// closed ones too.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "tasks/")]
pub struct LabelCount {
    pub label: String,
    pub count: u32,
}

/// The labels `tasks` carry, most used first, then by name — a vocabulary
/// derived and never stored: a label exists while a task carries it, and is
/// gone when the last one drops it.
pub fn labels_of<'a>(tasks: impl IntoIterator<Item = &'a Arc<Task>>) -> Vec<LabelCount> {
    let mut counts: BTreeMap<&str, u32> = BTreeMap::new();
    for task in tasks {
        for label in &task.labels {
            *counts.entry(label).or_default() += 1;
        }
    }
    let mut labels: Vec<(&str, u32)> = counts.into_iter().collect();
    labels.sort_by(|(a, x), (b, y)| y.cmp(x).then_with(|| label_order(a, b)));
    labels.into_iter().map(|(label, count)| LabelCount { label: label.to_string(), count }).collect()
}

/// How many tasks stand in each status.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export, export_to = "tasks/")]
pub struct StatusCounts {
    pub backlog: u32,
    pub todo: u32,
    pub in_progress: u32,
    pub blocked: u32,
    pub review: u32,
    pub done: u32,
    pub cancelled: u32,
}

impl StatusCounts {
    pub fn of(statuses: impl IntoIterator<Item = TaskStatus>) -> StatusCounts {
        let mut counts = StatusCounts::default();
        for status in statuses {
            *counts.slot(status) += 1;
        }
        counts
    }

    /// How many stand in `status`.
    pub fn get(self, status: TaskStatus) -> u32 {
        let mut counts = self;
        *counts.slot(status)
    }

    fn slot(&mut self, status: TaskStatus) -> &mut u32 {
        match status {
            TaskStatus::Backlog => &mut self.backlog,
            TaskStatus::Todo => &mut self.todo,
            TaskStatus::InProgress => &mut self.in_progress,
            TaskStatus::Blocked => &mut self.blocked,
            TaskStatus::Review => &mut self.review,
            TaskStatus::Done => &mut self.done,
            TaskStatus::Cancelled => &mut self.cancelled,
        }
    }
}

/// How far an epic has come: its tasks done, still open, and cancelled. The
/// work an epic counts is its done and its open — a cancelled task was taken
/// off, not finished.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "tasks/")]
pub struct EpicProgress {
    pub done: u32,
    pub open: u32,
    pub cancelled: u32,
}

impl EpicProgress {
    /// From an epic's tasks' counts: every open status is open work, so the
    /// two can never classify a status apart.
    pub fn of(counts: StatusCounts) -> EpicProgress {
        let open = TaskStatus::ALL.into_iter().filter(|status| status.is_open()).map(|status| counts.get(status)).sum();
        EpicProgress { done: counts.done, open, cancelled: counts.cancelled }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use serde_json::{json, to_value};

    use super::super::model::{RelationKind, Task, TaskPriority, TaskStatus};
    use super::super::relations::Source;
    use super::super::support::{blocks, board, epic, in_status, keys, relation, task};
    use super::*;

    #[test]
    fn a_task_is_found_by_its_key_whatever_its_uid_and_after_the_board_changed() {
        let mut b = board(
            vec![
                Task { uid: "zz".into(), ..task("task-1") },
                Task { uid: "aa".into(), team_id: "team-2".into(), ..task("task-2") },
                Task { uid: "mm".into(), ..task("task-10") },
            ],
            vec![],
        );
        let uid_of = |b: &Board, id: &str| b.find(id).map(|task| task.uid.clone());
        assert_eq!([uid_of(&b, "task-1"), uid_of(&b, "task-2"), uid_of(&b, "task-10")], [Some("zz".into()), Some("aa".into()), Some("mm".into())]);
        assert_eq!(uid_of(&b, "task-3"), None);
        assert!(b.keep_teams(&BTreeSet::from(["team-1"])));
        assert_eq!([uid_of(&b, "task-1"), uid_of(&b, "task-2"), uid_of(&b, "task-10")], [Some("zz".into()), None, Some("mm".into())]);
    }

    #[test]
    fn a_task_replaced_stands_in_its_place_and_is_found_by_its_key_afresh() {
        let mut b = board(vec![task("task-1"), task("task-2")], vec![]);
        assert!(b.find("task-2").is_some(), "asked once, so the index is built");
        b.replace_task(Arc::new(Task { title: "renamed".into(), ..task("task-2") }));
        assert_eq!(b.tasks().iter().map(|task| task.title.as_str()).collect::<Vec<_>>(), ["Task task-1", "renamed"]);
        assert_eq!(b.find("task-2").map(|task| task.title.as_str()), Some("renamed"));
        // Under another key, it is found by that one.
        b.replace_task(Arc::new(Task { uid: "uid-task-2".into(), ..task("task-7") }));
        assert_eq!(b.find("task-7").map(|task| task.uid.as_str()), Some("uid-task-2"));
        assert!(b.find("task-2").is_none());
        let before = b.clone();
        b.replace_task(Arc::new(task("task-9")));
        assert_eq!(b, before, "a task not on the board replaces nothing");
    }

    #[test]
    fn a_task_is_issuable_in_todo_with_every_blocker_resolved() {
        let b = board(vec![task("task-1")], vec![]);
        assert!(b.issuable(&b.tasks()[0]));
        for status in [TaskStatus::Backlog, TaskStatus::InProgress, TaskStatus::Blocked, TaskStatus::Review, TaskStatus::Done, TaskStatus::Cancelled] {
            let b = board(vec![in_status("task-1", status)], vec![]);
            assert!(!b.issuable(&b.tasks()[0]), "{status:?}");
        }
    }

    #[test]
    fn an_open_blocker_holds_a_todo_task_and_a_done_or_cancelled_one_lets_it_go() {
        for status in [TaskStatus::Backlog, TaskStatus::Todo, TaskStatus::InProgress, TaskStatus::Blocked, TaskStatus::Review] {
            let b = board(vec![in_status("task-1", status), task("task-2")], vec![blocks("task-1", "task-2")]);
            assert!(!b.issuable(&b.tasks()[1]), "{status:?}");
            assert_eq!(keys(&b.open_blockers_of(&b.tasks()[1])), ["task-1"]);
        }
        for status in [TaskStatus::Done, TaskStatus::Cancelled] {
            let b = board(vec![in_status("task-1", status), task("task-2")], vec![blocks("task-1", "task-2")]);
            assert!(b.issuable(&b.tasks()[1]), "{status:?}");
        }
    }

    #[test]
    fn a_blocker_the_board_does_not_hold_is_resolved_so_a_phantom_never_blocks_for_ever() {
        let b = board(vec![task("task-2")], vec![blocks("task-9", "task-2")]);
        assert!(b.issuable(&b.tasks()[0]));
    }

    #[test]
    fn the_queue_orders_by_urgency_then_age_then_key() {
        let mut queue = [
            Task { priority: TaskPriority::Low, created: 1, ..task("task-3") },
            Task { created: 5, ..task("task-2") },
            Task { created: 5, ..task("task-1") },
            Task { priority: TaskPriority::High, created: 9, ..task("task-4") },
            Task { created: 2, ..task("task-5") },
        ];
        queue.sort_by(queue_order);
        assert_eq!(queue.map(|task| task.id), ["task-4", "task-5", "task-1", "task-2", "task-3"]);
    }

    #[test]
    fn what_awaits_a_decision_is_the_team_s_review_and_blocked_work_most_urgent_first() {
        let b = board(
            vec![
                Task { priority: TaskPriority::Low, created: 1, ..in_status("task-1", TaskStatus::Review) },
                Task { priority: TaskPriority::High, created: 2, ..in_status("task-2", TaskStatus::Blocked) },
                in_status("task-3", TaskStatus::InProgress),
                Task { team_id: "team-2".into(), ..in_status("task-4", TaskStatus::Review) },
                in_status("task-5", TaskStatus::Done),
            ],
            vec![],
        );
        assert_eq!(keys(&b.awaiting_decision("team-1")), ["task-2", "task-1"]);
    }

    #[test]
    fn every_status_is_counted() {
        let statuses = [TaskStatus::Todo, TaskStatus::Blocked, TaskStatus::Review, TaskStatus::Review, TaskStatus::Done, TaskStatus::Cancelled];
        let counts = StatusCounts::of(statuses);
        assert_eq!(counts, StatusCounts { backlog: 0, todo: 1, in_progress: 0, blocked: 1, review: 2, done: 1, cancelled: 1 });
        assert_eq!(TaskStatus::ALL.map(|status| counts.get(status)), [0, 1, 0, 1, 2, 1, 1]);
        assert_eq!(
            to_value(counts).unwrap(),
            json!({ "backlog": 0, "todo": 1, "in-progress": 0, "blocked": 1, "review": 2, "done": 1, "cancelled": 1 })
        );
    }

    #[test]
    fn keeping_teams_drops_the_others_tasks_and_never_hands_a_key_out_again() {
        let mut b = Board::new(7, vec![Arc::new(task("task-1")), Arc::new(Task { team_id: "team-2".into(), ..task("task-2") })], vec![]);
        assert!(b.keep_teams(&BTreeSet::from(["team-1"])));
        assert_eq!(b.tasks().iter().map(|task| task.id.as_str()).collect::<Vec<_>>(), ["task-1"]);
        assert_eq!(b.next_id(), 7);
    }

    #[test]
    fn keeping_every_task_s_team_changes_nothing() {
        let mut b = board(vec![task("task-1"), Task { team_id: "team-2".into(), ..task("task-2") }], vec![blocks("task-1", "task-2")]);
        let before = b.clone();
        assert!(!b.keep_teams(&BTreeSet::from(["team-1", "team-2"])));
        assert_eq!(b, before);
        let mut empty = board(vec![], vec![]);
        assert!(!empty.keep_teams(&BTreeSet::<String>::new()));
    }

    #[test]
    fn a_disbanded_team_takes_its_links_with_its_tasks_and_a_copy_s_source_stays_read_as_gone() {
        let mut b = board(
            vec![
                Task { team_id: "team-2".into(), ..task("task-1") },
                task("task-2"),
                Task { team_id: "team-2".into(), ..task("task-3") },
            ],
            vec![blocks("task-1", "task-2"), blocks("task-2", "task-3"), relation(RelationKind::CopiedFrom, "task-2", "task-1")],
        );
        assert!(b.keep_teams(&BTreeSet::from(["team-1"])));
        assert_eq!(b.tasks().iter().map(|task| task.id.as_str()).collect::<Vec<_>>(), ["task-2"]);
        assert_eq!(b.relations(), [relation(RelationKind::CopiedFrom, "task-2", "task-1")]);
        let copy = Arc::clone(&b.tasks()[0]);
        assert_eq!(b.copied_from(&copy), Some(Source::Gone));
        assert!(b.open_blockers_of(&copy).is_empty());
        // The copy's own team going takes the fact about it along.
        let mut copy_gone = board(vec![task("task-1"), Task { team_id: "team-2".into(), ..task("task-2") }], vec![relation(RelationKind::CopiedFrom, "task-2", "task-1")]);
        assert!(copy_gone.keep_teams(&BTreeSet::from(["team-1"])));
        assert!(copy_gone.relations().is_empty());
    }

    #[test]
    fn an_epic_s_counts_are_its_own_tasks_by_status_not_its_own_and_not_work_beside_it() {
        let b = board(
            vec![
                Task { status: TaskStatus::InProgress, ..epic("task-1") },
                in_status("task-2", TaskStatus::Done),
                in_status("task-3", TaskStatus::Blocked),
                in_status("task-4", TaskStatus::Blocked),
                in_status("task-5", TaskStatus::Cancelled),
                in_status("task-6", TaskStatus::Review),
            ],
            ["task-2", "task-3", "task-4", "task-5"].map(|id| relation(RelationKind::ChildOf, id, "task-1")).to_vec(),
        );
        assert_eq!(b.epic_counts(&b.tasks()[0]), StatusCounts { blocked: 2, done: 1, cancelled: 1, ..StatusCounts::default() });
    }

    #[test]
    fn an_epic_s_progress_is_its_tasks_done_open_and_cancelled() {
        let b = board(
            vec![
                Task { status: TaskStatus::InProgress, ..epic("task-1") },
                in_status("task-2", TaskStatus::Done),
                in_status("task-3", TaskStatus::Review),
                in_status("task-4", TaskStatus::Backlog),
                in_status("task-5", TaskStatus::Cancelled),
                in_status("task-6", TaskStatus::Done),
                epic("task-7"),
                in_status("task-8", TaskStatus::Done),
            ],
            ["task-2", "task-3", "task-4", "task-5", "task-6"].map(|id| relation(RelationKind::ChildOf, id, "task-1")).to_vec(),
        );
        assert_eq!(EpicProgress::of(b.epic_counts(&b.tasks()[0])), EpicProgress { done: 2, open: 2, cancelled: 1 });
        // An epic with no tasks has come nowhere; work beside it is not its.
        assert_eq!(EpicProgress::of(b.epic_counts(&b.tasks()[6])), EpicProgress::default());
    }

    #[test]
    fn every_open_status_is_open_work_parked_and_blocked_too() {
        let one = StatusCounts { backlog: 1, todo: 1, in_progress: 1, blocked: 1, review: 1, done: 1, cancelled: 1 };
        assert_eq!(EpicProgress::of(one), EpicProgress { done: 1, open: 5, cancelled: 1 });
        let primes = StatusCounts { backlog: 2, todo: 3, in_progress: 5, blocked: 7, review: 11, done: 13, cancelled: 17 };
        assert_eq!(EpicProgress::of(primes), EpicProgress { done: 13, open: 28, cancelled: 17 });
    }

    #[test]
    fn the_vocabulary_is_every_label_a_task_carries_most_used_first_then_by_name() {
        let b = board(
            vec![
                Task { labels: vec!["ui".into(), "design".into()], ..task("task-1") },
                Task { labels: vec!["ui".into()], ..in_status("task-2", TaskStatus::Done) },
                Task { labels: vec!["bell".into()], ..task("task-3") },
                task("task-4"),
            ],
            vec![],
        );
        let counted = |b: &Board| labels_of(b.tasks()).into_iter().map(|LabelCount { label, count }| (label, count)).collect::<Vec<_>>();
        assert_eq!(counted(&b), [("ui".to_string(), 2), ("bell".to_string(), 1), ("design".to_string(), 1)], "a closed task's label counts");
        assert!(labels_of(board(vec![task("task-1")], vec![]).tasks()).is_empty(), "a label no task carries is gone");
        // Ties read as the page sorts text: by UTF-16 units.
        let b = board(vec![Task { labels: vec!["\u{fa0e}".into(), "\u{20000}".into()], ..task("task-1") }], vec![]);
        assert_eq!(counted(&b), [("\u{20000}".to_string(), 1), ("\u{fa0e}".to_string(), 1)]);
    }
}
