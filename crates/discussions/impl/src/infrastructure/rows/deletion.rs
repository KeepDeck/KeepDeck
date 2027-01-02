//! Deleting a published comment. Its row stays, so links, page marks, reply
//! numbers and decisions keep their meaning. Every copy of its text goes.
use super::super::{input::Scope, unavailable};
use super::{
    threads::{self, Listed},
    totals, Facts,
};
use keepdeck_discussions_api::{Failure, Message};
use rusqlite::{params, Error, OptionalExtension, Result, Transaction};
use std::{
    collections::{BTreeMap, HashMap},
    sync::Mutex,
};

/// The levels of `deleted_replies`, enough for every `u32` number.
const LEVELS: &str = "levels(level) AS (VALUES(0),(1),(2),(3),(4),(5),(6),(7))";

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

pub(super) fn erase(
    tx: &Transaction<'_>,
    scope: &Scope<'_>,
    message: &Message,
) -> Result<(), Failure> {
    scope.forget(tx, &message.message_id)?;
    clear(tx, message).map_err(unavailable)
}

fn clear(tx: &Transaction<'_>, message: &Message) -> Result<()> {
    let id = &message.message_id;
    tx.execute("UPDATE revisions SET body='' WHERE message=?1", [id])?;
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
    let (home, _) = totals::changed(tx, &message.review_uid, 0)?;
    threads::erased(tx, &home, id)
}

/// Counts made for readings that began before the newest replies. The pages of
/// one reading ask for the same ones again.
#[derive(Default)]
pub(in crate::infrastructure) struct Counts(HashMap<(String, String, u32), Counted>);

struct Counted {
    /// How many replies of the whole thread were deleted then. It only grows,
    /// so the same number means the same replies.
    of: u32,
    deleted: u32,
}

/// More than the threads of one page. Holds no text, only names and numbers.
const COUNTS: usize = 1024;

/// Bring the replies of each thread back to those the reading may show. Only a
/// thread that has both deleted replies and newer ones needs a count of its
/// own, and a page makes all that it misses in one statement.
pub(super) fn count_seen(
    tx: &Transaction<'_>,
    counts: &Mutex<Counts>,
    review: &str,
    threads: &mut HashMap<String, Listed>,
) -> Result<()> {
    let less = |from: u32, by| from.checked_sub(by).ok_or(Error::InvalidQuery);
    let Counts(known) = &mut *counts.lock().map_err(|_| Error::InvalidQuery)?;
    let mut missed = BTreeMap::new();
    for (id, thread) in threads.iter_mut() {
        if thread.seen == thread.last_reply {
            continue;
        }
        let of = less(thread.last_reply, thread.replies)?;
        if thread.seen == 0 || of == 0 {
            thread.replies = thread.seen;
            continue;
        }
        match known.get(&(review.to_owned(), id.clone(), thread.seen)) {
            Some(counted) if counted.of == of => {
                thread.replies = less(thread.seen, counted.deleted)?;
            }
            _ => {
                missed.insert(id.clone(), thread.seen);
            }
        }
    }
    if missed.is_empty() {
        return Ok(());
    }
    if known.len() + missed.len() > COUNTS {
        known.clear();
    }
    let missed = serde_json::to_string(&missed).map_err(|_| Error::InvalidQuery)?;
    let mut query = tx.prepare(&format!(
        "WITH {LEVELS}, asked AS MATERIALIZED (SELECT key AS thread,value AS seen FROM json_each(?2))
         SELECT a.thread,(
                    SELECT coalesce(sum(g.count),0) FROM levels l CROSS JOIN deleted_replies g
                     WHERE g.review=?1 AND g.thread=a.thread AND g.level=l.level
                       AND g.block>=(a.seen>>(4*l.level+4))<<4
                       AND g.block<a.seen>>(4*l.level)
                ) AS deleted
           FROM asked a"
    ))?;
    let mut rows = query.query(params![review, missed])?;
    while let Some(row) = rows.next()? {
        let (id, deleted): (String, u32) = (row.get(0)?, row.get(1)?);
        let thread = threads.get_mut(&id).ok_or(Error::InvalidQuery)?;
        let of = less(thread.last_reply, thread.replies)?;
        thread.replies = less(thread.seen, deleted)?;
        known.insert(
            (review.to_owned(), id, thread.seen),
            Counted { of, deleted },
        );
    }
    Ok(())
}
