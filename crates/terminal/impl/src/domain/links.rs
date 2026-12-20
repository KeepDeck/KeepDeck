//! The links in a terminal's text, the rules of "what is a link":
//!
//! - **A hyperlink** the program wrote (OSC 8) with an `http(s)` URI: the
//!   run of a row's cells written under it ([`hyperlinks`]).
//! - **A URL or a path** in a line's text ([`detect`]). Detection is
//!   conservative, to keep false links rare: a URL is `http(s)://` and what
//!   follows up to a space, a quote or a bracket, less the punctuation that
//!   ends a sentence; a path is absolute, or starts `./`, `../` or `~/`, or
//!   is a relative path of several segments ending in a name with an
//!   extension, never in the middle of a word, with no space in it, and
//!   may end in `:line` or `:line:col` — part of the link, not of where it
//!   leads ([`Link`]). Plain words and `and/or`, `n/a` are no links.
//! - **Across a program's own wrap** ([`around`]): a line's text goes on in
//!   the next line's when the program wrapped a long token itself, as an
//!   agent wraps a long path with a hanging indent — the line fills its last
//!   row to the terminal's edge and ends in a link's character, and the next
//!   line, past the spaces it is indented by, resumes with one ([`seam`]).
//!   The indent is not the link's. A line too long to store whole goes on in
//!   the next too. No more than [`SEAMED`] lines are read together.
//! - **By parts** ([`stretch`]): the same links, read with no whole line
//!   held, as far as their own characters go and in no more than
//!   [`LONGEST`] bytes — one longer than that is none.
//!
//! The link under a cell is the hyperlink first, then the text's
//! ([`link_at`]); one under the pointer is exact, one a click opens forgives
//! a cell either side ([`PAD`]).

mod stretch;

pub(crate) use stretch::{find, At, Part};

use std::ops::{ControlFlow, Range};

use keepdeck_vt::{LineNo, LineText, ShownRow, Toward, VtEmulator};
use serde::Serialize;
use ts_rs::TS;

use super::frame::TextPoint;
use super::selection::Unit;

/// What a link leads to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "terminal/")]
pub enum LinkKind {
    /// A web page: its URL.
    Url,
    /// A file: its path, absolute, from home (`~`) or from the pane's
    /// working directory.
    Path,
}

/// A link to open.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "terminal/")]
pub struct Link {
    pub kind: LinkKind,
    /// The URL, or the path without its `:line(:col)`.
    pub target: String,
}

/// A link found in a text: its bytes `start..end`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Detected {
    pub start: usize,
    pub end: usize,
    pub kind: LinkKind,
}

/// A link found in the terminal's text: from cell `start` of its line to
/// cell `end`, not included.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub start: TextPoint,
    pub end: TextPoint,
    pub link: Link,
}

/// The cells of slack either side of a link a click opens: a pointer near
/// a link's edge lands on its neighbour as often as on it.
pub const PAD: u32 = 1;

/// The most lines [`around`] reads a link across: a line wrapped longer than
/// that is read in parts.
pub const SEAMED: usize = 64;

/// The longest address a link read by parts leads to, and the most text it is
/// looked for in, in bytes.
pub const LONGEST: usize = 64 * 1024;

/// The most bytes that tell where the cells of that text are.
pub const MAPPED: usize = 64 * 1024;

/// An address, or the text it would be in, past [`LONGEST`] or [`MAPPED`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TooLong;

/// The URLs and paths in `text`, in order. A path inside a URL is the
/// URL's.
pub fn detect(text: &str) -> Vec<Detected> {
    let urls = urls(text);
    let paths = paths(text)
        .into_iter()
        .filter(|path| {
            !urls
                .iter()
                .any(|url| path.start < url.end && path.end > url.start)
        })
        .collect::<Vec<_>>();
    let mut links = urls;
    links.extend(paths);
    links.sort_by_key(|link| link.start);
    links
}

/// What a link found as `text` leads to: a URL itself, a path without its
/// `:line(:col)`.
pub fn target(kind: LinkKind, text: &str) -> String {
    match kind {
        LinkKind::Url => text.to_owned(),
        LinkKind::Path => {
            let cut = text
                .char_indices()
                .filter(|&(_, ch)| ch == ':')
                .map(|(at, _)| at)
                .find(|&at| line_col(text, at) == Some(text.len()));
            text[..cut.unwrap_or(text.len())].to_owned()
        }
    }
}

/// What of a line's text tells whether it goes on into the next line, and
/// from the one before ([`seam`]).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Edges {
    /// It fills its last row to the terminal's edge and ends in a link's
    /// character.
    brims: bool,
    continues: bool,
    /// The bytes of the spaces it is indented by, when a link's character
    /// comes next.
    resumes: Option<u32>,
}

impl Edges {
    /// Of `text`, a line's on a terminal `cols` wide.
    pub(crate) fn of(text: &LineText<'_>, cols: usize) -> Edges {
        let body = text.text();
        let filled = body.trim_end_matches(' ');
        let cells = text.cell_at(filled.len());
        let full = u32::try_from(cols)
            .is_ok_and(|cols| cols > 0 && cells > 0 && cells.is_multiple_of(cols));
        let indent = body.len() - body.trim_start_matches(' ').len();
        let resumes = at(body, indent).is_some_and(linked);
        Edges {
            brims: full && filled.chars().next_back().is_some_and(linked),
            continues: text.continues(),
            resumes: u32::try_from(indent).ok().filter(|_| resumes),
        }
    }

    pub(crate) fn brims(self) -> bool {
        self.brims
    }

    pub(crate) fn continues(self) -> bool {
        self.continues
    }

    /// The byte its text goes on from, if the line before goes on into it.
    fn entry(self) -> Option<usize> {
        if self.continues {
            Some(0)
        } else {
            self.indent()
        }
    }

    /// The bytes of the indent that is none of the text where a program's own
    /// wrap goes on in it.
    fn indent(self) -> Option<usize> {
        let indent = self.resumes.filter(|_| !self.continues);
        indent.map(|indent| indent as usize)
    }
}

/// A line's text, and the indent it goes on from.
struct Piece {
    line: LineNo,
    text: String,
    edges: Edges,
    /// The bytes of its text before what goes on from the line before.
    indent: usize,
}

impl Piece {
    fn of(line: LineNo, text: &LineText<'_>, cols: usize) -> Piece {
        Piece {
            line,
            text: text.text().to_owned(),
            edges: Edges::of(text, cols),
            indent: 0,
        }
    }
}

/// Whether a character may be in a link: what a token a program wrapped
/// ends and resumes with — no space, no tree's glyph.
fn linked(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || "._@%+:~/#?&=-".contains(ch)
}

/// Where `lower`'s text goes on from that of `upper`, the line before it:
/// from its start when it continues it; from past its indent when the program
/// wrapped a token itself — `upper` fills its last row to the edge and ends in
/// a link's character, and `lower`, past the spaces it is indented by, resumes
/// with one; else it does not.
pub(crate) fn seam(upper: Edges, lower: Edges) -> Option<usize> {
    lower.entry().filter(|_| lower.continues || upper.brims)
}

/// The URLs and paths in line `line`'s text and in the lines it goes on
/// from and into across the seams of a terminal `cols` wide ([`seam`]) — no
/// more than [`SEAMED`] lines, `line` among them — by cell.
pub fn around(screen: &mut VtEmulator, line: LineNo, cols: usize) -> Vec<Found> {
    // From the line up, then down from it.
    let mut pieces: Vec<Piece> = Vec::new();
    screen.scan(line, Toward::Older, |at, text| {
        let upper = Piece::of(at, text, cols);
        let read = pieces.len();
        let Some(lower) = pieces.last_mut() else {
            if at != line {
                return ControlFlow::Break(());
            }
            pieces.push(upper);
            return ControlFlow::Continue(());
        };
        match seam(upper.edges, lower.edges) {
            Some(indent) if read < SEAMED => {
                lower.indent = indent;
                pieces.push(upper);
                ControlFlow::Continue(())
            }
            _ => ControlFlow::Break(()),
        }
    });
    if pieces.is_empty() {
        return Vec::new();
    }
    pieces.reverse();
    let below = LineNo(line.0 + 1);
    screen.scan(below, Toward::Newer, |at, text| {
        let mut lower = Piece::of(at, text, cols);
        let upper = pieces.last().filter(|upper| upper.line.0 + 1 == at.0);
        match upper.and_then(|upper| seam(upper.edges, lower.edges)) {
            Some(indent) if pieces.len() < SEAMED => {
                lower.indent = indent;
                pieces.push(lower);
                ControlFlow::Continue(())
            }
            _ => ControlFlow::Break(()),
        }
    });
    // Their texts joined, each from its indent.
    let mut joined = String::new();
    let mut starts = Vec::with_capacity(pieces.len());
    for piece in &pieces {
        starts.push(joined.len());
        joined.push_str(&piece.text[piece.indent..]);
    }
    let detected = detect(&joined);
    if detected.is_empty() {
        return Vec::new();
    }
    // Each link's start and end as a piece and a byte of its text: an end
    // in the piece of the byte before it.
    let place = |offset: usize, probe: usize| {
        let piece = starts
            .partition_point(|&start| start <= probe)
            .saturating_sub(1);
        (piece, offset - starts[piece] + pieces[piece].indent)
    };
    let ends: Vec<(usize, usize)> = detected
        .iter()
        .flat_map(|link| [place(link.start, link.start), place(link.end, link.end - 1)])
        .collect();
    let mut cells = vec![0; ends.len()];
    let mut read = 0;
    screen.scan(pieces[0].line, Toward::Newer, |at, text| {
        if let Some(piece) = pieces.iter().position(|piece| piece.line == at) {
            for (cell, &(of, byte)) in cells.iter_mut().zip(&ends) {
                if of == piece {
                    *cell = text.cell_at(byte);
                }
            }
        }
        read += 1;
        if read < pieces.len() {
            ControlFlow::Continue(())
        } else {
            ControlFlow::Break(())
        }
    });
    let point = |end: usize| TextPoint {
        line: pieces[ends[end].0].line,
        col: cells[end],
    };
    detected
        .iter()
        .enumerate()
        .map(|(index, link)| Found {
            start: point(2 * index),
            end: point(2 * index + 1),
            link: Link {
                kind: link.kind,
                target: target(link.kind, &joined[link.start..link.end]),
            },
        })
        .collect()
}

/// The runs of `row`'s cells the program wrote under one `http(s)`
/// hyperlink, by cell of the row's line.
pub fn hyperlinks(row: &ShownRow<'_>) -> Vec<Found> {
    let written = written(row).into_iter();
    written
        .map(|(cells, uri)| hyperlink(row, cells, uri))
        .collect()
}

/// The one of [`hyperlinks`] on cell `cell` of the row's line.
pub(crate) fn hyperlink_at(row: &ShownRow<'_>, cell: u32) -> Result<Option<Found>, TooLong> {
    let mut written = written(row).into_iter();
    match written.find(|(cells, _)| cells.contains(&cell)) {
        Some((_, uri)) if uri.len() > LONGEST => Err(TooLong),
        Some((cells, uri)) => Ok(Some(hyperlink(row, cells, uri))),
        None => Ok(None),
    }
}

fn hyperlink(row: &ShownRow<'_>, cells: Range<u32>, uri: &str) -> Found {
    let point = |col| TextPoint {
        line: row.id.line,
        col,
    };
    Found {
        start: point(cells.start),
        end: point(cells.end),
        link: Link {
            kind: LinkKind::Url,
            target: uri.to_owned(),
        },
    }
}

/// Each run's cells of the row's line, and its URI.
fn written<'a>(row: &'a ShownRow<'_>) -> Vec<(Range<u32>, &'a str)> {
    let mut runs = Vec::new();
    let mut open: Option<(u32, &str)> = None;
    let cells = row.row.cells();
    // One past the last cell closes the run still open.
    for col in 0..=cells.len() {
        let uri = match cells.get(col) {
            // A wide character's spacer is its head's.
            Some(cell) if cell.flags().wide_char_spacer() => open.map(|(_, open)| open),
            Some(cell) => cell.hyperlink().filter(|uri| web(uri)),
            None => None,
        };
        let col = row.start + col as u32;
        if open.map(|(_, open)| open) != uri {
            if let Some((start, uri)) = open.take() {
                runs.push((start..col, uri));
            }
            open = uri.map(|uri| (col, uri));
        }
    }
    runs
}

/// What of `links` lies on `row`, each cut to its part there: none of the
/// rows beside it is reached from it.
pub fn on_row(links: Vec<Found>, row: Unit) -> Vec<Found> {
    let cut = |found: Found| Found {
        start: found.start.max(row.start),
        end: found.end.min(row.end),
        ..found
    };
    let links = links.into_iter().map(cut);
    links.filter(|found| found.start < found.end).collect()
}

/// The link of `links` at `point`: one holding its cell, else — with `pad`
/// cells of slack at its ends — one near it. A link across lines holds
/// every cell of the lines between.
pub fn link_at(links: &[Found], point: TextPoint, pad: u32) -> Option<&Found> {
    let near = |pad: u32| {
        move |found: &&Found| {
            let start = TextPoint {
                col: found.start.col.saturating_sub(pad),
                ..found.start
            };
            let end = TextPoint {
                col: found.end.col.saturating_add(pad),
                ..found.end
            };
            (start..end).contains(&point)
        }
    };
    links
        .iter()
        .find(near(0))
        .or_else(|| links.iter().find(near(pad)))
}

/// Whether a hyperlink's URI leads to a web page.
fn web(uri: &str) -> bool {
    let lower = uri.get(..8).unwrap_or(uri).to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

// ---- the scanner ----
//
// The rules as regular expressions, which the scanner follows case for
// case (`\w` and `\d` ASCII, `\s` the JavaScript set):
//
//   URL   \bhttps?://[^\s'"`<>()[\]{}]+   less trailing [.,;:!?)\]}'"]+
//   PATH  (?<![\w@%+./~-]) (ABS | REL) (?::\d+(?::\d+)?)?
//   ABS   (?:~|\.\.?)?/(?:[\w.@%+-]+/)*[\w.@%+-]+
//   REL   (?:[\w@%+-]+/)+[\w@%+-]+(?:\.[\w@%+-]+)+

fn word(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_'
}

/// JavaScript's `\s`.
fn space(ch: char) -> bool {
    matches!(
        ch,
        '\t' | '\n' | '\u{0B}' | '\u{0C}' | '\r' | ' ' | '\u{A0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200A}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202F}'
                | '\u{205F}'
                | '\u{3000}'
                | '\u{FEFF}'
    )
}

/// What no link has in it: a URL ends before it, and a path's characters are
/// none of these.
fn breaks(ch: char) -> bool {
    space(ch) || "'\"`<>()[]{}".contains(ch)
}

/// A character of an absolute path's segment.
fn seg(ch: char) -> bool {
    word(ch) || matches!(ch, '.' | '@' | '%' | '+' | '-')
}

/// A character of a relative path's segment: no dot.
fn rel(ch: char) -> bool {
    word(ch) || matches!(ch, '@' | '%' | '+' | '-')
}

/// A character a path may not follow.
fn glued(ch: char) -> bool {
    word(ch) || matches!(ch, '@' | '%' | '+' | '.' | '/' | '~' | '-')
}

/// The character at byte `at` of `text`.
fn at(text: &str, at: usize) -> Option<char> {
    text.get(at..).and_then(|rest| rest.chars().next())
}

/// The character before byte `at` of `text`.
fn before(text: &str, at: usize) -> Option<char> {
    text[..at].chars().next_back()
}

/// Where a run of `class` characters from byte `from` ends.
fn run(text: &str, from: usize, class: fn(char) -> bool) -> usize {
    text[from..]
        .char_indices()
        .find(|&(_, ch)| !class(ch))
        .map_or(text.len(), |(at, _)| from + at)
}

fn urls(text: &str) -> Vec<Detected> {
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(offset) = text[from..].find("http") {
        let start = from + offset;
        let rest = &text[start..];
        let scheme = if rest.starts_with("https://") {
            8
        } else if rest.starts_with("http://") {
            7
        } else {
            0
        };
        let boundary = before(text, start).is_none_or(|ch| !word(ch));
        let body = start + scheme;
        let end = run(text, body, |ch| !breaks(ch));
        if scheme == 0 || !boundary || end == body {
            from = start + 1;
            continue;
        }
        let kept = text[start..end].trim_end_matches(|ch| ".,;:!?)]}'\"".contains(ch));
        if !kept.is_empty() {
            found.push(Detected {
                start,
                end: start + kept.len(),
                kind: LinkKind::Url,
            });
        }
        from = end;
    }
    found
}

fn paths(text: &str) -> Vec<Detected> {
    let mut found = Vec::new();
    let mut start = 0;
    while start < text.len() {
        let free = before(text, start).is_none_or(|ch| !glued(ch));
        let end = free
            .then(|| absolute(text, start).or_else(|| relative(text, start)))
            .flatten();
        match end {
            Some(end) => {
                let end = line_col(text, end).unwrap_or(end);
                found.push(Detected {
                    start,
                    end,
                    kind: LinkKind::Path,
                });
                start = end;
            }
            None => start += at(text, start).map_or(1, char::len_utf8),
        }
    }
    found
}

/// ABS from byte `start`: where it ends, if it matches.
fn absolute(text: &str, start: usize) -> Option<usize> {
    // The prefix `~`, `..` or `.`, longest first, else none.
    let rest = &text[start..];
    let prefixes: &[usize] = if rest.starts_with('~') {
        &[1, 0]
    } else if rest.starts_with("..") {
        &[2, 1, 0]
    } else if rest.starts_with('.') {
        &[1, 0]
    } else {
        &[0]
    };
    prefixes.iter().find_map(|&prefix| {
        let slash = start + prefix;
        (at(text, slash) == Some('/'))
            .then(|| segments(text, slash + 1, seg))
            .flatten()
    })
}

/// REL from byte `start`: where it ends, if it matches.
fn relative(text: &str, start: usize) -> Option<usize> {
    let mut from = start;
    let mut dirs = 0;
    // Each `seg/` it can take, then the name.
    loop {
        let end = run(text, from, rel);
        if end == from {
            return None;
        }
        if at(text, end) == Some('/') {
            from = end + 1;
            dirs += 1;
            continue;
        }
        if dirs == 0 {
            return None;
        }
        // The name, then one or more `.ext`.
        let mut end = end;
        let mut exts = 0;
        while at(text, end) == Some('.') {
            let ext = run(text, end + 1, rel);
            if ext == end + 1 {
                break;
            }
            end = ext;
            exts += 1;
        }
        return (exts > 0).then_some(end);
    }
}

/// `(?:S+/)*S+` from byte `from` for segment class `S`: where it ends —
/// after the last segment that is followed by nothing it can take — if
/// it takes one at all.
fn segments(text: &str, from: usize, class: fn(char) -> bool) -> Option<usize> {
    let mut end = run(text, from, class);
    if end == from {
        return None;
    }
    while at(text, end) == Some('/') {
        let next = run(text, end + 1, class);
        if next == end + 1 {
            break;
        }
        end = next;
    }
    Some(end)
}

/// `:\d+(:\d+)?` from byte `from`: where it ends, if it is there.
fn line_col(text: &str, from: usize) -> Option<usize> {
    let digits = |from: usize| {
        (at(text, from) == Some(':'))
            .then(|| run(text, from + 1, |ch| ch.is_ascii_digit()))
            .filter(|&end| end > from + 1)
    };
    let line = digits(from)?;
    Some(digits(line).unwrap_or(line))
}

#[cfg(test)]
mod tests;
