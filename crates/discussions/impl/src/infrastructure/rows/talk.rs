//! One bounded read of published messages and decisions. It never touches a
//! draft or an editor: every message comes through its published version.
use super::publication::{published, Scope};
use super::thread::decision;
use super::{Assignment, Facts};
use crate::domain::{thread::status, Subject};
use keepdeck_discussions_api::{
    anchor::Anchor, Decided, Given, Mark, ReviewRound, Said, Slice, Talk, ThreadAction,
};
use rusqlite::{params, OptionalExtension, Result, Transaction};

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
                    (SELECT count(*) FROM decisions WHERE review=r.uid)
               FROM public_reviews n JOIN reviews r ON r.uid=n.review
               LEFT JOIN review_assignments a ON a.review=n.review
              WHERE n.workspace=?1 AND r.workspace=n.workspace AND r.source=?2 AND r.uid=?3",
            params![scope.target.resource.workspace, scope.source, uid],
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
    let (filter, name, mark) = match ask.slice {
        Slice::Publication { publication_id } => {
            // Another reader of this checkout learns nothing from the ID.
            let last: Option<i64> = tx.query_row(
                "SELECT max(m.visible_at) FROM notices n
                   JOIN publications p ON p.id=n.publication
                   JOIN published_versions v ON v.publication=p.id
                   JOIN messages m ON m.id=v.message
                  WHERE n.recipient=?1 AND p.id=?2 AND p.review=?3",
                params![scope.author, publication_id, uid],
                |row| row.get(0),
            )?;
            let Some(message) = last else {
                return Ok(Facts::Missing);
            };
            (
                "v.publication=?4",
                publication_id.as_str(),
                Mark { message, ..now },
            )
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
            ("m.thread=?4", thread_id.as_str(), now)
        }
        Slice::Since(_) => ("d.author<>?4", scope.author, now),
    };
    let until = ask.until.unwrap_or(match ask.slice {
        Slice::Publication { .. } => mark,
        _ => now,
    });
    let current = ReviewRound {
        review_uid: uid.into(),
        number: now.round,
    };
    let mut latest = tx.prepare(
        "SELECT * FROM decisions WHERE review=?1 AND thread=?2 ORDER BY version DESC LIMIT 1",
    )?;
    let mut talk = Talk {
        number,
        round: now.round,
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
                d.git_source,d.payload,v.publication,d.author,m.visible_at,d.original_presentation,d.is_reply,
                length(CAST(d.body AS BLOB)) AS size,
                (SELECT a.original_round FROM anchors a WHERE a.review=d.review AND a.thread=d.thread) AS placed,
                (SELECT count(*) FROM messages a WHERE a.review=m.review AND a.thread=m.thread
                    AND a.is_reply=1 AND a.visible_at IS NOT NULL) AS replies,
                NOT EXISTS(SELECT 1 FROM messages a JOIN published_versions b ON b.message=a.id
                    WHERE a.review=m.review AND a.thread=m.thread AND a.visible_at<m.visible_at
                      AND b.publication=v.publication) AS leads
           FROM messages m
           JOIN published_versions v ON v.message=m.id
           JOIN anchored_drafts d ON d.message=m.id AND d.version=v.version
          WHERE m.review=?1 AND m.visible_at>?2 AND m.visible_at<=?3 AND {filter}
          ORDER BY m.visible_at"
    ))?;
    let mut rows = query.query(params![uid, ask.after.message, until.message, name])?;
    while let Some(row) = rows.next()? {
        if !room.take(row.get::<_, u32>("size")? as usize) {
            talk.more = true;
            return Ok(Facts::Talk(talk));
        }
        let message = published(row)?;
        let last = latest
            .query_row(params![uid, message.revision.thread_id], decision)
            .optional()?;
        let quoted = match ask.slice {
            Slice::Publication { .. } => row.get("leads")?,
            _ => !message.revision.is_reply,
        };
        if let (true, Some(Anchor::GitV1(lines))) = (quoted, &message.revision.anchor) {
            room.bytes = room.bytes.saturating_sub(lines.excerpt.quote.len());
        }
        talk.messages.push(Said {
            at: Given {
                message: row.get("visible_at")?,
                ..ask.after
            },
            status: status(last.as_ref(), &current),
            version: last.map_or(0, |d| d.version),
            replies: row.get("replies")?,
            quoted,
            placed: row.get("placed")?,
            message,
        });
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
