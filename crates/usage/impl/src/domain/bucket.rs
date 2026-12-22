//! The quarter hours the ledger is kept in: what one session spent on one
//! model, in one mode and one price tier, within one of them.

use crate::domain::model::{Place, TokenCounts};

use super::booking::Entry;

/// The width of a bucket. A quarter hour divides every hour and day
/// boundary, and every real timezone offset is a multiple of it, so a bucket
/// never straddles an hour or a day, wherever its reader is.
pub const BUCKET_MS: f64 = 15.0 * 60.0 * 1000.0;

/// Which of a session's buckets.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Slot {
    /// The quarter hour, counted from 1970.
    pub quarter: i64,
    /// As it was booked, which stays so for good. One model may have several:
    /// readers tell models apart by [`crate::domain::models::key`].
    pub model: String,
    pub mode: String,
    pub tier: u64,
}

impl Slot {
    /// Where `entry` belongs.
    pub fn of(entry: &Entry) -> Slot {
        Slot {
            quarter: (entry.at / BUCKET_MS).floor() as i64,
            model: entry.model.clone(),
            mode: entry.mode.clone(),
            tier: entry.tier,
        }
    }

    /// When the quarter hour begins, unix ms.
    pub fn start(&self) -> f64 {
        self.quarter as f64 * BUCKET_MS
    }

    /// When it is over and the next one begins.
    pub fn end(&self) -> f64 {
        self.start() + BUCKET_MS
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Bucket {
    pub tokens: TokenCounts,
    /// How many entries it sums.
    pub count: i64,
    /// How many provider calls they were.
    pub calls: i64,
    pub first_at: f64,
    pub last_at: f64,
    /// Where the latest entry happened: a session that moved panes is shown
    /// where it was last.
    pub place: Place,
}

impl Bucket {
    /// `held` with `entry` added, made at `place`; a bucket of its own when
    /// nothing was held.
    pub fn with(held: Option<&Bucket>, entry: &Entry, place: &Place) -> Bucket {
        let mut bucket = held.cloned().unwrap_or_else(|| Bucket {
            tokens: TokenCounts::default(),
            count: 0,
            calls: 0,
            first_at: entry.at,
            last_at: entry.at,
            place: place.clone(),
        });
        bucket.tokens.add(&entry.tokens);
        bucket.count += 1;
        bucket.calls += i64::from(entry.calls);
        if entry.at >= bucket.last_at {
            bucket.place = place.clone();
        }
        bucket.first_at = bucket.first_at.min(entry.at);
        bucket.last_at = bucket.last_at.max(entry.at);
        bucket
    }
}

#[cfg(test)]
mod tests {
    use super::super::booking::Source;
    use super::super::key::Key;
    use super::*;

    fn place(pane: &str) -> Place {
        Place {
            workspace_id: "ws".into(),
            workspace_name: "Workspace".into(),
            workspace_cwd: "/w".into(),
            pane_id: pane.into(),
            pane_name: "claude".into(),
            worktree: None,
            team: None,
        }
    }

    fn entry(at: f64, input: f64, calls: u32) -> Entry {
        let tokens = TokenCounts { input: Some(input), ..TokenCounts::default() };
        Entry {
            source: Source::Call,
            key: Key::of_call("claude", "a"),
            remembered: tokens.clone(),
            at,
            model: "anthropic/opus".into(),
            mode: String::new(),
            tier: 0,
            tokens,
            calls,
        }
    }

    #[test]
    fn an_entry_belongs_to_the_quarter_hour_it_happened_in() {
        let start = |at| Slot::of(&entry(at, 1.0, 1)).start();
        assert_eq!([start(BUCKET_MS), start(2.0 * BUCKET_MS - 1.0), start(2.0 * BUCKET_MS)], [BUCKET_MS, BUCKET_MS, 2.0 * BUCKET_MS]);
    }

    #[test]
    fn a_bucket_sums_its_entries_and_stands_where_the_latest_happened() {
        let first = Bucket::with(None, &entry(20.0, 100.0, 1), &place("pane-1"));
        let earlier = Bucket::with(Some(&first), &entry(10.0, 5.0, 0), &place("pane-2"));
        assert_eq!((earlier.tokens.input, earlier.count, earlier.calls), (Some(105.0), 2, 1));
        assert_eq!((earlier.first_at, earlier.last_at, earlier.place.pane_id.as_str()), (10.0, 20.0, "pane-1"));
        let as_late = Bucket::with(Some(&earlier), &entry(20.0, 1.0, 1), &place("pane-3"));
        assert_eq!(as_late.place.pane_id, "pane-3", "of two at one instant, the one booked last");
    }
}
