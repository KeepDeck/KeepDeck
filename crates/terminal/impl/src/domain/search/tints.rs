//! A search's hits on the history's part of a frame, found as its rows are
//! read. The lines of the history stay as they are, so what was searched is
//! not searched again: not across the waits for records not in memory, nor
//! by the next frame that shows the same lines. A line is searched whole,
//! however little of it shows, and only the hits that reach what shows are
//! kept.

use std::ops::Range;

use keepdeck_vt::{LineNo, Need, Toward, VtEmulator};

use super::scan::past;
use super::{Hit, Needle};
use crate::domain::frame::TextPoint;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Tints {
    needle: Needle,
    /// What is searched so far: to the end of a row, or to the start of the
    /// next line where that row ends its own.
    text: Range<TextPoint>,
    hits: Vec<Hit>,
    /// Lines of it were passed over, as their record cannot be read.
    lacks: bool,
}

impl Tints {
    /// Nothing searched yet of a text that starts at `from`.
    pub(crate) fn new(needle: Needle, from: TextPoint) -> Tints {
        Tints {
            needle,
            text: from..from,
            hits: Vec::new(),
            lacks: false,
        }
    }

    /// Where its text starts.
    pub(crate) fn start(&self) -> TextPoint {
        self.text.start
    }

    pub(crate) fn lacks(&self) -> bool {
        self.lacks
    }

    /// Its hits, in order, those of each line whole.
    pub(crate) fn hits(&self) -> &[Hit] {
        &self.hits
    }

    /// Whether a search for `needle` of a text that starts at `from` can go
    /// on with it.
    pub(crate) fn leads(&self, needle: &Needle, from: TextPoint) -> bool {
        self.needle == *needle && self.text.start <= from && from <= self.text.end
    }

    /// Whether all of `text` is searched for `needle`.
    pub(crate) fn covers(&self, needle: &Needle, text: &Range<TextPoint>) -> bool {
        self.leads(needle, text.start) && text.end <= self.text.end
    }

    /// Searches on to `end`, or to a line whose record is not in memory: told
    /// then, unless it `passes` over the record's lines.
    pub(crate) fn search(
        &mut self,
        screen: &mut VtEmulator,
        end: TextPoint,
        passes: impl Fn(&Need) -> bool,
    ) -> Result<(), Need> {
        if end <= self.text.end {
            return Ok(());
        }
        // More shows of the line searched last, if it did not show to its
        // end: other hits of it may.
        let mut next = self.text.end.line;
        self.hits.retain(|hit| hit.line < next);
        let text = self.text.start..end;
        while let Some((need, from)) = self.needle.hits(screen, next, &text, &mut self.hits) {
            if !passes(&need) {
                let searched = TextPoint { line: from, col: 0 };
                self.text.end = searched.max(self.text.start);
                return Err(need);
            }
            self.lacks = true;
            match past(&screen.view(), need.reserve, from, Toward::Newer) {
                Some(line) => next = line,
                None => break,
            }
        }
        self.text.end = end;
        Ok(())
    }

    /// Keeps what reaches `text` alone.
    pub(crate) fn cut(&mut self, text: &Range<TextPoint>) {
        self.hits.retain(|hit| hit.crosses(text));
        self.text = text.start..self.text.end.min(text.end);
    }
}

/// `text` without the lines before `live`, the first of the screen's, which
/// may be written over; none when nothing is left.
pub(crate) fn live_text(text: Range<TextPoint>, live: LineNo) -> Option<Range<TextPoint>> {
    let text = text.start.max(TextPoint { line: live, col: 0 })..text.end;
    (!text.is_empty()).then_some(text)
}

#[cfg(test)]
impl super::Found {
    /// The hits that reach `text`, the visible part of its lines, each
    /// whole, on a screen with every record in memory.
    pub fn shown(&self, screen: &mut VtEmulator, text: Range<TextPoint>) -> Vec<Hit> {
        let mut hits = Vec::new();
        if let Some(needle) = self.needle() {
            let missing = needle.hits(screen, text.start.line, &text, &mut hits);
            assert_eq!(missing, None);
        }
        hits
    }
}
