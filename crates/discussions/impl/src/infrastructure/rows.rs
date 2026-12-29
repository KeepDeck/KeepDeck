use super::{unavailable, uuid};
use crate::domain::{valid_anchor, Effect, Facts, Write};
use keepdeck_discussions_api::anchor::{Anchor, Comparison};
use keepdeck_discussions_api::{Draft, Failure, Message, Operation, Presentation, Reply, Request};
use rusqlite::{params, OptionalExtension, Row, Transaction};

// All paths into private content, including retry and review membership,
// share the same four predicates. The workspace instance lives in the grant.
const PRIVATE: &str = "SELECT review, message, thread, round, version, body, opened_review, git_source, payload
    FROM anchored_drafts d WHERE workspace = ?1 AND source = ?2 AND presentation = ?3 AND author = ?4";
const LATEST: &str =
    "version = (SELECT max(v.version) FROM revisions v WHERE v.message = d.message)";

fn damaged(column: usize) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(
        column,
        rusqlite::types::Type::Text,
        std::io::Error::from(std::io::ErrorKind::InvalidData).into(),
    )
}

fn git_source(row: &Row<'_>) -> rusqlite::Result<Option<Comparison>> {
    row.get::<_, Option<String>>(7)?
        .map(|value| serde_json::from_str(&value).map_err(|_| damaged(7)))
        .transpose()
}

fn draft(row: &Row<'_>, presentation: &Presentation) -> rusqlite::Result<Draft> {
    let anchor = row
        .get::<_, Option<String>>(8)?
        .map(|value| {
            let anchor: Anchor = serde_json::from_str(&value).map_err(|_| damaged(8))?;
            if !valid_anchor(&anchor, presentation) {
                return Err(damaged(8));
            }
            if let Anchor::GitV1(git) = &anchor {
                if git_source(row)?.as_ref() != Some(&git.source) {
                    return Err(damaged(7));
                }
            }
            Ok(anchor)
        })
        .transpose()?;
    Ok(Draft {
        anchor,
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
                        draft: draft(row, &target.presentation)?,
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
        } => Ok(Facts::Review {
            round: None,
            git_source: None,
        }),
        Request::Create {
            review_uid: Some(uid),
            ..
        } => {
            let sql = format!("{PRIVATE} AND review = ?5 LIMIT 1");
            let found = tx
                .query_row(
                    &sql,
                    params![resource.workspace, source, presentation, author, uid],
                    |row| {
                        Ok(Facts::Review {
                            round: Some(row.get(3)?),
                            git_source: git_source(row)?,
                        })
                    },
                )
                .optional()
                .map_err(unavailable)?;
            Ok(found.unwrap_or(Facts::Review {
                round: None,
                git_source: None,
            }))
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
                    |row| draft(row, &target.presentation),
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
                    |row| draft(row, &target.presentation),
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
        (
            Operation::Draft { target, .. },
            Some(Effect::Append {
                write,
                key,
                body,
                anchor,
            }),
        ) => {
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
                    if let Some(selection) = &anchor {
                        if let Anchor::GitV1(git) = selection {
                            tx.execute(
                                "UPDATE rounds SET git_source = ?3
                                WHERE review = ?1 AND number = ?2 AND git_source IS NULL",
                                params![
                                    message.review_uid,
                                    round,
                                    serde_json::to_string(&git.source).map_err(unavailable)?
                                ],
                            )
                            .map_err(unavailable)?;
                        }
                        tx.execute(
                            "INSERT INTO anchors (review,thread,original_round,payload)
                                VALUES (?1,?2,?3,?4)",
                            params![
                                message.review_uid,
                                thread_id,
                                round,
                                serde_json::to_string(selection).map_err(unavailable)?
                            ],
                        )
                        .map_err(unavailable)?;
                    }
                    Draft {
                        anchor,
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
                    anchor,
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
