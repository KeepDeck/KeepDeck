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
//!
//! The link under a cell is the hyperlink first, then the text's
//! ([`link_at`]); one under the pointer is exact, one a click opens forgives
//! a cell either side ([`PAD`]).

use keepdeck_vt::{LineNo, LineText, ShownRow};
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

/// The URLs and paths in logical line `line`'s text, by cell.
pub fn in_text(line: LineNo, text: &LineText<'_>) -> Vec<Found> {
    let point = |byte| TextPoint {
        line,
        col: text.cell_at(byte),
    };
    detect(text.text())
        .into_iter()
        .map(|found| Found {
            start: point(found.start),
            end: point(found.end),
            link: Link {
                kind: found.kind,
                target: target(found.kind, &text.text()[found.start..found.end]),
            },
        })
        .collect()
}

/// The runs of `row`'s cells the program wrote under one `http(s)`
/// hyperlink, by cell of the row's line.
pub fn hyperlinks(row: &ShownRow<'_>) -> Vec<Found> {
    let mut found: Vec<Found> = Vec::new();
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
        let col = col as u32;
        if open.map(|(_, open)| open) != uri {
            if let Some((start, target)) = open.take() {
                found.push(Found {
                    start: TextPoint {
                        line: row.id.line,
                        col: row.start + start,
                    },
                    end: TextPoint {
                        line: row.id.line,
                        col: row.start + col,
                    },
                    link: Link {
                        kind: LinkKind::Url,
                        target: target.to_owned(),
                    },
                });
            }
            open = uri.map(|uri| (col, uri));
        }
    }
    found
}

/// The link of `links` at `point`: one holding its cell, else — with `pad`
/// cells of slack — one near it.
pub fn link_at(links: &[Found], point: TextPoint, pad: u32) -> Option<&Found> {
    let near = |pad: u32| {
        move |found: &&Found| {
            found.start.line == point.line
                && found.start.col.saturating_sub(pad) <= point.col
                && point.col < found.end.col.saturating_add(pad)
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
        let end = run(text, body, |ch| !space(ch) && !"'\"`<>()[]{}".contains(ch));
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
