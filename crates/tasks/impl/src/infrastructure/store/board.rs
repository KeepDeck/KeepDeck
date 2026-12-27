//! Reading a board whole, and applying a change to the boards as one
//! transaction.
//!
//! The rules here are the STORE's — what the disk must guarantee — never a
//! rule about what a task means: the domain decides what changed; this
//! writes it so that a change lands whole or not at all, is never applied
//! twice, never takes a number back, and never deletes a line of history.

use std::collections::HashMap;

use diesel::prelude::*;

use super::error::{Result, StoreError};
use super::model::*;
use super::rows::*;
use super::schema::*;
use super::search;

/// How many applied requests are remembered for answering a repeat.
const REQUESTS_KEPT: i64 = 500;

/// The board of a workspace, or `None` when the workspace has none yet:
/// whole — its tasks in board order, each with everything it holds, and its
/// links — every part read in ONE read transaction (in WAL, one snapshot),
/// so another opener's write between two of them cannot tear it.
pub fn load_workspace(conn: &mut SqliteConnection, workspace: &str) -> Result<Option<StoredBoard>> {
    conn.transaction(|conn| {
        let board: Option<String> =
            boards::table.filter(boards::workspace.eq(workspace)).select(boards::board).first(conn).optional()?;
        match board {
            Some(board) => read_board(conn, &board).map(Some),
            None => Ok(None),
        }
    })
}

fn read_board(conn: &mut SqliteConnection, board: &str) -> Result<StoredBoard> {
    let stored: BoardRow = boards::table
        .find(board)
        .select(BoardRow::as_select())
        .first(conn)
        .optional()?
        .ok_or_else(|| StoreError::Invalid { detail: format!("no board {board}") })?;

    let rows: Vec<TaskRow> = tasks::table
        .filter(tasks::board.eq(board))
        .order(tasks::board_pos)
        .select(TaskRow::as_select())
        .load(conn)?;
    let mut at: HashMap<String, usize> = HashMap::with_capacity(rows.len());
    let mut out: Vec<StoredTask> = Vec::with_capacity(rows.len());
    for row in rows {
        at.insert(row.uid.clone(), out.len());
        out.push(StoredTask {
            uid: row.uid,
            key: String::new(),
            old_keys: Vec::new(),
            team_id: row.team_id,
            assignment_v: row.assignment_v,
            title: row.title,
            body: row.body,
            body_v: row.body_v,
            kind: row.kind,
            status: row.status,
            priority: row.priority,
            assignee: row.assignee,
            author: row.author,
            author_team_id: row.author_team_id,
            created: row.created,
            updated: row.updated,
            rev: row.rev,
            labels: Vec::new(),
            artifacts: Vec::new(),
            comments: Vec::new(),
            log: Vec::new(),
            briefs: Vec::new(),
            created_rev: row.created_rev,
            comment_revs: Vec::new(),
            log_revs: Vec::new(),
        });
    }
    let on_board = tasks::table.filter(tasks::board.eq(board)).select(tasks::uid);

    let keys: Vec<KeyRow> = task_keys::table
        .filter(task_keys::uid.eq_any(on_board))
        .order((task_keys::board, task_keys::id))
        .select(KeyRow::as_select())
        .load(conn)?;
    for key in keys {
        if let Some(&i) = at.get(&key.uid) {
            if key.current && key.board == board {
                out[i].key = key.id;
            } else {
                out[i].old_keys.push(StoredKey { board: key.board, id: key.id });
            }
        }
    }
    let labels: Vec<LabelRow> = task_labels::table
        .filter(task_labels::uid.eq_any(on_board))
        .order((task_labels::uid, task_labels::label))
        .select(LabelRow::as_select())
        .load(conn)?;
    for label in labels {
        if let Some(&i) = at.get(&label.uid) {
            out[i].labels.push(label.label);
        }
    }
    let artifacts: Vec<ArtifactRow> = task_artifacts::table
        .filter(task_artifacts::uid.eq_any(on_board))
        .order((task_artifacts::uid, task_artifacts::pos))
        .select(ArtifactRow::as_select())
        .load(conn)?;
    for artifact in artifacts {
        if let Some(&i) = at.get(&artifact.uid) {
            out[i].artifacts.push(artifact.artifact);
        }
    }
    let comments: Vec<CommentRow> = task_comments::table
        .filter(task_comments::uid.eq_any(on_board))
        .order((task_comments::uid, task_comments::n))
        .select(CommentRow::as_select())
        .load(conn)?;
    for c in comments {
        if let Some(&i) = at.get(&c.uid) {
            out[i].comments.push(StoredComment { n: c.n, at: c.at, author: c.author, author_team_id: c.author_team_id, body: c.body });
            out[i].comment_revs.push(c.rev);
        }
    }
    let log: Vec<LogRow> = task_log::table
        .filter(task_log::uid.eq_any(on_board))
        .order((task_log::uid, task_log::seq))
        .select(LogRow::as_select())
        .load(conn)?;
    for e in log {
        if let Some(&i) = at.get(&e.uid) {
            out[i].log.push(StoredLogEntry {
                seq: e.seq,
                at: e.at,
                author: e.author,
                author_team_id: e.author_team_id,
                author_kind: e.author_kind,
                field: e.field,
                was: e.was,
                now: e.now,
            });
            out[i].log_revs.push(e.rev);
        }
    }
    let briefs: Vec<BriefRow> = task_briefs::table
        .filter(task_briefs::uid.eq_any(on_board))
        .order((task_briefs::uid, task_briefs::v))
        .select(BriefRow::as_select())
        .load(conn)?;
    for b in briefs {
        if let Some(&i) = at.get(&b.uid) {
            out[i].briefs.push(StoredBrief { v: b.v, body: b.body });
        }
    }
    // A link is its `from` end's board's. One whose `from` end is gone from
    // every board — kept by the domain while its other end lives — is the
    // board of its `to` end.
    let anywhere = tasks::table.select(tasks::uid);
    let links: Vec<RelationRow> = relations::table
        .filter(
            relations::from_uid
                .eq_any(on_board)
                .or(relations::from_uid.ne_all(anywhere).and(relations::to_uid.eq_any(on_board))),
        )
        .order((relations::kind, relations::from_uid, relations::to_uid))
        .select(RelationRow::as_select())
        .load(conn)?;

    if let Some(task) = out.iter().find(|task| task.key.is_empty()) {
        return Err(StoreError::Inconsistent { board: board.to_string(), detail: format!("task {} has no current address", task.uid) });
    }
    Ok(StoredBoard {
        board: stored.board,
        workspace: stored.workspace,
        next_id: stored.next_id,
        rev: stored.rev,
        receipt: stored.receipt,
        tasks: out,
        relations: links
            .into_iter()
            .map(|r| StoredRelation { kind: r.kind, from: r.from_uid, to: r.to_uid, at: r.at, by: r.by, by_team_id: r.by_team_id })
            .collect(),
    })
}

/// Apply one change to its board: all of it lands, or none of it does.
pub fn apply(conn: &mut SqliteConnection, change: &ChangeSet) -> Result<Applied> {
    if change.request_id.is_empty() {
        return Err(StoreError::Invalid { detail: "a change needs a request id".into() });
    }
    conn.immediate_transaction(|conn| {
        // Sent again after its answer was lost: answered, never applied
        // twice. The same id with other content is no repeat.
        let digest = digest_of(change)?;
        if let Some((rev, stored)) = applied_before(conn, &change.request_id)? {
            if stored != digest {
                return Err(StoreError::Constraint {
                    detail: format!("request {} was applied with other content", change.request_id),
                });
            }
            return Ok(Applied::AlreadyApplied { rev });
        }
        let rev = apply_board(conn, &change.request_id, &change.board)?;
        remember(conn, &change.request_id, &digest, &change.board.board, rev)?;
        Ok(Applied::Applied { rev })
    })
}

/// What a change held, as a fingerprint stored with its id.
fn digest_of(change: &ChangeSet) -> Result<String> {
    use sha2::{Digest, Sha256};
    let bytes = serde_json::to_vec(change).map_err(|e| StoreError::Invalid { detail: format!("reading the change: {e}") })?;
    Ok(Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect())
}

/// The rev request `request_id` landed at and its digest, when it was
/// applied — the board it named is in the digest.
fn applied_before(conn: &mut SqliteConnection, request_id: &str) -> Result<Option<(i64, String)>> {
    Ok(requests::table
        .filter(requests::request_id.eq(request_id))
        .select((requests::rev, requests::digest))
        .first(conn)
        .optional()?)
}

fn remember(conn: &mut SqliteConnection, request_id: &str, digest: &str, board: &str, rev: i64) -> Result<()> {
    let last: Option<i64> = requests::table.select(diesel::dsl::max(requests::seq)).first(conn)?;
    let seq = last.unwrap_or(0) + 1;
    let row = RequestRow { request_id: request_id.to_string(), board: board.to_string(), rev, seq, digest: digest.to_string() };
    diesel::insert_into(requests::table).values(&row).execute(conn)?;
    diesel::delete(requests::table.filter(requests::seq.le(seq - REQUESTS_KEPT))).execute(conn)?;
    Ok(())
}

/// Request `request_id`'s change to its board, its receipt written with it:
/// the board's new rev.
fn apply_board(conn: &mut SqliteConnection, request_id: &str, change: &BoardChange) -> Result<i64> {
    let stored: Option<BoardRow> =
        boards::table.find(&change.board).select(BoardRow::as_select()).first(conn).optional()?;
    let (next_id, rev) = match stored {
        None => {
            if change.expected_rev != 0 {
                return Err(StoreError::Conflict { board: change.board.clone(), rev: 0 });
            }
            diesel::insert_into(boards::table)
                .values(&BoardRow {
                    board: change.board.clone(),
                    workspace: Some(change.workspace.clone()),
                    next_id: change.next_id,
                    rev: 0,
                    receipt: None,
                })
                .execute(conn)?;
            (change.next_id, 0)
        }
        Some(row) => {
            if row.rev != change.expected_rev {
                return Err(StoreError::Conflict { board: change.board.clone(), rev: row.rev });
            }
            if row.workspace.as_deref() != Some(change.workspace.as_str()) {
                return Err(StoreError::Invalid { detail: format!("board {} belongs to another workspace", change.board) });
            }
            (row.next_id, row.rev)
        }
    };
    if change.next_id < next_id {
        return Err(StoreError::Constraint {
            detail: format!("board {}: the counter would go back from {next_id} to {}", change.board, change.next_id),
        });
    }
    let new_rev = rev + 1;

    for uid in &change.removed {
        let gone = diesel::delete(tasks::table.filter(tasks::uid.eq(uid)).filter(tasks::board.eq(&change.board)))
            .execute(conn)?;
        if gone == 0 {
            return Err(StoreError::Invalid { detail: format!("task {uid} is not on board {}", change.board) });
        }
        search::forget_task(conn, uid)?;
    }
    for task in &change.tasks {
        write_task(conn, &change.board, new_rev, task)?;
    }
    for key in &change.relations_removed {
        diesel::delete(relations::table.find((&key.kind, &key.from, &key.to))).execute(conn)?;
    }
    for relation in &change.relations_put {
        let row = RelationRow {
            kind: relation.kind.clone(),
            from_uid: relation.from.clone(),
            to_uid: relation.to.clone(),
            at: relation.at,
            by: relation.by.clone(),
            by_team_id: relation.by_team_id.clone(),
        };
        diesel::insert_into(relations::table)
            .values(&row)
            .on_conflict((relations::kind, relations::from_uid, relations::to_uid))
            .do_update()
            .set((relations::at.eq(row.at), relations::by.eq(&row.by), relations::by_team_id.eq(&row.by_team_id)))
            .execute(conn)?;
    }
    // Board order is the domain's: every task holds a place of its own.
    let clash: Option<i64> = tasks::table
        .filter(tasks::board.eq(&change.board))
        .group_by(tasks::board_pos)
        .having(diesel::dsl::count_star().gt(1))
        .select(tasks::board_pos)
        .first(conn)
        .optional()?;
    if let Some(pos) = clash {
        return Err(StoreError::Constraint { detail: format!("board {}: two tasks at place {pos}", change.board) });
    }
    diesel::update(boards::table.find(&change.board))
        .set((boards::next_id.eq(change.next_id), boards::rev.eq(new_rev), boards::receipt.eq(request_id)))
        .execute(conn)?;
    Ok(new_rev)
}

fn write_task(conn: &mut SqliteConnection, board: &str, rev: i64, task: &TaskWrite) -> Result<()> {
    let stored: Option<(String, i64)> =
        tasks::table.find(&task.uid).select((tasks::board, tasks::created_rev)).first(conn).optional()?;
    // A task lives on one board, and a change is one board's: another
    // board's task is not this change's to write.
    if let Some((from, _)) = stored.as_ref().filter(|(from, _)| from != board) {
        return Err(StoreError::Constraint { detail: format!("task {} lives on board {from}, not {board}", task.uid) });
    }
    let existed = stored.is_some();
    let row = TaskRow {
        uid: task.uid.clone(),
        board: board.to_string(),
        board_pos: task.board_pos,
        team_id: task.team_id.clone(),
        assignment_v: task.assignment_v,
        title: task.title.clone(),
        body: task.body.clone(),
        body_v: task.body_v,
        status: task.status.clone(),
        priority: task.priority.clone(),
        assignee: task.assignee.clone(),
        author: task.author.clone(),
        author_team_id: task.author_team_id.clone(),
        created: task.created,
        updated: task.updated,
        rev,
        // Made by this change, or kept from the one that made it.
        created_rev: stored.map_or(rev, |(_, created)| created),
        kind: task.kind.clone(),
    };
    diesel::insert_into(tasks::table).values(&row).on_conflict(tasks::uid).do_update().set(&row).execute(conn)?;

    // A new task brings its address; one already there keeps its own.
    match (&task.key, existed) {
        (Some(id), false) => {
            diesel::insert_into(task_keys::table)
                .values(&KeyRow { board: board.to_string(), id: id.clone(), uid: task.uid.clone(), current: true })
                .execute(conn)
                .map_err(|e| key_taken(e, board, id))?;
        }
        (None, true) => {}
        (None, false) => return Err(StoreError::Invalid { detail: format!("new task {} has no address", task.uid) }),
        (Some(id), true) => {
            return Err(StoreError::Invalid { detail: format!("task {} is on board {board} already: it takes no address {id}", task.uid) });
        }
    }
    if let Some(labels) = &task.labels {
        diesel::delete(task_labels::table.filter(task_labels::uid.eq(&task.uid))).execute(conn)?;
        let rows: Vec<LabelRow> =
            labels.iter().map(|label| LabelRow { uid: task.uid.clone(), label: label.clone() }).collect();
        if !rows.is_empty() {
            diesel::insert_into(task_labels::table).values(&rows).execute(conn)?;
        }
    }
    if let Some(artifacts) = &task.artifacts {
        diesel::delete(task_artifacts::table.filter(task_artifacts::uid.eq(&task.uid))).execute(conn)?;
        let rows: Vec<ArtifactRow> = artifacts
            .iter()
            .enumerate()
            .map(|(pos, artifact)| ArtifactRow { uid: task.uid.clone(), pos: pos as i64, artifact: artifact.clone() })
            .collect();
        if !rows.is_empty() {
            diesel::insert_into(task_artifacts::table).values(&rows).execute(conn)?;
        }
    }
    for comment in &task.comments {
        append_comment(conn, &task.uid, comment, rev)?;
    }
    for entry in &task.log {
        append_log(conn, &task.uid, entry, rev)?;
    }
    for brief in &task.briefs {
        append_brief(conn, &task.uid, brief)?;
    }
    search::index_task(conn, &task.uid, &task.title, &task.body)
}

fn key_taken(error: diesel::result::Error, board: &str, id: &str) -> StoreError {
    match StoreError::from(error) {
        StoreError::Constraint { .. } => StoreError::Constraint {
            detail: format!("{id} on board {board} is already an address — numbers are never handed out twice"),
        },
        other => other,
    }
}

/// History is appended, never rewritten: a row already stored is either
/// sent again exactly (no change — whatever change it landed in) or a
/// contradiction. A new row is stamped with the change it lands in.
fn append_comment(conn: &mut SqliteConnection, uid: &str, comment: &StoredComment, rev: i64) -> Result<()> {
    let row = CommentRow {
        uid: uid.to_string(),
        n: comment.n,
        at: comment.at,
        author: comment.author.clone(),
        author_team_id: comment.author_team_id.clone(),
        body: comment.body.clone(),
        rev,
    };
    let stored: Option<CommentRow> =
        task_comments::table.find((uid, comment.n)).select(CommentRow::as_select()).first(conn).optional()?;
    match stored {
        Some(stored) if CommentRow { rev, ..stored.clone() } == row => Ok(()),
        Some(_) => Err(StoreError::Constraint { detail: format!("task {uid}: comment {} is stored with other content", comment.n) }),
        None => {
            diesel::insert_into(task_comments::table).values(&row).execute(conn)?;
            search::index_comment(conn, uid, comment.n, &comment.body)
        }
    }
}

fn append_log(conn: &mut SqliteConnection, uid: &str, entry: &StoredLogEntry, rev: i64) -> Result<()> {
    let row = LogRow {
        uid: uid.to_string(),
        seq: entry.seq,
        at: entry.at,
        author: entry.author.clone(),
        author_team_id: entry.author_team_id.clone(),
        author_kind: entry.author_kind.clone(),
        field: entry.field.clone(),
        was: entry.was.clone(),
        now: entry.now.clone(),
        rev,
    };
    let stored: Option<LogRow> =
        task_log::table.find((uid, entry.seq)).select(LogRow::as_select()).first(conn).optional()?;
    match stored {
        Some(stored) if LogRow { rev, ..stored.clone() } == row => Ok(()),
        Some(_) => Err(StoreError::Constraint { detail: format!("task {uid}: log entry {} is stored with other content", entry.seq) }),
        None => {
            // A log grows at its end only: every entry before it is there.
            let count: i64 = task_log::table.filter(task_log::uid.eq(uid)).count().get_result(conn)?;
            if entry.seq != count {
                return Err(StoreError::Constraint {
                    detail: format!("task {uid}: log entry {} would leave a gap (the log has {count})", entry.seq),
                });
            }
            diesel::insert_into(task_log::table).values(&row).execute(conn)?;
            Ok(())
        }
    }
}

fn append_brief(conn: &mut SqliteConnection, uid: &str, brief: &StoredBrief) -> Result<()> {
    let row = BriefRow { uid: uid.to_string(), v: brief.v, body: brief.body.clone() };
    let stored: Option<BriefRow> =
        task_briefs::table.find((uid, brief.v)).select(BriefRow::as_select()).first(conn).optional()?;
    match stored {
        Some(stored) if stored == row => Ok(()),
        Some(_) => Err(StoreError::Constraint { detail: format!("task {uid}: brief version {} is stored with other content", brief.v) }),
        None => {
            diesel::insert_into(task_briefs::table).values(&row).execute(conn)?;
            Ok(())
        }
    }
}

/// Drop a workspace's board and everything on it. Links leaving its tasks
/// go with them; links from elsewhere INTO them stay, their far end gone —
/// what becomes of those is the domain's rule.
pub fn drop_workspace(conn: &mut SqliteConnection, workspace: &str) -> Result<bool> {
    conn.immediate_transaction(|conn| {
        let board: Option<String> =
            boards::table.filter(boards::workspace.eq(workspace)).select(boards::board).first(conn).optional()?;
        let Some(board) = board else { return Ok(false) };
        // By subquery, whatever the board's size: a list of its tasks would
        // be one SQL variable each.
        let on_board = tasks::table.filter(tasks::board.eq(&board)).select(tasks::uid);
        diesel::delete(relations::table.filter(relations::from_uid.eq_any(on_board))).execute(conn)?;
        search::forget_board(conn, &board)?;
        diesel::delete(boards::table.find(&board)).execute(conn)?;
        Ok(true)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The digest kept with a request is of the change's JSON, and a request
    /// sent again is told apart by it: the form stays as it is, every part
    /// of a change in it.
    #[test]
    fn a_change_is_digested_in_one_json_form() {
        let task = TaskWrite {
            uid: "u1".into(),
            board_pos: 0,
            team_id: Some("team-1".into()),
            assignment_v: 0,
            title: "T".into(),
            body: "B".into(),
            body_v: 1,
            kind: "task".into(),
            status: "todo".into(),
            priority: "normal".into(),
            assignee: None,
            author: "lead".into(),
            author_team_id: None,
            created: 1,
            updated: 2,
            key: Some("task-1".into()),
            labels: Some(vec!["ui".into()]),
            artifacts: Some(vec!["plan".into()]),
            comments: vec![StoredComment { n: 1, at: 3, author: "lead".into(), author_team_id: None, body: "c".into() }],
            log: vec![StoredLogEntry { seq: 0, at: 4, author: "lead".into(), author_team_id: None, author_kind: None, field: "status".into(), was: None, now: Some("todo".into()) }],
            briefs: vec![StoredBrief { v: 1, body: "b".into() }],
        };
        let change = ChangeSet {
            request_id: "r1".into(),
            board: BoardChange {
                board: "b1".into(),
                workspace: "ws-1".into(),
                expected_rev: 0,
                next_id: 2,
                tasks: vec![task],
                removed: vec!["u0".into()],
                relations_put: vec![StoredRelation { kind: "blocks".into(), from: "u1".into(), to: "u2".into(), at: 5, by: None, by_team_id: None }],
                relations_removed: vec![RelationKey { kind: "blocks".into(), from: "u2".into(), to: "u1".into() }],
            },
        };
        let json = concat!(
            r#"{"requestId":"r1","board":{"board":"b1","workspace":"ws-1","expectedRev":0,"nextId":2,"tasks":[{"#,
            r#""uid":"u1","boardPos":0,"teamId":"team-1","title":"T","body":"B","bodyV":1,"kind":"task","status":"todo","#,
            r#""priority":"normal","assignee":null,"author":"lead","created":1,"updated":2,"key":"task-1","labels":["ui"],"#,
            r#""artifacts":["plan"],"comments":[{"n":1,"at":3,"author":"lead","body":"c"}],"#,
            r#""log":[{"seq":0,"at":4,"author":"lead","field":"status","was":null,"now":"todo"}],"briefs":[{"v":1,"body":"b"}]}],"#,
            r#""removed":["u0"],"relationsPut":[{"kind":"blocks","from":"u1","to":"u2","at":5,"by":null}],"#,
            r#""relationsRemoved":[{"kind":"blocks","from":"u2","to":"u1"}]}}"#,
        );
        assert_eq!(serde_json::to_string(&change).unwrap(), json);
        // The SHA-256 of exactly that text, in lowercase hex.
        assert_eq!(digest_of(&change).unwrap(), "326d7d4cae98eea96229176a1f5d98b7f02894210f8d0b4a7496efb69bd83e65");
    }
}
