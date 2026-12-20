//! The text a link is looked for in, with no whole line held: a line's part
//! around a cell with nothing in it that ends a link, and the parts the
//! lines beside it go on with.
//!
//! No link reaches past such a character, and one before a link changes
//! nothing in what it is: what is found in the parts joined is what would be
//! in the whole lines.

use std::ops::Range;

use keepdeck_vt::{LineNo, LineText};

use super::{at, breaks, detect, target, Edges, Found, Link, TooLong, LONGEST, MAPPED};
use crate::domain::frame::TextPoint;

/// Where in a line its part is taken from.
#[derive(Clone, Copy, Debug)]
pub(crate) enum At {
    /// Around this cell: on the indent of a line that may go on from the one
    /// before it, from past the indent; past its text's end, from that end.
    Cell(u32),
    /// From where it goes on from the line before.
    Start,
    /// Up to its text's end, where the next line goes on from it.
    End,
}

/// A part of one line's text with nothing in it that ends a link.
#[derive(Clone, Debug)]
pub(crate) struct Part {
    pub edges: Edges,
    /// It starts where its line goes on from the one before.
    pub first: bool,
    /// It ends where its line's text does.
    pub last: bool,
    /// The cells it takes of its line.
    pub cells: Range<u32>,
    text: Box<str>,
    steps: Box<[Step]>,
}

/// Clusters of as many bytes and as many cells each, one after another: the
/// first one's byte in the part's text, and its cell in the line.
#[derive(Clone, Copy, Debug)]
struct Step {
    byte: u32,
    cell: u32,
    bytes: u16,
    cells: u16,
}

impl Step {
    fn cell_at(&self, byte: usize) -> u32 {
        let clusters = (byte - self.byte as usize) / usize::from(self.bytes);
        self.cell + clusters as u32 * u32::from(self.cells)
    }
}

impl Part {
    /// The part of the line of `text` and `edges` taken from `from`; none on
    /// a cell that ends a link.
    pub fn of(text: &LineText<'_>, edges: Edges, from: At) -> Result<Option<Part>, TooLong> {
        let body = text.text();
        let last_of = |end: usize| body[..end].char_indices().next_back().map_or(0, |(at, _)| at);
        let seed = match from {
            At::Cell(cell) => {
                let cluster = text.clusters().find(|cluster| cell < cluster.cells.end);
                match (cluster, edges.indent()) {
                    (Some(cluster), Some(indent)) if cluster.bytes.start < indent => indent,
                    // A cell is in a link when its cluster's end is.
                    (Some(cluster), _) => last_of(cluster.bytes.end),
                    (None, _) => last_of(body.len()),
                }
            }
            At::Start => edges.entry().unwrap_or(0),
            At::End => body.len(),
        };
        if matches!(from, At::Cell(_)) && at(body, seed).is_some_and(breaks) {
            return Ok(None);
        }
        let start = body[..seed]
            .char_indices()
            .rev()
            .find(|&(_, ch)| breaks(ch))
            .map_or(0, |(at, ch)| at + ch.len_utf8());
        let end = body[seed..].find(breaks).map_or(body.len(), |at| seed + at);
        if end - start > LONGEST {
            return Err(TooLong);
        }
        Ok(Some(Part {
            edges,
            first: edges.entry() == Some(start),
            last: end == body.len(),
            cells: text.cell_at(start)..text.cell_at(end),
            text: body[start..end].into(),
            steps: steps(text, start..end)?,
        }))
    }

    /// Whether the part around `cell` of its line is this one.
    pub fn holds(&self, cell: u32) -> bool {
        self.cells.contains(&cell)
            || (cell >= self.cells.end && self.last)
            || (cell < self.cells.start && self.first && self.edges.indent().is_some())
    }

    /// The bytes of its text.
    pub fn bytes(&self) -> usize {
        self.text.len()
    }

    /// The bytes its steps take.
    pub fn mapped(&self) -> usize {
        std::mem::size_of_val(&*self.steps)
    }

    /// The cell of its line byte `byte` of its text stands at: one past the
    /// cluster that ends there, for the end of what byte `within` is of.
    fn cell_at(&self, byte: usize, within: usize) -> u32 {
        let step = self
            .steps
            .partition_point(|step| step.byte as usize <= within);
        self.steps[step - 1].cell_at(byte)
    }
}

/// The steps of the clusters of `text` in its bytes `range`.
fn steps(text: &LineText<'_>, range: Range<usize>) -> Result<Box<[Step]>, TooLong> {
    let mut steps: Vec<Step> = Vec::new();
    for cluster in text.clusters() {
        if cluster.bytes.end <= range.start {
            continue;
        }
        if cluster.bytes.start >= range.end {
            break;
        }
        // Of a cluster the part takes some of, all its bytes to its end are
        // counted: what ends inside it ends before its cells.
        let start = cluster.bytes.start.max(range.start);
        let step = Step {
            byte: u32::try_from(start - range.start).map_err(|_| TooLong)?,
            cell: cluster.cells.start,
            bytes: u16::try_from(cluster.bytes.end - start).map_err(|_| TooLong)?,
            cells: u16::try_from(cluster.cells.end - cluster.cells.start).map_err(|_| TooLong)?,
        };
        let goes_on = steps.last().is_some_and(|last| {
            (last.bytes, last.cells) == (step.bytes, step.cells)
                && last.cell_at(step.byte as usize) == step.cell
        });
        if !goes_on {
            if (steps.len() + 1) * size_of::<Step>() > MAPPED {
                return Err(TooLong);
            }
            steps.push(step);
        }
    }
    Ok(steps.into())
}

/// The URL or the path on `cell` in the text `parts` make, in order, each
/// going on from the one before. It holds every cell of the lines between
/// its ends.
pub(crate) fn find<'a>(
    parts: impl Iterator<Item = (LineNo, &'a Part)>,
    cell: TextPoint,
) -> Option<Found> {
    let mut joined = String::new();
    let mut pieces: Vec<(usize, LineNo, &Part)> = Vec::new();
    for (line, part) in parts.filter(|(_, part)| !part.text.is_empty()) {
        pieces.push((joined.len(), line, part));
        joined.push_str(&part.text);
    }
    // An end is in the line of the byte before it.
    let point = |byte: usize, within: usize| {
        let piece = pieces.partition_point(|&(start, ..)| start <= within);
        let (start, line, part) = pieces[piece - 1];
        TextPoint {
            line,
            col: part.cell_at(byte - start, within - start),
        }
    };
    detect(&joined).into_iter().find_map(|link| {
        let start = point(link.start, link.start);
        let end = point(link.end, link.end - 1);
        (start..end).contains(&cell).then(|| Found {
            start,
            end,
            link: Link {
                kind: link.kind,
                target: target(link.kind, &joined[link.start..link.end]),
            },
        })
    })
}
