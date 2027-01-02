//! Deleting a published comment. Its row stays, so links, page marks, reply
//! numbers and decisions keep their meaning. Every copy of its text goes.
use super::{totals, Facts};
use keepdeck_discussions_api::Message;
use rusqlite::{params, OptionalExtension, Result, Transaction};

/// The levels of `deleted_replies`, enough for every `u32` number.
pub(super) const LEVELS: &str = "levels(level) AS (VALUES(0),(1),(2),(3),(4),(5),(6),(7))";

/// Whose work the comment is in, and who asks.
pub(super) struct Scope<'a> {
    pub workspace: &'a str,
    pub source: &'a str,
    pub author: &'a str,
}

pub(super) fn inspect(tx: &Transaction<'_>, scope: &Scope<'_>, message: &Message) -> Result<Facts> {
    tx.query_row(
        "SELECT m.author=?3,m.discarded
           FROM messages m JOIN reviews r ON r.uid=m.review
           JOIN published_versions v ON v.message=m.id
          WHERE r.workspace=?1 AND r.source=?2 AND m.review=?4 AND m.id=?5",
        params![
            scope.workspace,
            scope.source,
            scope.author,
            message.review_uid,
            message.message_id
        ],
        |row| {
            Ok(Facts::Comment {
                own: row.get(0)?,
                deleted: row.get(1)?,
            })
        },
    )
    .optional()
    .map(|found| found.unwrap_or(Facts::Missing))
}

pub(super) fn erase(tx: &Transaction<'_>, scope: &Scope<'_>, message: &Message) -> Result<()> {
    let id = &message.message_id;
    tx.execute("UPDATE revisions SET body='' WHERE message=?1", [id])?;
    // An editor left open in another window since before the publication.
    tx.execute(
        "DELETE FROM review_inputs WHERE workspace=?1 AND source=?2 AND author=?3 AND message=?4",
        params![scope.workspace, scope.source, scope.author, id],
    )?;
    tx.execute("UPDATE messages SET discarded=1 WHERE id=?1", [id])?;
    // A root has no number, and is no reply to count.
    tx.execute(
        &format!(
            "WITH {LEVELS}
             INSERT INTO deleted_replies(review,thread,level,block,count)
             SELECT m.review,m.thread,l.level,(m.reply_number-1)>>(4*l.level),1
               FROM messages m CROSS JOIN levels l
              WHERE m.id=?1 AND m.reply_number IS NOT NULL
             ON CONFLICT(review,thread,level,block) DO UPDATE SET count=count+1"
        ),
        [id],
    )?;
    totals::changed(tx, &message.review_uid, 0)
}
