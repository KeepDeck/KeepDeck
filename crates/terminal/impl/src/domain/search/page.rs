//! A bounded exact page over one search band: a bucket of 64 line numbers,
//! the live zone from the edge to newest, or a range counted for folding.
//! Hits stream through the needle ([`super::reading`]); only `WINDOW`
//! positions are kept.

use std::sync::Arc;

use keepdeck_vt::LineNo;

use super::buckets::Buckets;
use super::{Hit, Needle};
use crate::domain::attempt::Attempt;

/// Lines in one summary bucket: 64 logical line numbers.
pub const BUCKET: u64 = 64;

/// Most exact hits one stored window keeps, for buckets and the live zone
/// alike, however dense the query is.
pub const WINDOW: usize = 4096;

pub fn bucket_of(line: LineNo) -> u64 {
    line.0 / BUCKET
}

pub fn bucket_base(line: LineNo) -> LineNo {
    LineNo(bucket_of(line) * BUCKET)
}

/// The lines one page request reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Band {
    /// Lines at or after `from` through the newest.
    Zone { from: LineNo },
    /// One line-number bucket: `bucket * 64 ..= bucket * 64 + 63`.
    Bucket(u64),
    /// Whole lines from `from` through `to`, counted by bucket (folding).
    Range { from: LineNo, to: LineNo },
}

impl Band {
    pub(super) fn lower(self) -> LineNo {
        match self {
            Band::Zone { from } => from,
            Band::Bucket(bucket) => LineNo(bucket.saturating_mul(BUCKET)),
            Band::Range { from, .. } => from,
        }
    }

    pub(super) fn upper(self) -> Option<LineNo> {
        match self {
            Band::Zone { .. } => None,
            Band::Bucket(bucket) => Some(LineNo(
                bucket.saturating_mul(BUCKET).saturating_add(BUCKET - 1),
            )),
            Band::Range { to, .. } => Some(to),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Select {
    Newest,
    Oldest,
    Before(Hit),
    After(Hit),
    AtOrAfter(Hit),
    /// Count only: no positions are kept.
    Count,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    /// The Find attempt this page answers.
    pub search: Attempt,
    /// The unique request attempt within that Find.
    pub attempt: Attempt,
    pub needle: Needle,
    pub(crate) band: Band,
    pub(crate) select: Select,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PageScanned {
    pub total: u64,
    pub skip: u64,
    pub hits: Vec<Hit>,
    pub fallback: bool,
    /// Non-zero hit counts by bucket inside the scanned band.
    pub buckets: Vec<(u64, u32)>,
    /// The newest line passed over, as its record cannot be read: what the
    /// page says is then of the others only.
    pub missed: Option<LineNo>,
}

impl Page {
    pub(super) fn band(&self) -> Band {
        self.band
    }

    pub(super) fn select(&self) -> Select {
        self.select
    }

    /// Whether it reads what `other` does: the same lines for the same hits,
    /// whichever request each is.
    pub(super) fn reads_as(&self, other: &Page) -> bool {
        self.search == other.search && self.band == other.band && self.select == other.select
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Window {
    pub(super) band: Band,
    pub(super) total: u64,
    pub(super) skip: u64,
    pub(super) hits: Arc<[Hit]>,
}

impl Window {
    pub(super) fn from_page(band: Band, scanned: &PageScanned) -> Window {
        Window {
            band,
            total: scanned.total,
            skip: scanned.skip,
            hits: Arc::from(scanned.hits.clone()),
        }
    }
}

impl PageScanned {
    pub(super) fn target(&self, select: Select) -> Option<Hit> {
        match select {
            Select::Newest | Select::Before(_) => self.hits.last().copied(),
            Select::Oldest | Select::After(_) | Select::AtOrAfter(_) => {
                self.hits.first().copied()
            }
            Select::Count => None,
        }
    }

    pub(super) fn window(&self, band: Band) -> Window {
        Window::from_page(band, self)
    }

    pub(super) fn contains(&self, hit: Hit) -> bool {
        self.hits.binary_search(&hit).is_ok()
    }
}

/// The zone's per-bucket counts from a scanned live zone page.
pub(super) fn zone_buckets(from_bucket: u64, scanned: &PageScanned) -> Buckets {
    let end = scanned
        .buckets
        .iter()
        .map(|(bucket, _)| bucket.saturating_add(1))
        .max()
        .unwrap_or(from_bucket)
        .max(from_bucket);
    let mut buckets = Buckets::new(from_bucket, end);
    for &(bucket, count) in &scanned.buckets {
        buckets.add(bucket, u64::from(count));
    }
    buckets
}
