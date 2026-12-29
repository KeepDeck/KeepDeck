use super::{unavailable, uuid};
use crate::domain::{Effect, Facts, Write};
use keepdeck_discussions_api::{Draft, Failure, Message, Operation, Reply, Request};
use rusqlite::{params, OptionalExtension, Row, Transaction};

// All paths into private content, including retry and review membership,
// share the same four predicates. The workspace instance lives in the grant.
const PRIVATE: &str = "SELECT review, message, thread, round, version, body, opened_review
    FROM drafts d WHERE workspace = ?1 AND source = ?2 AND presentation = ?3 AND author = ?4";
const LATEST: &str =
    "version = (SELECT max(v.version) FROM revisions v WHERE v.message = d.message)";

fn draft(row: &Row<'_>) -> rusqlite::Result<Draft> {
    Ok(Draft {
        message: Message {
            review_uid: row.get(0)?,
            message_id: row.get(1)?,
        },
        thread_id: row.get(2)?,
        round: row.get(3)?,
        version: row.get(4)?,
        body: row.get(5)?,
    })
}

pub(super) fn inspect(
    tx: &Transaction<'_>,
    operation: &Operation,
    author: &str,
) -> Result<Facts, Failure> {
    let Operation::Draft { target, request } = operation else {
        return Ok(Facts::Cleanup);
    };
    let resource = &target.resource;
    let source = serde_json::to_string(&resource.source).map_err(unavailable)?;
    let presentation = serde_json::to_string(&target.presentation).map_err(unavailable)?;
    if let Request::Create { key, .. } | Request::Edit { key, .. } = request {
        let sql = format!("{PRIVATE} AND request_key = ?5");
        let previous = tx
            .query_row(
                &sql,
                params![resource.workspace, source, presentation, author, key],
                |row| {
                    Ok(Facts::Previous {
                        draft: draft(row)?,
                        opened_review: row.get(6)?,
                    })
                },
            )
            .optional()
            .map_err(unavailable)?;
        if let Some(previous) = previous {
            return Ok(previous);
        }
    }
    match request {
        Request::Create {
            review_uid: None, ..
        } => Ok(Facts::Review(None)),
        Request::Create {
            review_uid: Some(uid),
            ..
        } => {
            let sql = format!("{PRIVATE} AND review = ?5 LIMIT 1");
            let round = tx
                .query_row(
                    &sql,
                    params![resource.workspace, source, presentation, author, uid],
                    |row| row.get(3),
                )
                .optional()
                .map_err(unavailable)?;
            Ok(Facts::Review(round))
        }
        Request::Read { message, .. } | Request::Edit { message, .. } => {
            let version = match request {
                Request::Read { version, .. } => *version,
                _ => None,
            };
            let sql = format!("{PRIVATE} AND review = ?5 AND message = ?6
                AND version = coalesce(?7, (SELECT max(v.version) FROM revisions v WHERE v.message = d.message))");
            let found = tx
                .query_row(
                    &sql,
                    params![
                        resource.workspace,
                        source,
                        presentation,
                        author,
                        message.review_uid,
                        message.message_id,
                        version
                    ],
                    draft,
                )
                .optional()
                .map_err(unavailable)?;
            Ok(Facts::Message(found))
        }
        Request::List => {
            let sql = format!("{PRIVATE} AND {LATEST} ORDER BY review, message");
            let mut query = tx.prepare(&sql).map_err(unavailable)?;
            let found = query
                .query_map(
                    params![resource.workspace, source, presentation, author],
                    draft,
                )
                .map_err(unavailable)?
                .collect::<rusqlite::Result<Vec<_>>>()
                .map_err(unavailable)?;
            Ok(Facts::List(found))
        }
    }
}

pub(super) fn apply(
    tx: &Transaction<'_>,
    operation: &Operation,
    author: &str,
    plan: Option<Effect>,
) -> Result<Reply, Failure> {
    match (operation, plan) {
        (_, Some(Effect::Answer(reply))) => reply,
        (Operation::ForgetWorkspace { workspace }, Some(Effect::Delete)) => {
            tx.execute("DELETE FROM reviews WHERE workspace = ?1", [workspace])
                .map_err(unavailable)?;
            Ok(Reply::Forgotten)
        }
        (Operation::Draft { target, .. }, Some(Effect::Append { write, key, body })) => {
            let opened = matches!(
                write,
                Write::Create {
                    review_uid: None,
                    ..
                }
            );
            let draft = match write {
                Write::Create {
                    review_uid,
                    round,
                    version,
                } => {
                    let review_uid = if let Some(existing) = review_uid {
                        existing
                    } else {
                        let uid = uuid();
                        let source =
                            serde_json::to_string(&target.resource.source).map_err(unavailable)?;
                        let presentation =
                            serde_json::to_string(&target.presentation).map_err(unavailable)?;
                        tx.execute(
                            "INSERT INTO reviews (uid,workspace,source) VALUES (?1,?2,?3)",
                            params![uid, target.resource.workspace, source],
                        )
                        .map_err(unavailable)?;
                        tx.execute(
                            "INSERT INTO rounds (review,number,presentation) VALUES (?1,?2,?3)",
                            params![uid, round, presentation],
                        )
                        .map_err(unavailable)?;
                        uid
                    };
                    let message = Message {
                        review_uid,
                        message_id: uuid(),
                    };
                    let thread_id = uuid();
                    tx.execute("INSERT INTO messages (id,review,round,thread,author) VALUES (?1,?2,?3,?4,?5)",
                        params![message.message_id, message.review_uid, round, thread_id, author]).map_err(unavailable)?;
                    Draft {
                        message,
                        thread_id,
                        round,
                        version,
                        body,
                    }
                }
                Write::Edit {
                    message,
                    thread_id,
                    round,
                    version,
                } => Draft {
                    message,
                    thread_id,
                    round,
                    version,
                    body,
                },
            };
            tx.execute("INSERT INTO revisions (message,version,body,request_key,opened_review) VALUES (?1,?2,?3,?4,?5)",
                params![draft.message.message_id, draft.version, draft.body, key, opened]).map_err(unavailable)?;
            Ok(Reply::Draft(draft))
        }
        _ => Err(Failure::Unavailable),
    }
}
