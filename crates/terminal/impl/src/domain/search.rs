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
//!   goes on from the char after its start. Hits go left to right, none
//!   over another.
//! - **Whole word.** An edge between two clusters is a word's unless the
//!   bases of both join a word — an emoji's variation selector or a joiner
//!   joins nothing; a line's ends are edges. A letter, a mark, a digit and
//!   a connector join — but those of the scripts written with no space
//!   between words (Han, kana, Thai, Lao, Khmer, Myanmar), which join
//!   nothing: with no dictionary, a CJK word may begin or end at any of
//!   them. ASCII's `\b` would see an edge beside every Cyrillic letter.
//! - **The lines.** The screen's and the history's are read in one
//!   numbering, packed blocks through the history's cache, which gives the
//!   same text, so the same hits ([`Chunk`], [`Rescan`]).
//! - **A view's search** ([`Finding`]) keeps the hits on the lines below
//!   the screen's top line — the past, which only eviction and a wipe
//!   change — apart from those at and after it, read again at every change
//!   of the screen ([`Rescan`]). The past is read once, from the screen's
//!   top toward the oldest line, a chunk at a time ([`Chunk`]) — [`CHUNK`]
//!   lines and [`CHUNK_TEXT`] bytes of their text at most, as a line may
//!   be long and a query tried at its every char; a newer query is a new
//!   attempt, and a late chunk of an older one changes nothing.
//! - **The current hit** is held as itself, never by its place: new output
//!   grows the count and leaves it where it is. With hits and none
//!   current, the newest is; the first one the Find's own reading brings
//!   is revealed, and once that reading is over a hit new output brings
//!   reveals nothing. A step goes one hit older or newer, round both ends,
//!   and reveals it ([`reveal`] says where the view stands for it).
//! - **Eviction** drops the hits above the history's first line; a current
//!   one that went gives way to the oldest hit newer than it, else to the
//!   newest — with no reveal.
//! - **A wipe** (ED3, RIS) resets nothing: the history is read again while
//!   the past stays shown, and what that reading found takes the past's
//!   place when it is over; the current hit is found again as itself — the
//!   lines a reprint brings back keep their numbers.
//! - **The cap.** A view keeps [`CAP`] hits at most, the newest: past it
//!   the reading of older lines stops, and the count says so.

#[cfg(test)]
mod tests;

use std::borrow::Cow;
use std::ops::{ControlFlow, Range, RangeInclusive};
use std::sync::Arc;
use std::sync::LazyLock;

use keepdeck_vt::{Cluster, LineNo, LineText, Toward, VtEmulator};
use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::attempt::Attempt;
use super::frame::{Highlight, HighlightKind, Shape, TextPoint};
use super::selection::{self, Selection};

/// The lines a chunk of a pass reads at most: with [`CHUNK_TEXT`], what a
/// keystroke or the program's output waits for at most.
pub const CHUNK: usize = 4096;

/// The bytes of text a chunk of a pass reads at most — 4096 lines of 128
/// columns — a match tried counting [`TRY`] bytes: one line may hold 256
/// rows, and a query that matches nothing (`a*`) is tried at every char.
const CHUNK_TEXT: usize = 512 * 1024;

/// What a match tried costs a chunk, in bytes of text: trying a query
/// that matches nothing takes about as long as reading that much.
const TRY: usize = 16;

/// The hits a view keeps at most: a query like `.` would hold millions.
pub const CAP: usize = 100_000;

/// The rows a revealed hit stands inside its view at least, from its
/// nearer edge.
pub const MARGIN: usize = 5;

/// The runs a list of hits keeps at most: past it, neighbours merge.
const RUNS: usize = 64;

/// What the page asks of a view's search.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "terminal/")]
pub enum Search {
    /// Search for `query` with `options` — for the selection's text
    /// instead, when `offered` ([`offer`]) — the page's `asked`th Find,
    /// which its findings name.
    Find {
        query: String,
        options: SearchOptions,
        offered: bool,
        asked: u32,
    },
    /// The current hit moves one older, from the oldest to the newest.
    Older,
    /// The current hit moves one newer, from the newest to the oldest.
    Newer,
    /// The search ends.
    End,
}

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

/// What a view's search tells the page: codes and numbers — the words are
/// the page's.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "terminal/")]
pub enum Findings {
    /// The `asked`th Find's `query` — the selection's text, when it
    /// offered one — has `count` hits, `current` the one it stands on, 1
    /// the newest; `scanning` while the history is read for the first
    /// time, `capped` when the oldest went past the most a view keeps.
    Counted {
        asked: u32,
        query: String,
        count: u32,
        current: Option<u32>,
        scanning: bool,
        capped: bool,
    },
    /// The `asked`th Find's `query` — the selection's text, when it
    /// offered one — is refused.
    Refused {
        asked: u32,
        query: String,
        refusal: Refusal,
    },
    /// The search of the `asked`th Find is over — whether or not it told
    /// anything before.
    Ended { asked: u32 },
}

/// A query compiled to match lines: equal to another of the same query
/// and options, and a clone shares the compiled form.
#[derive(Clone, Debug)]
pub struct Needle {
    query: Arc<str>,
    options: SearchOptions,
    regex: Arc<Regex>,
}

impl PartialEq for Needle {
    fn eq(&self, other: &Self) -> bool {
        self.query == other.query && self.options == other.options
    }
}

impl Eq for Needle {}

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
        let built = RegexBuilder::new(&pattern)
            .case_insensitive(!options.match_case)
            .build();
        Some(match built {
            Ok(regex) => Ok(Needle {
                query: Arc::from(query),
                options,
                regex: Arc::new(regex),
            }),
            Err(regex::Error::CompiledTooBig(_)) => Err(Refusal::TooBig),
            Err(_) => Err(Refusal::Syntax),
        })
    }

    /// Line `line`'s hits, left to right, onto `hits`; `clusters` is the
    /// line's, read only once a match is found. How many matches it tried.
    fn hits(
        &self,
        line: LineNo,
        text: &LineText<'_>,
        clusters: &mut Vec<Cluster>,
        hits: &mut Vec<Hit>,
    ) -> usize {
        let all = text.text();
        let body = all.trim_end_matches(' ');
        clusters.clear();
        let (mut at, mut tried) = (0, 0);
        while at <= body.len() {
            tried += 1;
            let Some(found) = self.regex.find_at(body, at) else {
                break;
            };
            if clusters.is_empty() {
                clusters.extend(text.clusters());
            }
            match self.cells(all, found.range(), clusters) {
                Some((start, end)) => {
                    hits.push(Hit { line, start, end });
                    at = found.end();
                }
                None => {
                    let char_len = body[found.start()..]
                        .chars()
                        .next()
                        .map_or(1, char::len_utf8);
                    at = found.start() + char_len;
                }
            }
        }
        tried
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
        // Each side of an edge is its cluster's base: an emoji's variation
        // selector or a joiner is no letter of a word.
        let base = |at: Option<usize>| {
            let cluster = clusters.get(at?)?;
            text[cluster.bytes.start..].chars().next()
        };
        let whole = !self.options.whole_word
            || (edge(base(first.checked_sub(1)), base(Some(first)))
                && edge(base(Some(last)), base(Some(last + 1))));
        whole.then_some((head.cells.start, tail.cells.end))
    }
}

/// The chars a word is made of: a letter, a mark, a digit, a connector —
/// but none of the scripts written with no space between words.
static JOINS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"\A[\w--[\p{scx=Han}\p{scx=Hiragana}\p{scx=Katakana}\p{scx=Thai}\p{scx=Lao}\p{scx=Khmer}\p{scx=Myanmar}]]\z",
    )
    .expect("the word chars' class is a regular expression")
});

/// Whether `c` joins a word.
fn joins(c: char) -> bool {
    let mut utf8 = [0; 4];
    JOINS.is_match(c.encode_utf8(&mut utf8))
}

/// Whether the edge between the clusters whose bases are `before` and
/// `after` is a word's: they do not both join one; the text's ends — no
/// cluster — are edges.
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
    /// Where it starts: what revealing it shows.
    pub fn point(&self) -> TextPoint {
        TextPoint {
            line: self.line,
            col: self.start,
        }
    }

    fn highlight(&self, kind: HighlightKind) -> Highlight {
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

/// What a read of the lines found: its hits in order, and the line a next
/// read that way starts at — none when it read to the last line held.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scanned {
    pub hits: Vec<Hit>,
    pub next: Option<LineNo>,
}

/// How far a read of the lines goes: `lines` lines and `text` bytes of
/// their text at most — a match tried counting [`TRY`] bytes — and `room`
/// hits; it stops after the line that reached one of them.
#[derive(Clone, Copy, Debug)]
struct Reach {
    lines: usize,
    text: usize,
    room: usize,
}

impl Reach {
    /// No end but the lines'.
    const ALL: Reach = Reach {
        lines: usize::MAX,
        text: usize::MAX,
        room: usize::MAX,
    };
}

/// The hits of `needle` on the screen's lines from `from` toward
/// `toward`, as far as `reach`.
fn scan(
    screen: &mut VtEmulator,
    needle: &Needle,
    from: LineNo,
    toward: Toward,
    reach: Reach,
) -> Scanned {
    let mut hits = Vec::new();
    let mut clusters = Vec::new();
    let (mut lines, mut text, mut stopped) = (0, 0_usize, None);
    screen.scan(from, toward, |line, read| {
        let tried = needle.hits(line, read, &mut clusters, &mut hits);
        lines += 1;
        text = text
            .saturating_add(read.text().len())
            .saturating_add(tried.saturating_mul(TRY));
        if lines < reach.lines && text < reach.text && hits.len() <= reach.room {
            return ControlFlow::Continue(());
        }
        stopped = Some(line);
        ControlFlow::Break(())
    });
    hits.sort_unstable();
    let next = stopped.and_then(|line| match toward {
        Toward::Older => line.0.checked_sub(1),
        Toward::Newer => line.0.checked_add(1),
    });
    Scanned {
        hits,
        next: next.map(LineNo),
    }
}

/// A chunk of a pass: [`CHUNK`] lines and [`CHUNK_TEXT`] bytes of their
/// text at most from `from` toward older ones, keeping `room` hits — one
/// more says the cap is reached.
#[derive(Clone, Debug, PartialEq)]
pub struct Chunk {
    pub attempt: Attempt,
    pub needle: Needle,
    pub from: LineNo,
    pub room: usize,
}

impl Chunk {
    /// What the chunk finds on `screen`.
    pub fn read(&self, screen: &mut VtEmulator) -> Scanned {
        let reach = Reach {
            lines: CHUNK,
            text: CHUNK_TEXT,
            room: self.room,
        };
        scan(screen, &self.needle, self.from, Toward::Older, reach)
    }
}

/// The live lines read again, at once: from `from` to the newest.
#[derive(Clone, Debug, PartialEq)]
pub struct Rescan {
    pub attempt: Attempt,
    pub needle: Needle,
    pub from: LineNo,
}

impl Rescan {
    /// What the rescan finds on `screen`.
    pub fn read(&self, screen: &mut VtEmulator) -> Scanned {
        scan(screen, &self.needle, self.from, Toward::Newer, Reach::ALL)
    }
}

/// The Find a search runs: one that offers the selection searches the
/// selection's text — `selection` is the view's, with its width — when it
/// lies within one line and holds some text; any other search is as asked.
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
                .filter(|(selection, _)| {
                    let (start, end) = selection.range();
                    start.line == end.line
                })
                .and_then(|(selection, width)| selection::copy(screen, &selection, width))
                .map(|clip| clip.text)
                .filter(|text| !text.is_empty());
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

/// The top row a view `rows` high standing at `top` stands at to reveal
/// row `row`: where it stands when the row is [`MARGIN`] rows inside it or
/// more — fewer in a short view — else with the row that far from its
/// bottom edge, when it was above the view, or from its top edge, when it
/// was below. Whoever moves the view holds the top within the rows held.
pub fn reveal(row: usize, top: usize, rows: usize) -> usize {
    let rows = rows.max(1);
    let margin = MARGIN.min((rows - 1) / 2);
    if row < top + margin {
        row.saturating_sub(rows - 1 - margin)
    } else if row + margin > top + rows - 1 {
        row - margin
    } else {
        top
    }
}

/// A run of hits in order: a part of a shared list, so a part of it is
/// taken with no copy.
#[derive(Clone, Debug)]
struct Run {
    hits: Arc<[Hit]>,
    part: Range<usize>,
}

impl std::ops::Deref for Run {
    type Target = [Hit];

    fn deref(&self) -> &[Hit] {
        &self.hits[self.part.clone()]
    }
}

impl Run {
    /// All of `hits`.
    fn of(hits: Arc<[Hit]>) -> Run {
        let part = 0..hits.len();
        Run { hits, part }
    }

    /// Its hits from `start` to `end`, not included, of its own: the list
    /// shared.
    fn part(&self, start: usize, end: usize) -> Run {
        Run {
            hits: Arc::clone(&self.hits),
            part: self.part.start + start..self.part.start + end,
        }
    }

    /// Whether `other` is the same part of the same list.
    fn same(&self, other: &Run) -> bool {
        Arc::ptr_eq(&self.hits, &other.hits) && self.part == other.part
    }
}

/// Hits in order, as a short list of shared runs: a clone shares them, a
/// change copies the list — or, past [`RUNS`] runs, the two neighbours that
/// hold the fewest hits together; a part of a run shares its hits.
#[derive(Clone, Debug, Default)]
struct Runs {
    runs: Arc<[Run]>,
    len: usize,
}

impl PartialEq for Runs {
    /// Run by run, where the runs line up: one shared reads none of its
    /// hits — a screen's change leaves most of the past as it was.
    fn eq(&self, other: &Self) -> bool {
        if self.len != other.len {
            return false;
        }
        if Arc::ptr_eq(&self.runs, &other.runs) {
            return true;
        }
        let pairs = || self.runs.iter().zip(other.runs.iter());
        let aligned =
            self.runs.len() == other.runs.len() && pairs().all(|(run, its)| run.len() == its.len());
        if aligned {
            pairs().all(|(run, its)| run.same(its) || **run == **its)
        } else {
            self.iter().eq(other.iter())
        }
    }
}

impl Runs {
    /// `runs`, in order, the empty ones dropped and neighbours merged past
    /// [`RUNS`].
    fn of(runs: impl IntoIterator<Item = Run>) -> Runs {
        let mut runs: Vec<Run> = runs.into_iter().filter(|run| !run.is_empty()).collect();
        while runs.len() > RUNS {
            let at = (0..runs.len() - 1)
                .min_by_key(|&i| runs[i].len() + runs[i + 1].len())
                .unwrap_or(0);
            let merged: Arc<[Hit]> = runs[at]
                .iter()
                .chain(runs[at + 1].iter())
                .copied()
                .collect();
            runs.splice(at..at + 2, [Run::of(merged)]);
        }
        let len = runs.iter().map(|run| run.len()).sum();
        Runs {
            runs: runs.into(),
            len,
        }
    }

    fn len(&self) -> usize {
        self.len
    }

    fn iter(&self) -> impl DoubleEndedIterator<Item = &Hit> {
        self.runs.iter().flat_map(|run| run.iter())
    }

    /// Where the hits `at` takes start — the run and the hit in it — when
    /// it holds for none before them and for every one after.
    fn cut(&self, at: impl Fn(&Hit) -> bool) -> Cut {
        let run = self
            .runs
            .partition_point(|run| !run.last().is_some_and(&at));
        let hit = self
            .runs
            .get(run)
            .map_or(0, |hits| hits.partition_point(|hit| !at(hit)));
        Cut { run, hit }
    }

    /// The hits before `cut`.
    fn head(&self, cut: Cut) -> Runs {
        let part = self.runs.get(cut.run).map(|run| run.part(0, cut.hit));
        Runs::of(self.runs[..cut.run].iter().cloned().chain(part))
    }

    /// The hits from `cut` on.
    fn tail(&self, cut: Cut) -> Runs {
        let part = self
            .runs
            .get(cut.run)
            .map(|run| run.part(cut.hit, run.len()));
        let after = self.runs.get(cut.run + 1..).unwrap_or_default();
        Runs::of(part.into_iter().chain(after.iter().cloned()))
    }

    /// The hits on lines before `line`.
    fn before(&self, line: LineNo) -> Runs {
        self.head(self.cut(|hit| hit.line >= line))
    }

    /// The hits on `line` and the lines after it.
    fn from(&self, line: LineNo) -> Runs {
        self.tail(self.cut(|hit| hit.line >= line))
    }

    /// The newest `count` hits.
    fn newest(&self, count: usize) -> Runs {
        let mut drop = self.len.saturating_sub(count);
        for (run, hits) in self.runs.iter().enumerate() {
            if drop < hits.len() {
                return self.tail(Cut { run, hit: drop });
            }
            drop -= hits.len();
        }
        Runs::default()
    }

    /// These hits, then `newer`'s.
    fn then(&self, newer: &Runs) -> Runs {
        Runs::of(self.runs.iter().chain(newer.runs.iter()).cloned())
    }

    /// The hits on `lines`.
    fn within(&self, lines: RangeInclusive<LineNo>) -> impl Iterator<Item = &Hit> {
        let (first, last) = (*lines.start(), *lines.end());
        let index = self
            .runs
            .partition_point(|run| run.last().is_some_and(|hit| hit.line < first));
        self.runs[index..]
            .iter()
            .flat_map(move |run| run[run.partition_point(|hit| hit.line < first)..].iter())
            .take_while(move |hit| hit.line <= last)
    }

    /// How many hits go before `hit`.
    fn below(&self, hit: &Hit) -> usize {
        let index = self
            .runs
            .partition_point(|run| run.last().is_some_and(|last| last < hit));
        let whole: usize = self.runs[..index].iter().map(|run| run.len()).sum();
        whole
            + self
                .runs
                .get(index)
                .map_or(0, |run| run.partition_point(|h| h < hit))
    }

    /// Hit `index`, in order.
    fn at(&self, mut index: usize) -> Option<Hit> {
        for run in self.runs.iter() {
            match run.get(index) {
                Some(&hit) => return Some(hit),
                None => index -= run.len(),
            }
        }
        None
    }
}

/// A place in a list of runs: hit `hit` of run `run`.
#[derive(Clone, Copy, Debug)]
struct Cut {
    run: usize,
    hit: usize,
}

/// A view's hits as they are drawn and counted: those on the lines below
/// the screen's top line, those at and after it, and the one the search
/// stands on.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    past: Runs,
    live: Arc<[Hit]>,
    current: Option<Hit>,
}

impl Found {
    /// How many hits there are.
    pub fn count(&self) -> usize {
        self.past.len() + self.live.len()
    }

    /// The hits on `lines`, in order.
    pub fn within(&self, lines: RangeInclusive<LineNo>) -> impl Iterator<Item = &Hit> {
        let (first, last) = (*lines.start(), *lines.end());
        let live = &self.live[self.live.partition_point(|hit| hit.line < first)..];
        self.past
            .within(lines)
            .chain(live.iter().take_while(move |hit| hit.line <= last))
    }

    /// How the hits on `lines` are drawn: each one found, the one the
    /// search stands on the current one.
    pub fn highlights(
        &self,
        lines: RangeInclusive<LineNo>,
    ) -> impl Iterator<Item = Highlight> + '_ {
        self.within(lines).map(|hit| {
            hit.highlight(if Some(*hit) == self.current {
                HighlightKind::FoundCurrent
            } else {
                HighlightKind::Found
            })
        })
    }

    /// How many hits go before `hit`.
    fn below(&self, hit: &Hit) -> usize {
        self.past.below(hit) + self.live.partition_point(|h| h < hit)
    }

    /// Hit `index`, in order.
    fn at(&self, index: usize) -> Option<Hit> {
        match index.checked_sub(self.past.len()) {
            None => self.past.at(index),
            Some(index) => self.live.get(index).copied(),
        }
    }

    fn holds(&self, hit: &Hit) -> bool {
        self.at(self.below(hit)) == Some(*hit)
    }

    fn newest(&self) -> Option<Hit> {
        self.count().checked_sub(1).and_then(|index| self.at(index))
    }

    /// Where the current hit stands: 1 the newest.
    fn place(&self) -> Option<u32> {
        let current = self.current.filter(|hit| self.holds(hit))?;
        let newer = self.count() - self.below(&current) - 1;
        Some(u32::try_from(newer + 1).unwrap_or(u32::MAX))
    }
}

/// The lines a screen holds as a search reads them: its history's first
/// line, its top line — the first the live hits are on — and how many
/// times the history was wiped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct History {
    pub first: LineNo,
    pub live: LineNo,
    pub wipes: u64,
}

impl History {
    /// The lines `screen`'s shown buffer holds now, as a search reads them.
    pub fn of(screen: &VtEmulator) -> History {
        let view = screen.view();
        let top = view.visible_start();
        let live = view
            .rows(top..top + 1)
            .next()
            .map_or(view.first(), |row| row.id.line);
        History {
            first: view.first(),
            live,
            wipes: screen.wipes(),
        }
    }
}

/// A change of a view's search: the search it is now, the hit the view
/// moves to show, and the live lines to read again.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub finding: Finding,
    pub reveal: Option<Hit>,
    pub rescan: Option<Rescan>,
}

/// A view's search: the Find it answers, its needle, its hits, and its
/// reading of the history.
#[derive(Clone, Debug, PartialEq)]
pub struct Finding {
    /// The page's count of its Finds this one answers.
    asked: u32,
    query: Arc<str>,
    options: SearchOptions,
    needle: Option<Result<Needle, Refusal>>,
    /// The attempt its rescans name.
    attempt: Attempt,
    found: Found,
    pass: Option<Pass>,
    /// The screen's top line: the past's hits are on the lines below it.
    live: LineNo,
    /// The history's first line, as last told: the hits on the lines above
    /// it go with the next rescan.
    first: LineNo,
    /// The history's wipes when its reading began.
    wipes: u64,
    /// The oldest hits went past the most a view keeps.
    capped: bool,
    /// Its reveal is spent: the first hit of its own reading was revealed,
    /// or that reading is over.
    revealed: bool,
}

/// A reading of the history, from the screen's top toward the oldest line.
#[derive(Clone, Debug, PartialEq)]
struct Pass {
    /// What its chunks name.
    attempt: Attempt,
    /// The newest line it has still to read; every older one too.
    next: LineNo,
    /// One of its chunks is out.
    asked: bool,
    /// The history's first reading: the count is not whole yet.
    first: bool,
    /// After a wipe: what it found so far, which takes the past's place
    /// below its edge once it is over; none for the first reading, which
    /// adds to the past.
    aside: Option<Aside>,
}

/// What a reading after a wipe found so far, on the lines below `edge`.
#[derive(Clone, Debug, PartialEq)]
struct Aside {
    edge: LineNo,
    hits: Runs,
}

impl Pass {
    /// A reading under `attempt` of the lines below `history`'s top line;
    /// none when the history holds none.
    fn start(attempt: Attempt, history: History, first: bool, aside: bool) -> Option<Pass> {
        let next = history.live.0.checked_sub(1).map(LineNo)?;
        (next >= history.first).then(|| Pass {
            attempt,
            next,
            asked: false,
            first,
            aside: aside.then(|| Aside {
                edge: history.live,
                hits: Runs::default(),
            }),
        })
    }
}

impl Finding {
    /// The `asked`th Find: a search of `query` with `options` on
    /// `history`, under `attempt` — the live lines read at once, the
    /// history in chunks ([`Finding::chunk`]).
    pub fn find(
        asked: u32,
        query: &str,
        options: SearchOptions,
        attempt: Attempt,
        history: History,
    ) -> Change {
        let needle = Needle::new(query, options);
        let searches = matches!(needle, Some(Ok(_)));
        let finding = Finding {
            asked,
            query: Arc::from(query),
            options,
            needle,
            attempt,
            found: Found::default(),
            pass: searches
                .then(|| Pass::start(attempt, history, true, false))
                .flatten(),
            live: history.live,
            first: history.first,
            wipes: history.wipes,
            capped: false,
            revealed: false,
        };
        let rescan = finding.rescan(history.live);
        Change {
            finding,
            reveal: None,
            rescan,
        }
    }

    /// The hits as they are drawn.
    pub fn found(&self) -> &Found {
        &self.found
    }

    /// What the page is told once it is over.
    pub fn ended(&self) -> Findings {
        Findings::Ended { asked: self.asked }
    }

    /// What the page is told of it.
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
                count: u32::try_from(self.found.count()).unwrap_or(u32::MAX),
                current: self.found.place(),
                scanning: self.pass.as_ref().is_some_and(|pass| pass.first),
                capped: self.capped,
            },
        }
    }

    /// The next chunk of its reading, when one is owed and none is out:
    /// the search with the chunk out, and the chunk.
    pub fn chunk(&self) -> Option<(Finding, Chunk)> {
        let pass = self.pass.as_ref().filter(|pass| !pass.asked)?;
        let Some(Ok(needle)) = &self.needle else {
            return None;
        };
        let kept = match &pass.aside {
            Some(aside) => aside.hits.len() + self.newer_than(aside.edge),
            None => self.found.count(),
        };
        let chunk = Chunk {
            attempt: pass.attempt,
            needle: needle.clone(),
            from: pass.next,
            room: CAP.saturating_sub(kept),
        };
        let mut next = self.clone();
        if let Some(pass) = &mut next.pass {
            pass.asked = true;
        }
        Some((next, chunk))
    }

    /// A chunk under `attempt` found `scanned`: none when it is not its
    /// reading's.
    pub fn scanned(&self, attempt: Attempt, scanned: &Scanned) -> Option<Change> {
        let pass = self.pass.as_ref().filter(|pass| pass.attempt == attempt)?;
        // Only the lines the reading had still to read and the history
        // holds: a pull back to the screen or an eviction since the chunk
        // went out leaves it fewer.
        let fresh: Arc<[Hit]> = scanned
            .hits
            .iter()
            .filter(|hit| hit.line <= pass.next && hit.line >= self.first)
            .copied()
            .collect();
        let remaining = scanned
            .next
            .map(|line| line.min(pass.next))
            .filter(|line| *line >= self.first);
        let mut next = self.clone();
        let mut over = false;
        if let Some(pass) = &mut next.pass {
            match &mut pass.aside {
                Some(aside) => aside.hits = Runs::of([Run::of(fresh)]).then(&aside.hits),
                None => next.found.past = Runs::of([Run::of(fresh)]).then(&next.found.past),
            }
            pass.asked = false;
            match remaining {
                Some(line) => pass.next = line,
                None => over = true,
            }
        }
        if over {
            next.finish();
        }
        Some(next.settled())
    }

    /// A rescan under `attempt` from `from` found `hits`: the hits above
    /// the history's first line gone, the live ones replaced — none when it
    /// is not this search's.
    pub fn rescanned(&self, attempt: Attempt, from: LineNo, hits: &[Hit]) -> Option<Change> {
        if attempt != self.attempt {
            return None;
        }
        let split = hits.partition_point(|hit| hit.line < self.live);
        let mut next = self.clone();
        next.found.past = self
            .found
            .past
            .from(self.first)
            .before(from)
            .then(&Runs::of([Run::of(Arc::from(&hits[..split]))]));
        next.found.live = Arc::from(&hits[split..]);
        Some(next.settled())
    }

    /// The screen is about to change to `history`: its reading of the
    /// history keeps to the lines it holds, a wipe starts that reading again
    /// under `attempt`, and the live lines are read again from the older of
    /// its top lines, then and now — that rescan settles the hits: the ones
    /// above the first line go then, with the current one if it went.
    pub fn moved(&self, history: History, attempt: Attempt) -> Change {
        let mut next = self.clone();
        next.live = history.live;
        next.first = history.first;
        let mut over = false;
        if let Some(pass) = &mut next.pass {
            if let Some(aside) = &mut pass.aside {
                aside.edge = aside.edge.min(history.live);
                aside.hits = aside.hits.from(history.first).before(aside.edge);
            }
            match history.live.0.checked_sub(1).map(LineNo) {
                Some(top) if top.min(pass.next) >= history.first => {
                    pass.next = top.min(pass.next);
                }
                _ => over = true,
            }
        }
        if over {
            next.finish();
        }
        if history.wipes > self.wipes {
            next.wipes = history.wipes;
            if matches!(next.needle, Some(Ok(_))) {
                let first = self.pass.as_ref().is_some_and(|pass| pass.first);
                next.pass = Pass::start(attempt, history, first, true);
            }
        }
        let rescan = next.rescan(self.live.min(history.live));
        Change {
            finding: next,
            reveal: None,
            rescan,
        }
    }

    /// The current hit moves one hit `toward` older or newer ones, round
    /// both ends — from none, to the newest — and is revealed.
    pub fn step(&self, toward: Toward) -> Change {
        let found = &self.found;
        let count = found.count();
        let current = match (found.current, count) {
            (_, 0) => None,
            (None, _) => found.newest(),
            (Some(hit), _) => {
                let below = found.below(&hit);
                let index = match toward {
                    Toward::Older => below.checked_sub(1).unwrap_or(count - 1),
                    Toward::Newer => {
                        let after = below + usize::from(found.holds(&hit));
                        if after < count {
                            after
                        } else {
                            0
                        }
                    }
                };
                found.at(index)
            }
        };
        let mut next = self.clone();
        next.found.current = current;
        next.revealed |= current.is_some();
        Change {
            finding: next,
            reveal: current,
            rescan: None,
        }
    }

    /// The live lines read again from `from`, when it searches.
    fn rescan(&self, from: LineNo) -> Option<Rescan> {
        let Some(Ok(needle)) = &self.needle else {
            return None;
        };
        Some(Rescan {
            attempt: self.attempt,
            needle: needle.clone(),
            from,
        })
    }

    /// How many hits shown lie on `edge` and after it.
    fn newer_than(&self, edge: LineNo) -> usize {
        self.found.past.from(edge).len() + self.found.live.len()
    }

    /// Its reading is over: after a wipe, what it found takes the past's
    /// place below its edge, and it holds every hit again.
    fn finish(&mut self) {
        if let Some(Pass {
            aside: Some(aside), ..
        }) = self.pass.take()
        {
            self.found.past = aside.hits.then(&self.found.past.from(aside.edge));
            self.capped = false;
        }
    }

    /// The search after a change, kept within the cap, its current hit
    /// settled.
    fn settled(mut self) -> Change {
        self.cap();
        let reveal = self.settle();
        Change {
            finding: self,
            reveal,
            rescan: None,
        }
    }

    /// Keeps the newest [`CAP`] hits: a reading whose hits would go past
    /// it keeps what it may and stops; past it the oldest shown go.
    fn cap(&mut self) {
        let reading = match &self.pass {
            Some(Pass {
                aside: Some(aside), ..
            }) => Some(aside.hits.len() + self.newer_than(aside.edge)),
            Some(_) => Some(self.found.count()),
            None => None,
        };
        if reading.is_some_and(|kept| kept > CAP) {
            let newer = match &self.pass {
                Some(Pass {
                    aside: Some(aside), ..
                }) => self.newer_than(aside.edge),
                _ => 0,
            };
            if let Some(Pass {
                aside: Some(aside), ..
            }) = &mut self.pass
            {
                aside.hits = aside.hits.newest(CAP.saturating_sub(newer));
            }
            self.finish();
            self.capped = true;
        }
        let count = self.found.count();
        if count > CAP {
            let over = count - CAP;
            let past = self.found.past.len();
            self.found.past = self.found.past.newest(past.saturating_sub(over));
            if self.found.live.len() > CAP {
                let live = &self.found.live[self.found.live.len() - CAP..];
                self.found.live = Arc::from(live);
            }
            self.capped = true;
        }
    }

    /// The current hit after a change: kept while it is held; one that went
    /// gives way to the oldest hit newer than it, else to the newest; with
    /// none, the newest — the hit to reveal when it is the first the Find's
    /// own reading brought.
    fn settle(&mut self) -> Option<Hit> {
        let found = &mut self.found;
        let mut reveal = None;
        match found.current {
            Some(hit) if found.holds(&hit) => {}
            Some(hit) => {
                let newer = found.at(found.below(&hit));
                found.current = newer.or_else(|| found.newest());
            }
            None => {
                found.current = found.newest();
                reveal = found.current.filter(|_| !self.revealed);
            }
        }
        let reading = self.pass.as_ref().is_some_and(|pass| pass.first);
        if reveal.is_some() || !reading {
            self.revealed = true;
        }
        reveal
    }
}
