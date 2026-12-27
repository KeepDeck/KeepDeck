//! Which tasks of a board name one of them by its key, and where. It reads
//! every text the board holds, so it is asked for the task a person has open
//! alone, of tasks taken off the board: a board that waits for it could not
//! change meanwhile.

use std::cmp::Reverse;
use std::sync::Arc;

use serde::Serialize;
use ts_rs::TS;

use super::model::{task_keys_in, LogField, Task, TaskField};
use super::read::Matched;

/// A task that names another: where it does, and when it last did.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "tasks/")]
pub struct Mention {
    /// By its uid: the answer is not read again at each change, and a key may
    /// be another by then.
    pub uid: String,
    /// When the newest text that names it was written, in milliseconds since
    /// the epoch: a comment when it was made, the brief at its last edit, a
    /// title with its task.
    #[ts(type = "number")]
    pub at: i64,
    /// Whether its title does.
    pub title: bool,
    /// Its brief and its comments that do, newest first.
    pub places: Vec<Matched>,
}

/// The tasks among `tasks`, in board order, that name `of` — never itself —
/// the newest mention first.
pub fn mentions(tasks: &[Arc<Task>], of: &Task) -> Vec<Mention> {
    let mut found: Vec<Mention> = tasks.iter().rev().filter(|task| task.uid != of.uid).filter_map(|task| mention_in(task, &of.id)).collect();
    found.sort_by_key(|mention| Reverse(mention.at));
    found
}

/// Where `task` names `key`, if it does.
fn mention_in(task: &Task, key: &str) -> Option<Mention> {
    let title = names(&task.title, key);
    let brief = names(&task.body, key).then(|| (brief_at(task), Matched::Brief));
    let comments = task.comments.iter().filter(|comment| names(&comment.body, key));
    let mut places: Vec<(i64, Matched)> = brief.into_iter().chain(comments.map(|comment| (comment.at, Matched::Comment { n: comment.n as i64 }))).collect();
    // Of two of one moment the later in the thread is the newer.
    places.reverse();
    places.sort_by_key(|(at, _)| Reverse(*at));
    let at = places.first().map(|(at, _)| *at).or(title.then_some(task.created))?;
    Some(Mention { uid: task.uid.clone(), at, title, places: places.into_iter().map(|(_, place)| place).collect() })
}

/// Whether `text` names the task `key`. Few texts have its letters at all, so
/// the rule of what a key in a text is reads only those.
fn names(text: &str, key: &str) -> bool {
    text.contains(key) && task_keys_in(text).into_iter().any(|at| &text[at] == key)
}

/// When the brief of `task` was written as it stands.
fn brief_at(task: &Task) -> i64 {
    let edited = task.log.iter().rev().find(|entry| entry.field == LogField::Field(TaskField::Body));
    edited.map_or(task.created, |entry| entry.at)
}

#[cfg(test)]
mod tests {
    use super::super::model::{TaskComment, TaskLogEntry, TaskStatus};
    use super::super::support::{in_status, task};
    use super::*;

    fn saying(id: &str, body: &str) -> Task {
        Task { body: body.into(), ..task(id) }
    }

    fn comment(n: u64, at: i64, body: &str) -> TaskComment {
        TaskComment { author_team_id: None, n, at, from: "lead".into(), body: body.into() }
    }

    fn edited(at: i64, field: TaskField) -> TaskLogEntry {
        TaskLogEntry { author_team_id: None, system: false, at, from: "lead".into(), field: LogField::Field(field), was: None, now: None }
    }

    /// The mentions of task-1 among `tasks`, itself one of them.
    fn of_task_1(tasks: Vec<Task>) -> Vec<Mention> {
        let of = saying("task-1", "task-1 names itself");
        let tasks: Vec<Arc<Task>> = std::iter::once(of.clone()).chain(tasks).map(Arc::new).collect();
        mentions(&tasks, &of)
    }

    fn uids(found: &[Mention]) -> Vec<&str> {
        found.iter().map(|mention| mention.uid.as_str()).collect()
    }

    #[test]
    fn a_mention_says_every_place_that_names_the_task_the_newest_first() {
        let thread = vec![comment(1, 3_000, "see task-1"), comment(2, 4_000, "nothing"), comment(3, 5_000, "task-1, again")];
        let both = Task { comments: thread, ..saying("task-2", "after task-1") };
        let places = vec![Matched::Comment { n: 3 }, Matched::Comment { n: 1 }, Matched::Brief];
        assert_eq!(of_task_1(vec![both]), [Mention { uid: "uid-task-2".into(), at: 5_000, title: false, places }]);
        // A brief edited since is newer than the thread; of two comments of
        // one moment the later is.
        let thread = vec![comment(1, 3_000, "task-1"), comment(2, 3_000, "task-1")];
        let edited_since = Task { comments: thread, log: vec![edited(4_000, TaskField::Body)], ..saying("task-2", "task-1") };
        assert_eq!(of_task_1(vec![edited_since])[0].places, [Matched::Brief, Matched::Comment { n: 2 }, Matched::Comment { n: 1 }]);
    }

    #[test]
    fn a_title_that_names_it_is_a_mention_said_apart_as_old_as_its_task() {
        let review = Task { title: "Review (task-1)".into(), log: vec![edited(9_000, TaskField::Title)], ..task("task-2") };
        assert_eq!(of_task_1(vec![review.clone()]), [Mention { uid: "uid-task-2".into(), at: 1_000, title: true, places: vec![] }]);
        let said_again = Task { comments: vec![comment(1, 3_000, "task-1")], ..review };
        assert_eq!(of_task_1(vec![said_again]), [Mention { uid: "uid-task-2".into(), at: 3_000, title: true, places: vec![Matched::Comment { n: 1 }] }]);
    }

    #[test]
    fn a_longer_number_is_another_task_beside_the_key_too() {
        assert!(of_task_1(vec![saying("task-2", "task-11 and task-110")]).is_empty());
        assert_eq!(uids(&of_task_1(vec![saying("task-2", "task-11, then task-1")])), ["uid-task-2"]);
    }

    #[test]
    fn the_whole_board_is_read_the_closed_and_every_team_s_but_not_the_task_itself() {
        let closed = Task { body: "task-1".into(), ..in_status("task-2", TaskStatus::Done) };
        let theirs = Task { team_id: Some("team-2".into()), ..saying("task-3", "task-1") };
        let found = of_task_1(vec![closed, theirs, task("task-4")]);
        // Of one moment, the one made later is first.
        assert_eq!(uids(&found), ["uid-task-3", "uid-task-2"]);
    }

    #[test]
    fn they_stand_by_their_newest_mention_a_brief_s_being_its_last_edit() {
        let edited_late = Task { log: vec![edited(2_000, TaskField::Body), edited(6_000, TaskField::Body), edited(9_000, TaskField::Status)], ..saying("task-2", "task-1") };
        let commented = Task { comments: vec![comment(1, 5_000, "task-1"), comment(2, 8_000, "nothing")], ..task("task-3") };
        let as_made = saying("task-4", "task-1");
        let found = of_task_1(vec![edited_late, as_made, commented]);
        assert_eq!(found.iter().map(|mention| (mention.uid.as_str(), mention.at)).collect::<Vec<_>>(), [("uid-task-2", 6_000), ("uid-task-3", 5_000), ("uid-task-4", 1_000)]);
    }
}
