//! A board read back from where it is kept, checked whole before it is
//! held (`src/domain/tasks/codec.ts`, the one validator): another build, a
//! restore or a damaged file may have written it, and a board that does not
//! hold together would mint a twin key or link what cannot be linked. What
//! is wrong is said for a person to find it — the world's words as data.

use std::collections::BTreeSet;
use std::sync::Arc;

use super::board::{Board, COUNTER_MAX};
use super::model::{is_task_key, is_task_uid, Task, TaskRelation};

/// The board of `tasks` and `relations` with the counter `next_id`, or the
/// first way it does not hold together.
pub fn board(next_id: u64, tasks: Vec<Arc<Task>>, relations: Vec<TaskRelation>) -> Result<Board, String> {
    let mut keys = BTreeSet::new();
    let mut uids = BTreeSet::new();
    let mut highest = 0;
    for task in &tasks {
        task_fault(task).map_or(Ok(()), |field| Err(format!("{}: {field}", task.id)))?;
        if !keys.insert(task.id.as_str()) {
            return Err(format!("{}: a second task under the key", task.id));
        }
        if !uids.insert(task.uid.as_str()) {
            return Err(format!("{}: a second task with uid {}", task.id, task.uid));
        }
        highest = highest.max(number(&task.id));
    }
    // A counter at or below a key on the board mints a twin; one past what
    // the page reads exactly mints keys it cannot tell apart.
    if next_id <= highest || next_id > COUNTER_MAX {
        return Err(format!("the next key's number {next_id}: it must be above {highest} and at most {COUNTER_MAX}"));
    }
    let mut seen = BTreeSet::new();
    let mut sourced = BTreeSet::new();
    for relation in &relations {
        let name = relation.kind.name();
        let fault = |what: &str| format!("the link {name} from {} to {}: {what}", relation.from, relation.to);
        if name.is_empty() {
            return Err(fault("no kind"));
        }
        if !is_task_uid(&relation.from) || !is_task_uid(&relation.to) || relation.from == relation.to {
            return Err(fault("its ends"));
        }
        if !exact(relation.at) {
            return Err(fault("its time"));
        }
        if !seen.insert((name, relation.from.as_str(), relation.to.as_str())) {
            return Err(fault("a repeat of another link"));
        }
        let Some(rule) = relation.kind.known().map(|kind| kind.rule()) else { continue };
        if rule.one_per_from && !sourced.insert((name, relation.from.as_str())) {
            return Err(fault("a second link where one is the most"));
        }
        // The shape of the link, never the state of its ends: what each end
        // must be, where it is on the board — an end not here is no fault.
        if let Some((from, to)) = rule.ends {
            let unfit = |uid: &str, must| tasks.iter().any(|task| task.uid == uid && task.kind != must);
            if unfit(&relation.from, from) || unfit(&relation.to, to) {
                return Err(fault("an end of a kind it cannot be"));
            }
        }
    }
    Ok(Board::new(next_id, tasks, relations))
}

/// The first field of `task` that does not fit, by name.
fn task_fault(task: &Task) -> Option<&'static str> {
    if !is_task_key(&task.id) {
        return Some("key");
    }
    if !is_task_uid(&task.uid) {
        return Some("uid");
    }
    if task.team_id.is_empty() {
        return Some("team");
    }
    if !exact(task.created) || !exact(task.updated) {
        return Some("created/updated");
    }
    // The brief's versions are 1, 2, … up to the one before the current.
    if task.body_v < 1 || task.briefs.len() != task.body_v as usize - 1 || task.briefs.iter().zip(1..).any(|(brief, v)| brief.v != v) {
        return Some("brief versions");
    }
    if task.comments.iter().any(|comment| !exact(comment.at) || comment.n > COUNTER_MAX) {
        return Some("comments");
    }
    if task.log.iter().any(|entry| !exact(entry.at)) {
        return Some("log");
    }
    None
}

/// Whether `value` is a count or a time the page reads exactly: not below
/// zero, and not past 2^53 − 1. (A brief's version is narrower by its type,
/// which no board with that many versions could reach.)
fn exact(value: i64) -> bool {
    u64::try_from(value).is_ok_and(|value| value <= COUNTER_MAX)
}

/// The number in a key known to be `task-N`; a number too long for one is
/// past any counter.
fn number(key: &str) -> u64 {
    key["task-".len()..].parse().unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests;
