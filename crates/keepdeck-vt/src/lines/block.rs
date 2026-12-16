//! A block: consecutive lines and the palette their styles share. The open
//! block — the history's hot tail — is a builder; it closes at 256 lines or
//! 64 KiB of text into one immutable body, which a `BlockView` reads in
//! place, and which may be packed after (`pack`).
//!
//! A body is little-endian: six `u32`s (lines, styles, and the lengths of
//! the palette, the text, the runs and the layout), each style's start in
//! the palette, the palette, each line's three ends (text, runs, layout),
//! then the text, the runs and the layout.

use std::collections::BTreeMap;
use std::sync::Arc;

use super::line::{encode, rows_at, Encoded, LineHeader, Palette, Shape, Sink};
use super::numbers::{read_u32, read_u32_verified};
use super::pack::{Cache, Packed, Source, Unpacked};
use super::{Descriptor, GeometryLine, Reserve};
use crate::Row;

mod sections;
pub(crate) use sections::{check_sections, SectionError};

/// A block closes when it holds this many lines…
pub(crate) const BLOCK_LINES: usize = 256;
/// …or this much text.
const BLOCK_TEXT: usize = 64 * 1024;

pub(crate) const HEAD: usize = 6 * 4;
pub(crate) const ENDS_LINE_LEN: usize = 3 * 4;

/// The open block: its lines' bytes as they grow, and the styles they use.
#[derive(Default)]
pub(super) struct Builder {
    text: Vec<u8>,
    runs: Vec<u8>,
    layout: Vec<u8>,
    /// Each line's text, runs and layout ends.
    ends: Vec<u8>,
    palette: Vec<u8>,
    /// Each style's start in `palette`.
    offsets: Vec<u8>,
    /// Each style's id, by its bytes.
    ids: BTreeMap<Vec<u8>, u32>,
}

impl Builder {
    /// Encodes `rows` as the next line.
    pub(super) fn push(&mut self, rows: &[Row]) -> LineHeader {
        let Self {
            text,
            runs,
            layout,
            ends,
            palette,
            offsets,
            ids,
        } = self;
        let header = encode(rows, Sink { text, runs, layout }, &mut |style: &[u8]| {
            if let Some(&id) = ids.get(style) {
                return id;
            }
            let id = (offsets.len() / 4) as u32;
            offsets.extend_from_slice(&(palette.len() as u32).to_le_bytes());
            palette.extend_from_slice(style);
            ids.insert(style.to_vec(), id);
            id
        });
        for end in [text.len(), runs.len(), layout.len()] {
            ends.extend_from_slice(&(end as u32).to_le_bytes());
        }
        header
    }

    fn lines(&self) -> usize {
        self.ends.len() / ENDS_LINE_LEN
    }

    /// Whether it holds as much as a block holds.
    pub(super) fn is_full(&self) -> bool {
        self.lines() >= BLOCK_LINES || self.text.len() >= BLOCK_TEXT
    }

    /// Its lines from `lines` on leave.
    pub(super) fn truncate(&mut self, lines: usize) {
        let view = self.view();
        let (text, runs, layout) = view.starts(lines);
        self.text.truncate(text);
        self.runs.truncate(runs);
        self.layout.truncate(layout);
        self.ends.truncate(lines * ENDS_LINE_LEN);
    }

    pub(super) fn view(&self) -> BlockView<'_> {
        BlockView {
            palette: Palette {
                offsets: &self.offsets,
                bytes: &self.palette,
            },
            ends: &self.ends,
            text: &self.text,
            runs: &self.runs,
            layout: &self.layout,
        }
    }

    /// The closed block's body.
    pub(super) fn close(self) -> Arc<[u8]> {
        let mut body = Vec::with_capacity(
            HEAD + self.offsets.len()
                + self.palette.len()
                + self.ends.len()
                + self.text.len()
                + self.runs.len()
                + self.layout.len(),
        );
        for word in [
            self.lines(),
            self.offsets.len() / 4,
            self.palette.len(),
            self.text.len(),
            self.runs.len(),
            self.layout.len(),
        ] {
            body.extend_from_slice(&(word as u32).to_le_bytes());
        }
        for part in [
            &self.offsets,
            &self.palette,
            &self.ends,
            &self.text,
            &self.runs,
            &self.layout,
        ] {
            body.extend_from_slice(part);
        }
        body.into()
    }
}

struct Sections<'a> {
    lines: usize,
    styles: usize,
    offsets: &'a [u8],
    palette: &'a [u8],
    ends: &'a [u8],
    text: &'a [u8],
    runs: &'a [u8],
    layout: &'a [u8],
}

fn cut<'a>(body: &'a [u8], at: &mut usize, len: usize) -> Option<&'a [u8]> {
    let end = at.checked_add(len)?;
    let part = body.get(*at..end)?;
    *at = end;
    Some(part)
}

impl<'a> Sections<'a> {
    fn of(body: &'a [u8]) -> Option<Self> {
        if body.len() < HEAD {
            return None;
        }
        let word = |at: usize| -> Option<usize> {
            let value = read_u32(body, at.checked_mul(4)?).ok()?;
            usize::try_from(value).ok()
        };
        let lines = word(0)?;
        let styles = word(1)?;
        let palette_len = word(2)?;
        let text_len = word(3)?;
        let runs_len = word(4)?;
        let layout_len = word(5)?;
        let offsets_len = styles.checked_mul(4)?;
        let ends_len = lines.checked_mul(ENDS_LINE_LEN)?;
        let mut at = HEAD;
        let offsets = cut(body, &mut at, offsets_len)?;
        let palette = cut(body, &mut at, palette_len)?;
        let ends = cut(body, &mut at, ends_len)?;
        let text = cut(body, &mut at, text_len)?;
        let runs = cut(body, &mut at, runs_len)?;
        let layout = cut(body, &mut at, layout_len)?;
        if at != body.len() {
            return None;
        }
        Some(Self {
            lines,
            styles,
            offsets,
            palette,
            ends,
            text,
            runs,
            layout,
        })
    }
}

/// A block's bytes, read in place.
#[derive(Clone, Copy)]
pub(super) struct BlockView<'a> {
    palette: Palette<'a>,
    ends: &'a [u8],
    text: &'a [u8],
    runs: &'a [u8],
    layout: &'a [u8],
}

impl<'a> BlockView<'a> {
    /// Reads a closed block's body.
    pub(super) fn of(body: &'a [u8]) -> Self {
        let sections = Sections::of(body).expect("a stored block body");
        Self {
            palette: Palette {
                offsets: sections.offsets,
                bytes: sections.palette,
            },
            ends: sections.ends,
            text: sections.text,
            runs: sections.runs,
            layout: sections.layout,
        }
    }

    /// Where line `index`'s text, runs and layout start.
    fn starts(&self, index: usize) -> (usize, usize, usize) {
        if index == 0 {
            return (0, 0, 0);
        }
        let at = (index - 1) * ENDS_LINE_LEN;
        let word = |at: usize| {
            usize::try_from(read_u32_verified(self.ends, at))
                .expect("a verified line end fits usize")
        };
        (word(at), word(at + 4), word(at + 8))
    }

    /// Line `index`'s bytes.
    pub(super) fn line(&self, index: usize) -> Encoded<'a> {
        let (text, runs, layout) = self.starts(index);
        let (text_end, runs_end, layout_end) = self.starts(index + 1);
        Encoded {
            text: std::str::from_utf8(&self.text[text..text_end])
                .expect("a stored line's text is UTF-8"),
            runs: &self.runs[runs..runs_end],
            layout: &self.layout[layout..layout_end],
        }
    }

    pub(super) fn palette(&self) -> Palette<'a> {
        self.palette
    }
}

/// A block's body: growing while it is the hot tail, then closed, then
/// packed once a packing of it comes back. It is read through the store's
/// cache (`pack::Cache`).
pub(super) enum Body {
    Open(Box<Builder>),
    Closed(Arc<[u8]>),
    Packed(Arc<Packed>),
}

impl Body {
    pub(super) fn source(&self) -> Source<'_> {
        match self {
            Body::Open(builder) => Source::Builder(builder),
            Body::Closed(bytes) => Source::Closed(bytes),
            Body::Packed(packed) => Source::Packed(&packed.bytes),
        }
    }
}

/// A block's held lines' rows at another width than the store's, as
/// counted for the lines `front..end`: right while it holds those.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Counted {
    pub(super) width: usize,
    pub(super) front: usize,
    pub(super) end: usize,
    pub(super) rows: u64,
}

/// One block's accepted spill receipt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Recorded {
    pub(super) reserve: Reserve,
    pub(super) descriptor: Descriptor,
}

/// Consecutive lines, numbered from `base`: those in `front..end` are held.
pub(super) struct Block {
    /// The number of line 0.
    pub(super) base: u64,
    /// Its serial: the store gives it to no other block, and a packing of
    /// its body and the cache know the body by it.
    pub(super) made: u64,
    /// Its body went out to be packed and has not come back.
    pub(super) out: bool,
    pub(super) front: usize,
    pub(super) end: usize,
    headers: Vec<LineHeader>,
    /// The held lines' rows at the store's width.
    pub(super) rows: u64,
    /// Their rows at one other width, as last counted.
    pub(super) other: Option<Counted>,
    pub(super) body: Body,
    pub(super) record: Option<Recorded>,
}

impl Block {
    pub(super) fn new(base: u64, made: u64) -> Self {
        Self {
            base,
            made,
            out: false,
            front: 0,
            end: 0,
            headers: Vec::new(),
            rows: 0,
            other: None,
            body: Body::Open(Box::default()),
            record: None,
        }
    }

    /// Its held lines' rows at `width`, if counted at it for the lines it
    /// holds now: eviction and growth move `front` and `end`, and a line
    /// the open block takes back is dropped with the count.
    pub(super) fn counted(&self, width: usize) -> Option<u64> {
        self.other
            .filter(|counted| {
                (counted.width, counted.front, counted.end) == (width, self.front, self.end)
            })
            .map(|counted| counted.rows)
    }

    /// The number of the line after the last held one.
    pub(super) fn end_number(&self) -> u64 {
        self.base + self.end as u64
    }

    /// Line `index`'s number.
    pub(super) fn number(&self, index: usize) -> u64 {
        self.base + index as u64
    }

    /// The size of the whole original record: every line, held or not.
    pub(super) fn len(&self) -> usize {
        self.headers.len()
    }

    #[cfg(test)]
    pub(super) fn headers(&self) -> &[LineHeader] {
        &self.headers
    }

    /// A borrowed source of this block's bytes for the cache.
    pub(super) fn source(&self) -> Source<'_> {
        self.body.source()
    }

    /// The full original geometry and packed body, when this block is packed:
    /// every line in `0..len()`, including lines outside `front..end`.
    pub(super) fn spill_parts(&self) -> Option<(Box<[GeometryLine]>, Arc<Packed>)> {
        let Body::Packed(packed) = &self.body else {
            return None;
        };
        let geometry = self
            .headers
            .iter()
            .map(GeometryLine::from)
            .collect::<Vec<_>>()
            .into_boxed_slice();
        Some((geometry, Arc::clone(packed)))
    }

    /// Whether this block holds the packed record `descriptor` describes:
    /// its base, full line count and packed body.
    pub(super) fn accepts(&self, descriptor: &Descriptor) -> bool {
        descriptor.base == self.base
            && usize::from(descriptor.lines) == self.len()
            && matches!(self.body, Body::Packed(_))
    }

    /// Line `index`'s hash, for `index` in `0..self.len()`.
    pub(super) fn hash(&self, index: usize) -> u64 {
        self.headers[index].hash
    }

    /// Line `index`'s arrival rows, for `index` in `0..self.len()`.
    pub(super) fn arrival(&self, index: usize) -> u32 {
        self.headers[index].arrival
    }

    /// Line `index`'s shape, only for held `index` in `self.front..self.end`.
    pub(super) fn shape(&self, index: usize) -> Shape {
        self.headers[index].shape()
    }

    /// Line `index`'s current rows, only for held `index` in `self.front..self.end`.
    pub(super) fn rows(&self, index: usize) -> u32 {
        self.headers[index].rows
    }

    /// Adds `header` as the newest held line, updating `end` and the block's
    /// row sum.
    pub(super) fn hold(&mut self, header: LineHeader) {
        self.headers.push(header);
        self.end += 1;
        self.rows += u64::from(header.rows);
    }

    /// Drops the oldest held line, returning its rows and arrival.
    pub(super) fn drop_front(&mut self) -> (u64, u32) {
        let header = self.headers[self.front];
        self.front += 1;
        let rows = u64::from(header.rows);
        self.rows -= rows;
        (rows, header.arrival)
    }

    /// Drops the newest held line, returning its rows and arrival.
    pub(super) fn drop_back(&mut self) -> (u64, u32) {
        let index = self.end - 1;
        let header = self.headers[index];
        self.end -= 1;
        let rows = u64::from(header.rows);
        self.rows -= rows;
        self.trim_open();
        self.other = None;
        (rows, header.arrival)
    }

    /// Counts the held lines in `self.front..self.end` at `width`, updating
    /// their rows and the block's row sum.
    pub(super) fn recount(&mut self, width: usize, cache: &mut Cache) -> u64 {
        let units = self.has_units();
        let Self {
            made,
            front,
            end,
            headers,
            rows: block_rows,
            body,
            ..
        } = self;
        let bytes = units.then(|| cache.take(*made, body.source()));
        let view = bytes.as_ref().map(Unpacked::view);
        let mut total = 0;
        for (offset, header) in headers[*front..*end].iter_mut().enumerate() {
            let index = *front + offset;
            let line_rows = count_line(header.shape(), view.as_ref(), index, width);
            header.rows = line_rows;
            total += u64::from(line_rows);
        }
        *block_rows = total;
        total
    }

    /// Whether a held line in `self.front..self.end` holds a unit.
    pub(super) fn has_units(&self) -> bool {
        self.headers[self.front..self.end]
            .iter()
            .any(|header| header.shape().has_unit())
    }

    /// Closes the block if it is open, keeping only its held headers.
    pub(super) fn close(&mut self) {
        if let Body::Open(builder) = &mut self.body {
            let builder = std::mem::take(&mut **builder);
            self.body = Body::Closed(builder.close());
            self.headers.shrink_to_fit();
        }
    }

    /// The open block that takes line `number` next: open, not full, and
    /// holding every line it was given.
    pub(super) fn takes(&self, number: u64) -> bool {
        match &self.body {
            Body::Open(builder) => {
                !builder.is_full() && self.end == self.len() && self.end_number() == number
            }
            Body::Closed(_) | Body::Packed(_) => false,
        }
    }

    /// Lines from `end` on leave an open block's builder, so it takes the
    /// next line at `end`; its count at another width goes with them, as
    /// the line it takes there may lay out otherwise.
    pub(super) fn trim_open(&mut self) {
        if let Body::Open(builder) = &mut self.body {
            builder.truncate(self.end);
            self.headers.truncate(self.end);
            self.other = None;
        }
    }
}

/// Line `index`'s rows at `width`: from its shape alone, or with its layout
/// too when it holds a unit — `body` is its block's, given when a held line
/// of the block holds one.
pub(super) fn count_line(
    shape: Shape,
    body: Option<&BlockView<'_>>,
    index: usize,
    width: usize,
) -> u32 {
    let layout = match body {
        Some(view) if shape.has_unit() => view.line(index).layout,
        _ => &[],
    };
    rows_at(shape, layout, width)
}
