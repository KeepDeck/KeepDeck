//! What a list of discussions says of each review, and how many threads are
//! open in it and in its pair. Every write to what a reader of discussions sees passes through `changed`, in
//! its own transaction, so a replay or a rollback counts nothing twice.
use super::history::digest;
use super::threads;
use crate::domain::pair::{pair, Side};
use keepdeck_discussions_api::{Decision, DiscussionTotals, GitProvenance};
use rusqlite::{params, OptionalExtension, Result, Row, Transaction};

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

/// Where a public review and its threads are listed.
pub(super) struct Home {
    pub workspace: String,
    pub pair: Key,
    /// Its number below zero, so that the newest comes first.
    pub rank: i64,
}

/// None for a review that is not public in this work.
pub(super) fn of_review(
    tx: &Transaction<'_>,
    workspace: &str,
    source: &str,
    review: &str,
) -> Result<Option<(Home, DiscussionTotals)>> {
    tx.query_row(
        "SELECT k.open,k.revision,n.pair,-n.number
           FROM public_reviews n JOIN reviews r ON r.uid=n.review
           JOIN discussion_reviews k ON k.workspace=n.workspace AND k.pair=n.pair
                AND k.done IN (0,1) AND k.rank=-n.number
          WHERE n.review=?3 AND n.workspace=?1 AND r.workspace=n.workspace AND r.source=?2",
        params![workspace, source, review],
        |row| {
            let home = Home {
                workspace: workspace.into(),
                pair: row.get(2)?,
                rank: row.get(3)?,
            };
            Ok((home, totals(row)?))
        },
    )
    .optional()
}

fn totals(row: &Row<'_>) -> Result<DiscussionTotals> {
    Ok(DiscussionTotals {
        open: row.get(0)?,
        revision: row.get(1)?,
    })
}

/// The number of the change this transaction makes to a public review.
fn next_revision(tx: &Transaction<'_>, review: &str) -> Result<i64> {
    tx.query_row(
        "UPDATE review_counters SET revision=revision+1
          WHERE workspace=(SELECT workspace FROM public_reviews WHERE review=?1)
         RETURNING revision",
        [review],
        |row| row.get(0),
    )
}

/// A public review has something new, and so many more open threads. Answers
/// where it is listed, and the number of the change.
pub(super) fn changed(tx: &Transaction<'_>, review: &str, opened: i64) -> Result<(Home, i64)> {
    let revision = next_revision(tx, review)?;
    Ok((list(tx, review, opened, revision)?, revision))
}

/// Its latest round says which pair lists the review from now on.
fn list(tx: &Transaction<'_>, review: &str, opened: i64, revision: i64) -> Result<Home> {
    let (workspace, source, old, rank, provenance) = tx.query_row(
        "SELECT n.workspace,r.source,n.pair,-n.number,c.provenance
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
    let pair = match provenance.and_then(|value| serde_json::from_str(&value).ok()) {
        Some(provenance) => key(&source, &provenance)
            .unwrap_or_else(|| digest(&[source.as_bytes(), b"review", review.as_bytes()])),
        None => unrecorded(&source),
    };
    let home = Home {
        workspace,
        pair,
        rank,
    };
    let mut before = DiscussionTotals::default();
    let mut entered = true;
    if let Some(old) = old {
        let old = Home {
            workspace: home.workspace.clone(),
            pair: old,
            rank,
        };
        before = tx.query_row(
            "DELETE FROM discussion_reviews
              WHERE workspace=?1 AND pair=?2 AND done IN (0,1) AND rank=?3 RETURNING open,revision",
            params![old.workspace, old.pair, rank],
            totals,
        )?;
        entered = old.pair != pair;
        if entered {
            shift(tx, &old, &source, -i64::from(before.open), revision)?;
            threads::moved(tx, &old, revision, &pair)?;
        }
    }
    let open = i64::from(before.open) + opened;
    let more = if entered { open } else { opened };
    shift(tx, &home, &source, more, revision)?;
    tx.execute(
        "INSERT INTO discussion_reviews(workspace,pair,done,rank,review,round,presentation,provenance,
                                        author,assignment_uuid,epoch,open,revision)
         SELECT ?2,?3,?5=0,?4,?1,c.number,c.presentation,c.provenance,
                (SELECT author FROM publications WHERE review=?1 ORDER BY round,rowid LIMIT 1),
                a.assignment_uuid,a.epoch,?5,?6
           FROM rounds c LEFT JOIN review_assignments a ON a.review=c.review
          WHERE c.review=?1 ORDER BY c.number DESC LIMIT 1",
        params![
            review,
            home.workspace,
            home.pair,
            home.rank,
            open,
            revision
        ],
    )?;
    tx.execute(
        "UPDATE public_reviews SET pair=?2 WHERE review=?1 AND pair IS NOT ?2",
        params![review, home.pair],
    )?;
    Ok(home)
}

fn shift(
    tx: &Transaction<'_>,
    home: &Home,
    source: &str,
    opened: i64,
    revision: i64,
) -> Result<()> {
    let known = tx.execute(
        "UPDATE review_pairs SET open=open+?3,revision=?4 WHERE workspace=?1 AND pair=?2",
        params![home.workspace, home.pair, opened, revision],
    )?;
    if known == 0 {
        tx.execute(
            "INSERT INTO review_pairs(workspace,pair,source,open,revision) VALUES(?1,?2,?3,?4,?5)",
            params![home.workspace, home.pair, source, opened, revision],
        )?;
    }
    Ok(())
}

pub(super) fn decided(tx: &Transaction<'_>, last: &Decision) -> Result<()> {
    let review = &last.current.review_uid;
    let home = tx.query_row(
        "SELECT workspace,pair,-number FROM public_reviews WHERE review=?1",
        [review],
        |row| {
            Ok(Home {
                workspace: row.get(0)?,
                pair: row.get(1)?,
                rank: row.get(2)?,
            })
        },
    )?;
    let revision = next_revision(tx, review)?;
    let opened = threads::decided(tx, &home, revision, last)?;
    list(tx, review, opened, revision)?;
    Ok(())
}

/// Schema 19. What was published before is listed by the same rules as what
/// comes after. One pass over the roots of each review.
pub(in crate::infrastructure) fn index_pairs(tx: &Transaction<'_>) -> Result<()> {
    tx.execute_batch(include_str!("../pairs.sql"))?;
    // The loop writes to the table it reads. Step by the key, which no write
    // changes, and hold one review at a time.
    let mut next =
        tx.prepare("SELECT review FROM public_reviews WHERE review>?1 ORDER BY review LIMIT 1")?;
    let mut review = String::new();
    while let Some(found) = next
        .query_row([&review], |row| row.get::<_, String>(0))
        .optional()?
    {
        let (home, revision) = changed(tx, &found, 0)?;
        let open = threads::build(tx, &home, revision, &found)?;
        list(tx, &found, open, revision)?;
        review = found;
    }
    Ok(())
}
