//! A held board as the page is shown it (§7 "Дельта", §8): the snapshot that
//! starts a view, and the changes that carry it from one board to the next.
//! A view is a value — a task's facts change when other tasks do — so the
//! views are compared by value; a task's head is kept while its `Arc` is the
//! same, the one shortcut. History is counted from the board last shown, not
//! the store's: it need not continue it, since deciding again can drop what
//! the page was shown, so each part of it is sent from the place it starts to
//! differ — applied again, it lands the same.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use serde::Serialize;
use ts_rs::TS;

use crate::domain::board::{keys, Board};
use crate::domain::hand_in::{hand_in_of, HandIn};
use crate::domain::log::LogChange;
use crate::domain::moves::log_from;
use crate::domain::machine::Saving;
use crate::domain::model::{Task, TaskBrief, TaskComment};
use crate::domain::news::{self, News};
use crate::domain::view::{BoardFacts, TaskHead, TaskView, TeamFacts};

/// A held board, whole: what the page's view of it starts from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "tasks/")]
pub struct Snapshot {
    /// The board's revision: the one an intent's answer names.
    #[ts(type = "number")]
    pub rev: u64,
    /// Every task, in board order.
    pub tasks: Vec<TaskView>,
    /// Their keys in the order work is handed out in, all teams together.
    pub queue: Vec<String>,
    /// Each team with tasks on the board, including the empty key for unassigned tasks.
    pub teams: BTreeMap<String, TeamFacts>,
    pub board: BoardFacts,
    pub saving: Saving,
}

/// What changed of a held board between two it was shown as. Tasks are named
/// by uid: a task made gets another key when it is decided again.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "tasks/")]
pub struct Changes {
    /// The tasks whose view changed, in board order.
    pub changed: Vec<TaskView>,
    /// The tasks new to the board, in board order.
    pub born: Vec<TaskView>,
    /// The uids of the tasks that left it.
    pub removed: Vec<String>,
    /// The board's queue, when its order changed: a task made or gone, or
    /// another urgency. A move from status to status changes none of it.
    pub queue: Option<Vec<String>>,
    /// Each team whose facts changed, or that came onto the board.
    pub teams: BTreeMap<String, TeamFacts>,
    /// The teams with no task on the board any more.
    pub teams_gone: Vec<String>,
    /// Each task's log, from the place it starts to differ.
    pub log: Vec<Tail<LogChange>>,
    /// Each task's brief, comments, earlier briefs and last hand-in, when one
    /// of them changed — what an open task shows.
    pub details: Vec<Details>,
    /// What happened that the person did not do, in board order: what the
    /// notifications are raised from.
    pub news: Vec<News>,
    /// How the board stands with its store, when that changed.
    pub saving: Option<Saving>,
}

impl Changes {
    pub fn is_empty(&self) -> bool {
        *self == Changes::default()
    }
}

/// A part of a task's history from the place it starts to differ from what
/// was shown: every entry from `from` on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "tasks/")]
pub struct Tail<T> {
    /// The task's uid.
    pub task: String,
    #[ts(type = "number")]
    pub from: usize,
    pub entries: Vec<T>,
}

/// What changed of a task's details: its brief, when it did, its thread and
/// earlier briefs from where they start to differ, and its last hand-in as it
/// stands — changed or not.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "tasks/")]
pub struct Details {
    /// The task's uid.
    pub task: String,
    pub body: Option<String>,
    pub comments: Option<Tail<TaskComment>>,
    pub briefs: Option<Tail<TaskBrief>>,
    pub hand_in: Option<HandIn>,
}

/// A held board as the page was shown it: what the next changes are counted
/// from.
#[derive(Clone, Debug)]
pub(super) struct Shown {
    board: Board,
    rev: u64,
    saving: Saving,
    /// Each task's view by uid, with the task it was made of.
    views: HashMap<String, (Arc<Task>, TaskView)>,
    queue: Vec<String>,
    teams: BTreeMap<String, TeamFacts>,
}

impl Shown {
    /// `board` at `rev`, standing `saving`, made into views — keeping each
    /// head `before` made of the very same task.
    pub(super) fn of(board: Board, rev: u64, saving: Saving, before: Option<&Shown>) -> Shown {
        let mut views = HashMap::with_capacity(board.tasks().len());
        for task in board.tasks() {
            let kept = before.and_then(|before| before.views.get(&task.uid)).filter(|(was, _)| Arc::ptr_eq(was, task));
            let head = kept.map_or_else(|| TaskHead::of(task), |(_, view)| view.head.clone());
            views.insert(task.uid.clone(), (Arc::clone(task), TaskView { head, facts: board.facts(task) }));
        }
        let mut teams = BTreeMap::new();
        for task in board.tasks() {
            let team = task.team_id.as_deref().unwrap_or_default();
            if !teams.contains_key(team) {
                teams.insert(team.to_owned(), board.team_facts(team));
            }
        }
        let queue = keys(board.queue());
        Shown { board, rev, saving, views, queue, teams }
    }

    pub(super) fn rev(&self) -> u64 {
        self.rev
    }

    /// The board whole, for a view that starts here.
    pub(super) fn snapshot(&self) -> Snapshot {
        let tasks = self.board.tasks().iter().map(|task| self.views[&task.uid].1.clone()).collect();
        Snapshot { rev: self.rev, tasks, queue: self.queue.clone(), teams: self.teams.clone(), board: BoardFacts::now(), saving: self.saving.clone() }
    }

    /// What changed from this board to `next`.
    pub(super) fn changes(&self, next: &Shown) -> Changes {
        let mut changes = Changes::default();
        for task in next.board.tasks() {
            let (_, view) = &next.views[&task.uid];
            match self.views.get(&task.uid) {
                None => {
                    changes.born.push(view.clone());
                    push_history(&mut changes, &next.board, None, task);
                    changes.news.extend(news::created(task));
                }
                Some((was, shown)) => {
                    if shown != view {
                        changes.changed.push(view.clone());
                    }
                    if !Arc::ptr_eq(was, task) {
                        if let Some(from) = push_history(&mut changes, &next.board, Some(was), task) {
                            changes.news.extend(news::since(&next.board, task, from));
                        }
                    }
                }
            }
        }
        changes.removed = self.board.tasks().iter().filter(|task| !next.views.contains_key(&task.uid)).map(|task| task.uid.clone()).collect();
        changes.queue = (self.queue != next.queue).then(|| next.queue.clone());
        changes.teams = next.teams.iter().filter(|(team, facts)| self.teams.get(*team) != Some(*facts)).map(|(team, facts)| (team.clone(), facts.clone())).collect();
        changes.teams_gone = self.teams.keys().filter(|team| !next.teams.contains_key(*team)).cloned().collect();
        changes.saving = (self.saving != next.saving).then(|| next.saving.clone());
        changes
    }
}

/// `now`'s history, a task of `board`, where it differs from what `was` showed — from nothing,
/// for a task new to the board: its log, and its details. Answers where its
/// log starts to differ, when it does.
fn push_history(changes: &mut Changes, board: &Board, was: Option<&Task>, now: &Task) -> Option<usize> {
    let log = tail(&now.uid, was.map_or(&[][..], |was| &was.log), &now.log);
    let from = log.as_ref().map(|log| log.from);
    if let Some(log) = log {
        // Compared as the log keeps it, then read: two entries may read alike.
        changes.log.push(Tail { task: log.task, from: log.from, entries: log_from(board, now, log.from) });
    }
    let body = (was.map_or("", |was| was.body.as_str()) != now.body).then(|| now.body.clone());
    let comments = tail(&now.uid, was.map_or(&[][..], |was| &was.comments), &now.comments);
    let briefs = tail(&now.uid, was.map_or(&[][..], |was| &was.briefs), &now.briefs);
    let hand_in = hand_in_of(now);
    let handed = hand_in != was.and_then(hand_in_of);
    if body.is_some() || comments.is_some() || briefs.is_some() || handed {
        changes.details.push(Details { task: now.uid.clone(), body, comments, briefs, hand_in });
    }
    from
}

/// `now` from the place it starts to differ from `was`, or nothing when the
/// two are the same.
fn tail<T: Clone + PartialEq>(task: &str, was: &[T], now: &[T]) -> Option<Tail<T>> {
    let from = was.iter().zip(now).take_while(|(was, now)| was == now).count();
    (from < was.len() || from < now.len()).then(|| Tail { task: task.to_string(), from, entries: now[from..].to_vec() })
}

#[cfg(test)]
mod tests;
