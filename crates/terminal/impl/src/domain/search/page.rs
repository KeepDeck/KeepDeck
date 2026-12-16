//! A bounded exact page over one search band: a bucket of 64 line numbers,
//! the live zone from the edge to newest, or a range counted for folding.
//! Hits stream through the needle; only `WINDOW` positions are kept.

use std::collections::VecDeque;
use std::ops::ControlFlow;
use std::sync::Arc;

use keepdeck_vt::{LineNo, Toward, VtEmulator};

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
    fn lower(self) -> LineNo {
        match self {
            Band::Zone { from } => from,
            Band::Bucket(bucket) => LineNo(bucket.saturating_mul(BUCKET)),
            Band::Range { from, .. } => from,
        }
    }

    fn upper(self) -> Option<LineNo> {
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
}

struct Selection {
    select: Select,
    total: u64,
    ring: VecDeque<Hit>,
    chosen: Vec<Hit>,
    count: u64,
    saw_ge: bool,
}

impl Selection {
    fn new(select: Select) -> Selection {
        Selection {
            select,
            total: 0,
            ring: VecDeque::new(),
            chosen: Vec::new(),
            count: 0,
            saw_ge: false,
        }
    }

    fn push(&mut self, hit: Hit) {
        self.total = self.total.saturating_add(1);
        match self.select {
            Select::Count => {}
            Select::Newest => {
                if self.ring.len() == WINDOW {
                    self.ring.pop_front();
                }
                self.ring.push_back(hit);
            }
            Select::Oldest => {
                if self.chosen.len() < WINDOW {
                    self.chosen.push(hit);
                }
            }
            Select::Before(anchor) => {
                if hit < anchor {
                    self.count = self.count.saturating_add(1);
                    if self.ring.len() == WINDOW {
                        self.ring.pop_front();
                    }
                    self.ring.push_back(hit);
                }
            }
            Select::After(anchor) => {
                if hit <= anchor {
                    self.count = self.count.saturating_add(1);
                } else if self.chosen.len() < WINDOW {
                    self.chosen.push(hit);
                }
            }
            Select::AtOrAfter(anchor) => {
                if hit < anchor {
                    self.count = self.count.saturating_add(1);
                } else {
                    self.saw_ge = true;
                    if self.chosen.len() < WINDOW {
                        self.chosen.push(hit);
                    }
                }
                if self.ring.len() == WINDOW {
                    self.ring.pop_front();
                }
                self.ring.push_back(hit);
            }
        }
    }

    fn finish(self) -> (u64, Vec<Hit>, u64, bool) {
        let total = self.total;
        match self.select {
            Select::Count => (total, Vec::new(), 0, false),
            Select::Newest => {
                let len = self.ring.len() as u64;
                (total, self.ring.into_iter().collect(), total.saturating_sub(len), false)
            }
            Select::Oldest => (total, self.chosen, 0, false),
            Select::Before(_) => {
                let len = self.ring.len() as u64;
                (
                    total,
                    self.ring.into_iter().collect(),
                    self.count.saturating_sub(len),
                    false,
                )
            }
            Select::After(_) => (total, self.chosen, self.count, false),
            Select::AtOrAfter(_) => {
                if self.saw_ge {
                    (total, self.chosen, self.count, false)
                } else if total > 0 {
                    let len = self.ring.len() as u64;
                    (
                        total,
                        self.ring.into_iter().collect(),
                        total.saturating_sub(len),
                        true,
                    )
                } else {
                    (total, Vec::new(), 0, false)
                }
            }
        }
    }
}

struct Tally {
    buckets: Vec<(u64, u32)>,
}

impl Tally {
    fn new() -> Tally {
        Tally {
            buckets: Vec::new(),
        }
    }

    fn add(&mut self, line: LineNo, hits: u32) {
        if hits == 0 {
            return;
        }
        let bucket = bucket_of(line);
        match self.buckets.last_mut() {
            Some((at, count)) if *at == bucket => *count = count.saturating_add(hits),
            _ => self.buckets.push((bucket, hits)),
        }
    }
}

impl Page {
    pub(super) fn band(&self) -> Band {
        self.band
    }

    pub(super) fn select(&self) -> Select {
        self.select
    }

    pub fn read(&self, screen: &mut VtEmulator) -> PageScanned {
        let (low, high) = (self.band.lower(), self.band.upper());
        let mut selection = Selection::new(self.select);
        let mut tally = Tally::new();
        let mut clusters = Vec::new();
        screen.scan(low, Toward::Newer, |line, read| {
            if high.is_some_and(|high| line > high) {
                return ControlFlow::Break(());
            }
            let mut line_hits = 0u32;
            self.needle.walk(line, read, &mut clusters, |hit| {
                line_hits = line_hits.saturating_add(1);
                selection.push(hit);
            });
            tally.add(line, line_hits);
            ControlFlow::Continue(())
        });
        let (total, hits, skip, fallback) = selection.finish();
        PageScanned {
            total,
            skip,
            hits,
            fallback,
            buckets: tally.buckets,
        }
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
