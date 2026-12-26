//! A block's body: the open block's builder, the closed body layout, the
//! in-place `BlockView` read, and the cache-facing `Body` source.
//!
//! A body is little-endian: six `u32`s (lines, styles, and the lengths of
//! the palette, the text, the runs and the layout), each style's start in
//! the palette, the palette, each line's three ends (text, runs, layout),
//! then the text, the runs and the layout.

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::Arc;

use super::super::line::{
    encode, encode_stored, rows_at, Encoded, LineHeader, LinePrefix, Palette, Shape, Sink,
};
use super::super::numbers::read_u32_verified;
use super::super::pack::{PackedBody, Source};
use super::{Input, Sections, BLOCK_LINES, BLOCK_TEXT, ENDS_LINE_LEN, HEAD};
use crate::Row;

#[cfg(test)]
pub(super) mod memory;

pub(in crate::lines) struct Prefix {
    text: Vec<u8>,
    runs: Vec<u8>,
    layout: Vec<u8>,
    header: LineHeader,
    /// How many of the builder's first styles its ids need: the highest it
    /// uses and those before it.
    styles: u32,
}

/// The open block: its lines' bytes as they grow, and the styles they use.
#[derive(Default)]
pub(in crate::lines) struct Builder {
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
    /// How many styles there were after each line. Ids are given in the
    /// order styles are first used, so the lines up to one use only ids
    /// below its count.
    styles: Vec<u32>,
}

impl Builder {
    /// Encodes `input` as the next line.
    pub(in crate::lines) fn push(&mut self, input: Input<'_>) -> LineHeader {
        // A prefix was encoded before its line left, by the ids it had.
        let kept = match &input {
            Input::Encoded(prefix) => prefix.styles.max(self.styles_used()),
            _ => self.styles_used(),
        };
        self.forget_styles(kept);
        let Self {
            text,
            runs,
            layout: layout_bytes,
            palette,
            offsets,
            ids,
            ..
        } = self;
        let mut intern = |style: &[u8]| {
            if let Some(&id) = ids.get(style) {
                return id;
            }
            let id = (offsets.len() / 4) as u32;
            offsets.extend_from_slice(&(palette.len() as u32).to_le_bytes());
            palette.extend_from_slice(style);
            ids.insert(style.to_vec(), id);
            id
        };
        let mut encode_rows = |rows: &[Row]| {
            encode(
                rows,
                Sink {
                    text: &mut *text,
                    runs: &mut *runs,
                    layout: &mut *layout_bytes,
                },
                Some(&mut intern),
            )
        };
        let header = match input {
            Input::Rows(rows, arrival) => {
                let mut header = encode_rows(rows);
                header.arrival = arrival.unwrap_or(header.arrival);
                header
            }
            Input::Again(rows, weight) => {
                let mut header = encode_rows(rows);
                if header.hash == weight.hash {
                    header.arrival = weight.rows;
                }
                header
            }
            Input::Stored {
                line,
                prefix,
                palette: source_palette,
                arrival,
            } => encode_stored(
                line,
                prefix,
                source_palette,
                arrival,
                Sink {
                    text: &mut *text,
                    runs: &mut *runs,
                    layout: &mut *layout_bytes,
                },
                &mut intern,
            ),
            Input::Encoded(prefix) => {
                text.extend_from_slice(&prefix.text);
                runs.extend_from_slice(&prefix.runs);
                layout_bytes.extend_from_slice(&prefix.layout);
                prefix.header
            }
        };
        self.end_line();
        header
    }

    /// The bytes added since the line before are the next line's.
    fn end_line(&mut self) {
        for end in [self.text.len(), self.runs.len(), self.layout.len()] {
            self.ends.extend_from_slice(&(end as u32).to_le_bytes());
        }
        self.styles.push(self.style_count());
    }

    fn style_count(&self) -> u32 {
        (self.offsets.len() / 4) as u32
    }

    /// How many of the first styles its lines need.
    fn styles_used(&self) -> u32 {
        self.styles.last().copied().unwrap_or(0)
    }

    /// Drops the styles after the first `kept`: those that only lines gone
    /// since used. The others keep their ids.
    fn forget_styles(&mut self, kept: u32) {
        while self.style_count() > kept {
            let at = self.offsets.len() - 4;
            let start = read_u32_verified(&self.offsets, at) as usize;
            self.ids.remove(&self.palette[start..]);
            self.palette.truncate(start);
            self.offsets.truncate(at);
        }
    }

    /// Encodes the logical line `rows` as the next line without its styles:
    /// its text and where its cells stand.
    pub(in crate::lines) fn push_text(&mut self, rows: &[Row]) -> Shape {
        let header = encode(
            rows,
            Sink {
                text: &mut self.text,
                runs: &mut self.runs,
                layout: &mut self.layout,
            },
            None,
        );
        self.end_line();
        header.shape()
    }

    /// A copy of lines `lines` alone, the first its line 0, without their
    /// styles.
    pub(in crate::lines) fn text_of(&self, lines: Range<usize>) -> Self {
        let view = self.view();
        let mut copy = Self::default();
        for index in lines {
            let line = view.line(index);
            copy.text.extend_from_slice(line.text.as_bytes());
            copy.layout.extend_from_slice(line.layout);
            copy.end_line();
        }
        copy
    }

    pub(in crate::lines) fn lines(&self) -> usize {
        self.ends.len() / ENDS_LINE_LEN
    }

    pub(in crate::lines) fn encode_prefix(
        &self,
        index: usize,
        shape: Shape,
        end: u32,
        arrival: u32,
    ) -> Prefix {
        let view = self.view();
        let line = view.line(index);
        let mut text = Vec::new();
        let mut runs = Vec::new();
        let mut layout = Vec::new();
        let mut styles = 0;
        let mut intern = |style: &[u8]| {
            let id = *self
                .ids
                .get(style)
                .expect("a prefix style is already in the builder palette");
            styles = styles.max(id + 1);
            id
        };
        let header = encode_stored(
            line,
            LinePrefix::new(shape, end),
            view.palette(),
            arrival,
            Sink {
                text: &mut text,
                runs: &mut runs,
                layout: &mut layout,
            },
            &mut intern,
        );
        Prefix {
            text,
            runs,
            layout,
            header,
            styles,
        }
    }

    /// Whether it holds as much as a block holds.
    pub(in crate::lines) fn is_full(&self) -> bool {
        self.lines() >= BLOCK_LINES || self.text.len() >= BLOCK_TEXT
    }

    /// Its lines from `lines` on leave. Styles only they used stay until the
    /// next line or the close: a prefix of the last one may name them still.
    pub(in crate::lines) fn truncate(&mut self, lines: usize) {
        let view = self.view();
        let (text, runs, layout) = view.starts(lines);
        self.text.truncate(text);
        self.runs.truncate(runs);
        self.layout.truncate(layout);
        self.ends.truncate(lines * ENDS_LINE_LEN);
        self.styles.truncate(lines);
    }

    pub(in crate::lines) fn view(&self) -> BlockView<'_> {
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

    /// The bytes of the body it closes to.
    pub(in crate::lines) fn body_len(&self) -> usize {
        HEAD + self.offsets.len()
            + self.palette.len()
            + self.ends.len()
            + self.text.len()
            + self.runs.len()
            + self.layout.len()
    }

    /// The closed block's body.
    pub(in crate::lines) fn close(mut self) -> Arc<[u8]> {
        self.forget_styles(self.styles_used());
        let mut body = Vec::with_capacity(self.body_len());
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
pub(in crate::lines) struct BlockView<'a> {
    palette: Palette<'a>,
    ends: &'a [u8],
    text: &'a [u8],
    runs: &'a [u8],
    layout: &'a [u8],
}

impl<'a> BlockView<'a> {
    /// Reads a closed block's body.
    pub(in crate::lines) fn of(body: &'a [u8]) -> Self {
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
    pub(in crate::lines) fn line(&self, index: usize) -> Encoded<'a> {
        let (text, runs, layout) = self.starts(index);
        let (text_end, runs_end, layout_end) = self.starts(index + 1);
        Encoded {
            text: std::str::from_utf8(&self.text[text..text_end])
                .expect("a stored line's text is UTF-8"),
            runs: &self.runs[runs..runs_end],
            layout: &self.layout[layout..layout_end],
        }
    }

    pub(in crate::lines) fn palette(&self) -> Palette<'a> {
        self.palette
    }
}

/// A block's body: growing while it is the hot tail, then closed, then
/// packed once a packing of it comes back. It is read through the store's
/// cache (`pack::Cache`).
pub(in crate::lines) enum Body {
    Open(Box<Builder>),
    Closed(Arc<[u8]>),
    Packed(Arc<PackedBody>),
}

impl Body {
    pub(in crate::lines) fn source(&self) -> Source<'_> {
        match self {
            Body::Open(builder) => Source::Builder(builder),
            Body::Closed(bytes) => Source::Closed(bytes),
            Body::Packed(packed) => Source::Packed(&packed.bytes),
        }
    }
}

/// Line `index`'s rows at `width` up to `end` cells: from its shape alone,
/// or with its layout too when it holds a unit — `body` is its block's,
/// given when a held line of the block holds one.
pub(in crate::lines) fn count_line(
    shape: Shape,
    end: u32,
    body: Option<&BlockView<'_>>,
    index: usize,
    width: usize,
) -> u32 {
    let layout = match body {
        Some(view) if shape.has_unit() => view.line(index).layout,
        _ => &[],
    };
    rows_at(LinePrefix::new(shape, end), layout, width)
}
