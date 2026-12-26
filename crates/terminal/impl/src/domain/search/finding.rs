//! The search's live state: the current hit, its bounded window, the bucket
//! summary, the history reading pass, and every pending page request.

use std::collections::BTreeSet;
use std::sync::Arc;

use keepdeck_vt::{LineNo, Need, Shift, Toward};

use super::buckets::Buckets;
use super::page::{
    bucket_base, bucket_of, zone_buckets, Band, Page, PageScanned, Select, Window, BUCKET,
};
use super::reading::PageStop;
use super::scan::{Chunk, Scanned, Wait};
use super::wire::{Findings, History};
use super::{Hit, Needle, Refusal, SearchOptions};
use crate::domain::attempt::Attempt;
use crate::domain::frame::{Highlight, HighlightKind};
use crate::domain::reads::{RequestId, Reserve};

/// What the view is told changed: its new state, a hit to reveal, and the
/// page requests the feeder must carry out next.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub finding: Finding,
    pub reveal: Option<Hit>,
    pub pages: Vec<Page>,
}

impl Change {
    fn to(mut finding: Finding, reveal: Option<Hit>, pages: Vec<Page>) -> Change {
        finding.unshown &= reveal.is_none();
        finding.recounting &= finding.awaiting_pages();
        Change {
            finding,
            reveal,
            pages,
        }
    }

    /// The same change of `before` with nothing revealed, as the person went
    /// elsewhere: a search that has shown no hit yet has shown none still.
    pub fn quietly(mut self, before: &Finding) -> Change {
        if self.reveal.take().is_some() {
            self.finding.unshown |= before.unshown;
        }
        self
    }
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
    /// The zone as last read lacks a line too.
    zone_missed: bool,
    /// Text it counted took other numbers, and not all the pages asked since
    /// are answered: its parts may count the same text twice, or not at all.
    recounting: bool,
    /// The history lost lines ([`History::lost`]).
    lost: bool,
    live: LineNo,
    first: LineNo,
    wipes: u64,
    /// The first hit it comes to is not to be revealed: one was, or its Find's
    /// reading is over, or the person went elsewhere.
    revealed: bool,
    /// Its first hit could not be shown, or the person went elsewhere before
    /// it was, nor was any shown since: a step shows the current one, chosen
    /// by then, before it goes past it.
    unshown: bool,
    /// The way the last step went.
    toward: Option<Toward>,
    /// The last hit that could not be shown, while its steps go that way and
    /// none is shown.
    failed: Option<Failed>,
    pending: Vec<Pending>,
    /// The record its pages wait for, one at a time, by the request it was
    /// asked by.
    page_read: Option<(RequestId, Need)>,
    /// A choice of the current hit that goes on once the counts it goes by
    /// are read ([`Finding::counting`]).
    waiting: Option<Choice>,
}

/// A hit that could not be shown, and where the steps from the one shown go
/// on.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Failed {
    hit: Hit,
    /// The hit the search went back to; none before the first one shown.
    shown: Option<Hit>,
    /// The last one that failed twice in a row: a step from `shown` goes on
    /// past it. None until one did.
    past: Option<Hit>,
}

impl Failed {
    fn carried(self, shifts: &[Shift]) -> Failed {
        let carried = |hit: Hit| hit.carried(shifts);
        Failed {
            hit: carried(self.hit),
            shown: self.shown.map(carried),
            past: self.past.map(carried),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Pending {
    page: Page,
    op: Op,
    /// Why it is not answered yet; none while it is read.
    stop: Option<PageStop>,
    /// The record just loaded for it, and the line that waited for that.
    /// Missing again before the line is read, it is not asked for anew.
    loaded: Option<(Reserve, LineNo)>,
    /// The record last found unreadable: its lines are passed over.
    refused: Option<Reserve>,
}

impl Pending {
    /// Whether `page` is this very request.
    fn is(&self, page: &Page) -> bool {
        self.page.attempt == page.attempt && self.page.reads_as(page)
    }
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
}

impl Op {
    /// Whether it chooses the current hit, or checks it.
    fn chooses(&self) -> bool {
        matches!(self, Op::Step(_) | Op::Select { .. } | Op::Validate)
    }
}

/// A choice of the current hit still to be made, kept apart from the page it
/// was asked by: output that changes the page's lines has it begun anew.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Choice {
    /// One hit on from the current one.
    Step(Toward),
    /// The newest hit; `reveal` says whether it reveals.
    Newest { reveal: bool },
    /// This hit if it still stands, else the next newer one, else the newest.
    Gone(Hit),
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
            zone_missed: false,
            recounting: false,
            lost: history.lost,
            live: history.live,
            first: history.first,
            wipes: history.wipes,
            revealed: false,
            unshown: false,
            toward: None,
            failed: None,
            pending: Vec::new(),
            page_read: None,
            waiting: None,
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

    /// The hit the person was last taken to, standing or not.
    pub fn shown(&self) -> Option<Hit> {
        self.found.current.filter(|_| !self.unshown)
    }

    /// The hit it moved to is not shown: the search is at `shown` again, the
    /// last one that was — [`shown`](Self::shown) before it moved. With none,
    /// it is at no hit, and a step goes to the first one again. `failed` is
    /// that hit when its failure counts: the next step tries it again, and
    /// once it failed twice in a row, goes on past it. Nothing is revealed; a
    /// step whose page is read already goes on from the hit it was asked at.
    pub fn back(&self, shown: Option<Hit>, failed: Option<Hit>) -> Change {
        let mut next = self.clone();
        if let Some(hit) = failed {
            let before = next.failed.filter(|before| before.shown == shown);
            let past = match before {
                Some(before) if before.hit == hit => Some(hit),
                before => before.and_then(|before| before.past),
            };
            next.failed = Some(Failed { hit, shown, past });
        }
        let pages = match shown {
            Some(hit) => next.return_to(hit),
            None => {
                next.found.clear_current();
                next.revealed = true;
                next.unshown = true;
                Vec::new()
            }
        };
        Change::to(next, None, pages)
    }

    /// The person went elsewhere: the hit still being chosen to be revealed,
    /// its Find's first or one a step chooses with none current, takes them
    /// nowhere once it is chosen. The search goes on, and the next step shows
    /// the hit it stands on: so it does when the first hit was chosen, but not
    /// shown yet (`first`).
    pub fn leave(&mut self, first: bool) {
        let mut left = first | !std::mem::replace(&mut self.revealed, true);
        for pending in &mut self.pending {
            if let Op::Select { reveal } = &mut pending.op {
                left |= std::mem::take(reveal);
            }
        }
        if let Some(Choice::Newest { reveal }) = &mut self.waiting {
            left |= std::mem::take(reveal);
        }
        self.unshown |= left;
    }

    /// The hit it moved to is shown: steps go on from it.
    pub fn landed(&mut self) {
        self.failed = None;
    }

    /// The hit that failed twice a step goes on past, while the search is at
    /// the one shown last.
    fn past_failed(&self) -> Option<Hit> {
        self.failed
            .filter(|failed| failed.shown == self.shown())
            .and_then(|failed| failed.past)
    }

    /// Makes `hit` current, checked on a page of its own if the window does
    /// not hold it, or still does though its line has left the history.
    fn return_to(&mut self, hit: Hit) -> Vec<Page> {
        // What was chosen in place of the hit it leaves is not to replace it.
        for pending in &mut self.pending {
            if matches!(pending.op, Op::Zone | Op::Select { reveal: false }) {
                pending.op = Op::Count;
            }
        }
        self.waiting = self
            .waiting
            .take()
            .filter(|choice| matches!(choice, Choice::Step(_)));
        self.found.current = Some(hit);
        if hit.line >= self.first && self.found.refresh_newer() {
            return Vec::new();
        }
        self.found.window = None;
        if self.waiting.is_some() {
            // The step goes on from its place.
            return Vec::new();
        }
        self.settle_gone(hit)
    }

    /// Whether a step is waiting for a page before it can land. Until it
    /// lands the current hit is the place it goes from, standing or not.
    pub fn stepping(&self) -> bool {
        matches!(self.waiting, Some(Choice::Step(_)))
            || self
                .pending
                .iter()
                .any(|pending| matches!(pending.op, Op::Step(_)))
    }

    /// Whether the current hit is being chosen or checked already.
    fn choosing(&self) -> bool {
        self.waiting.is_some()
            || self.pending.iter().any(|pending| pending.op.chooses())
    }

    /// Whether the counts that lead from one band to the next are still read:
    /// the zone's, those of lines that left it, or a bucket's counted again.
    fn counting(&self) -> bool {
        self.pending.iter().any(|pending| {
            matches!(pending.op, Op::Fold { .. } | Op::Count)
                || matches!(pending.page.band, Band::Zone { .. })
        })
    }

    /// Whether any hit is counted in `bucket`, in the summary shown or in the
    /// one read to take its place.
    fn counts(&self, bucket: u64) -> bool {
        let aside = self.pass.as_ref().and_then(|pass| pass.aside.as_ref());
        self.found.past.count(bucket) > 0
            || aside.is_some_and(|aside| aside.buckets.count(bucket) > 0)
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
                scanning: self.recounting || self.pass.as_ref().is_some_and(|pass| pass.first),
                incomplete: self.missed.is_some() || self.zone_missed || self.lost,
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
            stop: None,
            loaded: None,
            refused: None,
        });
        Some(page)
    }

    /// Whether the person waits for a page: the hit to be shown is not chosen
    /// yet.
    pub fn awaited(&self) -> bool {
        self.stepping()
            || matches!(self.waiting, Some(Choice::Newest { reveal: true }))
            || self.pending.iter().any(|pending| match pending.op {
                Op::Select { reveal } => reveal,
                Op::Zone => pending.page.select == Select::Newest && !self.revealed,
                _ => false,
            })
    }

    /// The record whose lines `page` passes over.
    pub fn refused(&self, page: &Page) -> Option<Reserve> {
        self.pending
            .iter()
            .find(|pending| pending.is(page))
            .and_then(|pending| pending.refused)
    }

    /// `page` stopped before its answer; none when it is not waited for. With
    /// it the pages to read on now.
    pub fn page_stopped(&self, page: &Page, stop: PageStop) -> Option<(Finding, Vec<Page>)> {
        let mut next = self.clone();
        let pending = next.pending.iter_mut().find(|pending| pending.is(page))?;
        let loaded = pending.loaded.take();
        if let PageStop::Record { need, from } = stop {
            if loaded == Some((need.reserve, from)) {
                pending.refused = Some(need.reserve);
                pending.stop = None;
                return Some((next, vec![page.clone()]));
            }
        }
        pending.stop = Some(stop);
        Some((next, Vec::new()))
    }

    /// `page`, which had read enough at once, is read on.
    pub fn page_on(&self, page: &Page) -> Option<(Finding, Vec<Page>)> {
        let mut next = self.clone();
        let pending = next
            .pending
            .iter_mut()
            .find(|pending| pending.is(page) && pending.stop == Some(PageStop::More))?;
        pending.stop = None;
        Some((next, vec![page.clone()]))
    }

    /// The record its pages wait for by `request` is `loaded`, or cannot be
    /// read: all those that wait for it are read on.
    pub fn page_recorded(&self, request: RequestId, loaded: bool) -> Option<(Finding, Vec<Page>)> {
        let (asked, need) = self.page_read?;
        if asked != request {
            return None;
        }
        let mut next = self.clone();
        next.page_read = None;
        let mut pages = Vec::new();
        for pending in &mut next.pending {
            let Some(PageStop::Record { need: own, from }) = pending.stop else {
                continue;
            };
            if own.reserve != need.reserve {
                continue;
            }
            pending.stop = None;
            if loaded {
                pending.loaded = Some((own.reserve, from));
            } else {
                pending.refused = Some(own.reserve);
            }
            pages.push(pending.page.clone());
        }
        Some((next, pages))
    }

    /// Asks by `request` for the record a page waits for, unless one that a
    /// page still waits for is asked for already: a page that chooses the
    /// current hit goes first. Whether it asked.
    pub fn ask_page_record(&mut self, request: RequestId) -> bool {
        let wait = |pending: &Pending| match pending.stop {
            Some(PageStop::Record { need, .. }) => Some(need),
            _ => None,
        };
        if let Some((_, asked)) = self.page_read {
            if self
                .pending
                .iter()
                .filter_map(wait)
                .any(|need| need.reserve == asked.reserve)
            {
                return false;
            }
        }
        let first = |chooses: bool| {
            self.pending
                .iter()
                .filter(|pending| pending.op.chooses() == chooses)
                .find_map(wait)
        };
        self.page_read = first(true).or_else(|| first(false)).map(|need| (request, need));
        self.page_read.is_some()
    }

    /// The record its pages wait for, and the request it was asked by.
    pub fn page_read(&self) -> Option<(RequestId, Need)> {
        self.page_read
    }

    /// The pages it still waits for, if what was read for the others is of no
    /// use once it stands as `now`: one that stopped is waited for no more,
    /// or it is over.
    pub fn pages_left(&self, now: Option<&Finding>) -> Option<Vec<Page>> {
        let same = now.filter(|now| now.attempt == self.attempt);
        let dropped = match same {
            Some(now) => self.pending.iter().any(|pending| {
                pending.stop.is_some()
                    && !now
                        .pending
                        .iter()
                        .any(|left| left.page.reads_as(&pending.page))
            }),
            None => matches!(self.needle, Some(Ok(_))),
        };
        dropped.then(|| {
            same.into_iter()
                .flat_map(|now| &now.pending)
                .map(|pending| pending.page.clone())
                .collect()
        })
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

    /// Keeps that a page counted its buckets without `line` and maybe older
    /// ones; in the summary read to take the shown one's place too, when
    /// `aside`.
    fn lacks(&mut self, line: LineNo, aside: bool) {
        if line < self.first {
            return;
        }
        self.missed = self.missed.max(Some(line));
        if let Some(aside) = self
            .pass
            .as_mut()
            .and_then(|pass| pass.aside.as_mut())
            .filter(|_| aside)
        {
            aside.missed = aside.missed.max(Some(line));
        }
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

    /// Counts buckets `from..to` into the past summary, those of them still
    /// held below the edge.
    fn ask_fold(&mut self, from: u64, to: u64, fills_aside: bool) -> Option<Page> {
        let from = from.max(bucket_of(self.first));
        let to = to.min(bucket_of(self.found.edge));
        if from >= to {
            return None;
        }
        self.ask_page(
            Band::Range {
                from: LineNo(from * BUCKET),
                to: LineNo(to * BUCKET - 1),
            },
            Select::Count,
            Op::Fold {
                from,
                to,
                fills_aside,
            },
        )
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
                pages = next.settle_after_counts(false);
            }
            next.revealed = true;
        } else if next.found.current.is_some() {
            next.found.refresh_newer();
        }
        Some(Change {
            finding: next,
            reveal: None,
            pages,
        })
    }

    fn choose_newest(&mut self, reveal: bool) -> Vec<Page> {
        if self.counting() {
            self.waiting = Some(Choice::Newest { reveal });
            return Vec::new();
        }
        let band = if self.found.zone_total > 0 {
            Band::Zone { from: self.found.edge }
        } else if let Some(bucket) = self.found.past.newest_nonempty() {
            Band::Bucket(bucket)
        } else {
            return Vec::new();
        };
        self.ask_page(band, Select::Newest, Op::Select { reveal })
            .into_iter()
            .collect()
    }

    /// Goes on with `choice`, as far as what is read allows.
    fn choose(&mut self, choice: Choice) -> (Option<Hit>, Vec<Page>) {
        match (choice, self.found.current) {
            (Choice::Step(toward), _) => self.step_on(toward),
            // Chosen meanwhile: what is left is to show it.
            (Choice::Newest { reveal }, Some(current)) => {
                (Some(current).filter(|_| reveal), Vec::new())
            }
            (Choice::Newest { reveal }, None) => (None, self.choose_newest(reveal)),
            (Choice::Gone(gone), _) => (None, self.settle_gone(gone)),
        }
    }

    /// Once the counts are read: the current hit kept if it stands, replaced
    /// if not, and with none, the newest chosen, shown when `reveal` or when
    /// the search showed none yet.
    fn settle_after_counts(&mut self, reveal: bool) -> Vec<Page> {
        if self.found.has_current() {
            self.found.refresh_newer();
            return Vec::new();
        }
        if self.choosing() {
            return Vec::new();
        }
        if let Some(current) = self.found.current {
            self.found.clear_current();
            return self.settle_gone(current);
        }
        if self.pass.is_some() {
            return Vec::new();
        }
        let pages = self.choose_newest(reveal || !self.revealed);
        if pages.is_empty() && self.waiting.is_none() {
            self.revealed = true;
        }
        pages
    }

    /// Makes `gone` current again if it stands, else the next newer hit, else
    /// the newest.
    fn settle_gone(&mut self, gone: Hit) -> Vec<Page> {
        match self.found.band_of(gone.line) {
            Band::Bucket(bucket) if !self.found.past.in_range(bucket) => {
                self.settle_past_bucket(bucket, gone)
            }
            band => self.ask_validate(band, gone).into_iter().collect(),
        }
    }

    /// [`settle_gone`](Self::settle_gone), with nothing newer in `bucket`.
    fn settle_past_bucket(&mut self, bucket: u64, gone: Hit) -> Vec<Page> {
        if self.counting() {
            self.waiting = Some(Choice::Gone(gone));
            return Vec::new();
        }
        let band = if let Some(next) = self.found.past.nonempty_after(bucket) {
            Band::Bucket(next)
        } else if self.found.zone_total > 0 {
            Band::Zone { from: self.found.edge }
        } else {
            return self.choose_newest(false);
        };
        self.ask_validate(band, gone).into_iter().collect()
    }

    pub fn page_scanned(&self, page: &Page, scanned: &PageScanned) -> Option<Change> {
        if page.search != self.attempt {
            return None;
        }
        let index = self.pending.iter().position(|pending| pending.is(page))?;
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
                next.zone_missed = scanned.missed.is_some();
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
                    // Counted here, the lines passed over too: the pass would
                    // count the others twice.
                    Self::mark_exact(&mut next, bucket);
                    if let Some(line) = scanned.missed {
                        next.lacks(line, true);
                    }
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
                if let Some(line) = scanned.missed {
                    next.lacks(line, fills_aside);
                }
                if next.found.current.is_some() {
                    next.found.refresh_newer();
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
                } else {
                    // Not the current one if the search went back meanwhile.
                    let from = match select {
                        Select::Before(hit) | Select::After(hit) => Some(hit),
                        _ => next.past_failed().or(next.found.current),
                    };
                    if let Some(from) = from {
                        let (r, p) = next.step_exit(toward, from);
                        reveal = r;
                        pages = p;
                    } else {
                        pages = next.choose_newest(true);
                    }
                }
            }
            Op::Validate => {
                let (r, p) = next.apply_validate(band, page, scanned);
                reveal = r;
                pages = p;
            }
        }
        if !next.counting() {
            if let Some(choice) = next.waiting.take() {
                let (r, p) = next.choose(choice);
                reveal = r.or(reveal);
                pages.extend(p);
            }
        }
        Some(Change::to(next, reveal, pages))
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
        (None, self.settle_after_counts(reveal_it))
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
        if self.found.current.is_some_and(|current| current != anchor) {
            // Another hit was chosen meanwhile: the page counts only.
            self.found.refresh_newer();
            return (None, Vec::new());
        }
        if scanned.contains(anchor) {
            let window = scanned.window(band);
            self.found.set_current_window(anchor, window);
            self.found.refresh_newer();
            return (None, Vec::new());
        }
        if self.stepping() {
            // The step goes on from its place, and chooses what takes it.
            self.found.window = None;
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
                (None, self.choose_newest(false))
            }
            Band::Bucket(bucket) => (None, self.settle_past_bucket(bucket, anchor)),
            Band::Range { .. } => (None, Vec::new()),
        }
    }

    fn ask_step_page(&mut self, toward: Toward, current: Hit) -> (Option<Hit>, Vec<Page>) {
        let select = match toward {
            Toward::Older => Select::Before(current),
            Toward::Newer => Select::After(current),
        };
        let page = self.ask_page(
            self.found.band_of(current.line),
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

    /// The step from `current` into the next band, with no hit further on in
    /// its own.
    fn step_exit(&mut self, toward: Toward, current: Hit) -> (Option<Hit>, Vec<Page>) {
        if self.counting() {
            self.waiting = Some(Choice::Step(toward));
            return (None, Vec::new());
        }
        if self.found.count() == 0 {
            self.found.clear_current();
            return (None, Vec::new());
        }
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

    /// One hit on: from the one that failed twice, else from the current one —
    /// which is shown first if none was yet — else to the newest, or to the
    /// first its Find's reading comes to while it has found none.
    fn step_on(&mut self, toward: Toward) -> (Option<Hit>, Vec<Page>) {
        if let Some(past) = self.past_failed() {
            return self.step_after_window(toward, past);
        }
        match self.found.current {
            Some(current) if self.unshown && self.found.has_current() => {
                (Some(current), Vec::new())
            }
            Some(current) => self.step_after_window(toward, current),
            None => {
                let pages = self.choose_newest(true);
                let found = !pages.is_empty() || self.waiting.is_some();
                if !found && self.pass.as_ref().is_some_and(|pass| pass.first) {
                    self.revealed = false;
                }
                (None, pages)
            }
        }
    }

    /// The step from `current`, on the window kept if it holds it.
    fn step_after_window(&mut self, toward: Toward, current: Hit) -> (Option<Hit>, Vec<Page>) {
        let band = self.found.band_of(current.line);
        let Some(window) = self.found.window.as_ref().filter(|w| w.band == band).cloned() else {
            return self.ask_step_page(toward, current);
        };
        let Ok(index) = window.hits.binary_search(&current) else {
            return self.ask_step_page(toward, current);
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
                    return self.ask_step_page(Toward::Older, current);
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
                    return self.ask_step_page(Toward::Newer, current);
                }
                self.step_exit(Toward::Newer, current)
            }
        }
    }

    pub fn step(&self, toward: Toward) -> Change {
        let mut next = self.clone();
        let last = next.toward.replace(toward);
        if last.is_some_and(|last| last != toward) {
            next.failed = None;
        }
        if let Some(current) = next.found.current.filter(|_| !next.found.has_current()) {
            next.found.clear_current();
            let pages = next.settle_gone(current);
            return Change {
                finding: next,
                reveal: None,
                pages,
            };
        }
        let (reveal, pages) = next.step_on(toward);
        Change::to(next, reveal, pages)
    }

    /// The screen changed, and holds `history` now. The pages below the edge
    /// are still waited for, those that lost lines too: the answer leaves
    /// these out. The zone's go on under a new attempt, as an answer from
    /// before the change comes late. What the others were asked for is asked
    /// again: the ranges folded as far as they are held, and the current
    /// hit's choice begun anew. After a wipe no page goes on.
    ///
    /// `shifts` are the text that took other numbers before that: the hits it
    /// keeps go along, and the buckets from the oldest line of it on are
    /// counted anew, a page over them being of no use.
    pub fn moved(&self, history: History, shifts: &[Shift], attempt: Attempt) -> Change {
        let mut next = self.clone();
        let shifted = shifts.iter().map(|shift| bucket_of(shift.oldest())).min();
        let stale = |band: Band| {
            let newest = band.upper().map(bucket_of);
            shifted.is_some_and(|from| newest.is_none_or(|newest| newest >= from))
        };
        next.found.current = next.found.current.map(|hit| hit.carried(shifts));
        next.found.window = next.found.window.filter(|window| !stale(window.band));
        next.failed = next.failed.map(|failed| failed.carried(shifts));
        next.recounting |= shifted.is_some();
        let old_edge = next.found.edge;
        let new_edge = bucket_base(history.live);
        let old_first = next.first;
        next.lost = history.lost;
        next.live = history.live;
        next.first = history.first;
        next.found.edge = new_edge;
        let mut pages = Vec::new();
        let mut moved_to_past = None;
        let need_zone = matches!(next.needle, Some(Ok(_)));
        let wiped = history.wipes > self.wipes;
        let trimmed = history.first > old_first;
        let cut = !history.first.0.is_multiple_of(BUCKET);
        let first_bucket = bucket_of(history.first);
        let below = |bucket: u64| bucket >= first_bucket && bucket < bucket_of(new_edge);
        let mut again = next.waiting.take();
        for mut pending in std::mem::take(&mut next.pending) {
            let stands = !wiped
                && !stale(pending.page.band)
                && match pending.page.band {
                    Band::Zone { from } => from == new_edge,
                    Band::Bucket(bucket) => below(bucket),
                    Band::Range { to, .. } => below(bucket_of(to)),
                };
            if stands {
                let zone = matches!(pending.page.band, Band::Zone { .. });
                if zone {
                    pending.page.attempt = next.next_attempt();
                }
                let goes_on = match pending.stop {
                    Some(PageStop::Record { .. }) => false,
                    // The frame is ready now.
                    Some(PageStop::Frame) => true,
                    // The zone's was never read, or goes on under its new
                    // attempt; another is read on already.
                    Some(PageStop::More) | None => zone,
                };
                if goes_on {
                    pending.stop = None;
                    pages.push(pending.page.clone());
                }
                next.pending.push(pending);
                continue;
            }
            match pending.op {
                Op::Step(toward) => again = Some(Choice::Step(toward)),
                Op::Select { reveal } => again = Some(Choice::Newest { reveal }),
                Op::Validate => {
                    if let (None, Select::AtOrAfter(hit)) = (again, pending.page.select) {
                        again = Some(Choice::Gone(hit));
                    }
                }
                Op::Fold {
                    from,
                    to,
                    fills_aside,
                } if !wiped => pages.extend(next.ask_fold(from, to, fills_aside)),
                // Asked anew below, where they are still needed.
                Op::Zone | Op::Count | Op::Fold { .. } => {}
            }
        }
        if let Some(Choice::Gone(hit)) = &mut again {
            *hit = hit.carried(shifts);
        }
        let held = |line: &LineNo| *line >= history.first;
        next.missed = next.missed.filter(held);
        next.failed = next.failed.filter(|failed| {
            !wiped && failed.past.is_none_or(|past| held(&past.line))
        });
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
            pages.extend(next.ask_fold(fold_from, fold_to, !wiped));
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

        if trimmed {
            Arc::make_mut(&mut next.found.past).trim_before_bucket(first_bucket);
            if let Some(aside) = next.pass.as_mut().and_then(|pass| pass.aside.as_mut()) {
                aside.buckets.trim_before_bucket(first_bucket);
            }
            if let Some(current) = next.found.current.filter(|hit| !held(&hit.line)) {
                if next.stepping() || matches!(again, Some(Choice::Step(_))) {
                    next.found.window = None;
                } else {
                    next.found.clear_current();
                    if again.is_none() {
                        again = Some(Choice::Gone(current));
                    }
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

        let mut reveal = None;
        if need_zone {
            // The zone is read again, unless a page that goes on does it.
            let zone = Band::Zone { from: new_edge };
            let asked: Vec<Select> = next
                .pending
                .iter()
                .filter(|pending| pending.page.band == zone)
                .map(|pending| pending.page.select)
                .collect();
            pages.extend(match next.found.current {
                Some(current) if current.line >= new_edge => next.ask_validate(zone, current),
                None if again.is_none() && !next.choosing() => (!asked.contains(&Select::Newest))
                    .then(|| next.ask_page(zone, Select::Newest, Op::Zone))
                    .flatten(),
                _ if asked.is_empty() => next.ask_page(zone, Select::Count, Op::Zone),
                _ => None,
            });
            if let Some(current) = moved_to_past.filter(|hit| held(&hit.line)) {
                pages.extend(next.ask_validate(Band::Bucket(bucket_of(current.line)), current));
            }
            if let Some(choice) = again {
                if matches!(choice, Choice::Step(_))
                    && (wiped || next.found.current.is_some_and(|hit| hit.line >= new_edge))
                {
                    // Its lines may read otherwise now.
                    next.found.window = None;
                }
                let (r, p) = next.choose(choice);
                reveal = r;
                pages.extend(p);
            }
            // The bucket that lost lines is counted again, and those whose lines
            // took other numbers; the current hit in one stands on that page.
            // What was in the zone before is folded above.
            let shifted = shifted.map_or(0..0, |from| {
                from.max(first_bucket)..bucket_of(old_edge.min(new_edge))
            });
            let lost =
                Some(first_bucket).filter(|bucket| trimmed && cut && !shifted.contains(bucket));
            for bucket in lost.into_iter().chain(shifted) {
                if !next.found.past.in_range(bucket) {
                    continue;
                }
                let band = Band::Bucket(bucket);
                let asked = next.pending.iter().any(|pending| pending.page.band == band);
                pages.extend(match next.found.current {
                    Some(current) if bucket_of(current.line) == bucket => {
                        next.ask_validate(band, current)
                    }
                    _ if asked => None,
                    // No hit left with the lines, and those not read yet are
                    // still to be counted.
                    _ if lost == Some(bucket) && !next.counts(bucket) => None,
                    _ => next.ask_page(band, Select::Count, Op::Count),
                });
            }
        }
        if next.found.current.is_some() && next.found.has_current() {
            next.found.refresh_newer();
        }
        Change::to(next, reveal, pages)
    }
}
