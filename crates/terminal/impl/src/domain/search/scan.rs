//! Scanning requests for a search: a chunk of the history read for per-line
//! counts, and the live zone read for positions (through a page).

use keepdeck_vt::{LineNo, VtEmulator};

use super::Needle;
use crate::domain::attempt::Attempt;

/// The lines a chunk of a pass reads at most.
pub const CHUNK: usize = 4096;

/// The bytes of text a chunk of a pass reads at most — 4096 lines of 128
/// columns — a match tried counting `TRY` bytes.
const CHUNK_TEXT: usize = 512 * 1024;

/// What a match tried costs a chunk, in bytes of text.
const TRY: usize = 16;

#[derive(Clone, Debug, PartialEq)]
pub struct Scanned {
    pub counts: Vec<(LineNo, u32)>,
    pub next: Option<LineNo>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Chunk {
    pub attempt: Attempt,
    pub needle: Needle,
    pub from: LineNo,
}

impl Chunk {
    pub fn read(&self, screen: &mut VtEmulator) -> Scanned {
        scan_counts(screen, &self.needle, self.from)
    }
}

pub(super) fn scan_counts(screen: &mut VtEmulator, needle: &Needle, from: LineNo) -> Scanned {
    let mut counts = Vec::new();
    let mut clusters = Vec::new();
    let (mut lines, mut text, mut stopped) = (0_usize, 0_usize, None);
    screen.scan(from, keepdeck_vt::Toward::Older, |line, read| {
        let (tried, found) = needle.count(line, read, &mut clusters);
        if found > 0 {
            counts.push((line, found));
        }
        lines += 1;
        text = text
            .saturating_add(read.text().len())
            .saturating_add(tried.saturating_mul(TRY));
        if lines < CHUNK && text < CHUNK_TEXT {
            std::ops::ControlFlow::Continue(())
        } else {
            stopped = Some(line);
            std::ops::ControlFlow::Break(())
        }
    });
    counts.sort_unstable_by_key(|(line, _)| *line);
    let next = stopped.and_then(|line| line.0.checked_sub(1)).map(LineNo);
    Scanned { counts, next }
}
