use super::super::notices;
use super::{damaged, draft, uuid, Facts, LATEST, OWNED, PRIVATE};
use crate::domain::{Candidate, PublicationReplay};
use keepdeck_discussions_api::{Presentation, Publication, PublishedMessage, Revision, Target};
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
        let sql =
            format!("{OWNED} {PRIVATE} AND {LATEST} AND review=?5 AND message=?6 AND round=?7");
        let mut query = tx.prepare(&sql)?;
        let mut found = Vec::new();
        let inputs = super::super::input::Scope {
            workspace,
            source: self.source,
            author: self.author,
        };
        for item in selected {
            let row = query
                .query_row(
                    params![
                        workspace,
                        self.source,
                        self.presentation,
                        self.author,
                        review,
                        item.message_id,
                        round
                    ],
                    |row| {
                        // Validate the stored selection against the pinned round
                        // before any publication can make it visible.
                        let saved = draft(row)?;
                        Ok(Candidate {
                            revision: Revision {
                                message_id: saved.message.message_id,
                                version: saved.version,
                            },
                            is_reply: saved.is_reply,
                            published: row.get(9)?,
                            editing: inputs.holds(tx, &item.message_id)?,
                        })
                    },
                )
                .optional()?;
            if let Some(row) = row {
                found.push(row)
            }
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
            found,
        })
    }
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
                d.git_source,d.payload,p.id,d.author,n.number,d.original_presentation,d.is_reply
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
