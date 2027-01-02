//! One bounded page of published threads. Each starts from its place in the
//! indexes, past no review or thread that the answer leaves out.
use super::history::{presentation, PAGE};
use super::publication::published;
use super::talk::thread_facts;
use super::{damaged, totals, Facts};
use crate::domain::thread::{describe, Role};
use crate::infrastructure::notices::author;
use keepdeck_discussions_api::{
    Assignment, DiscussedReview, DiscussedReviewPlace, DiscussedReviews, Discussion,
    DiscussionPage, DiscussionPlace, DiscussionScope, DiscussionTotals, Discussions, ReviewRound,
    ReviewSummary,
};
use rusqlite::{params, types::Value, Result, Row, Transaction};

/// How to find the reviews: the table with its index, the condition on ?6
/// and the value for it.
struct Found {
    reviews: &'static str,
    when: &'static str,
    roots: &'static str,
    by: Value,
    totals: DiscussionTotals,
}

fn find(
    tx: &Transaction<'_>,
    workspace: &str,
    source: &str,
    of: &DiscussionScope,
    open_only: bool,
) -> Result<Option<Found>> {
    let roots = if open_only {
        "messages m INDEXED BY open_roots ON m.closed=0 AND"
    } else {
        "messages m INDEXED BY review_roots ON"
    };
    let pair = match of {
        DiscussionScope::Branch(provenance) => totals::key(source, provenance),
        DiscussionScope::Unrecorded => Some(totals::unrecorded(source)),
        DiscussionScope::Review(uid) => {
            return Ok(
                totals::of_review(tx, workspace, source, uid)?.map(|totals| Found {
                    reviews: "public_reviews n",
                    when: "n.review=?6",
                    roots,
                    by: Value::Text(uid.clone()),
                    totals,
                }),
            )
        }
        DiscussionScope::Threads(threads) => {
            let named: Vec<_> = threads.iter().map(|t| (&t.review_uid, t.at)).collect();
            return Ok(Some(Found {
                reviews: "json_each(?6) named CROSS JOIN public_reviews n",
                when: "n.review=json_extract(named.value,'$[0]')",
                roots: "messages m INDEXED BY review_roots
                        ON m.visible_at=json_extract(named.value,'$[1]') AND",
                by: Value::Text(
                    serde_json::to_string(&named).map_err(|_| rusqlite::Error::InvalidQuery)?,
                ),
                totals: DiscussionTotals::default(),
            }));
        }
    };
    let Some(pair) = pair else {
        return Ok(None);
    };
    Ok(Some(Found {
        reviews: if open_only {
            "public_reviews n INDEXED BY open_reviews_by_pair"
        } else {
            "public_reviews n INDEXED BY reviews_by_pair"
        },
        when: if open_only {
            "n.pair=?6 AND n.open>0"
        } else {
            "n.pair=?6"
        },
        roots,
        by: Value::Blob(pair.to_vec()),
        totals: totals::of_pair(tx, workspace, source, &pair)?,
    }))
}

/// What `discussed` reads, beside the review `n`, its latest round `c` and its
/// assignment `a`.
/// Its first publication is the one that gave it a number.
const DISCUSSED: &str =
    "n.number AS review_number,n.open AS review_open,n.review AS review_uid,
     c.number AS current_round,c.presentation,c.provenance,a.assignment_uuid,a.epoch,
     (SELECT author FROM publications WHERE review=n.review ORDER BY round,rowid LIMIT 1) AS review_author";

fn discussed(row: &Row<'_>) -> Result<DiscussedReview> {
    let opener: String = row.get("review_author")?;
    Ok(DiscussedReview {
        review: ReviewSummary {
            number: row.get("review_number")?,
            current: ReviewRound {
                review_uid: row.get("review_uid")?,
                number: row.get("current_round")?,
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
        open: row.get("review_open")?,
        // One unreadable record does not hide the reviews around it.
        provenance: row
            .get::<_, Option<String>>("provenance")?
            .and_then(|value| serde_json::from_str(&value).ok()),
    })
}

pub(super) fn reviews(
    tx: &Transaction<'_>,
    workspace: &str,
    source: &str,
    of: &DiscussionScope,
    after: Option<DiscussedReviewPlace>,
) -> Result<Facts> {
    let Some(found) = find(tx, workspace, source, of, false)? else {
        return Ok(Facts::Missing);
    };
    let revision = found.totals.revision;
    if after.is_some_and(|place| place.revision != revision) {
        return Ok(Facts::DiscussionsMoved);
    }
    let mut query = tx.prepare(&format!(
        "SELECT {DISCUSSED} FROM {}
          CROSS JOIN reviews r ON r.uid=n.review
          CROSS JOIN rounds c ON c.review=n.review
                 AND c.number=(SELECT max(number) FROM rounds WHERE review=n.review)
          LEFT JOIN review_assignments a ON a.review=n.review
          WHERE {} AND n.workspace=?1 AND n.number<?3 AND r.workspace=n.workspace AND r.source=?2
          ORDER BY n.number DESC LIMIT ?4",
        found.reviews,
        found.when.replace("?6", "?5")
    ))?;
    let before = after.map_or(i64::MAX, |place| i64::from(place.review));
    let mut rows = query.query(params![workspace, source, before, PAGE + 1, found.by])?;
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
    Ok(find(tx, workspace, source, of, false)?
        .map_or(Facts::Missing, |found| Facts::OpenDiscussions(found.totals)))
}

pub(super) fn page(
    tx: &Transaction<'_>,
    workspace: &str,
    source: &str,
    of: &DiscussionScope,
    open_only: bool,
    page: DiscussionPage,
) -> Result<Facts> {
    let Some(found) = find(tx, workspace, source, of, open_only)? else {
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
    // Backwards the same indexes are walked from the other side.
    let (reviews, threads, order) = if back {
        (
            "n.number>=?3",
            "m.visible_at<CASE WHEN n.number=?3 THEN ?4 ELSE 9223372036854775807 END",
            "n.number,m.visible_at DESC",
        )
    } else {
        (
            "n.number<=?3",
            "m.visible_at>CASE WHEN n.number=?3 THEN ?4 ELSE 0 END",
            "n.number DESC,m.visible_at",
        )
    };
    // The join order is the order of the answer. Left to itself SQLite may
    // start from the messages and sort them all. The review's own workspace
    // and source are checked on every page, whatever found it.
    let mut query = tx.prepare(&format!(
        "SELECT d.review,d.message,d.thread,d.round,d.version,d.body,d.opened_review,
                d.git_source,d.payload,v.publication,d.author,m.visible_at,d.original_presentation,d.is_reply,
                {DISCUSSED}
           FROM {}
          CROSS JOIN reviews r ON r.uid=n.review
          CROSS JOIN {} m.review=n.review AND m.is_reply=0 AND {threads}
          CROSS JOIN rounds c ON c.review=n.review
                 AND c.number=(SELECT max(number) FROM rounds WHERE review=n.review)
          LEFT JOIN review_assignments a ON a.review=n.review
          CROSS JOIN published_versions v ON v.message=m.id
          CROSS JOIN anchored_drafts d ON d.message=m.id AND d.version=v.version
          WHERE {} AND n.workspace=?1 AND {reviews} AND r.workspace=n.workspace AND r.source=?2
          ORDER BY {order} LIMIT ?5",
        found.reviews, found.roots, found.when
    ))?;
    let (review, message) = from.map_or((i64::MAX, 0), |place| {
        (i64::from(place.review), place.message)
    });
    let mut rows = query.query(params![
        workspace,
        source,
        review,
        message,
        PAGE + 1,
        found.by
    ])?;
    let mut reviews: Vec<DiscussedReview> = Vec::new();
    let mut roots = Vec::new();
    let mut last = None;
    let mut next = None;
    while let Some(row) = rows.next()? {
        if roots.len() == PAGE as usize {
            next = last;
            break;
        }
        let at = DiscussionPlace {
            revision,
            review: row.get("review_number")?,
            message: row.get("visible_at")?,
        };
        last = Some(at);
        let root = published(row)?;
        if reviews.last().map(|known| known.review.number) != Some(at.review) {
            reviews.push(discussed(row)?);
        }
        let original = serde_json::from_str(&row.get::<_, String>("original_presentation")?)
            .map_err(|_| damaged(12))?;
        roots.push((reviews.len() - 1, at.message, original, root));
    }
    if back {
        reviews.reverse();
        roots.reverse();
        for (review, ..) in &mut roots {
            *review = reviews.len() - 1 - *review;
        }
    }
    let asked: Vec<_> = roots
        .iter()
        .map(|(_, _, _, root)| {
            let revision = &root.revision;
            (
                revision.message.review_uid.as_str(),
                revision.thread_id.as_str(),
            )
        })
        .collect();
    let mut facts = thread_facts(tx, i64::MAX, &asked)?;
    let threads = roots
        .into_iter()
        .map(|(review, at, presentation, root)| {
            let key = (
                root.revision.message.review_uid.clone(),
                root.revision.thread_id.clone(),
            );
            let facts = facts.remove(&key).ok_or(rusqlite::Error::InvalidQuery)?;
            let current = &reviews[review].review.current;
            Ok(Discussion {
                thread: describe(root, current, facts.last, Role::Reader, false),
                at,
                replies: facts.replies,
                presentation,
            })
        })
        .collect::<Result<_>>()?;
    Ok(Facts::Discussions(Discussions {
        totals: found.totals,
        reviews,
        threads,
        next,
    }))
}
