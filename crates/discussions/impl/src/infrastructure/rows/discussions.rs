//! One bounded page of published threads. Each starts from its place in the
//! indexes, past no review or thread that the answer leaves out.
use super::history::{presentation, PAGE};
use super::publication::published;
use super::talk::thread_facts;
use super::{damaged, git_provenance, totals, Facts};
use crate::domain::thread::describe;
use keepdeck_discussions_api::{
    DiscussedReview, Discussion, DiscussionPlace, DiscussionScope, DiscussionTotals, Discussions,
    ReviewRound, ReviewSummary,
};
use rusqlite::{params, types::Value, Result, Transaction};

/// How to find the reviews: the table with its index, the condition on ?6
/// and the value for it.
struct Found {
    reviews: &'static str,
    when: &'static str,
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
    Ok(match of {
        DiscussionScope::Branch(provenance) => {
            let Some(pair) = totals::key(source, provenance) else {
                return Ok(None);
            };
            Some(Found {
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
                by: Value::Blob(pair.to_vec()),
                totals: totals::of_pair(tx, workspace, source, &pair)?,
            })
        }
        DiscussionScope::Review(uid) => {
            totals::of_review(tx, workspace, source, uid)?.map(|totals| Found {
                reviews: "public_reviews n",
                when: "n.review=?6",
                by: Value::Text(uid.clone()),
                totals,
            })
        }
    })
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
    after: Option<DiscussionPlace>,
) -> Result<Facts> {
    let Some(found) = find(tx, workspace, source, of, open_only)? else {
        return Ok(Facts::Missing);
    };
    let revision = found.totals.revision;
    if after
        .and_then(|place| place.revision)
        .is_some_and(|read| read != revision)
    {
        return Ok(Facts::DiscussionsMoved);
    }
    let roots = if open_only {
        "messages m INDEXED BY open_roots ON m.closed=0 AND"
    } else {
        "messages m INDEXED BY review_roots ON"
    };
    // The join order is the order of the answer. Left to itself SQLite may
    // start from the messages and sort them all. The review's own workspace
    // and source are checked on every page, whatever found it.
    let mut query = tx.prepare(&format!(
        "SELECT d.review,d.message,d.thread,d.round,d.version,d.body,d.opened_review,
                d.git_source,d.payload,v.publication,d.author,m.visible_at,d.original_presentation,d.is_reply,
                n.number AS review_number,c.number AS current_round,c.presentation,c.provenance
           FROM {}
          CROSS JOIN reviews r ON r.uid=n.review
          CROSS JOIN {roots} m.review=n.review AND m.is_reply=0
                 AND m.visible_at>CASE WHEN n.number=?3 THEN ?4 ELSE 0 END
          CROSS JOIN rounds c ON c.review=n.review
                 AND c.number=(SELECT max(number) FROM rounds WHERE review=n.review)
          CROSS JOIN published_versions v ON v.message=m.id
          CROSS JOIN anchored_drafts d ON d.message=m.id AND d.version=v.version
          WHERE {} AND n.workspace=?1 AND n.number<=?3 AND r.workspace=n.workspace AND r.source=?2
          ORDER BY n.number DESC,m.visible_at LIMIT ?5",
        found.reviews, found.when
    ))?;
    let (review, message) = after.map_or((i64::MAX, 0), |place| {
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
            revision: Some(revision),
            review: row.get("review_number")?,
            message: row.get("visible_at")?,
        };
        last = Some(at);
        let root = published(row)?;
        if reviews.last().map(|known| known.review.number) != Some(at.review) {
            reviews.push(DiscussedReview {
                review: ReviewSummary {
                    number: at.review,
                    current: ReviewRound {
                        review_uid: root.revision.message.review_uid.clone(),
                        number: row.get("current_round")?,
                    },
                    presentation: presentation(row)?,
                },
                provenance: git_provenance(row, 17)?,
            });
        }
        let original = serde_json::from_str(&row.get::<_, String>("original_presentation")?)
            .map_err(|_| damaged(12))?;
        roots.push((reviews.len() - 1, original, root));
    }
    let asked: Vec<_> = roots
        .iter()
        .map(|(_, _, root)| {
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
        .map(|(review, presentation, root)| {
            let key = (
                root.revision.message.review_uid.clone(),
                root.revision.thread_id.clone(),
            );
            let facts = facts.remove(&key).ok_or(rusqlite::Error::InvalidQuery)?;
            let current = &reviews[review].review.current;
            Ok(Discussion {
                thread: describe(root, current, facts.last, false, false),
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
