//! How many threads are open, kept beside each review and each pair. Every
//! write to what a reader of discussions sees passes through `changed`, in
//! its own transaction, so a replay or a rollback counts nothing twice.
use super::history::digest;
use super::thread::decision;
use crate::domain::{
    pair::{pair, Side},
    thread::closure,
};
use keepdeck_discussions_api::{Decision, DiscussionTotals, GitProvenance};
use rusqlite::{params, OptionalExtension, Result, Transaction};

pub(super) type Key = [u8; 32];

pub(super) fn key(source: &str, provenance: &GitProvenance) -> Option<Key> {
    fn field<'a>(side: &Side<'a>) -> [&'a [u8]; 2] {
        match *side {
            Side::Ref(name) => [b"ref", name],
            Side::Commit(oid) => [b"commit", oid.as_bytes()],
        }
    }
    let pair = pair(provenance)?;
    let [branch_kind, branch] = field(&pair.branch);
    let [base_kind, base] = field(&pair.base);
    Some(digest(&[
        source.as_bytes(),
        branch_kind,
        branch,
        base_kind,
        base,
    ]))
}

/// Reviews that recorded no comparison, kept together as a pair is.
pub(super) fn unrecorded(source: &str) -> Key {
    digest(&[source.as_bytes(), b"unrecorded"])
}

pub(super) fn of_pair(
    tx: &Transaction<'_>,
    workspace: &str,
    source: &str,
    pair: &Key,
) -> Result<DiscussionTotals> {
    let totals = tx
        .query_row(
            "SELECT open,revision FROM review_pairs WHERE workspace=?1 AND pair=?2 AND source=?3",
            params![workspace, pair, source],
            totals,
        )
        .optional()?;
    Ok(totals.unwrap_or_default())
}

pub(super) fn of_review(
    tx: &Transaction<'_>,
    workspace: &str,
    source: &str,
    review: &str,
) -> Result<Option<DiscussionTotals>> {
    tx.query_row(
        "SELECT n.open,n.revision FROM public_reviews n JOIN reviews r ON r.uid=n.review
          WHERE n.review=?3 AND n.workspace=?1 AND r.workspace=n.workspace AND r.source=?2",
        params![workspace, source, review],
        totals,
    )
    .optional()
}

fn totals(row: &rusqlite::Row<'_>) -> Result<DiscussionTotals> {
    Ok(DiscussionTotals {
        open: row.get(0)?,
        revision: row.get(1)?,
    })
}

/// A public review has something new, and so many more open threads. Its
/// latest round says which pair counts them from now on.
pub(super) fn changed(tx: &Transaction<'_>, review: &str, opened: i64) -> Result<()> {
    let (workspace, source, old, open, provenance) = tx.query_row(
        "SELECT n.workspace,r.source,n.pair,n.open,c.provenance
           FROM public_reviews n JOIN reviews r ON r.uid=n.review
           JOIN rounds c ON c.review=n.review
                AND c.number=(SELECT max(number) FROM rounds WHERE review=n.review)
          WHERE n.review=?1",
        [review],
        |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<Key>>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, Option<String>>(4)?,
            ))
        },
    )?;
    // Unreadable inputs are no worse than missing ones: the review stays
    // within reach, and the store open.
    let new = match provenance.and_then(|value| serde_json::from_str(&value).ok()) {
        Some(provenance) => key(&source, &provenance),
        None => Some(unrecorded(&source)),
    };
    if old == new {
        if let Some(pair) = &new {
            shift(tx, &workspace, pair, opened)?;
        }
    } else {
        if let Some(pair) = &old {
            shift(tx, &workspace, pair, -open)?;
        }
        if let Some(pair) = &new {
            tx.execute(
                "INSERT INTO review_pairs(workspace,pair,source,open,revision) VALUES(?1,?2,?3,?4,1)
                 ON CONFLICT(workspace,pair) DO UPDATE SET open=open+excluded.open,revision=revision+1",
                params![workspace, pair, source, open + opened],
            )?;
        }
    }
    tx.execute(
        "UPDATE public_reviews SET pair=?2,open=open+?3,revision=revision+1 WHERE review=?1",
        params![review, new, opened],
    )?;
    Ok(())
}

fn shift(tx: &Transaction<'_>, workspace: &str, pair: &Key, opened: i64) -> Result<()> {
    let found = tx.execute(
        "UPDATE review_pairs SET open=open+?3,revision=revision+1 WHERE workspace=?1 AND pair=?2",
        params![workspace, pair, opened],
    )?;
    if found == 1 {
        Ok(())
    } else {
        Err(rusqlite::Error::InvalidQuery)
    }
}

/// Count what the decision did to its root, not what it asked for: a root
/// that is closed already moves no total.
pub(super) fn decided(tx: &Transaction<'_>, last: &Decision) -> Result<()> {
    let closed = closure(last).is_some();
    let moved = mark(tx, last, closed)?;
    let opened = match (moved, closed) {
        (false, _) => 0,
        (true, true) => -1,
        (true, false) => 1,
    };
    changed(tx, &last.current.review_uid, opened)
}

fn mark(tx: &Transaction<'_>, last: &Decision, closed: bool) -> Result<bool> {
    let marked = tx.execute(
        "UPDATE messages SET closed=?3 WHERE review=?1 AND thread=?2 AND is_reply=0 AND closed<>?3",
        params![last.current.review_uid, last.thread_id, closed],
    )?;
    Ok(marked == 1)
}

/// Schema 19. Old decisions are read through the same rule as new ones. One
/// pass over the last decision of each thread and one over the roots of each
/// review, every step a seek in an index.
pub(in crate::infrastructure) fn index_pairs(tx: &Transaction<'_>) -> Result<()> {
    tx.execute_batch(include_str!("../pairs.sql"))?;
    let mut last = tx.prepare(
        "SELECT d.* FROM decisions d
          WHERE NOT EXISTS(SELECT 1 FROM decisions later
                            WHERE later.review=d.review AND later.thread=d.thread AND later.version>d.version)",
    )?;
    let mut rows = last.query([])?;
    while let Some(row) = rows.next()? {
        let last = decision(row)?;
        if closure(&last).is_some() {
            mark(tx, &last, true)?;
        }
    }
    let mut open = tx.prepare(
        "SELECT count(*) FROM messages INDEXED BY open_roots
          WHERE review=?1 AND is_reply=0 AND closed=0 AND visible_at IS NOT NULL",
    )?;
    // The loop writes to the table it reads. Step by the key, which no write
    // changes, and hold one review at a time.
    let mut next =
        tx.prepare("SELECT review FROM public_reviews WHERE review>?1 ORDER BY review LIMIT 1")?;
    let mut review = String::new();
    while let Some(found) = next
        .query_row([&review], |row| row.get::<_, String>(0))
        .optional()?
    {
        let opened = open.query_row([&found], |row| row.get(0))?;
        changed(tx, &found, opened)?;
        review = found;
    }
    Ok(())
}
