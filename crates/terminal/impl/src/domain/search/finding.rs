//! The search's live state: the current hit, its bounded window, the bucket
//! summary, the history reading pass, and every pending page request.

use std::collections::BTreeSet;
use std::ops::Range;
use std::sync::Arc;

use keepdeck_vt::{LineNo, Need, Toward, VtEmulator};

use super::buckets::Buckets;
use super::page::{
    bucket_base, bucket_of, zone_buckets, Band, Page, PageScanned, Select, Window, BUCKET,
};
use super::scan::{Chunk, Scanned, Wait};
use super::wire::{Findings, History};
use super::{Hit, Needle, Refusal, SearchOptions};
use crate::domain::attempt::Attempt;
use crate::domain::frame::{Highlight, HighlightKind, TextPoint};
use crate::domain::reads::{RequestId, Reserve};

/// What the view is told changed: its new state, a hit to reveal, and the
/// page requests the feeder must carry out next.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub finding: Finding,
    pub reveal: Option<Hit>,
    pub pages: Vec<Page>,
}

/// A view's search: its needle, bucket summary, current hit and the reads
/// it has asked for.
#[derive(Clone, Debug, PartialEq)]
pub struct Finding {
    asked: u32,
    query: Arc<str>,
    needle: Option<Result<Needle, Refusal>>,
    attempt: Attempt,
    clock: Attempt,
    found: Found,
    zone_counts: Buckets,
    pass: Option<Pass>,
    /// The newest line its summary lacks, as its record cannot be read: while
    /// that line is held, the count is of the others only.
    missed: Option<LineNo>,
    live: LineNo,
    first: LineNo,
    wipes: u64,
    revealed: bool,
    pending: Vec<Pending>,
    waiting_evicted: Option<u64>,
}

#[derive(Clone, Debug, PartialEq)]
struct Pending {
    page: Page,
    op: Op,
}

#[derive(Clone, Debug, PartialEq)]
enum Op {
    /// Synchronize the live zone from a page read; page.select decides
    /// whether it chooses the newest hit, validates/keeps the current one,
    /// or only refreshes counts.
    Zone,
    /// Choose a hit from the page as current; `reveal` says whether it reveals.
    Select { reveal: bool },
    /// Move one hit toward the page's direction.
    Step(Toward),
    /// Check that the anchor hit still stands in its band, replacing it when
    /// it went.
    Validate,
    /// Fold a bucket range's exact counts into the past summary.
    Fold { from: u64, to: u64, fills_aside: bool },
    /// Recount one bucket without changing the current hit.
    Count,
    Evicted,
}

enum PassEnd {
    Done,
    Validating(Option<Page>),
}

/// What the drawing and the page read from a search's state.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    needle: Option<Needle>,
    edge: LineNo,
    past: Arc<Buckets>,
    zone_total: u64,
    current: Option<Hit>,
    window: Option<Arc<Window>>,
    newer: u64,
}

impl Found {
    pub fn count(&self) -> u64 {
        self.past.total.saturating_add(self.zone_total)
    }

    pub fn current(&self) -> Option<Hit> {
        self.current.filter(|_| self.has_current())
    }

    fn band_of(&self, line: LineNo) -> Band {
        if line >= self.edge {
            Band::Zone { from: self.edge }
        } else {
            Band::Bucket(bucket_of(line))
        }
    }

    fn has_current(&self) -> bool {
        let Some(current) = self.current else {
            return false;
        };
        let Some(window) = &self.window else {
            return false;
        };
        window.band == self.band_of(current.line) && window.hits.binary_search(&current).is_ok()
    }

    fn place(&self) -> Option<u32> {
        self.has_current()
            .then(|| u32::try_from(self.newer.saturating_add(1)).unwrap_or(u32::MAX))
    }

    fn newer_in(&self, window: &Window, hit: Hit) -> Option<u64> {
        let index = window.hits.binary_search(&hit).ok()?;
        let in_band_newer = window
            .total
            .saturating_sub(window.skip.saturating_add(index as u64).saturating_add(1));
        let other_newer = match window.band {
            Band::Zone { .. } => 0,
            Band::Bucket(bucket) => self
                .zone_total
                .saturating_add(self.past.newer_than_bucket(bucket)),
            Band::Range { .. } => 0,
        };
        Some(other_newer.saturating_add(in_band_newer))
    }

    fn set_current_window(&mut self, hit: Hit, window: Window) {
        let Some(newer) = self.newer_in(&window, hit) else {
            return;
        };
        self.newer = newer;
        self.current = Some(hit);
        self.window = Some(Arc::new(window));
    }

    fn clear_current(&mut self) {
        self.current = None;
        self.window = None;
        self.newer = 0;
    }

    fn refresh_newer(&mut self) -> bool {
        let Some(current) = self.current else {
            return false;
        };
        let Some(window) = &self.window else {
            return false;
        };
        if window.band != self.band_of(current.line) {
            return false;
        }
        let Some(newer) = self.newer_in(window, current) else {
            return false;
        };
        self.newer = newer;
        true
    }

    /// What its hits are the matches of; none while it finds nothing.
    pub(crate) fn needle(&self) -> Option<&Needle> {
        self.needle.as_ref()
    }

    /// The hits that reach `text`, the visible part of its lines, each
    /// whole.
    pub fn shown(
        &self,
        screen: &mut VtEmulator,
        text: Range<TextPoint>,
    ) -> Vec<Hit> {
        let Some(needle) = &self.needle else {
            return Vec::new();
        };
        if text.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        let mut clusters = Vec::new();
        screen.scan(text.start.line, Toward::Newer, |line, read| {
            if line > text.end.line {
                return std::ops::ControlFlow::Break(());
            }
            needle.walk(line, read, &mut clusters, |hit| {
                if hit.crosses(&text) {
                    out.push(hit);
                }
            });
            std::ops::ControlFlow::Continue(())
        });
        out
    }

    /// How `hits` are tinted, the current one marked.
    pub fn tinted(&self, hits: &[Hit]) -> Vec<Highlight> {
        let kind = |hit: &Hit| {
            if Some(*hit) == self.current {
                HighlightKind::FoundCurrent
            } else {
                HighlightKind::Found
            }
        };
        hits.iter().map(|hit| hit.highlight(kind(hit))).collect()
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Pass {
    attempt: Attempt,
    next: LineNo,
    stage: Stage,
    /// The record last found unreadable: its lines are passed over.
    refused: Option<Reserve>,
    /// The record just loaded for the next chunk. Missing again before a
    /// line of it is read, it is not asked for anew.
    loaded: Option<Reserve>,
    first: bool,
    aside: Option<Aside>,
    exact: BTreeSet<u64>,
}

/// How a pass stands.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Stage {
    /// Its next chunk is to be asked for.
    Due,
    /// A chunk of it is read.
    Reading,
    /// It waits for this record, by `request` once it is asked for.
    Record {
        need: Need,
        request: Option<RequestId>,
    },
    /// It waits for the close of the frame.
    Frame,
}

/// The summary a pass reads to take the place of the one shown.
#[derive(Clone, Debug, PartialEq)]
struct Aside {
    buckets: Buckets,
    /// The newest line it lacks ([`Finding::missed`]).
    missed: Option<LineNo>,
}

impl Pass {
    fn start(
        attempt: Attempt,
        edge: LineNo,
        first: LineNo,
        first_flag: bool,
        aside: Option<Buckets>,
    ) -> Option<Pass> {
        let next = edge.0.checked_sub(1).map(LineNo)?;
        (next >= first).then(|| Pass {
            attempt,
            next,
            stage: Stage::Due,
            refused: None,
            loaded: None,
            first: first_flag,
            aside: aside.map(|buckets| Aside {
                buckets,
                missed: None,
            }),
            exact: BTreeSet::new(),
        })
    }
}

fn wire_u32(value: u64) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

impl Finding {
    pub fn find(
        asked: u32,
        query: &str,
        options: SearchOptions,
        attempt: Attempt,
        history: History,
    ) -> Change {
        let needle = Needle::new(query, options);
        let searches = matches!(needle, Some(Ok(_)));
        let edge = bucket_base(history.live);
        let edge_bucket = bucket_of(edge);
        let first_bucket = bucket_of(history.first);
        let from_bucket = first_bucket.min(edge_bucket);
        let found = Found {
            needle: needle.as_ref().and_then(|n| n.as_ref().ok().cloned()),
            edge,
            past: Arc::new(Buckets::new(from_bucket, edge_bucket)),
            zone_total: 0,
            current: None,
            window: None,
            newer: 0,
        };
        let pass = searches
            .then(|| Pass::start(attempt, edge, history.first, true, None))
            .flatten();
        let mut finding = Finding {
            asked,
            query: Arc::from(query),
            needle,
            attempt,
            clock: attempt,
            found,
            zone_counts: Buckets::new(edge_bucket, edge_bucket),
            pass,
            missed: None,
            live: history.live,
            first: history.first,
            wipes: history.wipes,
            revealed: false,
            pending: Vec::new(),
            waiting_evicted: None,
        };
        let mut pages = Vec::new();
        if searches {
            if let Some(page) = finding.ask_page(
                Band::Zone { from: edge },
                Select::Newest,
                Op::Zone,
            ) {
                pages.push(page);
            }
        }
        Change {
            finding,
            reveal: None,
            pages,
        }
    }

    pub fn found(&self) -> &Found {
        &self.found
    }

    /// Whether a step is waiting for a page before it can land.
    pub fn stepping(&self) -> bool {
        self.pending
            .iter()
            .any(|pending| matches!(pending.op, Op::Step(_)))
    }

    pub fn awaiting_pages(&self) -> bool {
        !self.pending.is_empty()
    }

    pub fn expects_scanned(&self, attempt: Attempt) -> bool {
        self.pass
            .as_ref()
            .is_some_and(|pass| pass.stage == Stage::Reading && pass.attempt == attempt)
    }

    /// The record its reading came to miss, asked for by `request` from now
    /// on; none when it waits for none, or has asked already.
    pub fn ask(&mut self, request: RequestId) -> Option<Need> {
        match &mut self.pass.as_mut()?.stage {
            Stage::Record {
                need,
                request: asked @ None,
            } => {
                *asked = Some(request);
                Some(*need)
            }
            _ => None,
        }
    }

    /// The request its reading waits for.
    pub fn request(&self) -> Option<RequestId> {
        match self.pass.as_ref()?.stage {
            Stage::Record { request, .. } => request,
            _ => None,
        }
    }

    /// It goes on, as the record it waits for by `request` is `loaded` or
    /// cannot be read; none when it waits for another.
    pub fn recorded(&self, request: RequestId, loaded: bool) -> Option<Finding> {
        let mut next = self.clone();
        let pass = next.pass.as_mut()?;
        let Stage::Record {
            need,
            request: Some(asked),
        } = pass.stage
        else {
            return None;
        };
        if asked != request {
            return None;
        }
        pass.stage = Stage::Due;
        if loaded {
            pass.loaded = Some(need.reserve);
        } else {
            pass.refused = Some(need.reserve);
        }
        Some(next)
    }

    pub fn ended(&self) -> Findings {
        Findings::Ended { asked: self.asked }
    }

    pub fn findings(&self) -> Findings {
        match &self.needle {
            Some(Err(refusal)) => Findings::Refused {
                asked: self.asked,
                query: self.query.to_string(),
                refusal: *refusal,
            },
            _ => Findings::Counted {
                asked: self.asked,
                query: self.query.to_string(),
                count: wire_u32(self.found.count()),
                current: self.found.place(),
                // A count that lacks lines is no more final than one still
                // read.
                scanning: self.missed.is_some()
                    || self.pass.as_ref().is_some_and(|pass| pass.first),
            },
        }
    }

    fn needle_ok(&self) -> Option<Needle> {
        self.needle
            .as_ref()
            .and_then(|needle| needle.as_ref().ok().cloned())
    }

    fn next_attempt(&mut self) -> Attempt {
        self.clock = self.clock.next();
        self.clock
    }

    fn ask_page(&mut self, band: Band, select: Select, op: Op) -> Option<Page> {
        let needle = self.needle_ok()?;
        let attempt = self.next_attempt();
        let page = Page {
            search: self.attempt,
            attempt,
            needle,
            band,
            select,
        };
        self.pending.push(Pending {
            page: page.clone(),
            op,
        });
        Some(page)
    }

    pub fn chunk(&self) -> Option<(Finding, Chunk)> {
        let pass = self.pass.as_ref().filter(|pass| pass.stage == Stage::Due)?;
        let needle = self.needle_ok()?;
        let chunk = Chunk {
            attempt: pass.attempt,
            needle,
            from: pass.next,
            refused: pass.refused,
        };
        let mut next = self.clone();
        if let Some(pass) = &mut next.pass {
            pass.stage = Stage::Reading;
        }
        Some((next, chunk))
    }

    fn add_counts(next: &mut Finding, counts: &[(LineNo, u32)]) {
        let first = next.first;
        let edge = next.found.edge;
        let limit = next.pass.as_ref().map(|pass| pass.next);
        for &(line, amount) in counts {
            if line < first
                || line >= edge
                || amount == 0
                || limit.is_some_and(|limit| line > limit)
            {
                continue;
            }
            let bucket = bucket_of(line);
            if next
                .pass
                .as_ref()
                .is_some_and(|pass| pass.exact.contains(&bucket))
            {
                continue;
            }
            if let Some(aside) = next.pass.as_mut().and_then(|pass| pass.aside.as_mut()) {
                aside.buckets.add(bucket, u64::from(amount));
            } else {
                Arc::make_mut(&mut next.found.past).add(bucket, u64::from(amount));
            }
        }
    }

    /// Keeps that the summary lacks `line` and maybe older ones, if it is
    /// still held.
    fn miss(&mut self, line: LineNo) {
        if line < self.first {
            return;
        }
        let missed = match self.pass.as_mut().and_then(|pass| pass.aside.as_mut()) {
            Some(aside) => &mut aside.missed,
            None => &mut self.missed,
        };
        *missed = (*missed).max(Some(line));
    }

    fn set_past_bucket(next: &mut Finding, bucket: u64, total: u64) {
        if next.found.past.in_range(bucket) {
            Arc::make_mut(&mut next.found.past).set(bucket, total);
        }
    }

    fn set_bucket(next: &mut Finding, bucket: u64, total: u64) {
        Self::set_past_bucket(next, bucket, total);
        if let Some(aside) = next.pass.as_mut().and_then(|pass| pass.aside.as_mut()) {
            aside.buckets.set(bucket, total);
        }
    }

    fn mark_exact(next: &mut Finding, bucket: u64) {
        let low = bucket_of(next.first);
        let high = bucket_of(next.found.edge);
        if let Some(pass) = next.pass.as_mut() {
            if bucket >= low && bucket < high {
                pass.exact.insert(bucket);
            }
        }
    }

    fn ask_validate(&mut self, band: Band, current: Hit) -> Option<Page> {
        let select = Select::AtOrAfter(current);
        if self.pending.iter().any(|pending| {
            pending.page.search == self.attempt
                && pending.op == Op::Validate
                && pending.page.band == band
                && pending.page.select == select
        }) {
            return None;
        }
        self.ask_page(band, select, Op::Validate)
    }

    fn finish_pass(&mut self, empty_past: bool) -> PassEnd {
        let Some(pass) = self.pass.take() else {
            return PassEnd::Done;
        };
        let Some(aside) = pass.aside else {
            return PassEnd::Done;
        };
        self.missed = aside.missed;
        self.found.past = if empty_past {
            let bucket = bucket_of(self.found.edge);
            Arc::new(Buckets::new(bucket, bucket))
        } else {
            Arc::new(aside.buckets)
        };
        self.found.window = None;
        let Some(current) = self.found.current else {
            return PassEnd::Done;
        };
        if current.line >= self.found.edge {
            return PassEnd::Done;
        }
        PassEnd::Validating(self.ask_validate(Band::Bucket(bucket_of(current.line)), current))
    }

    pub fn scanned(&self, attempt: Attempt, scanned: &Scanned) -> Option<Change> {
        let pass = self.pass.as_ref().filter(|pass| pass.attempt == attempt)?;
        let mut next = self.clone();
        Self::add_counts(&mut next, &scanned.counts);
        if let Some(line) = scanned.missed {
            // Those above went to the live zone since.
            next.miss(line.min(pass.next));
        }
        let unread = scanned.next == Some(pass.next);
        let edge = next.found.edge;
        let remaining = scanned
            .next
            .map(|line| line.min(pass.next))
            .filter(|line| *line >= next.first && *line < edge);
        let over = remaining.is_none();
        if let Some(pass) = &mut next.pass {
            let loaded = pass.loaded.take();
            pass.stage = match scanned.wait {
                None => Stage::Due,
                Some(Wait::Frame) => Stage::Frame,
                Some(Wait::Record(need)) if unread && loaded == Some(need.reserve) => {
                    pass.refused = loaded;
                    Stage::Due
                }
                Some(Wait::Record(need)) => Stage::Record {
                    need,
                    request: None,
                },
            };
            if let Some(line) = remaining {
                pass.next = line;
            }
        }
        let mut reveal = None;
        let mut pages = Vec::new();
        if over {
            let validating = match next.finish_pass(false) {
                PassEnd::Done => false,
                PassEnd::Validating(page) => {
                    if let Some(page) = page {
                        pages.push(page);
                    }
                    true
                }
            };
            if !validating {
                let (r, p) = next.settle_after_counts();
                reveal = r;
                pages = p;
            }
            next.revealed = true;
        } else if next.found.current.is_some() {
            next.found.refresh_newer();
        }
        Some(Change {
            finding: next,
            reveal,
            pages,
        })
    }

    fn choose_newest(&mut self, reveal: bool) -> Vec<Page> {
        if self.found.zone_total > 0 {
            let band = Band::Zone { from: self.found.edge };
            if self
                .pending
                .iter()
                .any(|p| p.page.band() == band && matches!(p.op, Op::Select { .. } | Op::Zone))
            {
                return Vec::new();
            }
            return self
                .ask_page(band, Select::Newest, Op::Select { reveal })
                .into_iter()
                .collect();
        }
        if let Some(bucket) = self.found.past.newest_nonempty() {
            let band = Band::Bucket(bucket);
            if self
                .pending
                .iter()
                .any(|p| matches!(p.op, Op::Select { .. }) && p.page.band() == band)
            {
                return Vec::new();
            }
            return self
                .ask_page(band, Select::Newest, Op::Select { reveal })
                .into_iter()
                .collect();
        }
        Vec::new()
    }

    fn settle_after_counts(&mut self) -> (Option<Hit>, Vec<Page>) {
        if let Some(current) = self.found.current {
            if !self.found.has_current() {
                self.found.clear_current();
                return self.settle_gone(current);
            }
            self.found.refresh_newer();
            return (None, Vec::new());
        }
        if self.pass.is_some() {
            return (None, Vec::new());
        }
        let reveal = !self.revealed;
        if self.found.zone_total > 0 {
            return (None, self.choose_newest(reveal));
        }
        if self.found.past.total > 0 {
            return (None, self.choose_newest(reveal));
        }
        self.revealed = true;
        (None, Vec::new())
    }

    fn settle_gone(&mut self, current: Hit) -> (Option<Hit>, Vec<Page>) {
        let band = if current.line >= self.found.edge {
            Band::Zone { from: self.found.edge }
        } else {
            Band::Bucket(bucket_of(current.line))
        };
        match band {
            Band::Bucket(bucket) if !self.found.past.in_range(bucket) => {
                if let Some(next) = self.found.past.nonempty_after(bucket) {
                    return (
                        None,
                        self.ask_page(
                            Band::Bucket(next),
                            Select::Oldest,
                            Op::Select { reveal: false },
                        )
                        .into_iter()
                        .collect(),
                    );
                }
                if self.found.zone_total > 0 {
                    return (
                        None,
                        self.ask_page(
                            Band::Zone { from: self.found.edge },
                            Select::Oldest,
                            Op::Select { reveal: false },
                        )
                        .into_iter()
                        .collect(),
                    );
                }
                return (None, self.choose_newest(false));
            }
            _ => {}
        }
        let page = self.ask_page(band, Select::AtOrAfter(current), Op::Validate);
        let pages = page.into_iter().collect();
        (None, pages)
    }

    pub fn page_scanned(&self, page: &Page, scanned: &PageScanned) -> Option<Change> {
        if page.search != self.attempt {
            return None;
        }
        let index = self.pending.iter().position(|pending| {
            pending.page.search == page.search
                && pending.page.attempt == page.attempt
                && pending.page.band == page.band
                && pending.page.select == page.select
        })?;
        let pending = self.pending[index].clone();
        let mut next = self.clone();
        next.pending.remove(index);
        let band = page.band();
        let select = page.select();
        match band {
            Band::Zone { from } => {
                if from != next.found.edge {
                    return None;
                }
                next.zone_counts = zone_buckets(bucket_of(from), scanned);
                next.found.zone_total = scanned.total;
            }
            Band::Bucket(bucket) => {
                let tracked = next.found.past.in_range(bucket)
                    || next
                        .pass
                        .as_ref()
                        .and_then(|pass| pass.aside.as_ref())
                        .is_some_and(|aside| aside.buckets.in_range(bucket));
                if tracked {
                    Self::set_bucket(&mut next, bucket, scanned.total);
                    Self::mark_exact(&mut next, bucket);
                }
            }
            Band::Range { .. } => {}
        }
        let mut reveal = None;
        let mut pages = Vec::new();
        match pending.op {
            Op::Fold {
                from,
                to,
                fills_aside,
            } => {
                Arc::make_mut(&mut next.found.past).ensure_to(to);
                if fills_aside {
                    if let Some(aside) = next.pass.as_mut().and_then(|pass| pass.aside.as_mut()) {
                        aside.buckets.ensure_to(to);
                    }
                }
                for bucket in from..to {
                    let count = scanned
                        .buckets
                        .iter()
                        .find(|(at, _)| *at == bucket)
                        .map_or(0, |(_, count)| u64::from(*count));
                    if fills_aside {
                        Self::set_bucket(&mut next, bucket, count);
                    } else {
                        Self::set_past_bucket(&mut next, bucket, count);
                    }
                }
                if next.found.current.is_some() {
                    next.found.refresh_newer();
                }
                if let Some(bucket) = next.waiting_evicted.take() {
                    if let Some(page) = next.continue_eviction(bucket) {
                        pages.push(page);
                    }
                }
            }
            Op::Count => {
                if next.found.current.is_some() {
                    next.found.refresh_newer();
                }
            }
            Op::Zone => match select {
                Select::Count => {
                    if next.found.current.is_some() {
                        next.found.refresh_newer();
                    }
                }
                Select::Newest => {
                    let reveal_it = !next.revealed;
                    let (r, p) = next.apply_select(band, select, scanned, reveal_it);
                    reveal = r;
                    pages = p;
                }
                Select::AtOrAfter(_) => {
                    let (r, p) = next.apply_validate(band, page, scanned);
                    reveal = r;
                    pages = p;
                }
                _ => {
                    let (r, p) = next.apply_select(band, select, scanned, false);
                    reveal = r;
                    pages = p;
                }
            },
            Op::Select { reveal: reveal_it } => {
                let (r, p) = next.apply_select(band, select, scanned, reveal_it);
                reveal = r;
                pages = p;
            }
            Op::Step(toward) => {
                let target = scanned.target(select);
                if let Some(hit) = target {
                    let window = scanned.window(band);
                    next.found.set_current_window(hit, window);
                    next.revealed = true;
                    reveal = Some(hit);
                } else if let Some(current) = next.found.current {
                    let (r, p) = next.step_exit(toward, current);
                    reveal = r;
                    pages = p;
                }
            }
            Op::Validate => {
                let (r, p) = next.apply_validate(band, page, scanned);
                reveal = r;
                pages = p;
            }
            Op::Evicted => {
                let (r, p) = next.evict_oldest(band, scanned);
                reveal = r;
                pages = p;
            }
        }
        Some(Change {
            finding: next,
            reveal,
            pages,
        })
    }

    fn evict_oldest(&mut self, band: Band, scanned: &PageScanned) -> (Option<Hit>, Vec<Page>) {
        if let Some(hit) = scanned.target(Select::Oldest) {
            let window = scanned.window(band);
            self.found.set_current_window(hit, window);
            return (None, Vec::new());
        }
        match band {
            Band::Bucket(bucket) => {
                if self.pending.iter().any(|p| matches!(p.op, Op::Fold { .. })) {
                    self.waiting_evicted = Some(bucket);
                    return (None, Vec::new());
                }
                (None, self.continue_eviction(bucket).into_iter().collect())
            }
            Band::Zone { .. } => {
                self.found.clear_current();
                (None, Vec::new())
            }
            Band::Range { .. } => (None, Vec::new()),
        }
    }

    fn continue_eviction(&mut self, after: u64) -> Option<Page> {
        let edge_bucket = bucket_of(self.found.edge);
        let next = self
            .found
            .past
            .nonempty_after(after)
            .filter(|&next| next < edge_bucket);
        match next {
            Some(next) => self.ask_page(Band::Bucket(next), Select::Oldest, Op::Evicted),
            None => self.ask_page(
                Band::Zone {
                    from: self.found.edge,
                },
                Select::Oldest,
                Op::Evicted,
            ),
        }
    }

    fn apply_select(
        &mut self,
        band: Band,
        select: Select,
        scanned: &PageScanned,
        reveal_it: bool,
    ) -> (Option<Hit>, Vec<Page>) {
        if let Some(hit) = scanned.target(select) {
            let window = scanned.window(band);
            self.found.set_current_window(hit, window);
            if reveal_it {
                self.revealed = true;
                return (Some(hit), Vec::new());
            }
            return (None, Vec::new());
        }
        self.settle_after_counts()
    }

    fn apply_validate(
        &mut self,
        band: Band,
        page: &Page,
        scanned: &PageScanned,
    ) -> (Option<Hit>, Vec<Page>) {
        let anchor = match page.select() {
            Select::AtOrAfter(hit) => hit,
            _ => match self.found.current {
                Some(hit) => hit,
                None => return (None, Vec::new()),
            },
        };
        if scanned.contains(anchor) {
            let window = scanned.window(band);
            self.found.set_current_window(anchor, window);
            self.found.refresh_newer();
            return (None, Vec::new());
        }
        self.found.clear_current();
        if !scanned.fallback {
            if let Some(hit) = scanned.hits.first().copied().filter(|hit| *hit > anchor) {
                let window = scanned.window(band);
                self.found.set_current_window(hit, window);
                return (None, Vec::new());
            }
        }
        match band {
            Band::Zone { .. } => {
                if scanned.total > 0 {
                    if let Some(&hit) = scanned.hits.last() {
                        let window = scanned.window(band);
                        self.found.set_current_window(hit, window);
                        return (None, Vec::new());
                    }
                }
                if self.found.past.total > 0 {
                    return (None, self.choose_newest(false));
                }
            }
            Band::Bucket(bucket) => {
                if let Some(next_bucket) = self.found.past.nonempty_after(bucket) {
                    return (
                        None,
                        self.ask_page(
                            Band::Bucket(next_bucket),
                            Select::Oldest,
                            Op::Select { reveal: false },
                        )
                        .into_iter()
                        .collect(),
                    );
                }
                if self.found.zone_total > 0 {
                    return (
                        None,
                        self.ask_page(
                            Band::Zone { from: self.found.edge },
                            Select::Oldest,
                            Op::Select { reveal: false },
                        )
                        .into_iter()
                        .collect(),
                    );
                }
                if self.found.past.total > 0 {
                    return (None, self.choose_newest(false));
                }
                if scanned.total > 0 {
                    if let Some(&hit) = scanned.hits.last() {
                        let window = scanned.window(band);
                        self.found.set_current_window(hit, window);
                    }
                }
            }
            Band::Range { .. } => {}
        }
        (None, Vec::new())
    }

    fn ask_step_page(&mut self, toward: Toward, current: Hit) -> (Option<Hit>, Vec<Page>) {
        let select = match toward {
            Toward::Older => Select::Before(current),
            Toward::Newer => Select::After(current),
        };
        let page = self.ask_page(
            Band::Bucket(bucket_of(current.line)),
            select,
            Op::Step(toward),
        );
        (None, page.into_iter().collect())
    }

    fn zone_wrap(&mut self, toward: Toward) -> Option<Hit> {
        let window = self.found.window.as_ref()?;
        if window.band != (Band::Zone { from: self.found.edge })
            || window.total != self.found.zone_total
        {
            return None;
        }
        match toward {
            Toward::Older if window.skip.saturating_add(window.hits.len() as u64) == window.total => {
                window.hits.last().copied()
            }
            Toward::Newer if window.skip == 0 => window.hits.first().copied(),
            _ => None,
        }
    }

    fn step_exit(&mut self, toward: Toward, current: Hit) -> (Option<Hit>, Vec<Page>) {
        if current.line >= self.found.edge {
            return match toward {
                Toward::Older => {
                    if let Some(bucket) = self.found.past.newest_nonempty() {
                        return (
                            None,
                            self.ask_page(
                                Band::Bucket(bucket),
                                Select::Newest,
                                Op::Step(toward),
                            )
                            .into_iter()
                            .collect(),
                        );
                    }
                    if let Some(hit) = self.zone_wrap(toward) {
                        self.found.set_current_window(hit, self.found.window.as_ref().expect("window").as_ref().clone());
                        self.revealed = true;
                        return (Some(hit), Vec::new());
                    }
                    let page = self.ask_page(
                        Band::Zone { from: self.found.edge },
                        Select::Newest,
                        Op::Step(toward),
                    );
                    (None, page.into_iter().collect())
                }
                Toward::Newer => {
                    if let Some(bucket) = self.found.past.oldest_nonempty() {
                        return (
                            None,
                            self.ask_page(
                                Band::Bucket(bucket),
                                Select::Oldest,
                                Op::Step(toward),
                            )
                            .into_iter()
                            .collect(),
                        );
                    }
                    if let Some(hit) = self.zone_wrap(toward) {
                        self.found.set_current_window(hit, self.found.window.as_ref().expect("window").as_ref().clone());
                        self.revealed = true;
                        return (Some(hit), Vec::new());
                    }
                    let page = self.ask_page(
                        Band::Zone { from: self.found.edge },
                        Select::Oldest,
                        Op::Step(toward),
                    );
                    (None, page.into_iter().collect())
                }
            };
        }
        let bucket = bucket_of(current.line);
        match toward {
            Toward::Older => {
                if let Some(prev) = self.found.past.nonempty_before(bucket) {
                    return (
                        None,
                        self.ask_page(
                            Band::Bucket(prev),
                            Select::Newest,
                            Op::Step(toward),
                        )
                        .into_iter()
                        .collect(),
                    );
                }
                if self.found.zone_total > 0 {
                    return (
                        None,
                        self.ask_page(
                            Band::Zone { from: self.found.edge },
                            Select::Newest,
                            Op::Step(toward),
                        )
                        .into_iter()
                        .collect(),
                    );
                }
                if let Some(newest) = self.found.past.newest_nonempty() {
                    return (
                        None,
                        self.ask_page(
                            Band::Bucket(newest),
                            Select::Newest,
                            Op::Step(toward),
                        )
                        .into_iter()
                        .collect(),
                    );
                }
            }
            Toward::Newer => {
                if let Some(next_bucket) = self.found.past.nonempty_after(bucket) {
                    return (
                        None,
                        self.ask_page(
                            Band::Bucket(next_bucket),
                            Select::Oldest,
                            Op::Step(toward),
                        )
                        .into_iter()
                        .collect(),
                    );
                }
                if self.found.zone_total > 0 {
                    return (
                        None,
                        self.ask_page(
                            Band::Zone { from: self.found.edge },
                            Select::Oldest,
                            Op::Step(toward),
                        )
                        .into_iter()
                        .collect(),
                    );
                }
                if let Some(oldest) = self.found.past.oldest_nonempty() {
                    return (
                        None,
                        self.ask_page(
                            Band::Bucket(oldest),
                            Select::Oldest,
                            Op::Step(toward),
                        )
                        .into_iter()
                        .collect(),
                    );
                }
            }
        }
        (None, Vec::new())
    }

    fn step_after_window(&mut self, toward: Toward, current: Hit) -> (Option<Hit>, Vec<Page>) {
        let band = self.found.band_of(current.line);
        let Some(window) = self.found.window.as_ref().filter(|w| w.band == band).cloned() else {
            return if matches!(band, Band::Bucket(_)) {
                self.ask_step_page(toward, current)
            } else {
                self.step_exit(toward, current)
            };
        };
        let Ok(index) = window.hits.binary_search(&current) else {
            return if matches!(band, Band::Bucket(_)) {
                self.ask_step_page(toward, current)
            } else {
                self.step_exit(toward, current)
            };
        };
        match toward {
            Toward::Older if index > 0 => {
                let hit = window.hits[index - 1];
                self.found.set_current_window(hit, (*window).clone());
                self.revealed = true;
                (Some(hit), Vec::new())
            }
            Toward::Older => {
                if window.skip > 0 {
                    if matches!(band, Band::Bucket(_)) {
                        return self.ask_step_page(Toward::Older, current);
                    }
                    let page = self.ask_page(
                        band,
                        Select::Before(current),
                        Op::Step(Toward::Older),
                    );
                    return (None, page.into_iter().collect());
                }
                self.step_exit(Toward::Older, current)
            }
            Toward::Newer if index + 1 < window.hits.len() => {
                let hit = window.hits[index + 1];
                self.found.set_current_window(hit, (*window).clone());
                self.revealed = true;
                (Some(hit), Vec::new())
            }
            Toward::Newer => {
                if window
                    .skip
                    .saturating_add(window.hits.len() as u64)
                    < window.total
                {
                    let page = self.ask_page(
                        band,
                        Select::After(current),
                        Op::Step(Toward::Newer),
                    );
                    return (None, page.into_iter().collect());
                }
                self.step_exit(Toward::Newer, current)
            }
        }
    }

    pub fn step(&self, toward: Toward) -> Change {
        let mut next = self.clone();
        if let Some(current) = next.found.current {
            if next.found.has_current() {
                let (reveal, pages) = next.step_after_window(toward, current);
                return Change {
                    finding: next,
                    reveal,
                    pages,
                };
            }
            next.found.clear_current();
            let (reveal, pages) = next.settle_gone(current);
            return Change {
                finding: next,
                reveal,
                pages,
            };
        }
        let pages = next.choose_newest(true);
        Change {
            finding: next,
            reveal: None,
            pages,
        }
    }

    pub fn moved(&self, history: History, attempt: Attempt) -> Change {
        let mut next = self.clone();
        let old_edge = next.found.edge;
        let new_edge = bucket_base(history.live);
        let old_first = next.first;
        next.live = history.live;
        next.first = history.first;
        next.found.edge = new_edge;
        next.pending.clear();
        next.waiting_evicted = None;
        let mut pages = Vec::new();
        let mut evicted = None;
        let mut moved_to_past = None;
        let need_zone = matches!(next.needle, Some(Ok(_)));
        let wiped = history.wipes > self.wipes;
        let held = |line: &LineNo| *line >= history.first;
        next.missed = next.missed.filter(held);
        if let Some(pass) = next.pass.as_mut() {
            if pass.stage == Stage::Frame {
                // The frame is closed.
                pass.stage = Stage::Due;
            }
            if let Some(aside) = pass.aside.as_mut() {
                aside.missed = aside.missed.filter(held);
            }
        }

        if new_edge > old_edge {
            let fold_from = bucket_of(old_edge);
            let fold_to = bucket_of(new_edge);
            let old_zone_end = next.zone_counts.range_end();
            let mut kept = Buckets::new(fold_to, old_zone_end.max(fold_to));
            for bucket in fold_to..old_zone_end {
                let count = next.zone_counts.count(bucket);
                if count > 0 {
                    kept.add(bucket, u64::from(count));
                }
            }
            let mut moved_total = 0u64;
            let past = Arc::make_mut(&mut next.found.past);
            past.ensure_to(fold_to);
            for bucket in fold_from..fold_to {
                let count = u64::from(next.zone_counts.count(bucket));
                if count > 0 {
                    past.add(bucket, count);
                    moved_total = moved_total.saturating_add(count);
                }
            }
            if let Some(aside) = next.pass.as_mut().and_then(|pass| pass.aside.as_mut()) {
                for bucket in fold_from..fold_to {
                    let count = u64::from(next.zone_counts.count(bucket));
                    if count > 0 {
                        aside.buckets.add(bucket, count);
                    }
                }
            }
            next.found.zone_total = next.found.zone_total.saturating_sub(moved_total);
            next.zone_counts = kept;
            if let Some(current) = next.found.current {
                if current.line >= old_edge && current.line < new_edge {
                    next.found.window = None;
                    moved_to_past = Some(current);
                }
            }
            if need_zone {
                if let Some(page) = next.ask_page(
                    Band::Range {
                        from: old_edge,
                        to: LineNo(new_edge.0.saturating_sub(1)),
                    },
                    Select::Count,
                    Op::Fold {
                        from: fold_from,
                        to: fold_to,
                        fills_aside: !wiped,
                    },
                ) {
                    pages.push(page);
                }
            }
        } else if new_edge < old_edge {
            let split_to = bucket_of(new_edge);
            let old_split = bucket_of(old_edge);
            let past = Arc::make_mut(&mut next.found.past);
            let mut moved_total = 0u64;
            let old_zone_end = next.zone_counts.range_end();
            let mut kept = Buckets::new(split_to, old_split.max(split_to));
            for bucket in split_to..old_split {
                let count = u64::from(past.count(bucket));
                if count > 0 {
                    kept.add(bucket, count);
                    moved_total = moved_total.saturating_add(count);
                }
            }
            for bucket in old_split..old_zone_end {
                let count = next.zone_counts.count(bucket);
                if count > 0 {
                    kept.add(bucket, u64::from(count));
                }
            }
            past.truncate_to(split_to);
            if let Some(aside) = next.pass.as_mut().and_then(|pass| pass.aside.as_mut()) {
                aside.buckets.truncate_to(split_to);
            }
            next.found.zone_total = next.found.zone_total.saturating_add(moved_total);
            next.zone_counts = kept;
            if let Some(current) = next.found.current {
                if current.line >= new_edge {
                    next.found.window = None;
                }
            }
        }

        if history.first > old_first {
            let bucket = bucket_of(history.first);
            let partial = !history.first.0.is_multiple_of(BUCKET);
            {
                let past = Arc::make_mut(&mut next.found.past);
                past.trim_before_bucket(bucket);
            }
            if let Some(aside) = next.pass.as_mut().and_then(|pass| pass.aside.as_mut()) {
                aside.buckets.trim_before_bucket(bucket);
            }
            if let Some(current) = next.found.current {
                if current.line < history.first {
                    evicted = Some(current);
                    next.found.clear_current();
                }
            }
            if evicted.is_none() && partial && need_zone && next.found.past.in_range(bucket) {
                let page = match next.found.current {
                    Some(current) if bucket_of(current.line) == bucket => {
                        next.ask_validate(Band::Bucket(bucket), current)
                    }
                    _ => next.ask_page(Band::Bucket(bucket), Select::Count, Op::Count),
                };
                if let Some(page) = page {
                    pages.push(page);
                }
            }
        }

        if let Some(pass) = next.pass.as_mut() {
            let low = bucket_of(next.first);
            let high = bucket_of(new_edge);
            pass.exact.retain(|&seen| seen >= low && seen < high);
        }

        if wiped {
            next.wipes = history.wipes;
            if need_zone {
                let first_flag = self.pass.as_ref().is_some_and(|p| p.first);
                let first_bucket = bucket_of(next.first).min(bucket_of(new_edge));
                let edge_bucket = bucket_of(new_edge);
                next.pass = Pass::start(
                    attempt,
                    new_edge,
                    next.first,
                    first_flag,
                    Some(Buckets::new(first_bucket, edge_bucket)),
                );
                if next.pass.is_none() {
                    next.missed = None;
                    next.found.past = Arc::new(Buckets::new(edge_bucket, edge_bucket));
                    next.found.window = None;
                    if next.found.current.is_some_and(|cur| cur.line < new_edge) {
                        next.found.clear_current();
                    }
                }
            }
        } else {
            let top = new_edge.0.checked_sub(1).map(LineNo);
            let over = top.is_none_or(|top| top < next.first)
                || next.pass.as_ref().is_some_and(|pass| pass.next < next.first);
            if let Some(pass) = next.pass.as_mut() {
                if !over {
                    if let Some(top) = top {
                        if pass.next > top {
                            pass.next = top;
                        }
                    }
                }
            }
            if over {
                if let PassEnd::Validating(Some(page)) =
                    next.finish_pass(next.first >= new_edge)
                {
                    pages.push(page);
                }
                if next.found.current.is_none() && next.found.count() == 0 {
                    next.revealed = true;
                }
            }
        }

        if need_zone {
            let current = next.found.current;
            let (select, op) = match current {
                Some(cur) if cur.line >= new_edge => (Select::AtOrAfter(cur), Op::Validate),
                Some(_) => (Select::Count, Op::Zone),
                None if evicted.is_some() => (Select::Count, Op::Zone),
                None => (Select::Newest, Op::Zone),
            };
            if !next
                .pending
                .iter()
                .any(|p| p.page.band() == Band::Zone { from: new_edge } && p.page.select() == select)
            {
                if let Some(page) = next.ask_page(Band::Zone { from: new_edge }, select, op) {
                    pages.push(page);
                }
            }
            if evicted.is_none() {
                if let Some(current) = moved_to_past {
                    if let Some(page) =
                        next.ask_validate(Band::Bucket(bucket_of(current.line)), current)
                    {
                        pages.push(page);
                    }
                }
            }
            if evicted.is_some() {
                let band = if next.first < new_edge {
                    Band::Bucket(bucket_of(next.first))
                } else {
                    Band::Zone { from: new_edge }
                };
                if let Some(page) = next.ask_page(band, Select::Oldest, Op::Evicted) {
                    pages.push(page);
                }
            }
        }
        if next.found.current.is_some() && next.found.has_current() {
            next.found.refresh_newer();
        }
        Change {
            finding: next,
            reveal: None,
            pages,
        }
    }
}
