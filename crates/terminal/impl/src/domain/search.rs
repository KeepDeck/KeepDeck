//! A search of a terminal's lines: what a match is, and a view's search —
//! its hits, the one it stands on, and how they keep as the lines change.
//!
//! - **The needle.** A query and its options ([`SearchOptions`]), all off
//!   by default: the query as a literal — escaped — matched by Unicode's
//!   simple case folding (Я/я, Ё/ё, Σ/σ), or as a regular expression.
//!   Unicode stays on: `\w`, `\b` and classes see Cyrillic and CJK. An
//!   empty query is no search; one the regex crate cannot build is refused
//!   with a code ([`Refusal`]).
//! - **A hit** is cells of one logical line ([`Hit`]): each line is matched
//!   alone, its whole wrap chain as one text, an empty cell a space and no
//!   blanks at its end — a match goes over a soft wrap, never over a line
//!   break. A match is a hit when it holds something, starts on a
//!   cluster's first byte and ends on one's last — a base without its mark,
//!   half a ZWJ sequence, is none — and, for a whole word, both its edges
//!   are a word's. A match that is no hit hides none after it: matching
//!   goes on from the next place past its start where one may start. Hits go
//!   left to right, none over another.
//! - **The summary.** History below the live bucket is kept as compact
//!   u32 counts, one per 64 logical line numbers; the live zone (the
//!   screen's lines plus the tail of its bucket) is exact. Exact positions
//!   for old lines live in one bounded page for the bucket the current hit
//!   stands in; navigation into another bucket asks for that bucket's page.
//!   Highlighting visible rows is computed from the needle when drawn.
//! - **The reading of the history** goes from its newest line to its oldest
//!   in chunks, each from where the one before stopped. A line whose record
//!   is not in memory waits for it, and while a frame is open nothing is
//!   read. The lines of a record that cannot be read are passed over, those
//!   between its parts are not; the count is told as incomplete for as long
//!   as any line it lacks is held, apart from whether the reading goes on,
//!   and once the history lost lines for want of room ([`History::lost`]),
//!   until it is wiped.
//! - **The pages** are read from their oldest line on, a portion at a time,
//!   each line once: a record that is not in memory is waited for, and the
//!   reading goes on from there ([`Readings`]). What is read of the history
//!   stands while output comes in; the screen's lines are read last, as the
//!   page is answered. A page that passed over a record that cannot be read
//!   says so, and the count is incomplete.
//! - **The current hit** is held as itself: output grows the count and
//!   leaves it where it is, and a resize that gives its line another number
//!   takes it along ([`Hit::carried`]). With hits and none current, the newest is; the
//!   first one the Find's own reading brings is revealed, unless the person
//!   went elsewhere before it came ([`Finding::leave`]). A step goes one
//!   hit older or newer, round both ends, asking only for the page a band
//!   needs. While the history is first read, it goes over no lines not read
//!   yet: it waits until its hit is known, and the steps asked meanwhile wait
//!   for it. Another Find ends the wait. A hit it cannot show leaves the
//!   search at the last one shown: the next step tries that hit again, and
//!   once it failed twice in a row, the steps the same way go on past it.

#[cfg(test)]
mod tests;

mod buckets;
mod finding;
mod page;
mod reading;
mod scan;
mod tints;
mod wire;

use std::borrow::Cow;
use std::ops::{ControlFlow, Range};
use std::sync::Arc;
use std::sync::LazyLock;

use keepdeck_vt::{Cluster, LineNo, LineText, Need, ScanStop, Shift, Toward, VtEmulator};
use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

pub use finding::{Change, Finding, Found};
#[cfg(test)]
pub(crate) use page::{Band, Select};
pub use page::{bucket_base, bucket_of, Page, PageScanned, BUCKET, WINDOW};
pub use reading::{PageStop, Readings};
use scan::TRY;
pub use scan::{Chunk, Scanned, Wait};
pub(crate) use tints::{live_text, Tints};
pub use wire::{Findings, History, Search};

use super::clipboard::{Clip, Refused};
use super::copies::rectangle;
use super::frame::{Highlight, HighlightKind, Shape, TextPoint};
use super::selection::{self, Selection, Unit};

/// The rows a revealed hit stands inside its view at least, from its
/// nearer edge.
pub const MARGIN: usize = 5;

/// The most a selection's text takes, in bytes of UTF-8, to be a query by
/// itself; one the person types has no such limit. Preliminary, until it is
/// measured what a query that long costs.
pub const OFFERED: u32 = 4096;

/// How a query is matched; all off by default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "terminal/")]
pub struct SearchOptions {
    /// Case counts; off, Unicode's simple case folding.
    pub match_case: bool,
    /// The query is a regular expression; off, a literal.
    pub regex: bool,
    /// A hit is a whole word: both its edges are a word's.
    pub whole_word: bool,
}

/// Why a query is no needle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "terminal/")]
pub enum Refusal {
    /// It is no regular expression the search reads.
    Syntax,
    /// Its compiled form would be too big.
    TooBig,
}

/// A query compiled to match lines: equal to another of the same query
/// and options, and a clone shares the compiled form.
#[derive(Clone, Debug)]
pub struct Needle {
    query: Arc<str>,
    options: SearchOptions,
    regex: Arc<Regex>,
    initial: Option<u8>,
}

impl PartialEq for Needle {
    fn eq(&self, other: &Self) -> bool {
        self.query == other.query && self.options == other.options
    }
}

impl Eq for Needle {}

/// Only immutable history can resume between turns. Keep the byte offset
/// in the original line so regex anchors and word boundaries stay valid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Cursor {
    line: LineNo,
    at: usize,
    hits: u32,
}

impl Cursor {
    fn new(line: LineNo) -> Self {
        Self { line, at: 0, hits: 0 }
    }
}

impl Needle {
    /// The needle of `query` with `options`: none for an empty query,
    /// refused when the regex crate cannot build it.
    pub fn new(query: &str, options: SearchOptions) -> Option<Result<Needle, Refusal>> {
        if query.is_empty() {
            return None;
        }
        let pattern = if options.regex {
            Cow::Borrowed(query)
        } else {
            Cow::Owned(regex::escape(query))
        };
        // Only a mandatory first literal can rule out a start. Alternatives,
        // optional prefixes and non-ASCII folds are left to the regex engine.
        let initial = match pattern.as_bytes() {
            [first, rest @ ..] if first.is_ascii_alphanumeric()
                && !matches!(rest.first(), Some(b'?' | b'*' | b'{'))
                && !rest.contains(&b'|') => Some(*first),
            _ => None,
        };
        let built = RegexBuilder::new(&pattern)
            .case_insensitive(!options.match_case)
            .build();
        Some(match built {
            Ok(regex) => Ok(Needle {
                query: Arc::from(query),
                options,
                regex: Arc::new(regex),
                initial,
            }),
            Err(regex::Error::CompiledTooBig(_)) => Err(Refusal::TooBig),
            Err(_) => Err(Refusal::Syntax),
        })
    }

    /// Walks line `line`'s hits left to right, handing each to `on_hit`, and
    /// returns what that cost besides the line's text, in bytes of text: each
    /// match tried, and what is read again after one that is no hit.
    pub(super) fn walk(
        &self,
        line: LineNo,
        text: &LineText<'_>,
        clusters: &mut Vec<Cluster>,
        on_hit: impl FnMut(Hit),
    ) -> usize {
        self.walk_from(Cursor::new(line), text, clusters, false, on_hit).0
    }

    /// Returns the cost, hits so far and the next position if work remains.
    fn walk_from(
        &self,
        mut cursor: Cursor,
        text: &LineText<'_>,
        clusters: &mut Vec<Cluster>,
        can_yield: bool,
        mut on_hit: impl FnMut(Hit),
    ) -> (usize, u32, Option<Cursor>) {
        let all = text.text();
        let body = all.trim_end_matches(' ');
        clusters.clear();
        let (mut at, mut cost) = (cursor.at, 0_usize);
        let mut repeated = 0_usize;
        while at <= body.len() {
            if can_yield && repeated >= scan::CHUNK_TEXT {
                cursor.at = at;
                return (cost, cursor.hits, Some(cursor));
            }
            cost = cost.saturating_add(TRY);
            let Some(found) = self.regex.find_at(body, at) else {
                break;
            };
            if clusters.is_empty() {
                clusters.extend(text.clusters());
            }
            match self.cells(all, found.range(), clusters) {
                Some((start, end)) => {
                    cursor.hits = cursor.hits.saturating_add(1);
                    on_hit(Hit { line: cursor.line, start, end });
                    at = found.end();
                }
                None => {
                    let Some(next) = self.next_start(all, found.start(), clusters) else {
                        break;
                    };
                    at = next;
                    let retried = found.end().saturating_sub(at);
                    repeated = repeated.saturating_add(retried);
                    cost = cost.saturating_add(retried);
                }
            }
        }
        (cost, cursor.hits, None)
    }

    /// The first byte of `text` past `from` a hit may start at: a cluster's,
    /// and a word's edge when a hit is a whole word. A match that starts before
    /// it is none, so none is tried there: a long word would be read to its end
    /// from each of its characters.
    fn next_start(&self, text: &str, from: usize, clusters: &[Cluster]) -> Option<usize> {
        let next = clusters.partition_point(|cluster| cluster.bytes.start <= from);
        let starts = |at: usize| {
            // In "xe xe ..." a whole-word e.* would otherwise scan to the
            // end again from each space, only to find another internal e.
            if let Some(first) = self.initial {
                let byte = text.as_bytes()[clusters[at].bytes.start];
                if byte.is_ascii() && !first.eq_ignore_ascii_case(&byte) {
                    return false;
                }
            }
            !self.options.whole_word
                || edge(
                    base(text, clusters, at.checked_sub(1)),
                    base(text, clusters, Some(at)),
                )
        };
        let at = (next..clusters.len()).find(|&at| starts(at))?;
        Some(clusters[at].bytes.start)
    }

    /// Adds to `hits` those that reach `text` on its lines from `from` on,
    /// each whole: all of them, or those before the first line whose record
    /// is not in memory, told with that record.
    pub(crate) fn hits(
        &self,
        screen: &mut VtEmulator,
        from: LineNo,
        text: &Range<TextPoint>,
        hits: &mut Vec<Hit>,
    ) -> Option<(Need, LineNo)> {
        let past = |line| TextPoint { line, col: 0 } >= text.end;
        let mut clusters = Vec::new();
        let end = screen.try_scan(from, Toward::Newer, |line, read| {
            if past(line) {
                return ControlFlow::Break(());
            }
            self.walk(line, read, &mut clusters, |hit| {
                if hit.crosses(text) {
                    hits.push(hit);
                }
            });
            ControlFlow::Continue(())
        });
        match end {
            ControlFlow::Break(ScanStop::Need { need, from, .. }) if !past(from) => {
                Some((need, from))
            }
            _ => None,
        }
    }

    /// The cells the match `bytes` of `text`, whose `clusters` these are,
    /// covers, when it is a hit.
    fn cells(&self, text: &str, bytes: Range<usize>, clusters: &[Cluster]) -> Option<(u32, u32)> {
        if bytes.is_empty() {
            return None;
        }
        let first = clusters.partition_point(|c| c.bytes.end <= bytes.start);
        let last = clusters.partition_point(|c| c.bytes.end < bytes.end);
        let (head, tail) = (clusters.get(first)?, clusters.get(last)?);
        if head.bytes.start != bytes.start || tail.bytes.end != bytes.end {
            return None;
        }
        let base = |at| base(text, clusters, at);
        let whole = !self.options.whole_word
            || (edge(base(first.checked_sub(1)), base(Some(first)))
                && edge(base(Some(last)), base(Some(last + 1))));
        whole.then_some((head.cells.start, tail.cells.end))
    }
}

static JOINS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"\A[\w--[\p{scx=Han}\p{scx=Hiragana}\p{scx=Katakana}\p{scx=Thai}\p{scx=Lao}\p{scx=Khmer}\p{scx=Myanmar}]]\z",
    )
    .expect("the word chars' class is a regular expression")
});

/// The first character of the cluster at `at` among `clusters` of `text`.
fn base(text: &str, clusters: &[Cluster], at: Option<usize>) -> Option<char> {
    let cluster = clusters.get(at?)?;
    text[cluster.bytes.start..].chars().next()
}

fn joins(c: char) -> bool {
    if c.is_ascii() {
        return c.is_ascii_alphanumeric() || c == '_';
    }
    let mut utf8 = [0; 4];
    JOINS.is_match(c.encode_utf8(&mut utf8))
}

fn edge(before: Option<char>, after: Option<char>) -> bool {
    !(before.is_some_and(joins) && after.is_some_and(joins))
}

/// A hit: cells `start` to `end`, not included, of line `line`, counted
/// along the whole line — the same text at every width. Hits go in order
/// of their line, then of their cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Hit {
    pub line: LineNo,
    pub start: u32,
    pub end: u32,
}

impl Hit {
    pub fn point(&self) -> TextPoint {
        TextPoint {
            line: self.line,
            col: self.start,
        }
    }

    /// The same text once `shifts` moved it. One that a resize divided goes by
    /// its start, and is found there no more.
    pub fn carried(self, shifts: &[Shift]) -> Hit {
        let place = (self.line, self.start);
        let (line, start) = shifts.iter().fold(place, |place, shift| shift.carry(place));
        Hit {
            line,
            start,
            end: start + (self.end - self.start),
        }
    }

    /// Whether any of its cells is in `text`.
    pub(super) fn crosses(&self, text: &Range<TextPoint>) -> bool {
        let end = TextPoint {
            line: self.line,
            col: self.end,
        };
        text.start < end && self.point() < text.end
    }

    pub(super) fn highlight(&self, kind: HighlightKind) -> Highlight {
        Highlight {
            kind,
            start: self.point(),
            end: TextPoint {
                line: self.line,
                col: self.end,
            },
            shape: Shape::Linear,
        }
    }
}

/// The Find a search runs: one that offers the selection searches the
/// selection's text when it lies within one line, over all the pieces that is
/// held in — a rectangle's too, within one piece, when that is one line: each
/// of its rows is one, but those with no text at its end — and holds some
/// text, all of it read and no more than [`OFFERED`]; else its own query
/// stays.
pub fn offer(
    search: Search,
    screen: &mut VtEmulator,
    selection: Option<(Selection, usize)>,
) -> Search {
    match search {
        Search::Find {
            query,
            options,
            offered: true,
            asked,
        } => {
            let text = selection
                .and_then(|(selection, width)| one_line(screen, &selection, width).ok().flatten())
                .map(|clip| clip.text);
            Search::Find {
                query: text.unwrap_or(query),
                options,
                offered: true,
                asked,
            }
        }
        search => search,
    }
}

/// The text of `selection`, in a view of `screen` `width` wide, when it lies
/// within one line and is one line; refused when it is not in memory, or past
/// [`OFFERED`]. Nothing is counted for it.
fn one_line(
    screen: &mut VtEmulator,
    selection: &Selection,
    width: usize,
) -> Result<Option<Clip>, Refused> {
    let Some(corners) = selection.corners() else {
        let (start, end) = selection.range();
        return selection::one_line(screen, Unit { start, end }, OFFERED);
    };
    let [a, b] = corners.map(|corner| corner.start.line);
    if a != b {
        return Ok(None);
    }
    rectangle::one_line(screen, corners, width, OFFERED)
}

/// The rows below a view's top a hit may stand on for the view to stay: from
/// `near` to `far`. One above them is put `far` rows below the new top, one
/// below them `near` rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Inset {
    pub near: usize,
    pub far: usize,
}

/// Where a hit stands well inside a view `rows` high.
pub(crate) fn inset(rows: usize) -> Inset {
    let last = rows.max(1) - 1;
    let near = MARGIN.min(last / 2);
    Inset {
        near,
        far: last - near,
    }
}

/// The top row a view `rows` high standing at `top` stands at to reveal
/// row `row`, all of them counted from the same one ([`inset`]).
pub fn reveal(row: usize, top: usize, rows: usize) -> usize {
    let Inset { near, far } = inset(rows);
    if row < top + near {
        row.saturating_sub(far)
    } else if row > top + far {
        row - near
    } else {
        top
    }
}
