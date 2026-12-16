//! A block: consecutive lines and the palette their styles share, with their
//! numbering, held range and row accounting; its bytes live in `body`.

use std::sync::Arc;

use super::line::{rows_at, LineHeader, Shape};
use super::numbers::read_u32;
use super::pack::{Cache, PackJob, Packed, Source, Unpacked};
use super::{Descriptor, GeometryLine, Reserve};
use crate::Row;

mod body;
mod sections;
pub(super) use body::{count_line, BlockView, Body, Builder};
pub(crate) use sections::{check_sections, SectionError};

/// A block closes when it holds this many lines…
pub(crate) const BLOCK_LINES: usize = 256;
/// …or this much text.
const BLOCK_TEXT: usize = 64 * 1024;

pub(crate) const HEAD: usize = 6 * 4;
pub(crate) const ENDS_LINE_LEN: usize = 3 * 4;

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

    /// Whether this block carries an accepted record.
    pub(super) fn has_record(&self) -> bool {
        self.record.is_some()
    }

    /// Whether this block is packed and has no accepted record yet.
    pub(super) fn spillable(&self) -> bool {
        matches!(self.body, Body::Packed(_)) && !self.has_record()
    }

    /// Whether this block holds the packed record `descriptor` describes:
    /// its base, full line count and packed body.
    pub(super) fn accepts(&self, descriptor: &Descriptor) -> bool {
        descriptor.base == self.base
            && usize::from(descriptor.lines) == self.len()
            && matches!(self.body, Body::Packed(_))
    }

    /// Records `recorded` when this block has no record and accepts its
    /// descriptor; returns whether it was stored.
    pub(super) fn record(&mut self, recorded: Recorded) -> bool {
        if self.has_record() || !self.accepts(&recorded.descriptor) {
            return false;
        }
        self.record = Some(recorded);
        true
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

    /// Encodes `rows` as the next held line at `width`, updating `end`,
    /// the block's row sum and closing the block when full. Returns the
    /// line's contribution to `(rows, arrival)`.
    pub(super) fn push_line(
        &mut self,
        rows: &[Row],
        arrival: Option<u32>,
        width: usize,
    ) -> (u64, u32) {
        let Body::Open(builder) = &mut self.body else {
            unreachable!("the block that takes a line is open")
        };
        let mut header = builder.push(rows);
        let full = builder.is_full();
        header.arrival = arrival.unwrap_or(header.arrival);
        header.rows = if usize::from(header.width) == width {
            rows.len() as u32
        } else {
            let view = builder.view();
            rows_at(header.shape(), view.line(self.end).layout, width)
        };
        let rows = u64::from(header.rows);
        let arrival = header.arrival;
        self.hold(header);
        if full {
            self.close();
        }
        (rows, arrival)
    }

    fn hold(&mut self, header: LineHeader) {
        self.headers.push(header);
        self.end += 1;
        self.rows += u64::from(header.rows);
    }

    /// Takes this closed block for packing when it is not out and `shown`
    /// says it is not visible; `shown` is called only after those checks.
    pub(super) fn pack_job(&mut self, shown: impl FnOnce(&Block) -> bool) -> Option<PackJob> {
        let Body::Closed(body) = &self.body else {
            return None;
        };
        if self.out || shown(self) {
            return None;
        }
        self.out = true;
        Some(PackJob {
            made: self.made,
            body: Arc::clone(body),
        })
    }

    /// Takes back a packing result for this block: only a closed block
    /// clears `out`, and installs the packed body when it is not shown.
    pub(super) fn install(&mut self, packed: Packed, shown: bool) {
        if !matches!(self.body, Body::Closed(_)) {
            return;
        }
        self.out = false;
        if !shown {
            self.body = Body::Packed(Arc::new(packed));
        }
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

    #[cfg(test)]
    pub(super) fn check(&self, at: usize, last: bool) -> Result<(), String> {
        let len = self.len();
        if self.front >= self.end || self.end > len {
            return Err(format!(
                "block {at} holds {}..{} of {len}",
                self.front, self.end
            ));
        }
        if len > BLOCK_LINES {
            return Err(format!("block {at} has {len} lines"));
        }
        if !last && matches!(self.body, Body::Open(_)) {
            return Err(format!("block {at} is open before the last"));
        }
        if let Some(record) = &self.record {
            if record.reserve.id != record.descriptor.id || !self.accepts(&record.descriptor) {
                return Err(format!("block {at} has an invalid record"));
            }
        }
        Ok(())
    }
}
