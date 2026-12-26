//! Scanning requests for a search: a chunk of the history read for per-line
//! counts; and how much a search reads at once, a chunk or a page.

use std::ops::ControlFlow;

use keepdeck_vt::{LineNo, Need, RenderView, Reserve, ScanStop, Toward, VtEmulator};

use super::{Cursor, Needle};
use crate::domain::attempt::Attempt;

/// The lines a search reads at once at most.
pub const CHUNK: usize = 4096;

/// The bytes of text a search reads at once at most — 4096 lines of 128
/// columns — a match tried counting `TRY` bytes.
pub(super) const CHUNK_TEXT: usize = 512 * 1024;

/// What a match tried costs, in bytes of text.
pub(super) const TRY: usize = 16;

/// What a chunk, or a page, has read at once so far.
#[derive(Debug, Default)]
pub(super) struct Budget {
    lines: usize,
    text: usize,
}

impl Budget {
    /// A line of `text` bytes was read, and finding its hits cost `cost` more
    /// ([`Needle::walk`]).
    pub(super) fn spend(&mut self, text: usize, cost: usize) {
        self.lines += 1;
        self.text = self.text.saturating_add(text).saturating_add(cost);
    }

    /// No line more is to be read at once.
    pub(super) fn spent(&self) -> bool {
        self.lines >= CHUNK || self.text >= CHUNK_TEXT
    }
}

/// What a chunk found, and how the reading goes on from it.
#[derive(Clone, Debug, PartialEq)]
pub struct Scanned {
    /// How many hits each line read has, for those with some.
    pub counts: Vec<(LineNo, u32)>,
    pub(crate) resume: Option<Cursor>,
    /// The newest line not read yet; none once all of them are.
    pub next: Option<LineNo>,
    /// What that line waits for.
    pub wait: Option<Wait>,
    /// The newest line passed over, as its record cannot be read.
    pub missed: Option<LineNo>,
}

/// What a reading waits for before it goes on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Wait {
    /// The record of its next line, not in memory.
    Record(Need),
    /// The close of the frame: the lines it set aside are not held.
    Frame,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Chunk {
    pub attempt: Attempt,
    pub needle: Needle,
    pub from: LineNo,
    pub(super) resume: Option<Cursor>,
    /// The record that could not be read: its lines are passed over.
    pub refused: Option<Reserve>,
}

impl Chunk {
    /// Reads its lines, none of them twice, until it has read enough, or
    /// comes to one it must wait for. Nothing of an unfinished frame is read.
    pub fn read(&self, screen: &mut VtEmulator) -> Scanned {
        if screen.has_pending_frame() {
            return Scanned {
                counts: Vec::new(),
                resume: self.resume,
                next: Some(self.from),
                wait: Some(Wait::Frame),
                missed: None,
            };
        }
        let mut counts = Vec::new();
        let mut resume = self.resume;
        let mut clusters = Vec::new();
        let mut budget = Budget::default();
        let (mut next, mut wait, mut missed) = (Some(self.from), None, None);
        while let Some(from) = next {
            let mut stopped = None;
            let end = screen.try_scan(from, Toward::Older, |line, read| {
                let cursor = resume.take()
                    .filter(|c| c.line == line)
                    .unwrap_or_else(|| Cursor::new(line));
                let (cost, found, more) = self.needle.walk_from(
                    cursor, read, &mut clusters, self.needle.options.regex, |_| {},
                );
                if more.is_some() {
                    resume = more;
                    stopped = Some(line);
                    return ControlFlow::Break(());
                }
                if found > 0 {
                    counts.push((line, found));
                }
                budget.spend(read.text().len(), cost);
                if budget.spent() {
                    stopped = Some(line);
                    ControlFlow::Break(())
                } else {
                    ControlFlow::Continue(())
                }
            });
            next = match end {
                ControlFlow::Continue(()) => None,
                ControlFlow::Break(ScanStop::Visitor) if resume.is_some() => stopped,
                ControlFlow::Break(ScanStop::Visitor) => stopped
                    .and_then(|line| line.0.checked_sub(1))
                    .map(LineNo),
                ControlFlow::Break(ScanStop::Need { need, from, .. }) => {
                    if self.refused == Some(need.reserve) {
                        missed = missed.max(Some(from));
                        past(&screen.view(), need.reserve, from, Toward::Older)
                    } else {
                        wait = Some(Wait::Record(need));
                        Some(from)
                    }
                }
            };
            if stopped.is_some() || wait.is_some() {
                break;
            }
        }
        counts.sort_unstable_by_key(|(line, _)| *line);
        Scanned {
            counts,
            resume: resume.filter(|c| Some(c.line) == next),
            next,
            wait,
            missed,
        }
    }
}

/// The nearest line past `from`, a line of `record`, `toward` older or newer
/// lines, that does not wait for that record too: lines printed again may
/// stand between two parts of it, and are read. A part holds no more lines
/// than a block does.
pub(super) fn past(
    view: &RenderView<'_>,
    record: Reserve,
    from: LineNo,
    toward: Toward,
) -> Option<LineNo> {
    let other = |line: &LineNo| {
        view.missing_ahead(*line, toward, 0)
            .is_none_or(|need| need.reserve != record)
    };
    match toward {
        Toward::Older => (view.first().0..from.0).rev().map(LineNo).find(other),
        // The screen's lines wait for no record.
        Toward::Newer => (from.0.saturating_add(1)..=view.live().0)
            .map(LineNo)
            .find(other),
    }
}
