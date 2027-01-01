//! One bounded read across every public review of one work. Each part starts
//! from its place in two indexes, so none walks the threads before it.
use super::history::{presentation, PAGE};
use super::publication::published;
use super::talk::thread_facts;
use super::thread::last_decision;
use super::{damaged, git_provenance, Facts};
use crate::domain::thread::{closure, describe};
use keepdeck_discussions_api::{
    DiscussedReview, Discussion, DiscussionPlace, Discussions, ReviewRound, ReviewSummary,
};
use rusqlite::{params, Result, Row, Transaction};

/// Threads counted while the store and the access grant are held.
const COUNTED: i64 = 1024;

// The join order is the order of the answer. Left to itself SQLite may start
// from the messages and sort them all.
const THREADS: &str = "public_reviews n
      CROSS JOIN reviews r ON r.uid=n.review
      CROSS JOIN messages m INDEXED BY review_roots ON m.review=n.review AND m.is_reply=0
             AND m.visible_at>CASE WHEN n.number=?3 THEN ?4 ELSE 0 END";
const PLACED: &str = "n.workspace=?1 AND r.workspace=n.workspace AND r.source=?2 AND n.number<=?3
      ORDER BY n.number DESC,m.visible_at LIMIT ?5";

fn start(after: Option<DiscussionPlace>) -> (i64, i64) {
    after.map_or((i64::MAX, 0), |place| {
        (i64::from(place.review), place.message)
    })
}

fn place(row: &Row<'_>) -> Result<DiscussionPlace> {
    Ok(DiscussionPlace {
        review: row.get("review_number")?,
        message: row.get("visible_at")?,
    })
}

pub(super) fn page(
    tx: &Transaction<'_>,
    workspace: &str,
    source: &str,
    after: Option<DiscussionPlace>,
) -> Result<Facts> {
    let mut query = tx.prepare(&format!(
        "SELECT d.review,d.message,d.thread,d.round,d.version,d.body,d.opened_review,
                d.git_source,d.payload,v.publication,d.author,m.visible_at,d.original_presentation,d.is_reply,
                n.number AS review_number,c.number AS current_round,c.presentation,c.provenance
           FROM {THREADS}
          CROSS JOIN rounds c ON c.review=n.review
                 AND c.number=(SELECT max(number) FROM rounds WHERE review=n.review)
          CROSS JOIN published_versions v ON v.message=m.id
          CROSS JOIN anchored_drafts d ON d.message=m.id AND d.version=v.version
          WHERE {PLACED}"
    ))?;
    let (review, message) = start(after);
    let mut rows = query.query(params![workspace, source, review, message, PAGE + 1])?;
    let mut reviews: Vec<DiscussedReview> = Vec::new();
    let mut roots = Vec::new();
    let mut last = None;
    let mut next = None;
    while let Some(row) = rows.next()? {
        if roots.len() == PAGE as usize {
            next = last;
            break;
        }
        let at = place(row)?;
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
        reviews,
        threads,
        next,
    }))
}

pub(super) fn open(
    tx: &Transaction<'_>,
    workspace: &str,
    source: &str,
    after: Option<DiscussionPlace>,
) -> Result<Facts> {
    let mut query = tx.prepare(&format!(
        "SELECT n.number AS review_number,m.visible_at,d.*
           FROM {THREADS}
           LEFT JOIN decisions d ON d.rowid=(
               SELECT last.rowid FROM decisions last WHERE last.review=m.review AND last.thread=m.thread
                ORDER BY last.version DESC LIMIT 1
           )
          WHERE {PLACED}"
    ))?;
    let (review, message) = start(after);
    let mut rows = query.query(params![workspace, source, review, message, COUNTED + 1])?;
    let (mut seen, mut open, mut last) = (0, 0, None);
    while let Some(row) = rows.next()? {
        if seen == COUNTED {
            return Ok(Facts::OpenDiscussions(open, last));
        }
        seen += 1;
        last = Some(place(row)?);
        if last_decision(row)?.as_ref().and_then(closure).is_none() {
            open += 1;
        }
    }
    Ok(Facts::OpenDiscussions(open, None))
}
