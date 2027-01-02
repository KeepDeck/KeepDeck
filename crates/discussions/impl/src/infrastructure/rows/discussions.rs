//! One bounded page of published threads. Each starts from its place in the
//! indexes, past no review or thread that the answer leaves out.
use super::{
    damaged,
    history::{presentation, PAGE},
    publication::published,
    threads::standing,
    totals, Facts,
};
use crate::domain::thread::{describe, Role, Standing};
use crate::infrastructure::notices::author;
use keepdeck_discussions_api::{
    Assignment, DiscussedReview, DiscussedReviewPlace, DiscussedReviews, Discussion, DiscussionAt,
    DiscussionPage, DiscussionPlace, DiscussionPlaces, DiscussionScope, DiscussionTotals,
    Discussions, DiscussionsAt, ListedDiscussion, PlacedReview, PlacedThread, ReviewRound,
    ReviewSummary,
};
use rusqlite::{params, Result, Row, Transaction};
use std::collections::BTreeSet;

/// The part of the lists a scope names.
struct Found {
    pair: totals::Key,
    /// One review of the pair, by its rank.
    only: Option<i64>,
    totals: DiscussionTotals,
}

/// None for a review that is not public in this work.
fn find(
    tx: &Transaction<'_>,
    workspace: &str,
    source: &str,
    of: &DiscussionScope,
) -> Result<Option<Found>> {
    let pair = match of {
        DiscussionScope::Branch(provenance) => totals::key(source, provenance),
        DiscussionScope::Unrecorded => Some(totals::unrecorded(source)),
        DiscussionScope::Review(uid) => {
            return Ok(
                totals::of_review(tx, workspace, source, uid)?.map(|(home, totals)| Found {
                    pair: home.pair,
                    only: Some(home.rank),
                    totals,
                }),
            )
        }
    };
    let Some(pair) = pair else {
        return Ok(None);
    };
    Ok(Some(Found {
        pair,
        only: None,
        totals: totals::of_pair(tx, workspace, source, &pair)?,
    }))
}

/// Both parts of a table that keeps what is done apart, merged in one order.
/// Each part is a range of its key, so nothing is sorted or passed over.
fn merged(columns: &str, table: &str, apart: &str, range: &str, order: &str, open: bool) -> String {
    let part = |done: u8| {
        format!(
            "SELECT {columns} FROM {table}
              WHERE workspace=?1 AND pair=?2 AND {apart}={done} AND {range}"
        )
    };
    let all = if open {
        part(0)
    } else {
        format!("{} UNION ALL {}", part(0), part(1))
    };
    format!("{all} ORDER BY {order}")
}

const REVIEW: &str = "rank,review,round,presentation,provenance,author,assignment_uuid,epoch,open";

fn discussed(row: &Row<'_>) -> Result<DiscussedReview> {
    let opener: String = row.get("author")?;
    Ok(DiscussedReview {
        review: ReviewSummary {
            number: number(row.get("rank")?)?,
            current: ReviewRound {
                review_uid: row.get("review")?,
                number: row.get("round")?,
            },
            presentation: presentation(row)?,
        },
        author: author(&opener).ok_or_else(|| damaged(0))?,
        assignment: match row.get("epoch")? {
            Some(epoch) => Some(Assignment {
                assignment_uuid: row.get("assignment_uuid")?,
                epoch,
            }),
            None => None,
        },
        open: row.get("open")?,
        // One unreadable record does not hide the reviews around it.
        provenance: row
            .get::<_, Option<String>>("provenance")?
            .and_then(|value| serde_json::from_str(&value).ok()),
    })
}

fn number(rank: i64) -> Result<u32> {
    u32::try_from(-rank).map_err(|_| damaged(0))
}

pub(super) fn reviews(
    tx: &Transaction<'_>,
    workspace: &str,
    source: &str,
    of: &DiscussionScope,
    after: Option<DiscussedReviewPlace>,
) -> Result<Facts> {
    let Some(found) = find(tx, workspace, source, of)? else {
        return Ok(Facts::Missing);
    };
    let revision = found.totals.revision;
    if after.is_some_and(|place| place.revision != revision) {
        return Ok(Facts::DiscussionsMoved);
    }
    let after = after.map_or(i64::MIN, |place| -i64::from(place.review));
    let (from, to) = found
        .only
        .map_or((after, 0), |rank| (after.max(rank - 1), rank + 1));
    let mut query = tx.prepare(&format!(
        "{} LIMIT ?5",
        merged(
            REVIEW,
            "discussion_reviews",
            "done",
            "rank>?3 AND rank<?4",
            "rank",
            false
        )
    ))?;
    let mut rows = query.query(params![workspace, found.pair, from, to, PAGE + 1])?;
    let mut reviews: Vec<DiscussedReview> = Vec::new();
    let mut next = None;
    while let Some(row) = rows.next()? {
        if reviews.len() == PAGE as usize {
            next = reviews.last().map(|last| DiscussedReviewPlace {
                revision,
                review: last.review.number,
            });
            break;
        }
        reviews.push(discussed(row)?);
    }
    Ok(Facts::DiscussedReviews(DiscussedReviews {
        totals: found.totals,
        reviews,
        next,
    }))
}

pub(super) fn open(
    tx: &Transaction<'_>,
    workspace: &str,
    source: &str,
    of: &DiscussionScope,
) -> Result<Facts> {
    Ok(find(tx, workspace, source, of)?
        .map_or(Facts::Missing, |found| Facts::OpenDiscussions(found.totals)))
}

/// A thread whose status still waits for the round its review has come to.
struct Pending {
    rank: i64,
    standing: Standing,
    thread: ListedDiscussion,
}

fn listed(row: &Row<'_>) -> Result<Pending> {
    let standing = standing(row)?;
    Ok(Pending {
        rank: row.get("rank")?,
        standing,
        thread: ListedDiscussion {
            review_uid: row.get("review")?,
            thread_id: row.get("thread")?,
            at: row.get("at")?,
            author: author(&row.get::<_, String>("author")?).ok_or_else(|| damaged(0))?,
            round: row.get("round")?,
            status: standing.status(0),
            closure: standing.closure,
            version: row.get("version")?,
            replies: row.get("replies")?,
            last_reply: row.get("last_reply")?,
            presentation: presentation(row)?,
            span: row
                .get::<_, Option<String>>("place")?
                .map(|value| serde_json::from_str(&value).map_err(|_| damaged(0)))
                .transpose()?,
            deleted: row.get("deleted")?,
            preview: row.get("preview")?,
            cut: row.get("cut")?,
        },
    })
}

pub(super) fn page(
    tx: &Transaction<'_>,
    workspace: &str,
    source: &str,
    of: &DiscussionScope,
    open_only: bool,
    page: DiscussionPage,
) -> Result<Facts> {
    let Some(found) = find(tx, workspace, source, of)? else {
        return Ok(Facts::Missing);
    };
    let revision = found.totals.revision;
    let (from, back) = match page {
        DiscussionPage::First => (None, false),
        DiscussionPage::After(place) => (Some(place), false),
        DiscussionPage::Before(place) => (Some(place), true),
    };
    if from.is_some_and(|place| place.revision != revision) {
        return Ok(Facts::DiscussionsMoved);
    }
    let (rank, at) = from.map_or((found.only.unwrap_or(i64::MIN), 0), |place| {
        (-i64::from(place.review), place.message)
    });
    // A place in another review of the pair says nothing about this one, though
    // both may have the same revision.
    if found.only.is_some_and(|only| only != rank) {
        return Ok(Facts::DiscussionsMoved);
    }
    // Within one review its rank has to be an equality, or a page would pass
    // over all the threads before it.
    let range = match (found.only, back) {
        (Some(_), false) => "rank=?3 AND at>?4",
        (Some(_), true) => "rank=?3 AND at<?4",
        (None, false) => "(rank,at)>(?3,?4)",
        (None, true) => "(rank,at)<(?3,?4)",
    };
    let mut query = tx.prepare(&format!(
        "{} LIMIT ?5",
        merged(
            "rank,at,review,thread,author,round,presentation,place,version,closure,ready,
             replies,last_reply,deleted,preview,cut",
            "discussion_threads",
            "closed",
            range,
            if back { "rank DESC,at DESC" } else { "rank,at" },
            open_only,
        )
    ))?;
    let mut threads = query
        .query_map(params![workspace, found.pair, rank, at, PAGE + 1], listed)?
        .collect::<Result<Vec<_>>>()?;
    let more = threads.len() > PAGE as usize;
    threads.truncate(PAGE as usize);
    let next = match threads.last() {
        Some(last) if more => Some(DiscussionPlace {
            revision,
            review: number(last.rank)?,
            message: last.thread.at,
        }),
        _ => None,
    };
    if back {
        threads.reverse();
    }
    let reviews = match (threads.first(), threads.last()) {
        (Some(first), Some(last)) => {
            // Each review between them has a thread between them.
            let mut query = tx.prepare(&merged(
                REVIEW,
                "discussion_reviews",
                "done",
                "rank BETWEEN ?3 AND ?4",
                "rank",
                open_only,
            ))?;
            let found = query
                .query_map(
                    params![workspace, found.pair, first.rank, last.rank],
                    discussed,
                )?
                .collect::<Result<Vec<_>>>()?;
            found
        }
        _ => Vec::new(),
    };
    let mut of = reviews.iter();
    let mut review = of.next();
    let threads = threads
        .into_iter()
        .map(|mut pending| {
            let number = number(pending.rank)?;
            while review.is_some_and(|review| review.review.number != number) {
                review = of.next();
            }
            let current = &review.ok_or_else(|| damaged(0))?.review.current;
            pending.thread.status = pending.standing.status(current.number);
            Ok(pending.thread)
        })
        .collect::<Result<_>>()?;
    Ok(Facts::Discussions(Discussions {
        totals: found.totals,
        reviews,
        threads,
        next,
    }))
}

/// A page of places, and the rows one may pass over to fill it. Those of a
/// change come fewer at a time.
const PLACES: usize = 1024;
const PASSED: usize = 4096;
const CHANGES: usize = 128;

pub(super) fn places(
    tx: &Transaction<'_>,
    workspace: &str,
    source: &str,
    of: &DiscussionScope,
    since: Option<i64>,
    after: Option<DiscussionPlace>,
) -> Result<Facts> {
    let Some(found) = find(tx, workspace, source, of)? else {
        return Ok(Facts::Missing);
    };
    let revision = found.totals.revision;
    let mut left = Vec::new();
    if let Some(since) = since {
        // Not a state of this pair: nothing can be said of what came after it.
        if since > revision {
            return Ok(Facts::DiscussionsMoved);
        }
        if after.is_none() {
            let mut query = tx.prepare(
                "SELECT rank FROM discussion_departures
                  WHERE workspace=?1 AND pair=?2 AND revision>?3 ORDER BY revision LIMIT ?4",
            )?;
            left = query
                .query_map(
                    params![workspace, found.pair, since, CHANGES as i64 + 1],
                    |row| number(row.get(0)?),
                )?
                .collect::<Result<Vec<_>>>()?;
            // Reading everything again costs less than following so many.
            if left.len() > CHANGES {
                return Ok(Facts::DiscussionsMoved);
            }
        }
    }
    let columns = "rank,at,review,thread,presentation,place,closed,placed";
    let (query, full, passed) = match since {
        None => (
            merged(
                columns,
                "discussion_threads",
                "closed",
                "(rank,at)>(?3,?4)",
                "rank,at",
                false,
            ),
            PLACES,
            PASSED,
        ),
        Some(_) => (
            format!(
                "SELECT {columns} FROM discussion_threads INDEXED BY discussion_places
                  WHERE workspace=?1 AND pair=?2 AND place IS NOT NULL AND (placed,rank,at)>(?5,?3,?4)
                  ORDER BY placed,rank,at"
            ),
            CHANGES,
            CHANGES,
        ),
    };
    // Past every row of the state asked about, or before the first one.
    let (rank, at, placed) = match (since, after) {
        (None, None) => (i64::MIN, 0, 0),
        (None, Some(place)) => (-i64::from(place.review), place.message, 0),
        (Some(since), None) => (i64::MAX, 0, since),
        (Some(_), Some(place)) => (-i64::from(place.review), place.message, place.revision),
    };
    let mut query = tx.prepare(&format!("{query} LIMIT ?6"))?;
    let mut rows = query.query(params![
        workspace,
        found.pair,
        rank,
        at,
        placed,
        passed as i64 + 1
    ])?;
    let mut reviews: Vec<PlacedReview> = Vec::new();
    let mut from: Option<(i64, String)> = None;
    let mut next = None;
    let (mut seen, mut count) = (0, 0);
    let mut last = None;
    while let Some(row) = rows.next()? {
        if seen == passed || count == full {
            next = last;
            break;
        }
        seen += 1;
        let (rank, at): (i64, i64) = (row.get("rank")?, row.get("at")?);
        last = Some(DiscussionPlace {
            revision: if since.is_some() {
                row.get("placed")?
            } else {
                revision
            },
            review: number(rank)?,
            message: at,
        });
        let Some(place) = row.get::<_, Option<String>>("place")? else {
            continue;
        };
        count += 1;
        let of: String = row.get("presentation")?;
        if from
            .as_ref()
            .is_none_or(|(known, started)| *known != rank || *started != of)
        {
            reviews.push(PlacedReview {
                review_uid: row.get("review")?,
                number: number(rank)?,
                presentation: presentation(row)?,
                threads: Vec::new(),
            });
            from = Some((rank, of));
        }
        if let Some(review) = reviews.last_mut() {
            review.threads.push(PlacedThread {
                thread_id: row.get("thread")?,
                at,
                open: !row.get::<_, bool>("closed")?,
                span: serde_json::from_str(&place).map_err(|_| damaged(0))?,
            });
        }
    }
    Ok(Facts::DiscussionPlaces(DiscussionPlaces {
        totals: found.totals,
        left,
        reviews,
        next,
    }))
}

/// Each is sought by itself: they stand anywhere in the list. Everything about
/// all of them comes with two statements, however many reviews they are of.
pub(super) fn at(
    tx: &Transaction<'_>,
    workspace: &str,
    source: &str,
    threads: &[DiscussionAt],
) -> Result<Facts> {
    let named: Vec<_> = threads.iter().map(|t| (&t.review_uid, t.at)).collect();
    let named = serde_json::to_string(&named).map_err(|_| rusqlite::Error::InvalidQuery)?;
    // The first columns are those a published message is read from. The
    // review's own workspace and source are checked for each.
    let mut query = tx.prepare(
        "SELECT d.review,d.message,d.thread,d.round,d.version,d.body,d.opened_review,
                d.git_source,d.payload,v.publication,d.author,m.visible_at,d.original_presentation,d.is_reply,
                d.discarded,t.closure,t.ready,t.version AS decided,t.replies,t.last_reply
           FROM json_each(?3) named
          CROSS JOIN public_reviews n ON n.review=json_extract(named.value,'$[0]')
          CROSS JOIN reviews r ON r.uid=n.review
          CROSS JOIN messages m INDEXED BY review_roots ON m.review=n.review AND m.is_reply=0
                 AND m.visible_at=json_extract(named.value,'$[1]')
          CROSS JOIN discussion_threads t ON t.workspace=n.workspace AND t.pair=n.pair
                 AND t.closed IN (0,1) AND t.rank=-n.number AND t.at=m.visible_at
          CROSS JOIN published_versions v ON v.message=m.id
          CROSS JOIN anchored_drafts d ON d.message=m.id AND d.version=v.version
          WHERE n.workspace=?1 AND r.workspace=n.workspace AND r.source=?2
          ORDER BY n.number DESC,m.visible_at",
    )?;
    let mut rows = query.query(params![workspace, source, named])?;
    let mut roots = Vec::new();
    while let Some(row) = rows.next()? {
        let original = serde_json::from_str(&row.get::<_, String>("original_presentation")?)
            .map_err(|_| damaged(12))?;
        roots.push((
            published(row)?,
            standing(row)?,
            row.get::<_, u32>("decided")?,
            row.get::<_, i64>("visible_at")?,
            (
                row.get::<_, u32>("replies")?,
                row.get::<_, u32>("last_reply")?,
            ),
            original,
        ));
    }
    let of: BTreeSet<_> = roots
        .iter()
        .map(|(root, ..)| &root.revision.message.review_uid)
        .collect();
    let of = serde_json::to_string(&of).map_err(|_| rusqlite::Error::InvalidQuery)?;
    let mut query = tx.prepare(
        "SELECT k.* FROM json_each(?3) named
          CROSS JOIN public_reviews n ON n.review=named.value
          CROSS JOIN reviews r ON r.uid=n.review
          CROSS JOIN discussion_reviews k ON k.workspace=n.workspace AND k.pair=n.pair
                 AND k.done IN (0,1) AND k.rank=-n.number
          WHERE n.workspace=?1 AND r.workspace=n.workspace AND r.source=?2
          ORDER BY k.rank",
    )?;
    let reviews = query
        .query_map(params![workspace, source, of], discussed)?
        .collect::<Result<Vec<_>>>()?;
    let mut of = reviews.iter().map(|review| &review.review.current);
    let mut current = of.next();
    let threads = roots
        .into_iter()
        .map(
            |(root, standing, version, at, (replies, last_reply), presentation)| {
                let uid = &root.revision.message.review_uid;
                while current.is_some_and(|current| current.review_uid != *uid) {
                    current = of.next();
                }
                let round = current.ok_or(rusqlite::Error::InvalidQuery)?.number;
                Ok(Discussion {
                    thread: describe(root, round, standing, version, Role::Reader, false),
                    at,
                    replies,
                    last_reply,
                    presentation,
                })
            },
        )
        .collect::<Result<_>>()?;
    Ok(Facts::DiscussionsAt(DiscussionsAt { reviews, threads }))
}
