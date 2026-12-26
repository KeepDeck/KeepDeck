//! The links in a terminal's text, the rules of "what is a link":
//!
//! - **A hyperlink** the program wrote (OSC 8) with an `http(s)` URI: the
//!   run of a row's cells written under it ([`hyperlink_at`]). One whose
//!   address is not told or is too long ([`address`]) leads nowhere, whatever
//!   its scheme, and no link in its text is taken for it.
//! - **A URL or a path** in a line's text ([`detect`]). Detection is
//!   conservative, to keep false links rare: a URL is `http(s)://` and what
//!   follows up to a space, a quote or a bracket, less the punctuation that
//!   ends a sentence; a path is absolute, or starts `./`, `../` or `~/`, or
//!   is a relative path of several segments ending in a name with an
//!   extension, never in the middle of a word, with no space in it, and
//!   may end in `:line` or `:line:col` — part of the link, not of where it
//!   leads ([`Link`]). Plain words and `and/or`, `n/a` are no links.
//! - **Across a program's own wrap** ([`seam`]): a line's text goes on in
//!   the next line's when the program wrapped a long token itself, as an
//!   agent wraps a long path with a hanging indent — the line filled its last
//!   row to the terminal's edge as it was written, whatever the width is now,
//!   and ends in a link's character, and the next line, past the spaces it is
//!   indented by, resumes with one, or with a comma and one right after it, as
//!   a URL may. The indent is not the link's. A line that starts with a URL's
//!   scheme there is an address of its own, not the rest of one, unless the
//!   line before ends in `=`, as a URL that takes another for a value. Nor is
//!   one that starts with a list's marker, `- `, or with a comma before a
//!   scheme, the rest of anything. A line too long to store whole goes on in
//!   the next, whatever that starts with.
//! - **By parts** ([`stretch`]): a link is read with no whole line held, as
//!   far as its own characters go and in no more than [`LONGEST`] bytes — one
//!   longer than that is none.
//! - **A reference** the app knows by its looks ([`FindReferences`]), where
//!   it is no part of a URL or a path. It is short, and one cut wrong is
//!   another whole one: it is looked for in whole words, on across lines only
//!   where the terminal itself goes on, never across a program's own wrap,
//!   and one such a wrap may have cut — a digit goes on below it — is none.
//!
//! The link under a cell is the hyperlink first, then the text's; one under
//! the pointer is exact, one a click opens forgives a cell either side
//! ([`PAD`]).

mod stretch;

pub(crate) use stretch::{find, find_reference, names, At, Extent, Part};

use std::ops::Range;

use keepdeck_vt::{Cell, LineText, ShownRow};
use serde::Serialize;
use ts_rs::TS;

use super::frame::TextPoint;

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
    /// Something of the app's own, named in the text: its name.
    Reference,
}

/// Where a text names what the app refers to: the bytes of each name, in
/// order. A name is told by its word alone, from one space to the next: such
/// a word is asked about, never a whole line.
pub type FindReferences = fn(&str) -> Vec<Range<usize>>;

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

/// The longest address a link read by parts leads to, and the most text it is
/// looked for in, in bytes.
pub const LONGEST: usize = 64 * 1024;

/// The most bytes that tell where the cells of that text are.
pub const MAPPED: usize = 64 * 1024;

/// An address, or the text it would be in, past [`LONGEST`] or [`MAPPED`]; or
/// an address the cells were read without.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TooLong;

/// The URLs and paths in `text`, in order. A path inside a URL is the
/// URL's.
pub fn detect(text: &str) -> Vec<Detected> {
    let urls = urls(text);
    let paths = paths(text);
    if paths.is_empty() {
        return urls;
    }
    if urls.is_empty() {
        return paths;
    }
    // Both scans advance in byte order. The first URL that has not ended
    // before this path is the only one we need to check for overlap.
    let mut links = Vec::with_capacity(urls.len() + paths.len());
    let mut urls = urls.into_iter().peekable();
    for path in paths {
        while let Some(url) = urls.next_if(|url| url.end <= path.start) {
            links.push(url);
        }
        if urls.peek().is_none_or(|url| path.end <= url.start) {
            links.push(path);
        }
    }
    links.extend(urls);
    links
}

/// What a link found as `text` leads to: a URL itself, a path without its
/// `:line(:col)`.
pub fn target(kind: LinkKind, text: &str) -> String {
    match kind {
        LinkKind::Url | LinkKind::Reference => text.to_owned(),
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

/// What starts an item of a list. A hyphen with no space after it may be a
/// link's.
const ITEM: &str = "- ";

/// What of a line's text tells whether it goes on into the next line, and
/// from the one before ([`seam`]).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Edges {
    /// It ends in a link's character.
    linked: bool,
    /// Its last row was full as it was written. A part of a longer line cut
    /// off the rest is told not to be.
    filled: bool,
    /// It ends in `=`: a URL may come next as a value.
    asks: bool,
    continues: bool,
    /// The bytes of the spaces it is indented by, when a token may go on
    /// there ([`start`]).
    resumes: Option<u32>,
    /// The last cell of what comes there that starts a text of its own.
    starts: Option<u32>,
}

impl Edges {
    /// Of `text`, a line's.
    pub(crate) fn of(text: &LineText<'_>) -> Edges {
        let body = text.text();
        let last = body.chars().next_back();
        let indent = body.len() - body.trim_start_matches(' ').len();
        let (resumes, starts) = start(&body[indent..]);
        Edges {
            linked: last.is_some_and(linked),
            filled: text.filled(),
            asks: last == Some('='),
            continues: text.continues(),
            resumes: u32::try_from(indent).ok().filter(|_| resumes),
            starts: starts.map(|last| text.cell_at(indent + last)),
        }
    }

    /// Whether the program wrapped a token at its end, if the next line
    /// resumes one.
    fn brims(self) -> bool {
        self.linked && self.filled
    }

    /// Whether a next line of another text may be what it went on into: the
    /// program wrapped it, or it reaches the edge of the screen now, as
    /// `full` tells, and may be a part whose rest was written over.
    pub(crate) fn may_go_on(self, full: bool) -> bool {
        self.linked && (self.filled || full)
    }

    pub(crate) fn continues(self) -> bool {
        self.continues
    }

    /// The last cell of what it starts with past its indent that tells it is a
    /// text of its own: a URL's scheme, a list's marker, or a comma and what is
    /// no link's after it.
    pub(crate) fn starts(self) -> Option<u32> {
        self.starts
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

/// Whether a character may be in a link: what a token a program wrapped
/// ends and resumes with — no space, no tree's glyph.
fn linked(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || "._@%+:~/#?&=-".contains(ch)
}

/// Whether a token may go on in `text`, a line's past its indent, and the last
/// byte of what it starts with that tells it is a text of its own. A URL's
/// scheme is both: it may be another's value.
fn start(text: &str) -> (bool, Option<usize>) {
    if text.starts_with(ITEM) {
        return (false, Some(ITEM.len() - 1));
    }
    // A URL's comma, if the URL goes on right after it.
    let comma = usize::from(text.starts_with(','));
    let resumes = at(text, comma).is_some_and(linked);
    match scheme(&text[comma..]) {
        Some(bytes) => (comma == 0, Some(comma + bytes - 1)),
        None => (resumes, (comma > 0 && !resumes).then_some(comma)),
    }
}

/// Where `lower`'s text goes on from that of `upper`, the line before it:
/// from its start when it continues it, however full `upper` is; from past its
/// indent when the program wrapped a token itself — `upper` filled its last row
/// to the edge and ends in a link's character, and a token may go on in
/// `lower` past the spaces it is indented by ([`start`]), but not with a URL's
/// scheme unless `upper` ends in `=`; else it does not.
pub(crate) fn seam(upper: Edges, lower: Edges) -> Option<usize> {
    let wrapped = upper.brims() && (upper.asks || lower.starts.is_none());
    lower.entry().filter(|_| lower.continues || wrapped)
}

/// Where the hyperlink the program wrote on `cell` leads; none where there is
/// no hyperlink. One the cell only says is there and one past [`LONGEST`] are
/// the same: nothing more of them may be told.
pub(crate) fn address(cell: &Cell) -> Option<Result<&str, TooLong>> {
    cell.has_hyperlink().then(|| {
        let told = cell.hyperlink().filter(|uri| uri.len() <= LONGEST);
        told.ok_or(TooLong)
    })
}

/// The hyperlink the program wrote on cell `cell` of the row's line, with an
/// `http(s)` URI: the whole run of the row's cells written under it.
pub(crate) fn hyperlink_at(row: &ShownRow<'_>, cell: u32) -> Result<Option<Found>, TooLong> {
    let mut written = written(row).into_iter();
    match written.find(|(cells, _)| cells.contains(&cell)) {
        Some((cells, address)) => Ok(Some(hyperlink(row, cells, address?))),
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

/// Each run's cells of the row's line, and its address: one of a web page, or
/// one that opens nothing.
fn written<'a>(row: &'a ShownRow<'_>) -> Vec<(Range<u32>, Result<&'a str, TooLong>)> {
    let mut runs = Vec::new();
    let mut open: Option<(u32, Result<&str, TooLong>)> = None;
    let cells = row.row.cells();
    // One past the last cell closes the run still open.
    for col in 0..=cells.len() {
        let address = match cells.get(col) {
            // A wide character's spacer is its head's.
            Some(cell) if cell.flags().wide_char_spacer() => open.map(|(_, open)| open),
            Some(cell) => match address(cell) {
                Some(Ok(uri)) if !web(uri) => None,
                address => address,
            },
            None => None,
        };
        let col = row.start + col as u32;
        if open.map(|(_, open)| open) != address {
            if let Some((start, address)) = open.take() {
                runs.push((start..col, address));
            }
            open = address.map(|address| (col, address));
        }
    }
    runs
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

/// The bytes of the scheme of the URL `text` starts with, if it does.
fn scheme(text: &str) -> Option<usize> {
    let schemes = ["https://", "http://"];
    let found = schemes.iter().find(|scheme| text.starts_with(**scheme));
    found.map(|scheme| scheme.len())
}

fn urls(text: &str) -> Vec<Detected> {
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(offset) = text[from..].find("http") {
        let start = from + offset;
        // A false prefix must never scan the remainder of the word.
        // Another scheme may start immediately after these four bytes.
        from = start + "http".len();
        let Some(length) = scheme(&text[start..]) else {
            continue;
        };
        if before(text, start).is_some_and(word) {
            continue;
        }
        let body = start + length;
        let end = run(text, body, |ch| !breaks(ch));
        if end == body {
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
