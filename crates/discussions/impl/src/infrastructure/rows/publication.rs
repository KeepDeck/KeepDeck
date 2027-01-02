use super::super::notices;
use super::{damaged, draft, uuid, Facts, EDITING, LATEST, OWNED, PRIVATE};
use crate::domain::{Candidate, PublicationReplay};
use keepdeck_discussions_api::{
    Presentation, Publication, PublicationLookup, PublishedMessage, Revision, Target,
};
use rusqlite::{params, OptionalExtension, Result, Transaction};

pub(super) struct Scope<'a> {
    pub target: &'a Target,
    pub source: &'a str,
    pub presentation: &'a str,
    pub author: &'a str,
}

impl Scope<'_> {
    pub(super) fn selection(
        &self,
        tx: &Transaction<'_>,
        review: &str,
        round: u32,
        selected: &[Revision],
        key: &str,
        bounded: bool,
    ) -> Result<Facts> {
        let workspace = &self.target.resource.workspace;
        // A key is per publisher. Never return the receipt or selection
        // from another target, even to the same author.
        let prior = tx
            .query_row(
                "SELECT p.id, n.number, p.review=?3 AND p.round=?4 AND r.workspace=?5
                AND r.source=?6 AND s.presentation=?7, b.message
             FROM publications p JOIN public_reviews n ON n.review=p.review
             JOIN reviews r ON r.uid=p.review
             JOIN rounds s ON s.review=p.review AND s.number=p.round
             LEFT JOIN notice_batches b ON b.publication=p.id
             WHERE p.author=?1 AND p.request_key=?2",
                params![
                    self.author,
                    key,
                    review,
                    round,
                    workspace,
                    self.source,
                    self.presentation
                ],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get(1)?,
                        row.get::<_, bool>(2)?,
                        row.get::<_, Option<String>>(3)?,
                    ))
                },
            )
            .optional()?;
        if let Some((id, number, same, message)) = prior {
            if !same {
                return Ok(Facts::Replay(None));
            }
            let mut query=tx.prepare(
                "SELECT message, version FROM published_versions WHERE publication=?1 ORDER BY message")?;
            let saved = query
                .query_map([&id], |row| {
                    Ok(Revision {
                        message_id: row.get(0)?,
                        version: row.get(1)?,
                    })
                })?
                .collect::<Result<Vec<_>>>()?;
            let recipients = notices::recipients(tx, &id)?;
            return Ok(Facts::Replay(Some(PublicationReplay {
                publication: Publication {
                    id,
                    review_uid: review.into(),
                    round,
                    number,
                },
                selected: saved,
                recipients,
                message,
            })));
        }

        if !bounded {
            return Ok(Facts::Oversize);
        }
        let ids: Vec<_> = selected.iter().map(|item| &item.message_id).collect();
        let ids = serde_json::to_string(&ids).map_err(|_| rusqlite::Error::InvalidQuery)?;
        // Drive the join from the selected IDs and seek to each owned draft.
        // Save the caller's order by array index without a SQL sort.
        let sql = format!(
            "SELECT d.*, chosen.key AS position, {EDITING} AS editing
             FROM json_each(?6) chosen
             CROSS JOIN ({OWNED} {PRIVATE} AND {LATEST} AND review=?5 AND round=?7) d
               ON d.message=chosen.value"
        );
        let mut query = tx.prepare(&sql)?;
        let mut rows = query.query(params![
            workspace,
            self.source,
            self.presentation,
            self.author,
            review,
            ids,
            round
        ])?;
        let mut found = Vec::new();
        found.resize_with(selected.len(), || None);
        while let Some(row) = rows.next()? {
            let position = row.get::<_, u32>("position")? as usize;
            // Validate the stored selection against the pinned round
            // before any publication can make it visible.
            let saved = draft(row)?;
            found[position] = Some(Candidate {
                revision: Revision {
                    message_id: saved.message.message_id,
                    version: saved.version,
                },
                is_reply: saved.is_reply,
                published: row.get(9)?,
                editing: row.get("editing")?,
            });
        }
        let current = tx.query_row(
            "SELECT max(p.number) FROM rounds p JOIN reviews r ON r.uid=p.review
             WHERE p.review=?1 AND r.workspace=?2 AND r.source=?3",
            params![review, workspace, self.source],
            |row| row.get(0),
        )?;
        Ok(Facts::Selection {
            opened: self.target.presentation != Presentation::Unavailable,
            current,
            found: found.into_iter().flatten().collect(),
        })
    }
}

pub(super) fn receipt(
    tx: &Transaction<'_>,
    workspace: &str,
    source: &str,
    author: &str,
    review: &str,
    lookup: &PublicationLookup,
) -> Result<Facts> {
    let (column, value) = match lookup {
        PublicationLookup::Key(key) => ("request_key", key),
        PublicationLookup::Id { id, .. } => ("id", id),
    };
    tx.query_row(
        &format!(
            "SELECT p.id, p.round, n.number
             FROM publications p
             JOIN reviews r ON r.uid=p.review
             JOIN public_reviews n ON n.review=p.review
             WHERE p.author=?1 AND p.{column}=?2 AND p.review=?3
               AND r.workspace=?4 AND r.source=?5"
        ),
        params![author, value, review, workspace, source],
        |row| {
            Ok(Facts::PublicationReceipt(Publication {
                id: row.get(0)?,
                review_uid: review.into(),
                round: row.get(1)?,
                number: row.get(2)?,
            }))
        },
    )
    .optional()
    .map(|found| found.unwrap_or(Facts::Missing))
}

pub(super) fn publish(
    tx: &Transaction<'_>,
    workspace: &str,
    author: &str,
    review: &str,
    round: u32,
    selected: &[Revision],
    key: &str,
) -> Result<Publication> {
    let existing = tx
        .query_row(
            "SELECT number FROM public_reviews WHERE review=?1 AND workspace=?2",
            params![review, workspace],
            |row| row.get(0),
        )
        .optional()?;
    let number = match existing {
        Some(number) => number,
        None => {
            let next: u32 = tx.query_row(
                "INSERT INTO review_counters(workspace,last) VALUES(?1,1)
                 ON CONFLICT(workspace) DO UPDATE SET last=last+1 RETURNING last",
                [workspace],
                |row| row.get(0),
            )?;
            tx.execute(
                "INSERT INTO public_reviews(review,workspace,number) VALUES(?1,?2,?3)",
                params![review, workspace, next],
            )?;
            next
        }
    };
    let id = uuid();
    tx.execute(
        "INSERT INTO publications(id,review,round,author,request_key) VALUES(?1,?2,?3,?4,?5)",
        params![id, review, round, author, key],
    )?;
    let mut insert =
        tx.prepare("INSERT INTO published_versions(publication,message,version) VALUES(?1,?2,?3)")?;
    let mut position:i64=tx.query_row("SELECT coalesce(max(visible_at),0) FROM messages WHERE review=?1 AND visible_at IS NOT NULL",[review],|row| row.get(0))?;
    let mut expose = tx.prepare(
        "UPDATE messages AS exposed
            SET visible_at=?1, draft_scope=NULL,
                reply_number=CASE WHEN exposed.is_reply=1 THEN 1+coalesce((
                    SELECT previous.reply_number FROM messages previous
                     WHERE previous.review=exposed.review AND previous.thread=exposed.thread
                       AND previous.is_reply=1 AND previous.visible_at IS NOT NULL
                     ORDER BY previous.visible_at DESC LIMIT 1
                ),0) END
          WHERE exposed.id=?2 AND exposed.review=?3 AND exposed.visible_at IS NULL",
    )?;
    for item in selected {
        position = position
            .checked_add(1)
            .ok_or(rusqlite::Error::InvalidQuery)?;
        if expose.execute(params![position, item.message_id, review])? != 1 {
            return Err(rusqlite::Error::InvalidQuery);
        }
        insert.execute(params![id, item.message_id, item.version])?;
    }
    let roots = tx.query_row(
        "SELECT count(*) FROM published_versions v JOIN messages m ON m.id=v.message
          WHERE v.publication=?1 AND m.is_reply=0",
        [&id],
        |row| row.get(0),
    )?;
    let (home, revision) = super::totals::changed(tx, review, roots)?;
    super::threads::published(tx, &home, revision, &id)?;
    Ok(Publication {
        id,
        review_uid: review.into(),
        round,
        number,
    })
}

pub(super) fn published(row: &rusqlite::Row<'_>) -> Result<PublishedMessage> {
    let stored: String = row.get(10)?;
    Ok(PublishedMessage {
        publication_id: row.get(9)?,
        author: notices::author(&stored).ok_or_else(|| damaged(10))?,
        deleted: row.get("discarded")?,
        revision: draft(row)?,
    })
}

pub(in crate::infrastructure) fn read(
    tx: &Transaction<'_>,
    target: &Target,
    source: &str,
    presentation: &str,
    review: &str,
    batch: Option<&str>,
) -> Result<Facts> {
    let mut query = tx.prepare(
        "SELECT d.review,d.message,d.thread,d.round,d.version,d.body,d.opened_review,
                d.git_source,d.payload,p.id,d.author,n.number,d.original_presentation,d.is_reply,d.discarded
         FROM publications p
         JOIN public_reviews n ON n.review=p.review
         JOIN published_versions v ON v.publication=p.id
         JOIN anchored_drafts d ON d.message=v.message AND d.version=v.version
            AND d.review=p.review AND d.round=p.round AND d.author=p.author
         WHERE d.workspace=?1 AND d.source=?2 AND d.presentation=?3 AND p.review=?4 AND (?5 IS NULL OR p.id=?5)
         ORDER BY p.rowid,v.rowid",
    )?;
    let mut rows = query.query(params![
        target.resource.workspace,
        source,
        presentation,
        review,
        batch
    ])?;
    let mut messages = Vec::new();
    let mut number = None;
    while let Some(row) = rows.next()? {
        number = Some(row.get(11)?);
        messages.push(published(row)?);
    }
    Ok(Facts::Published(messages, number))
}
