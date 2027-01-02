use super::super::notices::author;
use super::publication::{published, Scope};
use super::thread::{decision, last_decision};
use super::{damaged, Facts};
use crate::domain::thread::{describe, Role, Standing};
use keepdeck_discussions_api::{
    Presentation, ReplySpan, Review, ReviewItems, ReviewPage, ReviewRound,
};
use rusqlite::{params, OptionalExtension, Result, Transaction};

// Cap the number of bodies and original selections materialized in a read.
// The first undisplayed row is only stepped, never decoded.
pub(super) const PAGE: i64 = 16;

pub(super) fn presentation(row: &rusqlite::Row<'_>) -> Result<Presentation> {
    serde_json::from_str(&row.get::<_, String>("presentation")?).map_err(|_| damaged(1))
}

// This fixed-size key only narrows the index scan. Verify the persisted
// target as well as the grant on every page, even on a key collision.
pub(super) fn draft_scope(workspace: &str, source: &str, presentation: &str) -> [u8; 32] {
    digest(&[
        workspace.as_bytes(),
        source.as_bytes(),
        presentation.as_bytes(),
    ])
}

pub(super) fn digest(fields: &[&[u8]]) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    let mut digest = Sha256::new();
    for field in fields {
        digest.update((field.len() as u64).to_le_bytes());
        digest.update(field);
    }
    digest.finalize().into()
}

pub(in crate::infrastructure) fn index_drafts(tx: &Transaction<'_>) -> Result<()> {
    tx.execute_batch(
        "DROP INDEX private_positions;
         ALTER TABLE messages ADD COLUMN draft_scope BLOB;",
    )?;
    {
        // Stream one presentation at a time without loading draft texts.
        let mut rounds = tx.prepare(
            "SELECT p.review,p.number,r.workspace,r.source,p.presentation
             FROM rounds p JOIN reviews r ON r.uid=p.review
             WHERE EXISTS(SELECT 1 FROM messages m
                         WHERE m.review=p.review AND m.round=p.number AND m.visible_at IS NULL)",
        )?;
        let mut update = tx.prepare(
            "UPDATE messages SET draft_scope=?3 WHERE review=?1 AND round=?2 AND visible_at IS NULL",
        )?;
        let mut rows = rounds.query([])?;
        while let Some(row) = rows.next()? {
            let key = draft_scope(
                &row.get::<_, String>(2)?,
                &row.get::<_, String>(3)?,
                &row.get::<_, String>(4)?,
            );
            update.execute(params![
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                key
            ])?;
        }
    }
    tx.execute_batch(
        "CREATE INDEX private_positions ON messages(author,draft_scope,draft_position,review,round,id)
         WHERE visible_at IS NULL;",
    )
}

pub(super) fn drafts(
    tx: &Transaction<'_>,
    workspace: &str,
    source: &str,
    presentation: &str,
    author: &str,
    before: Option<u32>,
) -> Result<Facts> {
    // Seek within this author's unpublished messages first. A join over all
    // revisions would sort or decode bodies while holding the access grant.
    let mut keys = tx.prepare_cached(
        "SELECT m.draft_position,m.id
           FROM messages m INDEXED BY private_positions
           CROSS JOIN reviews r ON r.uid=m.review
           CROSS JOIN rounds p ON p.review=m.review AND p.number=m.round
          WHERE m.author=?4 AND m.draft_scope=?7 AND m.visible_at IS NULL AND m.discarded=0 AND m.draft_position<?5
            AND r.workspace=?1 AND r.source=?2 AND p.presentation=?3
            AND NOT EXISTS(SELECT 1 FROM published_versions pv WHERE pv.message=m.id)
          ORDER BY m.draft_position DESC LIMIT ?6",
    )?;
    let ceiling = before.map_or(i64::MAX, i64::from);
    let rows = keys.query(params![
        workspace,
        source,
        presentation,
        author,
        ceiling,
        PAGE + 1,
        draft_scope(workspace, source, presentation)
    ])?;
    read_drafts(tx, workspace, source, Some(presentation), author, rows)
}

pub(super) fn past_drafts(
    tx: &Transaction<'_>,
    workspace: &str,
    source: &str,
    author: &str,
    review: &str,
    before: Option<u32>,
) -> Result<Facts> {
    let mut keys = tx.prepare_cached(
        "SELECT m.draft_position,m.id
           FROM messages m INDEXED BY private_review_positions
           CROSS JOIN reviews r ON r.uid=m.review
           CROSS JOIN public_reviews n ON n.review=r.uid
          WHERE m.author=?3 AND m.review=?4 AND m.visible_at IS NULL AND m.discarded=0
            AND m.draft_position<?5 AND r.workspace=?1 AND r.source=?2
            AND m.round<(SELECT max(number) FROM rounds WHERE review=m.review)
            AND NOT EXISTS(SELECT 1 FROM published_versions pv WHERE pv.message=m.id)
          ORDER BY m.draft_position DESC LIMIT ?6",
    )?;
    let rows = keys.query(params![
        workspace,
        source,
        author,
        review,
        before.map_or(i64::MAX, i64::from),
        PAGE + 1
    ])?;
    read_drafts(tx, workspace, source, None, author, rows)
}

fn read_drafts(
    tx: &Transaction<'_>,
    workspace: &str,
    source: &str,
    presentation: Option<&str>,
    author: &str,
    mut rows: rusqlite::Rows<'_>,
) -> Result<Facts> {
    let mut ids = Vec::new();
    let mut position = None;
    let mut next = None;
    while let Some(row) = rows.next()? {
        if ids.len() == PAGE as usize {
            next = position;
            break;
        }
        position = Some(row.get(0)?);
        ids.push(row.get::<_, String>(1)?);
    }
    if ids.is_empty() {
        return Ok(Facts::List(Vec::new(), None));
    }
    // Drive the join from the page's IDs. Given the IDs as a filter, SQLite
    // walks every message of the author instead.
    let mut read = tx.prepare_cached(&format!(
        "SELECT d.*, page.key AS place
           FROM json_each(?5) page
           CROSS JOIN ({} {} AND {}) d ON d.message=page.value",
        super::OWNED,
        super::PRIVATE,
        super::LATEST
    ))?;
    let asked = serde_json::to_string(&ids).map_err(|_| rusqlite::Error::InvalidQuery)?;
    let mut rows = read.query(params![workspace, source, presentation, author, asked])?;
    let mut items = vec![None; ids.len()];
    while let Some(row) = rows.next()? {
        items[row.get::<_, u32>("place")? as usize] = Some(super::draft(row)?);
    }
    // A listed draft without readable contents is damage, not a shorter page.
    let items = items
        .into_iter()
        .collect::<Option<_>>()
        .ok_or(rusqlite::Error::QueryReturnedNoRows)?;
    Ok(Facts::List(items, next))
}

pub(super) fn catalog(
    tx: &Transaction<'_>,
    workspace: &str,
    source: &str,
    before: Option<u32>,
) -> Result<Facts> {
    use keepdeck_discussions_api::ReviewSummary;
    let mut query=tx.prepare(
        "SELECT n.number,p.presentation,p.number,n.review
           FROM public_reviews n JOIN reviews r ON r.uid=n.review
           JOIN rounds p ON p.review=r.uid AND p.number=(SELECT max(number) FROM rounds WHERE review=r.uid)
          WHERE n.workspace=?1 AND r.workspace=n.workspace AND r.source=?2 AND n.number<?3
          ORDER BY n.number DESC LIMIT ?4"
    )?;
    let ceiling = before.map_or(i64::MAX, i64::from);
    let mut rows = query.query(params![workspace, source, ceiling, PAGE + 1])?;
    let mut items: Vec<ReviewSummary> = Vec::new();
    let mut next = None;
    while let Some(row) = rows.next()? {
        if items.len() == PAGE as usize {
            next = items.last().map(|item| item.number);
            break;
        }
        items.push(ReviewSummary {
            number: row.get(0)?,
            current: ReviewRound {
                review_uid: row.get(3)?,
                number: row.get(2)?,
            },
            presentation: presentation(row)?,
        });
    }
    Ok(Facts::Catalog(items, next))
}

pub(super) fn read(
    tx: &Transaction<'_>,
    scope: &Scope<'_>,
    uid: &str,
    page: &ReviewPage,
    presenter: Option<&crate::domain::Subject>,
) -> Result<Facts> {
    let header = tx
        .prepare_cached(
            "SELECT n.number,p.presentation,p.number,a.assignment_uuid,a.epoch FROM public_reviews n
           LEFT JOIN review_assignments a ON a.review=n.review
           JOIN reviews r ON r.uid=n.review JOIN rounds p ON p.review=r.uid
          WHERE n.workspace=?1 AND r.workspace=n.workspace AND r.source=?2 AND r.uid=?3
          ORDER BY p.number DESC LIMIT 1",
        )?
        .query_row(
            params![scope.target.resource.workspace, scope.source, uid],
            |row| {
                let assignment_uuid = row.get(3)?;
                let assignment = row.get::<_, Option<String>>(4)?.map(|epoch| {
                    super::Assignment { assignment_uuid, epoch }
                });
                Ok((row.get(0)?, presentation(row)?, row.get(2)?, assignment))
            },
        )
        .optional()?;
    let Some((number, snapshot, latest, assignment)) = header else {
        return Ok(Facts::Missing);
    };
    let can_present = presenter.is_some_and(|who| who.is_implementer(assignment.as_ref()));
    let current = ReviewRound {
        review_uid: uid.into(),
        number: latest,
    };
    let mut next = None;
    let mut span: Option<ReplySpan> = None;
    let items = match page {
        ReviewPage::Rounds { after } => {
            let mut query=tx.prepare(
                "SELECT number, presentation FROM rounds WHERE review=?1 AND number>?2 ORDER BY number LIMIT ?3"
            )?;
            let mut rows = query.query(params![uid, after, PAGE + 1])?;
            let mut list: Vec<(u32, Presentation)> = Vec::new();
            while let Some(row) = rows.next()? {
                if list.len() == PAGE as usize {
                    next = Some(ReviewPage::Rounds {
                        after: list[PAGE as usize - 1].0,
                    });
                    break;
                }
                list.push((row.get(0)?, presentation(row)?));
            }
            ReviewItems::Rounds(list)
        }
        ReviewPage::Decisions { thread_id, after } => {
            let mut query=tx.prepare(
                "SELECT * FROM decisions WHERE review=?1 AND thread=?2 AND version>?3 ORDER BY version LIMIT ?4"
            )?;
            let mut rows = query.query(params![uid, thread_id, after, PAGE + 1])?;
            let mut list: Vec<keepdeck_discussions_api::Decision> = Vec::new();
            while let Some(row) = rows.next()? {
                if list.len() == PAGE as usize {
                    next = Some(ReviewPage::Decisions {
                        thread_id: thread_id.clone(),
                        after: list[PAGE as usize - 1].version,
                    });
                    break;
                }
                list.push(decision(row)?);
            }
            ReviewItems::Decisions(list)
        }
        ReviewPage::Threads { .. }
        | ReviewPage::Replies { .. }
        | ReviewPage::EarlierReplies { .. } => {
            let (thread, from, back) = match page {
                ReviewPage::Replies { thread_id, after } => (Some(thread_id), *after, false),
                ReviewPage::EarlierReplies { thread_id, before } => {
                    (Some(thread_id), before.unwrap_or(i64::MAX), true)
                }
                ReviewPage::Threads { after } => (None, *after, false),
                _ => unreachable!("read above"),
            };
            let (side, order) = if back { ("<", " DESC") } else { (">", "") };
            // Only a list of threads asks for decisions. Each root seeks its
            // latest one, which keeps its own column names for `decision`.
            let (filter, columns, latest) = if thread.is_some() {
                ("m.is_reply=1 AND m.thread=?4", "", "")
            } else {
                (
                    "m.is_reply=0 AND ?4 IS NULL",
                    ",last.*",
                    "LEFT JOIN decisions last ON last.rowid=(
                         SELECT rowid FROM decisions WHERE review=m.review AND thread=m.thread
                          ORDER BY version DESC LIMIT 1)",
                )
            };
            let mut query = tx.prepare_cached(&format!(
                "SELECT d.review AS message_review,d.message,d.thread AS message_thread,
                        d.round AS message_round,d.version AS message_version,d.body,d.opened_review,
                        d.git_source,d.payload,v.publication,d.author AS message_author,
                        m.visible_at,d.original_presentation,d.is_reply,d.discarded,m.reply_number{columns}
                   FROM messages m
                   JOIN published_versions v ON v.message=m.id
                   JOIN anchored_drafts d ON d.message=m.id AND d.version=v.version
                   {latest}
                  WHERE m.review=?1 AND m.visible_at{side}?2 AND {filter}
                  ORDER BY m.visible_at{order} LIMIT ?3"
            ))?;
            let mut rows = query.query(params![uid, from, PAGE + 1, thread])?;
            let actor = author(scope.author).ok_or(rusqlite::Error::InvalidQuery)?;
            let exact = scope.target.presentation == snapshot;
            let mut roots = Vec::new();
            let mut replies = Vec::new();
            let mut seen = from;
            while let Some(row) = rows.next()? {
                if roots.len() + replies.len() == PAGE as usize {
                    next = match thread {
                        Some(_) if back => None,
                        Some(id) => Some(ReviewPage::Replies {
                            thread_id: id.clone(),
                            after: seen,
                        }),
                        None => Some(ReviewPage::Threads { after: seen }),
                    };
                    break;
                }
                seen = row.get("visible_at")?;
                let message = published(row)?;
                if thread.is_some() {
                    let first = row.get("reply_number")?;
                    let read = span.get_or_insert(ReplySpan {
                        first,
                        start: seen,
                        end: seen,
                    });
                    if back {
                        (read.first, read.start) = (first, seen);
                    } else {
                        read.end = seen;
                    }
                    replies.push(message);
                } else {
                    let role = if exact {
                        let owns = row.get::<_, String>("message_author")? == scope.author;
                        Role::for_thread(
                            &scope.target.resource.source,
                            &actor,
                            &message.author,
                            owns,
                        )
                    } else {
                        Role::Reader
                    };
                    let last = last_decision(row)?;
                    roots.push(describe(
                        message,
                        current.number,
                        last.as_ref().map(Standing::of).unwrap_or_default(),
                        last.map_or(0, |last| last.version),
                        role,
                        can_present && exact,
                    ));
                }
            }
            if back {
                replies.reverse();
            }
            if thread.is_some() {
                ReviewItems::Replies(replies)
            } else {
                ReviewItems::Threads(roots)
            }
        }
    };
    Ok(Facts::History(Review {
        assignment,
        number,
        current,
        presentation: snapshot,
        items,
        span,
        next,
    }))
}

// A notification may identify a reply, not the original comment. Require
// the selected thread in this recipient's batch before following it back.
pub(super) fn notice_root(
    tx: &Transaction<'_>,
    scope: &Scope<'_>,
    link: &keepdeck_discussions_api::ReviewLink,
    thread_id: &str,
) -> Result<Option<keepdeck_discussions_api::PublishedMessage>> {
    let uid = &link.review_uid;
    tx.query_row(
        "SELECT d.review,d.message,d.thread,d.round,d.version,d.body,d.opened_review,
                d.git_source,d.payload,v.publication,d.author,m.visible_at,d.original_presentation,d.is_reply,d.discarded
           FROM messages m
           JOIN published_versions v ON v.message=m.id
           JOIN anchored_drafts d ON d.message=m.id AND d.version=v.version
          WHERE d.workspace=?1 AND d.source=?2 AND m.review=?3 AND m.thread=?4 AND m.is_reply=0
            AND EXISTS (
                SELECT 1 FROM notices n
                JOIN published_versions b ON b.publication=n.publication
                JOIN messages hit ON hit.id=b.message
                WHERE n.recipient=?5 AND n.publication=?6 AND hit.review=m.review AND hit.thread=m.thread
            )",
        params![scope.target.resource.workspace, scope.source, uid, thread_id, scope.author, link.publication_id],
        published,
    ).optional()
}

pub(super) fn notice_thread(
    tx: &Transaction<'_>,
    scope: &Scope<'_>,
    link: &keepdeck_discussions_api::ReviewLink,
    thread_id: &str,
    after: i64,
) -> Result<Facts> {
    let uid = &link.review_uid;
    let Some(root) = notice_root(tx, scope, link, thread_id)? else {
        return Ok(Facts::Missing);
    };
    let page = ReviewPage::Replies {
        thread_id: thread_id.into(),
        after,
    };
    let Facts::History(Review {
        items: ReviewItems::Replies(replies),
        next,
        ..
    }) = read(tx, scope, uid, &page, None)?
    else {
        return Ok(Facts::Missing);
    };
    let next = match next {
        Some(ReviewPage::Replies { after, .. }) => Some(after),
        _ => None,
    };
    let mut tasks = tx.prepare(
        "SELECT task_uid FROM thread_tasks WHERE review=?1 AND thread=?2 ORDER BY task_uid",
    )?;
    let task_uids = tasks
        .query_map(params![uid, thread_id], |row| row.get(0))?
        .collect::<Result<Vec<_>>>()?;
    Ok(Facts::NoticeThread {
        task_uids,
        root: Box::new(root),
        replies,
        next,
    })
}
