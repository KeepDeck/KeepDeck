use super::{unavailable, uuid};
use crate::domain::{storage, valid_anchor, Effect, Facts, Write};
use keepdeck_discussions_api::anchor::{Anchor, Comparison};
use keepdeck_discussions_api::{
    Assignment, Draft, Failure, GitProvenance, Message, Operation, Presentation, Reply, Request,
    Resource, ReviewRound,
};
use rusqlite::{params, OptionalExtension, Row, Transaction};

mod deletion;
pub(super) use deletion::Counts;
mod discussions;
mod history;
pub(super) use history::index_drafts;
pub(super) mod publication;
mod talk;
mod thread;
mod threads;
mod totals;
pub(super) use totals::index_pairs;

// The workspace instance lives in the grant. A null presentation is reserved
// for operations that explicitly read or discard stored private drafts.
const OWNED: &str =
    "SELECT review, message, thread, round, version, body, opened_review, git_source, payload,
    EXISTS(SELECT 1 FROM published_versions pv WHERE pv.message=d.message)
    , original_presentation, is_reply, discarded FROM anchored_drafts d
    WHERE workspace = ?1 AND source = ?2 AND (presentation = ?3 OR ?3 IS NULL) AND author = ?4";
const PRIVATE: &str = "AND discarded=0";
const LATEST: &str =
    "version = (SELECT max(v.version) FROM revisions v WHERE v.message = d.message)";
const EDITING: &str = "EXISTS(SELECT 1 FROM review_inputs i
     WHERE i.workspace=?1 AND i.source=?2 AND i.author=?4 AND i.message=d.message)";

fn damaged(column: usize) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(
        column,
        rusqlite::types::Type::Text,
        std::io::Error::from(std::io::ErrorKind::InvalidData).into(),
    )
}

fn git_source(row: &Row<'_>, index: usize) -> rusqlite::Result<Option<Comparison>> {
    row.get::<_, Option<String>>(index)?
        .map(|value| serde_json::from_str(&value).map_err(|_| damaged(index)))
        .transpose()
}

fn git_provenance(row: &Row<'_>, index: usize) -> rusqlite::Result<Option<GitProvenance>> {
    row.get::<_, Option<String>>(index)?
        .map(|value| serde_json::from_str(&value).map_err(|_| damaged(index)))
        .transpose()
}

fn draft(row: &Row<'_>) -> rusqlite::Result<Draft> {
    let anchor = row
        .get::<_, Option<String>>(8)?
        .map(|value| {
            let anchor: Anchor = serde_json::from_str(&value).map_err(|_| damaged(8))?;
            let presentation: Presentation =
                serde_json::from_str(&row.get::<_, String>("original_presentation")?)
                    .map_err(|_| damaged(8))?;
            if !valid_anchor(&anchor, &presentation) {
                return Err(damaged(8));
            }
            if let Anchor::GitV1(git) = &anchor {
                if git_source(row, 7)?.as_ref() != Some(&git.source) {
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
        is_reply: row.get("is_reply")?,
        round: row.get(3)?,
        version: row.get(4)?,
        body: row.get(5)?,
    })
}

pub(super) fn assignment(
    db: &rusqlite::Connection,
    resource: &Resource,
    uid: &str,
) -> Result<Option<Assignment>, Failure> {
    let source = serde_json::to_string(&resource.source).map_err(unavailable)?;
    db.query_row(
        "SELECT a.assignment_uuid,a.epoch FROM review_assignments a
         JOIN public_reviews n ON n.review=a.review JOIN reviews r ON r.uid=n.review
         WHERE n.workspace=?1 AND r.workspace=n.workspace AND r.source=?2 AND r.uid=?3",
        params![resource.workspace, source, uid],
        |row| {
            Ok(Assignment {
                assignment_uuid: row.get(0)?,
                epoch: row.get(1)?,
            })
        },
    )
    .optional()
    .map_err(unavailable)
}

pub(super) fn inspect(
    tx: &Transaction<'_>,
    operation: &Operation,
    author: &str,
    presenter: Option<&crate::domain::Subject>,
    provenance: Option<&GitProvenance>,
    counts: &std::sync::Mutex<Counts>,
) -> Result<Facts, Failure> {
    if matches!(operation, Operation::Storage(_)) {
        return super::storage::inspect(tx)
            .map(Facts::Storage)
            .map_err(unavailable);
    }
    let Operation::Draft { target, request } = operation else {
        return Ok(Facts::Cleanup);
    };
    let resource = &target.resource;
    let source = serde_json::to_string(&resource.source).map_err(unavailable)?;
    let mut presentation = serde_json::to_string(&target.presentation).map_err(unavailable)?;
    // With no comparison open, a reply or a step that judges no code is about
    // what its round has recorded.
    // Everything below then checks that round, as if its code were open.
    if let (
        Presentation::Unavailable,
        Request::ReplyDraft {
            current:
                ReviewRound {
                    review_uid,
                    number: round,
                },
            ..
        }
        | Request::Transition {
            current:
                ReviewRound {
                    review_uid,
                    number: round,
                },
            ..
        }
        | Request::Publish {
            review_uid, round, ..
        },
    ) = (&target.presentation, request)
    {
        let recorded = tx
            .query_row(
                "SELECT t.presentation FROM public_reviews n
                 JOIN reviews r ON r.uid=n.review JOIN rounds t ON t.review=n.review
                 WHERE n.workspace=?1 AND r.workspace=n.workspace AND r.source=?2
                   AND r.uid=?3 AND t.number=?4",
                params![resource.workspace, source, review_uid, round],
                |row| row.get(0),
            )
            .optional()
            .map_err(unavailable)?;
        let Some(recorded) = recorded else {
            return Ok(Facts::Missing);
        };
        presentation = recorded;
    }
    if let Request::Create { key, .. }
    | Request::Edit { key, .. }
    | Request::ReplyDraft { key, .. } = request
    {
        let sql = format!("{OWNED} AND request_key = ?5");
        let previous = tx
            .query_row(
                &sql,
                params![resource.workspace, source, presentation, author, key],
                |row| {
                    if row.get::<_, bool>("discarded")? {
                        return Ok(Facts::Discarded);
                    }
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
        Request::Input(request) => super::input::Scope {
            workspace: &resource.workspace, source: &source, author,
        }.inspect(tx, request),
        Request::Reviews{before}=>history::catalog(tx,&resource.workspace,&source,*before).map_err(unavailable),
        Request::Discussions { of, open_only, page } => {
            discussions::page(tx, &resource.workspace, &source, of, *open_only, *page)
                .map_err(unavailable)
        }
        Request::DiscussionsAt { threads } => {
            discussions::at(tx, &resource.workspace, &source, threads).map_err(unavailable)
        }
        Request::DiscussionPlaces { of, since, after } => {
            discussions::places(tx, &resource.workspace, &source, of, *since, *after)
                .map_err(unavailable)
        }
        Request::OpenDiscussions { of } => {
            discussions::open(tx, &resource.workspace, &source, of).map_err(unavailable)
        }
        Request::DiscussedReviews { of, after } => {
            discussions::reviews(tx, &resource.workspace, &source, of, *after).map_err(unavailable)
        }
        Request::Review{review_uid,page}=> history::read(tx,&publication::Scope {
            target, source:&source, presentation:&presentation, author
        },review_uid,page,presenter).map_err(unavailable),
        Request::Talk { review_uid, slice, after, until, room } => talk::read(
            tx,
            &publication::Scope { target, source: &source, presentation: &presentation, author },
            &talk::Ask { review: review_uid, slice, after: *after, until: *until, room: *room },
            presenter,
            counts,
        ).map_err(unavailable),
        Request::Transition {current,thread_id,key,..} => thread::inspect(tx, &publication::Scope {
            target, source:&source, presentation:&presentation, author
        },&current.review_uid,thread_id,key).map_err(unavailable),
        Request::Create {
            review: None, ..
        } => Ok(Facts::Review {
            round: None,
            git_source: None,
        }),
        Request::Create {
            review: Some(expected),
            ..
        } => {
            // Explicit admission by review UID. Until the first publication
            // only the author sees that this review exists.
            let found = tx
                .query_row(
                    "SELECT p.number, p.git_source FROM rounds p JOIN reviews r ON r.uid=p.review
                     WHERE r.workspace=?1 AND r.source=?2 AND p.presentation=?3 AND r.uid=?5
                       AND p.number=(SELECT max(number) FROM rounds WHERE review=r.uid)
                       AND (EXISTS(SELECT 1 FROM public_reviews WHERE review=r.uid)
                         OR EXISTS(SELECT 1 FROM messages WHERE review=r.uid AND author=?4))",
                    params![resource.workspace, source, presentation, author, expected.review_uid],
                    |row| {
                        Ok(Facts::Review {
                            round: Some(row.get(0)?),
                            git_source: git_source(row, 1)?,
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
        Request::Assign { current, expected_epoch, assignment_uuid } => {
            if !expected_epoch.iter().chain(assignment_uuid).all(|s| super::valid_uuid(s)) {
                return Err(Failure::Invalid);
            }
            tx.query_row(
                "SELECT t.number,a.epoch FROM public_reviews n
                 JOIN reviews r ON r.uid=n.review JOIN rounds t ON t.review=n.review
                 LEFT JOIN review_assignments a ON a.review=n.review
                 WHERE n.workspace=?1 AND r.workspace=n.workspace AND r.source=?2 AND r.uid=?3
                 ORDER BY t.number DESC LIMIT 1",
                params![resource.workspace, source, current.review_uid],
                |row| Ok(Facts::Assignment { latest: row.get(0)?, epoch: row.get(1)? }),
            ).optional().map(|f| f.unwrap_or(Facts::Missing)).map_err(unavailable)
        }
        Request::RoundSource { current } => {
            tx.query_row("SELECT t.provenance FROM public_reviews n
                JOIN reviews r ON r.uid=n.review JOIN rounds t ON t.review=n.review
                WHERE r.workspace=?1 AND r.source=?2 AND r.uid=?3 AND t.number=?4",
                params![resource.workspace,source,current.review_uid,current.number],
                |row| Ok(Facts::RoundSource(git_provenance(row, 0)?))
            ).optional().map(|facts| facts.unwrap_or(Facts::Missing)).map_err(unavailable)
        }
        Request::CurrentRoundSource { current } => {
            tx.query_row("SELECT t.number,t.presentation,t.provenance FROM public_reviews n
                JOIN reviews r ON r.uid=n.review JOIN rounds t ON t.review=n.review
                WHERE n.workspace=?1 AND r.workspace=n.workspace AND r.source=?2 AND r.uid=?3
                ORDER BY t.number DESC LIMIT 1",
                params![resource.workspace,source,current.review_uid],
                |row| Ok(Facts::CurrentRoundSource {
                    latest: row.get(0)?,
                    presentation: history::presentation(row)?,
                    provenance: git_provenance(row, 2)?,
                }),
            ).optional().map(|facts| facts.unwrap_or(Facts::Missing)).map_err(unavailable)
        }
        Request::Present { current, .. } | Request::PreviewRound { current, .. } => {
            let uid=&current.review_uid;
            if let Request::Present { key, .. } = request {
                let requested = serialized_provenance(provenance)?;
                let previous=tx.query_row(
                    "SELECT p.round,r.workspace=?1 AND r.source=?2 AND t.presentation=?3 AND p.review=?4
                        AND t.provenance IS ?7
                     FROM presentations p JOIN rounds t ON t.review=p.review AND t.number=p.round
                     JOIN reviews r ON r.uid=p.review WHERE p.author=?5 AND p.request_key=?6",
                    params![resource.workspace,source,presentation,uid,author,key,requested],
                    |row| Ok(Facts::Presented(row.get::<_,bool>(1)?.then_some(row.get(0)?)))
                ).optional().map_err(unavailable)?;
                if let Some(previous)=previous {return Ok(previous);}
            }
            tx.query_row("SELECT t.number,t.presentation=?3,t.provenance FROM public_reviews n
                JOIN reviews r ON r.uid=n.review JOIN rounds t ON t.review=n.review
                WHERE r.workspace=?1 AND r.source=?2 AND r.uid=?4 ORDER BY t.number DESC LIMIT 1",
                params![resource.workspace,source,presentation,uid],
                |row| Ok(Facts::Presentation(Box::new(crate::domain::round::Candidate {
                    latest: row.get(0)?,
                    same: row.get(1)?,
                    previous: git_provenance(row, 2)?,
                    proposed: provenance.cloned(),
                    descends: None,
                })))
            ).optional().map(|f| f.unwrap_or(Facts::Missing)).map_err(unavailable)
        }
        Request::ReplyDraft {current,thread_id,..} => {
            tx.query_row("SELECT d.review,d.message,d.thread,d.round,d.version,d.body,d.opened_review,
                d.git_source,d.payload,d.original_presentation,t.number,d.is_reply,t.presentation=?3
                FROM anchored_drafts d JOIN published_versions v ON v.message=d.message AND v.version=d.version
                JOIN rounds t ON t.review=d.review AND t.number=(SELECT max(number) FROM rounds WHERE review=d.review)
                WHERE d.workspace=?1 AND d.source=?2 AND d.review=?4 AND d.thread=?5 AND d.is_reply=0",
                params![resource.workspace,source,presentation,current.review_uid,thread_id],
                |row| Ok(Facts::Root {round:row.get(10)?, same:row.get(12)?, anchor:draft(row)?.anchor})
            ).optional().map(|f| f.unwrap_or(Facts::Missing)).map_err(unavailable)
        }
        Request::Read { message, .. } | Request::Edit { message, .. } => {
            let version = match request {
                Request::Read { version, .. } => *version,
                _ => None,
            };
            let sql = format!("{OWNED} {PRIVATE} AND review = ?5 AND message = ?6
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
                    |row| Ok(Facts::Message {
                        draft: draft(row)?,
                        published: row.get(9)?,
                        latest_round: tx.query_row("SELECT max(number) FROM rounds WHERE review=?1",
                            [&message.review_uid], |r| r.get(0))?,
                    }),
                )
                .optional()
                .map_err(unavailable)?;
            Ok(found.unwrap_or(Facts::Missing))
        }
        Request::DiscardDraft { message, .. } => {
            let bound = match &target.presentation {
                Presentation::Unavailable => None,
                _ => Some(&presentation),
            };
            tx.query_row(
                &format!("SELECT d.*, {EDITING} AS editing
                          FROM ({OWNED} AND review=?5 AND message=?6 AND {LATEST}) d"),
                params![resource.workspace, source, bound, author, message.review_uid, message.message_id],
                |row| Ok(Facts::Removal {
                    version: row.get("version")?,
                    discarded: row.get("discarded")?,
                    published: row.get(9)?,
                    editing: row.get("editing")?,
                }),
            ).optional().map(|facts| facts.unwrap_or(Facts::Missing)).map_err(unavailable)
        }
        Request::DeleteComment { message } => deletion::inspect(
            tx, &super::input::Scope { workspace: &resource.workspace, source: &source, author }, message,
        ).map_err(unavailable),
        Request::Publish {
            review_uid,
            round,
            selected,
            key,
            ..
        } => publication::Scope {
            target,
            source: &source,
            presentation: &presentation,
            author,
        }
        .selection(
            tx,
            review_uid,
            *round,
            selected,
            key,
            storage::bounded(request),
        )
        .map_err(unavailable),
        Request::PublicationReceipt { review_uid, lookup } => {
            publication::receipt(tx, &resource.workspace, &source, author, review_uid, lookup)
                .map_err(unavailable)
        }
        Request::Published { review_uid } => {
            publication::read(tx, target, &source, &presentation, review_uid, None)
                .map_err(unavailable)
        }
        Request::LinkTask { link, thread_id, .. } => {
            let scope = publication::Scope { target, source: &source, presentation: &presentation, author };
            let root = history::notice_root(tx, &scope, link, thread_id).map_err(unavailable)?;
            Ok(if root.is_some() { Facts::LinkedRoot } else { Facts::Missing })
        }
        Request::NoticeThread { link, thread_id, after } => history::notice_thread(
            tx, &publication::Scope { target, source: &source, presentation: &presentation, author },
            link, thread_id, *after,
        ).map_err(unavailable),
        Request::Notify { current, thread_id, key, .. } => super::notices::notify_request(
            tx, &resource.workspace, &source, author, current, thread_id.as_deref(), key,
        ).map_err(unavailable),
        Request::Inbox
        | Request::MailInbox
        | Request::DeliveredNoticeIds
        | Request::NotificationDeliveries { .. }
        | Request::RetryNotification { .. }
        | Request::Deliveries { .. }
        | Request::Deliver { .. }
        | Request::Open { .. } => {
            super::notices::inspect(tx, target, &source, &presentation, author, request)
                .map_err(unavailable)
        }
        Request::List { before } => history::drafts(
            tx, &resource.workspace, &source, &presentation, author, *before,
        ).map_err(unavailable),
        Request::PastDrafts { review_uid, before } => history::past_drafts(
            tx, &resource.workspace, &source, author, review_uid, *before
        ).map_err(unavailable),
    }
}

fn serialized(value: serde_json::Result<String>) -> Result<String, Failure> {
    let value = value.map_err(unavailable)?;
    if value.len() > storage::MAX_SERIALIZED {
        return Err(Failure::Invalid);
    }
    Ok(value)
}

fn serialized_provenance(value: Option<&GitProvenance>) -> Result<Option<String>, Failure> {
    value
        .map(|source| serialized(serde_json::to_string(source)))
        .transpose()
}

pub(super) fn apply(
    tx: &Transaction<'_>,
    operation: &Operation,
    author: &str,
    plan: Option<Effect>,
    provenance: Option<&GitProvenance>,
) -> Result<Reply, Failure> {
    match (operation, plan) {
        (_, Some(Effect::Answer(reply))) => reply,
        (
            Operation::Draft {
                request: Request::DiscardDraft { message, .. },
                ..
            },
            Some(Effect::DiscardDraft),
        ) => {
            tx.execute(
                "DELETE FROM anchors WHERE review=?1 AND thread IN
                    (SELECT thread FROM messages WHERE id=?2 AND is_reply=0)",
                params![message.review_uid, message.message_id],
            )
            .map_err(unavailable)?;
            tx.execute(
                "UPDATE revisions SET body='' WHERE message=?1",
                [&message.message_id],
            )
            .map_err(unavailable)?;
            tx.execute(
                "UPDATE messages SET discarded=1,draft_scope=NULL WHERE id=?1",
                [&message.message_id],
            )
            .map_err(unavailable)?;
            Ok(Reply::DraftDiscarded)
        }
        (
            Operation::Draft {
                target,
                request: Request::DeleteComment { message },
            },
            Some(Effect::DeleteComment),
        ) => {
            let source = serialized(serde_json::to_string(&target.resource.source))?;
            let scope = super::input::Scope {
                workspace: &target.resource.workspace,
                source: &source,
                author,
            };
            deletion::erase(tx, &scope, message)?;
            Ok(Reply::CommentDeleted)
        }
        (
            Operation::Draft {
                target,
                request: Request::Input(request),
            },
            Some(Effect::WriteInput),
        ) => {
            let source = serialized(serde_json::to_string(&target.resource.source))?;
            super::input::Scope {
                workspace: &target.resource.workspace,
                source: &source,
                author,
            }
            .apply(tx, request)
        }
        (
            Operation::Draft {
                request:
                    Request::LinkTask {
                        link,
                        thread_id,
                        task_uid,
                    },
                ..
            },
            Some(Effect::LinkTask),
        ) => {
            tx.execute(
                "INSERT INTO thread_tasks(review,thread,task_uid) VALUES(?1,?2,?3)
                 ON CONFLICT(review,thread,task_uid) DO NOTHING",
                params![link.review_uid, thread_id, task_uid],
            )
            .map_err(unavailable)?;
            Ok(Reply::TaskLinked)
        }
        (
            Operation::Draft {
                request:
                    Request::Assign {
                        current,
                        assignment_uuid,
                        ..
                    },
                ..
            },
            Some(Effect::Assign),
        ) => {
            let epoch = uuid();
            tx.execute(
                "INSERT INTO review_assignments(review,assignment_uuid,epoch) VALUES(?1,?2,?3)
                 ON CONFLICT(review) DO UPDATE SET assignment_uuid=excluded.assignment_uuid,epoch=excluded.epoch",
                params![current.review_uid,assignment_uuid,epoch],
            ).map_err(unavailable)?;
            totals::changed(tx, &current.review_uid, 0).map_err(unavailable)?;
            Ok(Reply::Assignment(Assignment {
                assignment_uuid: assignment_uuid.clone(),
                epoch,
            }))
        }
        (
            Operation::Draft {
                request: Request::Transition { key, .. },
                ..
            },
            Some(Effect::RecordDecision(decision)),
        ) => {
            thread::record(tx, &decision, author, key).map_err(unavailable)?;
            Ok(Reply::Decision(decision))
        }
        (
            Operation::Storage(keepdeck_discussions_api::StorageRequest::Set { version, .. }),
            Some(Effect::SetStorage(report)),
        ) => {
            super::storage::configure(tx, *version, &report)?;
            Ok(Reply::Storage(report))
        }
        (
            Operation::Draft {
                target,
                request: Request::Present { key, .. },
            },
            Some(Effect::Present(round)),
        ) => {
            let value = serialized(serde_json::to_string(&target.presentation))?;
            tx.execute(
                "INSERT INTO rounds(review,number,presentation,provenance) VALUES(?1,?2,?3,?4)",
                params![
                    round.review_uid,
                    round.number,
                    value,
                    serialized_provenance(provenance)?
                ],
            )
            .map_err(unavailable)?;
            tx.execute(
                "INSERT INTO presentations(review,round,author,request_key) VALUES(?1,?2,?3,?4)",
                params![round.review_uid, round.number, author, key],
            )
            .map_err(unavailable)?;
            totals::changed(tx, &round.review_uid, 0).map_err(unavailable)?;
            Ok(Reply::Round(round))
        }
        (_, Some(Effect::Record(item))) => super::notices::record(tx, *item, author),
        (
            Operation::Draft {
                request:
                    Request::Notify {
                        current,
                        thread_id,
                        key,
                        message,
                        ..
                    },
                ..
            },
            Some(Effect::EnqueueNotification),
        ) => super::notices::create_notification(
            tx,
            author,
            current,
            thread_id.as_deref(),
            key,
            message.as_deref(),
        ),
        (
            Operation::Draft {
                target,
                request:
                    Request::Publish {
                        review_uid,
                        round,
                        selected,
                        key,
                        ..
                    },
            },
            Some(Effect::Publish),
        ) => publication::publish(
            tx,
            &target.resource.workspace,
            author,
            review_uid,
            *round,
            selected,
            key,
        )
        .map(|receipt| Reply::Publication {
            receipt,
            notices: Default::default(),
        })
        .map_err(unavailable),
        (Operation::ForgetWorkspace { workspace }, Some(Effect::Delete)) => {
            tx.execute("DELETE FROM review_inputs WHERE workspace=?1", [workspace])
                .map_err(unavailable)?;
            tx.execute(
                "DELETE FROM input_revisions WHERE workspace=?1",
                [workspace],
            )
            .map_err(unavailable)?;
            tx.execute("DELETE FROM reviews WHERE workspace = ?1", [workspace])
                .map_err(unavailable)?;
            for table in [
                "review_pairs",
                "discussion_reviews",
                "discussion_threads",
                "discussion_departures",
            ] {
                tx.execute(
                    &format!("DELETE FROM {table} WHERE workspace=?1"),
                    [workspace],
                )
                .map_err(unavailable)?;
            }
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
                    thread,
                    review_uid,
                    round,
                    version,
                } => {
                    let source = serialized(serde_json::to_string(&target.resource.source))?;
                    let mut presentation = serialized(serde_json::to_string(&target.presentation))?;
                    let review_uid = if let Some(existing) = review_uid {
                        // The checks above have matched this round already.
                        presentation = tx
                            .query_row(
                                "SELECT presentation FROM rounds WHERE review=?1 AND number=?2",
                                params![existing, round],
                                |row| row.get(0),
                            )
                            .map_err(unavailable)?;
                        existing
                    } else {
                        let uid = uuid();
                        tx.execute(
                            "INSERT INTO reviews (uid,workspace,source) VALUES (?1,?2,?3)",
                            params![uid, target.resource.workspace, source],
                        )
                        .map_err(unavailable)?;
                        tx.execute(
                            "INSERT INTO rounds (review,number,presentation,provenance) VALUES (?1,?2,?3,?4)",
                            params![uid, round, presentation, serialized_provenance(provenance)?],
                        )
                        .map_err(unavailable)?;
                        uid
                    };
                    let scope =
                        history::draft_scope(&target.resource.workspace, &source, &presentation);
                    let message = Message {
                        review_uid,
                        message_id: uuid(),
                    };
                    let is_reply = thread.is_some();
                    let thread_id = thread.unwrap_or_else(uuid);
                    tx.execute(
                        "INSERT INTO messages (id,review,round,thread,author,is_reply,draft_scope,draft_position)
                         VALUES (?1,?2,?3,?4,?5,?6,?7,
                            (SELECT coalesce(max(draft_position),0)+1 FROM messages WHERE author=?5))",
                        params![message.message_id, message.review_uid, round, thread_id, author, is_reply, scope],
                    ).map_err(unavailable)?;
                    if let Some(selection) = anchor.as_ref().filter(|_| !is_reply) {
                        if let Anchor::GitV1(git) = selection {
                            tx.execute(
                                "UPDATE rounds SET git_source = ?3
                                WHERE review = ?1 AND number = ?2 AND git_source IS NULL",
                                params![
                                    message.review_uid,
                                    round,
                                    serialized(serde_json::to_string(&git.source))?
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
                                serialized(serde_json::to_string(selection))?
                            ],
                        )
                        .map_err(unavailable)?;
                    }
                    Draft {
                        anchor,
                        message,
                        thread_id,
                        is_reply,
                        round,
                        version,
                        body,
                    }
                }
                Write::Edit {
                    message,
                    thread_id,
                    is_reply,
                    round,
                    version,
                } => Draft {
                    anchor,
                    message,
                    thread_id,
                    is_reply,
                    round,
                    version,
                    body,
                },
            };
            tx.execute("INSERT INTO revisions (message,version,body,request_key,opened_review) VALUES (?1,?2,?3,?4,?5)",
                params![draft.message.message_id, draft.version, draft.body, key, opened]).map_err(unavailable)?;
            super::input::promoted(tx, target, author, &key, &draft, opened)?;
            Ok(Reply::Draft(draft))
        }
        _ => Err(Failure::Unavailable),
    }
}
