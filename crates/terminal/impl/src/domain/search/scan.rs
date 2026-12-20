//! Scanning requests for a search: a chunk of the history read for per-line
//! counts, and the live zone read for positions (through a page).

use std::ops::ControlFlow;

use keepdeck_vt::{LineNo, Need, RenderView, Reserve, ScanStop, Toward, VtEmulator};

use super::Needle;
use crate::domain::attempt::Attempt;

/// The lines a chunk of a pass reads at most.
pub const CHUNK: usize = 4096;

/// The bytes of text a chunk of a pass reads at most — 4096 lines of 128
/// columns — a match tried counting `TRY` bytes.
const CHUNK_TEXT: usize = 512 * 1024;

/// What a match tried costs a chunk, in bytes of text.
const TRY: usize = 16;

/// What a chunk found, and how the reading goes on from it.
#[derive(Clone, Debug, PartialEq)]
pub struct Scanned {
    /// How many hits each line read has, for those with some.
    pub counts: Vec<(LineNo, u32)>,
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
                next: Some(self.from),
                wait: Some(Wait::Frame),
                missed: None,
            };
        }
        let mut counts = Vec::new();
        let mut clusters = Vec::new();
        let (mut lines, mut text) = (0_usize, 0_usize);
        let (mut next, mut wait, mut missed) = (Some(self.from), None, None);
        while let Some(from) = next {
            let mut stopped = None;
            let end = screen.try_scan(from, Toward::Older, |line, read| {
                let (tried, found) = self.needle.count(line, read, &mut clusters);
                if found > 0 {
                    counts.push((line, found));
                }
                lines += 1;
                text = text
                    .saturating_add(read.text().len())
                    .saturating_add(tried.saturating_mul(TRY));
                if lines < CHUNK && text < CHUNK_TEXT {
                    ControlFlow::Continue(())
                } else {
                    stopped = Some(line);
                    ControlFlow::Break(())
                }
            });
            next = match end {
                ControlFlow::Continue(()) => None,
                ControlFlow::Break(ScanStop::Visitor) => stopped
                    .and_then(|line| line.0.checked_sub(1))
                    .map(LineNo),
                ControlFlow::Break(ScanStop::Need { need, from, .. }) => {
                    if self.refused == Some(need.reserve) {
                        missed = missed.max(Some(from));
                        past(&screen.view(), need.reserve, from)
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
            next,
            wait,
            missed,
        }
    }
}

/// The newest line older than `from`, a line of `record`, that does not wait
/// for that record too: lines printed again may stand between two parts of
/// it, and are read. A part holds no more lines than a block does.
fn past(view: &RenderView<'_>, record: Reserve, from: LineNo) -> Option<LineNo> {
    (view.first().0..from.0).rev().map(LineNo).find(|&line| {
        view.missing_ahead(line, Toward::Older, 0)
            .is_none_or(|need| need.reserve != record)
    })
}
