//! One bounded read of published messages and decisions. It never touches a
//! draft or an editor: every message comes through its published version.
use super::deletion::LEVELS;
use super::publication::{published, Scope};
use super::thread::{decision, last_decision};
use super::{Assignment, Facts};
use crate::domain::{thread::status, Subject};
use keepdeck_discussions_api::{
    anchor::Anchor, Decided, Decision, Given, Mark, PublishedMessage, ReviewRound, Said, Slice,
    Talk, ThreadAction,
};
use rusqlite::{params, OptionalExtension, Result, Transaction};
use std::collections::HashMap;

/// Rows of one part, however short their texts are.
const ROWS: usize = 128;

pub(super) struct Ask<'a> {
    pub review: &'a str,
    pub slice: &'a Slice,
    pub after: Given,
    pub until: Option<Mark>,
    /// Stop after the row that fills so many bytes of text.
    pub room: usize,
}

/// What is left of one part. The row that empties it is still given.
struct Room {
    bytes: usize,
    rows: usize,
}

impl Room {
    fn take(&mut self, size: usize) -> bool {
        if self.bytes == 0 || self.rows == 0 {
            return false;
        }
        self.bytes = self.bytes.saturating_sub(size);
        self.rows -= 1;
        true
    }
}

struct Visible {
    at: Given,
    quoted: bool,
    placed: Option<u32>,
    message: PublishedMessage,
}

pub(super) struct ThreadFacts {
    /// Published replies that are not deleted, up to the message asked for.
    pub replies: u32,
    /// The number of the last one up to there, deleted or not.
    pub last_reply: u32,
    pub last: Option<Decision>,
}

/// The threads of one bounded page, each by its review and its own ID. Find
/// the last visible reply, how many up to it are deleted and the latest
/// decision once per distinct thread, in a single statement.
pub(super) fn thread_facts(
    tx: &Transaction<'_>,
    until: i64,
    threads: &[(&str, &str)],
) -> Result<HashMap<(String, String), ThreadFacts>> {
    let threads = serde_json::to_string(threads).map_err(|_| rusqlite::Error::InvalidQuery)?;
    let mut query = tx.prepare(&format!(
        "WITH {LEVELS}, asked AS MATERIALIZED (
             SELECT t.review,t.thread,coalesce((
                        SELECT r.reply_number FROM messages r
                         WHERE r.review=t.review AND r.thread=t.thread AND r.is_reply=1 AND r.visible_at<=?1
                         ORDER BY r.visible_at DESC LIMIT 1
                    ),0) AS last_reply
               FROM (SELECT DISTINCT json_extract(value,'$[0]') AS review,json_extract(value,'$[1]') AS thread
                       FROM json_each(?2)) t
         )
         SELECT t.review AS requested_review, t.thread AS requested_thread, t.last_reply,
                CASE WHEN EXISTS(SELECT 1 FROM deleted_replies WHERE review=t.review AND thread=t.thread)
                     THEN (SELECT coalesce(sum(g.count),0)
                             FROM levels l CROSS JOIN deleted_replies g
                            WHERE g.review=t.review AND g.thread=t.thread AND g.level=l.level
                              AND g.block>=(t.last_reply>>(4*l.level+4))<<4
                              AND g.block<t.last_reply>>(4*l.level))
                     ELSE 0 END AS deleted, d.*
           FROM asked t
           LEFT JOIN decisions d ON d.rowid=(
               SELECT last.rowid FROM decisions last WHERE last.review=t.review AND last.thread=t.thread
                ORDER BY last.version DESC LIMIT 1
           )",
    ))?;
    let facts = query
        .query_map(params![until, threads], |row| {
            let last_reply: u32 = row.get("last_reply")?;
            let replies = last_reply
                .checked_sub(row.get("deleted")?)
                .ok_or(rusqlite::Error::InvalidQuery)?;
            Ok((
                (row.get("requested_review")?, row.get("requested_thread")?),
                ThreadFacts {
                    replies,
                    last_reply,
                    last: last_decision(row)?,
                },
            ))
        })?
        .collect();
    facts
}

pub(super) fn read(
    tx: &Transaction<'_>,
    scope: &Scope<'_>,
    ask: &Ask<'_>,
    presenter: Option<&Subject>,
) -> Result<Facts> {
    let uid = ask.review;
    let header = tx
        .query_row(
            "SELECT n.number,(SELECT max(number) FROM rounds WHERE review=r.uid),
                    a.assignment_uuid,a.epoch,
                    (SELECT max(visible_at) FROM messages WHERE review=r.uid AND visible_at IS NOT NULL),
                    coalesce(?4,(SELECT count(*) FROM decisions WHERE review=r.uid))
               FROM public_reviews n JOIN reviews r ON r.uid=n.review
               LEFT JOIN review_assignments a ON a.review=n.review
              WHERE n.workspace=?1 AND r.workspace=n.workspace AND r.source=?2 AND r.uid=?3",
            params![
                scope.target.resource.workspace,
                scope.source,
                uid,
                ask.until.map(|mark| mark.decision)
            ],
            |row| {
                let assignment_uuid = row.get(2)?;
                let assignment = row.get::<_, Option<String>>(3)?;
                Ok((
                    row.get::<_, u32>(0)?,
                    assignment.map(|epoch| Assignment { assignment_uuid, epoch }),
                    Mark {
                        round: row.get(1)?,
                        message: row.get(4)?,
                        decision: row.get(5)?,
                    },
                ))
            },
        )
        .optional()?;
    let Some((number, assignment, now)) = header else {
        return Ok(Facts::Missing);
    };
    let mut linked_round = None;
    let (messages, filter, name, mark) = match ask.slice {
        Slice::Publication { publication_id } => {
            // Possessing a link does not grant access. Match the exact recipient
            // and review on every page. Only the server's cursor supplies an
            // end mark, and its visible position must belong to this link.
            if ask.until.is_some_and(|mark| {
                mark.round > now.round
                    || mark.message < ask.after.message
                    || mark.message < 0
                    || mark.message > now.message
            }) {
                return Ok(Facts::Missing);
            }
            let batch = tx
                .query_row(
                    "SELECT b.round,b.publication,
                    CASE WHEN ?4 IS NOT NULL THEN ?4
                    WHEN b.publication IS NULL THEN coalesce((
                        SELECT max(m.visible_at) FROM messages m
                         WHERE m.review=b.review AND m.visible_at IS NOT NULL AND m.round<=b.round
                    ),0) ELSE (
                        SELECT max(m.visible_at) FROM published_versions v
                         JOIN messages m ON m.id=v.message WHERE v.publication=b.publication
                    ) END
                   FROM notices n JOIN notice_batches b ON b.id=n.publication
                  WHERE n.recipient=?1 AND b.id=?2 AND b.review=?3
                    AND (?5 IS NULL OR ?5>=b.round)
                    AND (?4 IS NULL OR (?4=0 AND b.publication IS NULL) OR EXISTS (
                        SELECT 1 FROM messages m WHERE m.review=b.review AND m.visible_at=?4
                          AND (b.publication IS NULL AND m.round<=b.round OR EXISTS (
                              SELECT 1 FROM published_versions v
                               WHERE v.message=m.id AND v.publication=b.publication
                          ))
                    ))",
                    params![
                        scope.author,
                        publication_id,
                        uid,
                        ask.until.map(|mark| mark.message),
                        ask.until.map(|mark| mark.round),
                    ],
                    |row| {
                        Ok((
                            row.get::<_, u32>(0)?,
                            row.get::<_, Option<String>>(1)?,
                            row.get::<_, Option<i64>>(2)?,
                        ))
                    },
                )
                .optional()?;
            let Some((round, publication, Some(message))) = batch else {
                return Ok(Facts::Missing);
            };
            let filter = if publication.is_some() {
                "v.publication=?4"
            } else {
                linked_round = Some(round);
                "m.round=CAST(?4 AS INTEGER)"
            };
            let name = match linked_round {
                Some(round) => rusqlite::types::Value::Integer(i64::from(round)),
                None => rusqlite::types::Value::Text(publication_id.clone()),
            };
            ("messages m", filter, name, Mark { message, ..now })
        }
        Slice::Thread { thread_id } => {
            let known = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM messages WHERE review=?1 AND thread=?2
                                 AND is_reply=0 AND visible_at IS NOT NULL)",
                params![uid, thread_id],
                |row| row.get::<_, bool>(0),
            )?;
            if !known {
                return Ok(Facts::Missing);
            }
            (
                "messages m INDEXED BY thread_positions",
                "m.thread=?4",
                thread_id.clone().into(),
                now,
            )
        }
        Slice::Since(_) => (
            "messages m",
            "d.author<>?4",
            scope.author.to_owned().into(),
            now,
        ),
    };
    let until = ask.until.unwrap_or(match ask.slice {
        Slice::Publication { .. } => mark,
        _ => now,
    });
    let current = ReviewRound {
        review_uid: uid.into(),
        number: now.round,
    };
    let mut talk = Talk {
        number,
        round: now.round,
        linked_round,
        assignment_epoch: presenter
            .filter(|who| who.is_implementer(assignment.as_ref()))
            .and(assignment)
            .map(|a| a.epoch),
        messages: Vec::new(),
        decisions: Vec::new(),
        mark: ask.until.unwrap_or(mark),
        more: false,
    };
    let mut room = Room {
        bytes: ask.room,
        rows: ROWS,
    };
    let mut query = tx.prepare(&format!(
        "SELECT d.review,d.message,d.thread,d.round,d.version,d.body,d.opened_review,
                d.git_source,d.payload,v.publication,d.author,m.visible_at,d.original_presentation,d.is_reply,d.discarded,
                length(CAST(d.body AS BLOB)) AS size,
                (SELECT a.original_round FROM anchors a WHERE a.review=d.review AND a.thread=d.thread) AS placed,
                CASE WHEN ?5 THEN NOT EXISTS(
                    SELECT 1 FROM messages a JOIN published_versions b ON b.message=a.id
                     WHERE a.review=m.review AND a.thread=m.thread AND a.visible_at<m.visible_at
                       AND b.publication=v.publication
                ) ELSE m.is_reply=0 END AS quoted
           FROM {messages}
           JOIN published_versions v ON v.message=m.id
           JOIN anchored_drafts d ON d.message=m.id AND d.version=v.version
          WHERE m.review=?1 AND m.visible_at>?2 AND m.visible_at<=?3 AND {filter}
          ORDER BY m.visible_at"
    ))?;
    let mut rows = query.query(params![
        uid,
        ask.after.message,
        until.message,
        name,
        matches!(ask.slice, Slice::Publication { .. }) && linked_round.is_none(),
    ])?;
    let mut visible = Vec::new();
    while let Some(row) = rows.next()? {
        if !room.take(row.get::<_, u32>("size")? as usize) {
            talk.more = true;
            break;
        }
        let message = published(row)?;
        let quoted = row.get("quoted")?;
        if let (true, Some(Anchor::GitV1(lines))) = (quoted, &message.revision.anchor) {
            room.bytes = room.bytes.saturating_sub(lines.excerpt.quote.len());
        }
        visible.push(Visible {
            at: Given {
                message: row.get("visible_at")?,
                ..ask.after
            },
            quoted,
            placed: row.get("placed")?,
            message,
        });
    }

    if !visible.is_empty() {
        // The notice mark stays at its publication so later replies are
        // available through updates. Its count describes the thread now.
        let replies_through = match ask.slice {
            Slice::Publication { .. } => now.message,
            _ => until.message,
        };
        let threads: Vec<_> = visible
            .iter()
            .map(|row| (uid, row.message.revision.thread_id.as_str()))
            .collect();
        let facts = thread_facts(tx, replies_through, &threads)?;
        for row in visible {
            let thread = facts
                .get(&(uid.to_owned(), row.message.revision.thread_id.clone()))
                .ok_or(rusqlite::Error::InvalidQuery)?;
            talk.messages.push(Said {
                at: row.at,
                message: row.message,
                quoted: row.quoted,
                placed: row.placed,
                status: status(thread.last.as_ref(), &current),
                version: thread.last.as_ref().map_or(0, |last| last.version),
                replies: thread.replies,
            });
        }
    }
    if talk.more {
        return Ok(Facts::Talk(talk));
    }

    // A decision has no time of its own. Within one review the rows keep the
    // order in which they were made, also after VACUUM, and none is removed.
    let (numbered, name) = match ask.slice {
        Slice::Publication { .. } => return Ok(Facts::Talk(talk)),
        Slice::Thread { thread_id } => (
            "SELECT *,version AS place FROM decisions WHERE review=?1 AND thread=?4",
            thread_id.as_str(),
        ),
        Slice::Since(_) => (
            "SELECT * FROM (SELECT *,row_number() OVER (ORDER BY rowid) AS place
                              FROM decisions WHERE review=?1) WHERE author<>?4",
            scope.author,
        ),
    };
    let given = Given {
        message: talk
            .messages
            .last()
            .map_or(ask.after.message, |said| said.at.message),
        decision: ask.after.decision,
    };
    let mut query = tx.prepare(&format!(
        "SELECT * FROM ({numbered}) WHERE place>?2 AND place<=?3 ORDER BY place"
    ))?;
    let mut rows = query.query(params![uid, given.decision, until.decision, name])?;
    while let Some(row) = rows.next()? {
        let made = decision(row)?;
        let size = match &made.action {
            ThreadAction::Return { explanation } => explanation.len(),
            _ => 0,
        };
        if !room.take(size) {
            talk.more = true;
            break;
        }
        talk.decisions.push(Decided {
            at: Given {
                decision: row.get("place")?,
                ..given
            },
            status: status(Some(&made), &current),
            decision: made,
        });
    }
    Ok(Facts::Talk(talk))
}
