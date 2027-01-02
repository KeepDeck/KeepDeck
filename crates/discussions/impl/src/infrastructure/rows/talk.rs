//! One bounded read of published messages and decisions. It never touches a
//! draft or an editor: every message comes through its published version.
use super::deletion::{count_seen, Counts};
use super::publication::{published, Scope};
use super::thread::{decision, last_through};
use super::threads;
use super::{totals::Home, Assignment, Facts};
use crate::domain::{thread::status, Subject};
use keepdeck_discussions_api::{
    anchor::Anchor, Decided, Given, Mark, PublishedMessage, ReviewRound, Said, Slice, Talk,
    ThreadAction,
};
use rusqlite::{params, OptionalExtension, Result, Transaction};
use std::{collections::BTreeMap, sync::Mutex};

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

pub(super) fn read(
    tx: &Transaction<'_>,
    scope: &Scope<'_>,
    ask: &Ask<'_>,
    presenter: Option<&Subject>,
    counts: &Mutex<Counts>,
) -> Result<Facts> {
    let uid = ask.review;
    // A link to one thread reads that thread and nothing beside it. Ask for
    // the exact recipient again on every page. Its decisions are numbered by
    // the thread's version, so that is where they end, not at their count in
    // the whole review.
    let linked_thread = match ask.slice {
        Slice::Publication { publication_id } => tx
            .query_row(
                "SELECT b.thread FROM notices n JOIN notice_batches b ON b.id=n.publication
                  WHERE n.recipient=?1 AND b.id=?2 AND b.review=?3 AND b.thread IS NOT NULL",
                params![scope.author, publication_id, uid],
                |row| row.get::<_, String>(0),
            )
            .optional()?,
        _ => None,
    };
    let header = tx
        .query_row(
            "SELECT n.number,(SELECT max(number) FROM rounds WHERE review=r.uid),
                    a.assignment_uuid,a.epoch,
                    (SELECT max(visible_at) FROM messages WHERE review=r.uid AND visible_at IS NOT NULL),
                    CASE WHEN ?4 IS NOT NULL THEN ?4
                    WHEN ?5 IS NULL THEN (SELECT count(*) FROM decisions WHERE review=r.uid)
                    ELSE (SELECT coalesce(max(version),0) FROM decisions WHERE review=r.uid AND thread=?5) END,
                    n.pair
               FROM public_reviews n JOIN reviews r ON r.uid=n.review
               LEFT JOIN review_assignments a ON a.review=n.review
              WHERE n.workspace=?1 AND r.workspace=n.workspace AND r.source=?2 AND r.uid=?3",
            params![
                scope.target.resource.workspace,
                scope.source,
                uid,
                ask.until.map(|mark| mark.decision),
                linked_thread
            ],
            |row| {
                let assignment_uuid = row.get(2)?;
                let assignment = row.get::<_, Option<String>>(3)?;
                let number = row.get::<_, u32>(0)?;
                Ok((
                    number,
                    Home {
                        workspace: scope.target.resource.workspace.clone(),
                        pair: row.get(6)?,
                        rank: -i64::from(number),
                    },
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
    let Some((number, home, assignment, now)) = header else {
        return Ok(Facts::Missing);
    };
    let asked_thread = linked_thread
        .clone()
        .map(|thread_id| Slice::Thread { thread_id });
    let slice = asked_thread.as_ref().unwrap_or(ask.slice);
    let mut linked_round = None;
    // Where the only thread of this reading starts.
    let mut root = None;
    let (messages, filter, name, mark) = match slice {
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
            root = tx
                .query_row(
                    "SELECT visible_at FROM messages
                      WHERE review=?1 AND thread=?2 AND is_reply=0 AND visible_at IS NOT NULL",
                    params![uid, thread_id],
                    |row| row.get::<_, i64>(0),
                )
                .optional()?;
            if root.is_none() {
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
    let until = ask.until.unwrap_or(match slice {
        Slice::Publication { .. } => mark,
        _ => now,
    });
    // An asked thread is shown on every page as it stood when the link was
    // opened. What came later is read by opening it again.
    let current = ReviewRound {
        review_uid: uid.into(),
        number: match linked_thread {
            Some(_) => until.round,
            None => now.round,
        },
    };
    let mut talk = Talk {
        number,
        round: current.number,
        linked_round,
        linked_thread,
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
        matches!(slice, Slice::Publication { .. }) && linked_round.is_none(),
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
        let replies_through = match slice {
            Slice::Publication { .. } => now.message,
            _ => until.message,
        };
        // A root on the page comes before its replies.
        let mut asked = BTreeMap::new();
        for row in &visible {
            let at = root.or((!row.message.revision.is_reply).then_some(row.at.message));
            asked
                .entry(row.message.revision.thread_id.as_str())
                .or_insert(at);
        }
        let earlier = (replies_through < now.message).then_some(replies_through);
        let mut threads = threads::listed(tx, &home, uid, &asked, earlier)?;
        count_seen(tx, counts, uid, &mut threads)?;
        let opened = match &talk.linked_thread {
            Some(thread) => {
                let last = last_through(tx, uid, thread, until.decision)?;
                Some((status(last.as_ref(), &current), until.decision))
            }
            None => None,
        };
        for row in visible {
            let thread = threads
                .get(&row.message.revision.thread_id)
                .ok_or(rusqlite::Error::InvalidQuery)?;
            let (status, version) =
                opened.unwrap_or((thread.standing.status(current.number), thread.version));
            talk.messages.push(Said {
                at: row.at,
                quoted: row.quoted,
                placed: row.placed,
                status,
                version,
                replies: thread.replies,
                message: row.message,
            });
        }
    }
    if talk.more {
        return Ok(Facts::Talk(talk));
    }

    // A decision has no time of its own. Within one review the rows keep the
    // order in which they were made, also after VACUUM, and none is removed.
    let (numbered, name) = match slice {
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
