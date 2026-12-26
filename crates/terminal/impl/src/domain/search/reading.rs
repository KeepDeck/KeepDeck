//! How a page is read: from its oldest line on, each line once, across the
//! waits for records not in memory. A reading that stopped is kept
//! ([`Readings`]) and goes on from its first line not read yet.
//!
//! What is kept holds lines of the history only. Those stay as they are until
//! they are evicted, so output in the meantime takes nothing of it: the lines
//! evicted are left out of the answer, and the screen's lines, which may be
//! written over, are read last and in one go, by the answer itself. A wipe
//! begins a reading anew. So does a resize, which may give lines other
//! numbers: whoever keeps the readings drops them then ([`Readings::clear`]).

use std::collections::VecDeque;
use std::ops::ControlFlow;

use keepdeck_vt::{Cluster, LineNo, LineText, Need, Reserve, ScanStop, Toward, VtEmulator};

use super::page::{bucket_of, Band, Page, PageScanned, Select, WINDOW};
use super::scan::{past, Budget};
use super::{Cursor, Hit};

/// Why a page is not answered yet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PageStop {
    /// Line `from`, the first not read, waits for this record.
    Record { need: Need, from: LineNo },
    /// What is left waits for a frame that is ready.
    Frame,
    /// It has read enough at once.
    More,
}

#[derive(Clone, Debug)]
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

    fn ring_push(&mut self, hit: Hit) {
        if self.ring.len() == WINDOW {
            self.ring.pop_front();
        }
        self.ring.push_back(hit);
    }

    fn push(&mut self, hit: Hit) {
        self.total = self.total.saturating_add(1);
        match self.select {
            Select::Count => {}
            Select::Newest => self.ring_push(hit),
            Select::Oldest => {
                if self.chosen.len() < WINDOW {
                    self.chosen.push(hit);
                }
            }
            Select::Before(anchor) => {
                if hit < anchor {
                    self.count = self.count.saturating_add(1);
                    self.ring_push(hit);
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
                self.ring_push(hit);
            }
        }
    }

    /// Commit only the hits collected on the unfinished line. Both windows
    /// obey the same selection, keeping the oldest chosen and newest ring.
    fn append(&mut self, line: Self) {
        self.total = self.total.saturating_add(line.total);
        self.count = self.count.saturating_add(line.count);
        self.saw_ge |= line.saw_ge;
        self.chosen.extend(line.chosen.into_iter().take(WINDOW - self.chosen.len()));
        for hit in line.ring {
            self.ring_push(hit);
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

/// A page's reading as far as it got.
#[derive(Clone, Debug)]
struct Reading {
    page: Page,
    /// The first line not read yet.
    next: LineNo,
    /// The wipes of the screen it reads.
    wipes: u64,
    selection: Selection,
    // Keep an unfinished line separate until it is complete. It may be
    // evicted or refused between turns, taking its tentative hits with it.
    partial: Option<(Cursor, Selection)>,
    /// How many hits each line read has, for those with some, in order.
    lines: Vec<(LineNo, u32)>,
    /// The newest line passed over, as its record cannot be read.
    missed: Option<LineNo>,
    /// It was answered, and is kept for the next page that reads the same.
    answered: bool,
}

/// What going on with a reading comes to.
enum Progress {
    /// The answer, and what of the reading the next page like it starts from.
    Answered(PageScanned, Option<Reading>),
    Stopped(Reading, PageStop),
}

impl Reading {
    fn new(page: Page, wipes: u64) -> Reading {
        Reading {
            next: page.band().lower(),
            selection: Selection::new(page.select()),
            partial: None,
            page,
            wipes,
            lines: Vec::new(),
            missed: None,
            answered: false,
        }
    }

    fn visit(
        &mut self,
        line: LineNo,
        text: &LineText<'_>,
        clusters: &mut Vec<Cluster>,
        history: bool,
    ) -> Option<usize> {
        // At most L positions can retry at most L bytes each. Short lines
        // never yield, so the common path needs no copy of the selection.
        let len = text.text().len();
        let bounded = history && self.page.needle.options.regex
            && len.saturating_mul(len) >= super::scan::CHUNK_TEXT;
        let mut pending = self.partial.take().filter(|(cursor, _)| cursor.line == line);
        if bounded && pending.is_none() {
            pending = Some((Cursor::new(line), Selection::new(self.selection.select)));
        }
        let (cursor, selection) = match &mut pending {
            Some((cursor, selection)) => (*cursor, selection),
            None => (Cursor::new(line), &mut self.selection),
        };
        let (cost, found, more) = self.page.needle.walk_from(
            cursor, text, clusters, bounded, |hit| selection.push(hit),
        );
        if let Some((_, selection)) = pending {
            if let Some(cursor) = more {
                self.partial = Some((cursor, selection));
                self.next = line;
                return None;
            }
            self.selection.append(selection);
        }
        if found > 0 {
            self.lines.push((line, found));
        }
        self.next = LineNo(line.0.saturating_add(1));
        Some(cost)
    }

    /// Reads on until the page is answered, or stops. The lines of `refused`
    /// are passed over. Nothing of an unfinished frame is read: while it is
    /// not `ready`, the history is read on, and no answer given.
    fn go_on(
        mut self,
        screen: &mut VtEmulator,
        refused: Option<Reserve>,
        ready: bool,
    ) -> Progress {
        let wipes = screen.wipes();
        if self.wipes != wipes {
            self = Reading::new(self.page, wipes);
        }
        if screen.has_pending_frame() {
            return Progress::Stopped(self, PageStop::Frame);
        }
        let upper = self.page.band().upper();
        let over = |line: LineNo| upper.is_some_and(|upper| line > upper);
        let live = screen.view().live();
        let mut clusters = Vec::new();
        let mut budget = Budget::default();
        while self.next < live && !over(self.next) {
            let mut at = None;
            let end = screen.try_scan(self.next, Toward::Newer, |line, text| {
                if line >= live || over(line) || budget.spent() {
                    at = Some(line);
                    return ControlFlow::Break(());
                }
                let Some(cost) = self.visit(line, text, &mut clusters, true) else {
                    at = Some(line);
                    return ControlFlow::Break(());
                };
                budget.spend(text.text().len(), cost);
                ControlFlow::Continue(())
            });
            match end {
                ControlFlow::Continue(()) => break,
                ControlFlow::Break(ScanStop::Visitor) => {
                    let Some(line) = at else { break };
                    if line < live && !over(line) {
                        return Progress::Stopped(self, PageStop::More);
                    }
                    self.next = line;
                }
                ControlFlow::Break(ScanStop::Need { from, .. }) if over(from) => break,
                ControlFlow::Break(ScanStop::Need { need, from, .. }) => {
                    self.next = from;
                    if refused != Some(need.reserve) {
                        return Progress::Stopped(self, PageStop::Record { need, from });
                    }
                    self.partial = None;
                    self.missed = Some(from);
                    let Some(line) = past(&screen.view(), need.reserve, from, Toward::Newer)
                    else {
                        break;
                    };
                    self.next = line;
                }
            }
        }
        if !ready {
            return Progress::Stopped(self, PageStop::Frame);
        }
        self.partial = None;
        let first = screen.view().first();
        // Asked again as output comes in: the zone, and the bucket that
        // loses its lines.
        let again = match self.page.band() {
            Band::Zone { .. } => true,
            Band::Bucket(bucket) => bucket == bucket_of(first),
            Band::Range { .. } => false,
        };
        let kept = again.then(|| Reading {
            answered: true,
            ..self.clone()
        });
        if !over(self.next) {
            // The screen's lines are always in memory.
            let _ = screen.try_scan(self.next, Toward::Newer, |line, text| {
                if over(line) {
                    return ControlFlow::Break(());
                }
                self.visit(line, text, &mut clusters, false);
                ControlFlow::Continue(())
            });
        }
        let page = self.page.clone();
        match self.answer(first) {
            Some(scanned) => Progress::Answered(scanned, kept),
            None => Reading::new(page, wipes).go_on(screen, refused, ready),
        }
    }

    /// What it found, on the lines from `first` on, the oldest still held;
    /// none when the hits it kept have all left and others have not.
    fn answer(self, first: LineNo) -> Option<PageScanned> {
        let mut removed = 0_u64;
        let mut buckets: Vec<(u64, u32)> = Vec::new();
        for &(line, found) in &self.lines {
            if line < first {
                removed += u64::from(found);
                continue;
            }
            let bucket = bucket_of(line);
            match buckets.last_mut() {
                Some((at, count)) if *at == bucket => *count = count.saturating_add(found),
                _ => buckets.push((bucket, found)),
            }
        }
        let (total, mut hits, skip, fallback) = self.selection.finish();
        // The lines read were read in order: those that left are its oldest.
        let left = removed.saturating_sub(skip).min(hits.len() as u64) as usize;
        if left > 0 && left == hits.len() && total > removed {
            return None;
        }
        hits.drain(..left);
        Some(PageScanned {
            total: total.saturating_sub(removed),
            skip: skip.saturating_sub(removed),
            hits,
            fallback,
            buckets,
            missed: self.missed.filter(|line| *line >= first),
        })
    }
}

/// The readings of a view's pages that are not over, and the last answered of
/// the zone and of the oldest bucket: each change of the screen asks for
/// those again, and only what is new of them is read.
#[derive(Debug, Default)]
pub struct Readings(Vec<Reading>);

impl Readings {
    /// Reads `page`, from where its reading stopped if it did, until it is
    /// answered or stops again ([`PageStop`]).
    pub fn read(
        &mut self,
        page: &Page,
        refused: Option<Reserve>,
        ready: bool,
        screen: &mut VtEmulator,
    ) -> Result<PageScanned, PageStop> {
        let held = self.0.iter().position(|held| held.page.reads_as(page));
        let reading = match held {
            Some(at) => Reading {
                answered: false,
                ..self.0.swap_remove(at)
            },
            None => Reading::new(page.clone(), screen.wipes()),
        };
        match reading.go_on(screen, refused, ready) {
            Progress::Answered(scanned, kept) => {
                if let Some(kept) = kept {
                    let zone = |reading: &Reading| matches!(reading.page.band(), Band::Zone { .. });
                    self.0
                        .retain(|held| !held.answered || zone(held) != zone(&kept));
                    self.0.push(kept);
                }
                Ok(scanned)
            }
            Progress::Stopped(reading, stop) => {
                self.0.push(reading);
                Err(stop)
            }
        }
    }

    /// Drops all but the readings of `left`.
    pub fn keep(&mut self, left: &[Page]) {
        self.0
            .retain(|held| left.iter().any(|page| held.page.reads_as(page)));
    }

    /// Drops them all: the lines may have other numbers now.
    pub fn clear(&mut self) {
        self.0.clear();
    }
}

#[cfg(test)]
impl Page {
    /// Reads it whole from a screen with every record in memory.
    pub(crate) fn read(&self, screen: &mut VtEmulator) -> PageScanned {
        let mut readings = Readings::default();
        loop {
            match readings.read(self, None, true, screen) {
                Ok(scanned) => return scanned,
                Err(PageStop::More) => {}
                Err(stop) => panic!("a page that waits: {stop:?}"),
            }
        }
    }
}
