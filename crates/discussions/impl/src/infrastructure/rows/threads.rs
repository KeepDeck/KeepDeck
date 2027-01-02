//! One narrow row for each published thread, beside the others its pair lists.
//! It repeats what a list shows and nothing else, and every write to a thread
//! brings it along in its own transaction.
use super::{damaged, thread::last_of};
use crate::domain::thread::{preview, Standing};
use keepdeck_discussions_api::{
    anchor::{Anchor, Side},
    Closure, Decision, DiscussionSpan,
};
use rusqlite::{params, Error, OptionalExtension, Result, Row, Transaction};
use std::collections::{BTreeMap, HashMap};

use super::totals::Home;

/// What a publication showed: new threads, and replies in known ones.
pub(super) fn published(
    tx: &Transaction<'_>,
    home: &Home,
    revision: i64,
    publication: &str,
) -> Result<()> {
    let mut query = tx.prepare(
        "SELECT m.id,m.review,m.thread,m.is_reply,m.reply_number
           FROM published_versions v JOIN messages m ON m.id=v.message
          WHERE v.publication=?1 ORDER BY m.visible_at",
    )?;
    let mut rows = query.query([publication])?;
    while let Some(row) = rows.next()? {
        if row.get(3)? {
            let (review, thread): (String, String) = (row.get(1)?, row.get(2)?);
            answered(tx, home, &review, &thread, 1, row.get(4)?)?;
        } else {
            add(tx, home, revision, &row.get::<_, String>(0)?)?;
        }
    }
    Ok(())
}

fn add(tx: &Transaction<'_>, home: &Home, revision: i64, root: &str) -> Result<()> {
    let (place, text) = tx.query_row(
        "SELECT d.payload,d.body FROM published_versions v
           JOIN anchored_drafts d ON d.message=v.message AND d.version=v.version
          WHERE v.message=?1",
        [root],
        |row| {
            let anchor = row
                .get::<_, Option<String>>(0)?
                .map(|value| serde_json::from_str(&value).map_err(|_| damaged(0)))
                .transpose()?;
            Ok((anchor.as_ref().and_then(span), row.get::<_, String>(1)?))
        },
    )?;
    let place = place
        .map(|place| serde_json::to_string(&place).map_err(|_| damaged(0)))
        .transpose()?;
    let (text, cut) = preview(&text);
    let added = tx.execute(
        "INSERT INTO discussion_threads(workspace,pair,closed,rank,at,review,thread,author,round,
                                        presentation,place,placed,preview,cut)
         SELECT ?2,?3,0,?4,m.visible_at,m.review,m.thread,m.author,m.round,o.presentation,?5,?8,?6,?7
           FROM messages m
           LEFT JOIN anchors a ON a.review=m.review AND a.thread=m.thread
           JOIN rounds o ON o.review=m.review AND o.number=coalesce(a.original_round,m.round)
          WHERE m.id=?1 AND m.is_reply=0 AND m.visible_at IS NOT NULL",
        params![
            root,
            home.workspace,
            home.pair,
            home.rank,
            place,
            text,
            cut,
            revision
        ],
    )?;
    one(added)
}

fn span(anchor: &Anchor) -> Option<DiscussionSpan> {
    let Anchor::GitV1(anchor) = anchor else {
        return None;
    };
    let file = match anchor.side {
        Side::Before => &anchor.before,
        Side::After => &anchor.after,
    };
    Some(DiscussionSpan {
        path: file.as_ref()?.path.clone(),
        side: anchor.side,
        lines: anchor.lines.clone(),
    })
}

fn one(changed: usize) -> Result<()> {
    if changed == 1 {
        Ok(())
    } else {
        Err(Error::InvalidQuery)
    }
}

/// So many replies more, the last of them with this number.
fn answered(
    tx: &Transaction<'_>,
    home: &Home,
    review: &str,
    thread: &str,
    more: u32,
    last: u32,
) -> Result<()> {
    one(tx.execute(
        "UPDATE discussion_threads SET replies=replies+?4,last_reply=?5
          WHERE workspace=?1 AND pair=?2 AND closed IN (0,1) AND rank=?3
            AND at=(SELECT visible_at FROM messages
                     WHERE review=?6 AND thread=?7 AND is_reply=0 AND visible_at IS NOT NULL)",
        params![
            home.workspace,
            home.pair,
            home.rank,
            more,
            last,
            review,
            thread
        ],
    )?)
}

/// The author deleted this comment: a reply less, or nothing left to preview.
pub(super) fn erased(tx: &Transaction<'_>, home: &Home, message: &str) -> Result<()> {
    let (reply, at): (bool, i64) = tx.query_row(
        "SELECT m.is_reply,root.visible_at FROM messages m
           JOIN messages root ON root.review=m.review AND root.thread=m.thread AND root.is_reply=0
          WHERE m.id=?1",
        [message],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let set = if reply {
        "replies=replies-1"
    } else {
        "deleted=1,preview='',cut=0"
    };
    one(tx.execute(
        &format!(
            "UPDATE discussion_threads SET {set}
              WHERE workspace=?1 AND pair=?2 AND closed IN (0,1) AND rank=?3 AND at=?4"
        ),
        params![home.workspace, home.pair, home.rank, at],
    )?)
}

/// A thread as it is now.
pub(super) struct Listed {
    pub replies: u32,
    pub last_reply: u32,
    /// The number of the last reply a reading may show. Another one than
    /// `last_reply` if the reading began before it.
    pub seen: u32,
    pub standing: Standing,
    pub version: u32,
}

/// The threads on one page of a review, in one statement. Each comes with the
/// place of its root, if the page knows it. `until` is the last place shown by
/// a reading that began earlier.
pub(super) fn listed(
    tx: &Transaction<'_>,
    home: &Home,
    review: &str,
    threads: &BTreeMap<&str, Option<i64>>,
    until: Option<i64>,
) -> Result<HashMap<String, Listed>> {
    let threads = serde_json::to_string(threads).map_err(|_| Error::InvalidQuery)?;
    let mut query = tx.prepare(
        "WITH asked AS MATERIALIZED (
             SELECT key AS thread,coalesce(value,(
                        SELECT visible_at FROM messages
                         WHERE review=?4 AND thread=key AND is_reply=0 AND visible_at IS NOT NULL
                    )) AS at
               FROM json_each(?5)
         )
         SELECT a.thread,t.replies,t.last_reply,t.closure,t.ready,t.version,
                CASE WHEN ?6 IS NULL THEN t.last_reply ELSE coalesce((
                    SELECT r.reply_number FROM messages r
                     WHERE r.review=?4 AND r.thread=a.thread AND r.is_reply=1 AND r.visible_at<=?6
                     ORDER BY r.visible_at DESC LIMIT 1
                ),0) END AS seen
           FROM asked a
          CROSS JOIN discussion_threads t ON t.workspace=?1 AND t.pair=?2
                 AND t.closed IN (0,1) AND t.rank=?3 AND t.at=a.at",
    )?;
    let found = query
        .query_map(
            params![home.workspace, home.pair, home.rank, review, threads, until],
            |row| {
                let listed = Listed {
                    replies: row.get("replies")?,
                    last_reply: row.get("last_reply")?,
                    seen: row.get("seen")?,
                    standing: standing(row)?,
                    version: row.get("version")?,
                };
                Ok((row.get("thread")?, listed))
            },
        )?
        .collect();
    found
}

pub(super) fn standing(row: &Row<'_>) -> Result<Standing> {
    Ok(Standing {
        closure: match row.get::<_, Option<String>>("closure")?.as_deref() {
            None => None,
            Some("resolved") => Some(Closure::Resolved),
            Some("accepted") => Some(Closure::Accepted),
            Some(_) => return Err(damaged(0)),
        },
        ready: row.get("ready")?,
    })
}

/// How many threads more are open now. None for a decision on a closed thread
/// that leaves it closed, whatever it asked for.
pub(super) fn decided(
    tx: &Transaction<'_>,
    home: &Home,
    revision: i64,
    last: &Decision,
) -> Result<i64> {
    let standing = Standing::of(last);
    let (closed, at): (bool, i64) = tx.query_row(
        "SELECT closed,at FROM discussion_threads
          WHERE workspace=?1 AND pair=?2 AND closed IN (0,1) AND rank=?3
            AND at=(SELECT visible_at FROM messages
                     WHERE review=?4 AND thread=?5 AND is_reply=0 AND visible_at IS NOT NULL)",
        params![
            home.workspace,
            home.pair,
            home.rank,
            last.current.review_uid,
            last.thread_id
        ],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let closure = standing.closure.map(|closure| match closure {
        Closure::Resolved => "resolved",
        Closure::Accepted => "accepted",
    });
    one(tx.execute(
        "UPDATE discussion_threads SET closed=?6,closure=?7,ready=?8,version=?9,
                placed=CASE WHEN closed=?6 THEN placed ELSE ?10 END
          WHERE workspace=?1 AND pair=?2 AND closed=?3 AND rank=?4 AND at=?5",
        params![
            home.workspace,
            home.pair,
            closed,
            home.rank,
            at,
            closure.is_some(),
            closure,
            standing.ready,
            last.version,
            revision
        ],
    )?)?;
    Ok(i64::from(closed) - i64::from(closure.is_some()))
}

/// The review compares something else from now on, and its threads are listed
/// there. Each of them is written anew, without a look at any comment.
pub(super) fn moved(tx: &Transaction<'_>, from: &Home, revision: i64, to: &[u8; 32]) -> Result<()> {
    tx.execute(
        "UPDATE discussion_threads SET pair=?4,placed=?5
          WHERE workspace=?1 AND pair=?2 AND closed IN (0,1) AND rank=?3",
        params![from.workspace, from.pair, from.rank, to, revision],
    )?;
    tx.execute(
        "INSERT INTO discussion_departures(workspace,pair,revision,rank) VALUES(?1,?2,?3,?4)",
        params![from.workspace, from.pair, revision, from.rank],
    )?;
    Ok(())
}

/// The rows of a review that has none yet, from what was written before they
/// existed. Answers how many of its threads are open.
pub(super) fn build(tx: &Transaction<'_>, home: &Home, revision: i64, review: &str) -> Result<i64> {
    let mut roots = tx.prepare(
        "SELECT id,thread FROM messages
          WHERE review=?1 AND is_reply=0 AND visible_at IS NOT NULL ORDER BY visible_at",
    )?;
    let mut last = tx.prepare(
        "SELECT reply_number FROM messages
          WHERE review=?1 AND thread=?2 AND is_reply=1 AND visible_at IS NOT NULL
          ORDER BY visible_at DESC LIMIT 1",
    )?;
    let mut open = 0;
    let mut rows = roots.query([review])?;
    while let Some(row) = rows.next()? {
        let (root, thread): (String, String) = (row.get(0)?, row.get(1)?);
        add(tx, home, revision, &root)?;
        open += 1;
        let replies: Option<u32> = last
            .query_row([review, &thread], |row| row.get(0))
            .optional()?;
        if let Some(replies) = replies {
            answered(tx, home, review, &thread, replies, replies)?;
        }
        if let Some(decision) = last_of(tx, review, &thread)? {
            open += decided(tx, home, revision, &decision)?;
        }
    }
    Ok(open)
}
