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

use super::line::{encode, read_u32, Encoded, LineHeader, Palette, Sink};
use crate::Row;

/// A block closes when it holds this many lines…
pub(crate) const BLOCK_LINES: usize = 256;
/// …or this much text.
const BLOCK_TEXT: usize = 64 * 1024;

pub(crate) const HEAD: usize = 6 * 4;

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
        self.ends.len() / 12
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
        self.ends.truncate(lines * 12);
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
        let word = |at: usize| read_u32(body, at * 4) as usize;
        let (lines, styles) = (word(0), word(1));
        let lengths = [styles * 4, word(2), lines * 12, word(3), word(4), word(5)];
        let mut parts = [&body[..0]; 6];
        let mut at = HEAD;
        for (part, len) in parts.iter_mut().zip(lengths) {
            *part = &body[at..at + len];
            at += len;
        }
        let [offsets, palette, ends, text, runs, layout] = parts;
        Self {
            palette: Palette {
                offsets,
                bytes: palette,
            },
            ends,
            text,
            runs,
            layout,
        }
    }

    /// Where line `index`'s text, runs and layout start.
    fn starts(&self, index: usize) -> (usize, usize, usize) {
        if index == 0 {
            return (0, 0, 0);
        }
        let at = (index - 1) * 12;
        (
            read_u32(self.ends, at) as usize,
            read_u32(self.ends, at + 4) as usize,
            read_u32(self.ends, at + 8) as usize,
        )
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
    Packed(Box<[u8]>),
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
    pub(super) headers: Vec<LineHeader>,
    /// The held lines' rows at the store's width.
    pub(super) rows: u64,
    /// Their rows at one other width, as last counted.
    pub(super) other: Option<Counted>,
    pub(super) body: Body,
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
                !builder.is_full() && self.end == self.headers.len() && self.end_number() == number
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
