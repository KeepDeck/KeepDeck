//! A position always belongs to its original comparison. New matches
//! describe where to display a thread, never where to overwrite its anchor.
use super::wire::{GitComparison, GitContent, GitFailure, GitFileVersion, GitLineEdit, GitName};
use keepdeck_discussions_api::anchor::{
    Anchor, Comparison, Context, Excerpt, File, GitAnchor, Location, Side,
};
use std::ops::Range;

fn bytes(path: &GitName) -> &[u8] {
    match path {
        GitName::Text(name) => name.as_bytes(),
        GitName::Raw { bytes } => bytes,
    }
}

fn text(file: &GitFileVersion) -> Result<&str, GitFailure> {
    match &file.content {
        GitContent::Text { text } => Ok(text),
        _ => Err(GitFailure::RangeUnsupported),
    }
}

// Use the diff's line convention even for CRLF and an unterminated last line.
// Keep only the four boundary offsets. An anchor does not need a line table.
fn excerpt(body: &str, lines: Range<u32>) -> Result<Excerpt, GitFailure> {
    if lines.is_empty() {
        return Err(GitFailure::Stale);
    }
    let mut offset = 0;
    let mut start = None;
    let mut end = None;
    let mut left = 0;
    let mut right = body.len();
    for (i, line) in body.split_inclusive('\n').enumerate() {
        let i = i as u32;
        if i == lines.start.saturating_sub(3) {
            left = offset;
        }
        if i == lines.start {
            start = Some(offset);
        }
        if i == lines.end.saturating_add(3) {
            right = offset;
            break;
        }
        offset += line.len();
        if i + 1 == lines.end {
            end = Some(offset);
        }
    }
    let span = start.ok_or(GitFailure::Stale)?..end.ok_or(GitFailure::Stale)?;
    Excerpt::capture(body, span, left..right).ok_or(GitFailure::RangeTooLarge)
}

// Find the corresponding block on the opposite side. Include whole
// replacements, including a zero-length side for insertions/deletions.
fn project(edits: &[GitLineEdit], side: Side, at: u32, end: bool) -> u32 {
    let (mut a, mut b) = (0, 0);
    for e in edits {
        let (from, n, to, m) = match side {
            Side::Before => (e.before, e.removed, e.after, e.added),
            Side::After => (e.after, e.added, e.before, e.removed),
        };
        if at < from || (at == from && end) {
            break;
        }
        if at < from + n {
            return if end { to + m } else { to };
        }
        (a, b) = (from + n, to + m);
    }
    b + (at - a)
}

fn context(body: &str, lines: Range<u32>) -> Result<Context, GitFailure> {
    let first = lines.start.saturating_sub(3);
    let count = lines.end.saturating_add(3).saturating_sub(first);
    let mut text = String::new();
    for line in body
        .split_inclusive('\n')
        .skip(first as usize)
        .take(count as usize)
    {
        if line.len() + text.len() > 16 * 1024 {
            return Err(GitFailure::RangeTooLarge);
        }
        text.push_str(line);
    }
    Ok(Context {
        first_line: first,
        text,
    })
}

pub(crate) fn capture(
    pair: &GitComparison,
    source: Comparison,
    comparison: [u8; 32],
    side: Side,
    lines: Range<u32>,
    digest: impl Fn(Side, &str) -> [u8; 32],
) -> Result<Anchor, GitFailure> {
    let selected = match side {
        Side::Before => &pair.before,
        Side::After => &pair.after,
    };
    let excerpt = excerpt(
        text(selected.as_ref().ok_or(GitFailure::Stale)?)?,
        lines.clone(),
    )?;
    let make = |file: &GitFileVersion, which: Side| -> Result<File, GitFailure> {
        let body = text(file)?;
        let other = if side != which {
            let edits = pair.edits.as_deref().ok_or(GitFailure::RangeUnsupported)?;
            let span =
                project(edits, side, lines.start, false)..project(edits, side, lines.end, true);
            Some(context(body, span)?)
        } else {
            None
        };
        Ok(File {
            path: bytes(&file.path).to_vec(),
            mode: file.mode,
            oid: file.oid.clone(),
            content: digest(which, body),
            context: other,
        })
    };
    let anchor = Anchor::GitV1(Box::new(GitAnchor {
        source,
        comparison,
        side,
        lines: lines.clone(),
        excerpt,
        before: pair
            .before
            .as_ref()
            .map(|f| make(f, Side::Before))
            .transpose()?,
        after: pair
            .after
            .as_ref()
            .map(|f| make(f, Side::After))
            .transpose()?,
    }));
    anchor.valid().then_some(anchor).ok_or(GitFailure::Stale)
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize)]
#[serde(tag = "kind", content = "lines", rename_all = "camelCase")]
pub enum Position {
    Exact(Range<u32>),
    Moved(Range<u32>),
    Ambiguous,
    Missing,
    Unavailable,
}

pub(crate) fn locate(
    anchor: &GitAnchor,
    current: &GitFileVersion,
    renamed_from: Option<&GitName>,
    digest: impl Fn(&str) -> [u8; 32],
) -> Position {
    let original = match anchor.side {
        Side::Before => &anchor.before,
        Side::After => &anchor.after,
    };
    let (Some(original), Ok(body)) = (original, text(current)) else {
        return Position::Unavailable;
    };
    let same = original.path == bytes(&current.path);
    if !same && renamed_from.map(bytes) != Some(original.path.as_slice()) {
        return Position::Unavailable;
    }
    // Identical bytes preserve the exact line even when two blocks are
    // indistinguishable as text. A confirmed rename changes only its path.
    if digest(body) == original.content {
        return if same {
            Position::Exact(anchor.lines.clone())
        } else {
            Position::Moved(anchor.lines.clone())
        };
    }
    let offset = match anchor.excerpt.locate(Some(body)) {
        Location::Unique(span) => span.start,
        Location::Missing => return Position::Missing,
        Location::Ambiguous => return Position::Ambiguous,
        Location::Unavailable => return Position::Unavailable,
    };
    let mut start = 0;
    for (i, line) in body.split_inclusive('\n').enumerate() {
        if start == offset {
            let span = i as u32..i as u32 + anchor.lines.len() as u32;
            return if excerpt(body, span.clone()).is_ok_and(|e| e.quote == anchor.excerpt.quote) {
                Position::Moved(span)
            } else {
                Position::Missing
            };
        }
        start += line.encode_utf16().count() as u32;
        if start > offset {
            break;
        }
    }
    Position::Missing
}
