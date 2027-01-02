//! The store's shapes and the board machine's: a board read back, its words
//! put in the domain's vocabularies and the whole checked by the domain;
//! and a frozen write as the store's change. Every word a vocabulary holds is spelled where the
//! vocabulary is; nothing here spells one again.

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::domain::check;
use crate::domain::diff::TaskDiff;
use crate::domain::machine::{BoardWrite, Landing, LoadFault, LoadedBoard};
use crate::domain::model::{LogField, RelationTag, Task, TaskBrief, TaskComment, TaskKind, TaskLogEntry, TaskPriority, TaskRelation, TaskStatus, USER_NAME};
use crate::domain::text::normalize_labels;
use crate::infrastructure::store::{
    BoardChange, ChangeSet, RelationKey, StoredBoard, StoredBrief, StoredComment, StoredLogEntry, StoredRelation, StoredTask, TaskWrite,
};

/// A board the store read, as the machine holds it — or the first way it
/// does not hold together.
pub fn loaded(stored: StoredBoard) -> Result<LoadedBoard, LoadFault> {
    let inconsistent = |detail: String| LoadFault::Inconsistent { detail };
    let next_id = u64::try_from(stored.next_id).map_err(|_| inconsistent(format!("the next key's number {}", stored.next_id)))?;
    let mut landings = BTreeMap::new();
    let mut tasks = Vec::with_capacity(stored.tasks.len());
    for mut task in stored.tasks {
        let mut landing = Landing {
            created: task.created_rev,
            rev: task.rev,
            comments: std::mem::take(&mut task.comment_revs),
            log: std::mem::take(&mut task.log_revs),
            team_changes: Vec::new(),
        };
        let task = domain_task(task).map_err(inconsistent)?;
        landing.index_team_changes(&task, 0);
        landings.insert(task.uid.clone(), landing);
        tasks.push(Arc::new(task));
    }
    let relations = stored.relations.into_iter().map(domain_relation).collect();
    let board = check::board(next_id, tasks, relations).map_err(inconsistent)?;
    Ok(LoadedBoard { board, id: Some(stored.board), store_rev: stored.rev, landings, receipt: stored.receipt })
}

/// A stored task in the domain's words, or which of its fields does not fit.
fn domain_task(stored: StoredTask) -> Result<Task, String> {
    let key = stored.key.clone();
    let fault = |field: String| format!("{key}: {field}");
    let kind = TaskKind::named(&stored.kind).ok_or_else(|| fault(format!("kind \"{}\"", stored.kind)))?;
    let status = TaskStatus::named(&stored.status).ok_or_else(|| fault(format!("status \"{}\"", stored.status)))?;
    let priority = TaskPriority::named(&stored.priority).ok_or_else(|| fault(format!("priority \"{}\"", stored.priority)))?;
    let assignment_v = u32::try_from(stored.assignment_v).map_err(|_| fault("assignment version".into()))?;
    // Read the way the board keeps them — or refused, like any field that
    // does not fit.
    let labels = normalize_labels(&stored.labels).map_err(|_| fault("labels".into()))?;
    let body_v = u32::try_from(stored.body_v).map_err(|_| fault("brief versions".into()))?;
    let briefs = stored
        .briefs
        .into_iter()
        .map(|brief| u32::try_from(brief.v).map(|v| TaskBrief { v, body: brief.body }))
        .collect::<Result<_, _>>()
        .map_err(|_| fault("brief versions".into()))?;
    let comments = stored
        .comments
        .into_iter()
        .map(|comment| {
            u64::try_from(comment.n).map(|n| TaskComment {
                n,
                at: comment.at,
                from: comment.author,
                author_team_id: comment.author_team_id,
                body: comment.body,
            })
        })
        .collect::<Result<_, _>>()
        .map_err(|_| fault("comments".into()))?;
    let mut log = Vec::with_capacity(stored.log.len());
    for (at, entry) in stored.log.into_iter().enumerate() {
        // A log is stored by place: an entry out of place is a broken log.
        if usize::try_from(entry.seq) != Ok(at) {
            return Err(fault(format!("log[{at}] (out of place)")));
        }
        let field = LogField::named(&entry.field).ok_or_else(|| fault(format!("log[{at}] field \"{}\"", entry.field)))?;
        let system = match entry.author_kind.as_deref() {
            None => false, // Older entries carry only the original signature.
            Some("system") if entry.author.is_empty() && entry.author_team_id.is_none() => true,
            Some("user") if entry.author == USER_NAME && entry.author_team_id.is_none() => false,
            Some("role") if !entry.author.is_empty() && entry.author != USER_NAME => false,
            Some(_) => return Err(fault(format!("log[{at}] author"))),
        };
        log.push(TaskLogEntry {
            at: entry.at,
            from: entry.author,
            author_team_id: entry.author_team_id,
            system,
            field,
            was: entry.was,
            now: entry.now,
        });
    }
    Ok(Task {
        uid: stored.uid,
        id: stored.key,
        team_id: stored.team_id,
        assignment_v,
        kind,
        title: stored.title,
        body: stored.body,
        body_v,
        briefs,
        status,
        priority,
        assignee: stored.assignee,
        author: stored.author,
        author_team_id: stored.author_team_id,
        artifacts: stored.artifacts,
        labels,
        comments,
        log,
        created: stored.created,
        updated: stored.updated,
    })
}

fn domain_relation(stored: StoredRelation) -> TaskRelation {
    TaskRelation { kind: RelationTag::named(&stored.kind), from: stored.from, to: stored.to, at: stored.at, by: stored.by, by_team_id: stored.by_team_id }
}

/// `write` to the project `project`'s board, as the store's change: the board
/// named, its revision the change was computed against, and each task the
/// change carries with only what the store does not hold of its history.
pub fn change_set(project: &str, write: &BoardWrite) -> ChangeSet {
    let change = &write.change;
    let board = BoardChange {
        board: write.board.clone(),
        project: project.to_string(),
        expected_rev: write.expected_rev,
        next_id: i64::try_from(change.next_id).unwrap_or(i64::MAX),
        tasks: change.tasks.iter().map(task_write).collect(),
        removed: change.removed.clone(),
        relations_put: change.relations_put.iter().map(stored_relation).collect(),
        relations_removed: change
            .relations_removed
            .iter()
            .map(|relation| RelationKey { kind: relation.kind.name().to_string(), from: relation.from.clone(), to: relation.to.clone() })
            .collect(),
    };
    ChangeSet { request_id: write.id.clone(), board }
}

fn task_write(diff: &TaskDiff) -> TaskWrite {
    let task = &diff.task;
    TaskWrite {
        uid: task.uid.clone(),
        board_pos: diff.pos as i64,
        team_id: task.team_id.clone(),
        assignment_v: i64::from(task.assignment_v),
        title: task.title.clone(),
        body: task.body.clone(),
        body_v: i64::from(task.body_v),
        kind: task.kind.name().to_string(),
        status: task.status.name().to_string(),
        priority: task.priority.name().to_string(),
        assignee: task.assignee.clone(),
        author: task.author.clone(),
        author_team_id: task.author_team_id.clone(),
        created: task.created,
        updated: task.updated,
        // A task new to the board brings its key; one already there keeps its.
        key: diff.arrives.then(|| task.id.clone()),
        labels: diff.labels.then(|| task.labels.clone()),
        artifacts: diff.artifacts.then(|| task.artifacts.clone()),
        comments: task.comments[diff.comments_from..]
            .iter()
            .map(|comment| StoredComment {
                n: comment.n as i64,
                at: comment.at,
                author: comment.from.clone(),
                author_team_id: comment.author_team_id.clone(),
                body: comment.body.clone(),
            })
            .collect(),
        log: task.log[diff.log_from..]
            .iter()
            .zip(diff.log_from..)
            .map(|(entry, seq)| {
                let kind = if entry.system { "system" } else if entry.from == USER_NAME { "user" } else { "role" };
                StoredLogEntry {
                    seq: seq as i64,
                    at: entry.at,
                    author: entry.from.clone(),
                    author_team_id: entry.author_team_id.clone(),
                    author_kind: Some(kind.into()),
                    field: entry.field.name().to_string(),
                    was: entry.was.clone(),
                    now: entry.now.clone(),
                }
            })
            .collect(),
        briefs: task.briefs[diff.briefs_from..].iter().map(|brief| StoredBrief { v: i64::from(brief.v), body: brief.body.clone() }).collect(),
    }
}

fn stored_relation(relation: &TaskRelation) -> StoredRelation {
    StoredRelation {
        kind: relation.kind.name().to_string(),
        from: relation.from.clone(),
        to: relation.to.clone(),
        at: relation.at,
        by: relation.by.clone(),
        by_team_id: relation.by_team_id.clone(),
    }
}
