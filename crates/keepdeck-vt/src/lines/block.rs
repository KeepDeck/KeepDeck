//! A block: consecutive lines and the palette their styles share, with their
//! numbering, held range and row accounting; its bytes live in `body`.

use std::cell::Cell;
use std::ops::Range;
use std::sync::Arc;

use super::line::{rows_at, Encoded, LineHeader, LinePrefix, Palette, Shape};
use super::numbers::read_u32;
use super::pack::{Cache, PackJob, Packed, PackedBody, Source};
use super::snapshot::HeldPart;
use super::GeometryLine;
use super::{Descriptor, Need, Reserve};
use crate::Row;

mod body;
mod recorded;
mod sections;
#[cfg(test)]
pub(in crate::lines) mod tests;
pub(super) use body::{count_line, BlockView, Body, Builder, Prefix};
pub(super) use recorded::Recorded;
use recorded::{Arrival, Held, Index};
pub(crate) use sections::{check_sections, SectionError};

/// A block closes when it holds this many lines…
pub(crate) const BLOCK_LINES: usize = 256;
/// …or this much text.
const BLOCK_TEXT: usize = 64 * 1024;

pub(crate) const HEAD: usize = 6 * 4;
pub(crate) const ENDS_LINE_LEN: usize = 3 * 4;

/// What a whole line counts against the history limit, whatever rows it is
/// laid out in, while its hash is still `hash`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Weight {
    pub(crate) rows: u32,
    pub(crate) hash: u64,
}

pub(super) enum Input<'a> {
    Rows(&'a [Row], Option<u32>),
    /// The rows of a line that had this weight: it counts it again if it is
    /// the same line still, and its rows if not.
    Again(&'a [Row], Weight),
    Stored {
        line: Encoded<'a>,
        prefix: LinePrefix,
        palette: Palette<'a>,
        arrival: u32,
    },
    Encoded(&'a Prefix),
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

/// A block's held lines' rows at another width than its own, as
/// counted for the lines `front..end`: right while it holds those.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Counted {
    pub(super) width: usize,
    pub(super) front: usize,
    pub(super) end: usize,
    pub(super) rows: u64,
    // Both counts belong to exactly the same range.
    pub(super) previous: Option<(usize, u64)>,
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
    content: Content,
    refused: bool,
    /// The width its held lines' rows are laid out at, each line's own and
    /// their sum: whoever reads those rows compares its width with this one.
    pub(super) laid: usize,
    /// The held lines' rows at `laid`.
    pub(super) rows: u64,
    /// How many held lines hold a unit.
    unit_lines: usize,
    /// Rows at up to two other widths for alternating views.
    pub(super) other: Cell<Option<Counted>>,
}

enum Content {
    Plain {
        headers: Vec<LineHeader>,
        body: Body,
    },
    Recorded {
        index: Arc<Index>,
        held: Held,
    },
}

impl Block {
    /// An empty block that lays the lines it takes out at `laid`.
    pub(super) fn new(base: u64, made: u64, laid: usize) -> Self {
        Self {
            base,
            made,
            out: false,
            front: 0,
            end: 0,
            content: Content::Plain {
                headers: Vec::new(),
                body: Body::Open(Box::default()),
            },
            refused: false,
            laid,
            rows: 0,
            unit_lines: 0,
            other: Cell::new(None),
        }
    }

    /// Its held lines' rows at `width`, if counted at it for the lines it
    /// holds now: eviction and growth move `front` and `end`, and a line
    /// the open block takes back is dropped with the count.
    pub(super) fn counted(&self, width: usize) -> Option<u64> {
        let count = self.held_counts()?;
        if count.width == width {
            return Some(count.rows);
        }
        let (other, rows) = count.previous?;
        (other == width).then_some(rows)
    }

    fn held_counts(&self) -> Option<Counted> {
        self.other.get().filter(|c| (c.front, c.end) == (self.front, self.end))
    }

    /// Keep a second width so two views do not evict each other's heights.
    pub(super) fn keep_count(&self, width: usize, rows: u64) {
        let previous = self.held_counts().and_then(|c| {
            if c.width == width { c.previous } else { Some((c.width, c.rows)) }
        });
        self.other.set(Some(Counted {
            width,
            front: self.front,
            end: self.end,
            rows,
            previous,
        }));
    }

    /// Its held lines' rows at `width` when no line need be walked for
    /// them. At its own width the caller must first rule out a deferred
    /// trim of it.
    pub(super) fn known_rows(&self, width: usize) -> Option<u64> {
        if width == self.laid {
            return Some(self.rows);
        }
        if let Some(rows) = self.counted(width) {
            return Some(rows);
        }
        let max_cells = self.simple_max_cells()?;
        (width >= max_cells as usize).then_some((self.end - self.front) as u64)
    }

    /// The number of the line after the last held one.
    pub(super) fn end_number(&self) -> u64 {
        self.base + self.end as u64
    }

    /// What names a plain block apart from every other, in the order of the
    /// lines: the number of its line 0 and its serial. The fragments of a
    /// record share theirs.
    pub(super) fn key(&self) -> (u64, u64) {
        (self.base, self.made)
    }

    /// Line `index`'s number.
    pub(super) fn number(&self, index: usize) -> u64 {
        self.base + index as u64
    }

    /// The size of the whole original record: every line, held or not.
    pub(super) fn len(&self) -> usize {
        match &self.content {
            Content::Plain { headers, .. } => headers.len(),
            Content::Recorded { index, .. } => index.len(),
        }
    }

    /// A borrowed source of this block's bytes for the cache.
    pub(super) fn source(&self) -> Result<Source<'_>, Need> {
        match &self.content {
            Content::Plain { body, .. } => Ok(body.source()),
            Content::Recorded { index, held } => held.source(index.recorded.reserve),
        }
    }

    /// Releases this block's body when its record has exactly `reserve`.
    pub(super) fn release_body(&mut self, reserve: Reserve) -> bool {
        match &mut self.content {
            Content::Recorded { index, held } if index.recorded.reserve == reserve => {
                held.release_body();
                true
            }
            _ => false,
        }
    }

    pub(super) fn body_released(&self) -> bool {
        match &self.content {
            Content::Recorded { held, .. } => held.body_released(),
            Content::Plain { .. } => false,
        }
    }

    pub(super) fn release_geometry(&mut self, reserve: Reserve, max_cells: u32) -> bool {
        let converted = match &mut self.content {
            Content::Recorded { index, held } if index.recorded.reserve == reserve => {
                held.release_geometry(max_cells)
            }
            _ => false,
        };
        if converted {
            self.unit_lines = 0;
        }
        converted
    }

    /// Whether this block's body bytes as returned by `packed_body` are
    /// available.
    pub(super) fn packed_body(&self) -> Option<&Arc<PackedBody>> {
        match &self.content {
            Content::Plain {
                body: Body::Packed(packed),
                ..
            } => Some(packed),
            Content::Recorded { held, .. } => held.packed(),
            _ => None,
        }
    }

    pub(super) fn unit_at(&self, index: usize) -> bool {
        match &self.content {
            Content::Plain { headers, .. } => headers[index].shape().has_unit(),
            Content::Recorded { held, .. } => held.unit(index),
        }
    }

    /// Recomputes the held unit-line count after the held range changed.
    pub(super) fn refresh_units(&mut self) {
        self.unit_lines = match &self.content {
            Content::Plain { headers, .. } => headers[self.front..self.end]
                .iter()
                .filter(|header| header.shape().has_unit())
                .count(),
            Content::Recorded { held, .. } => held.unit_count(self.front, self.end),
        };
    }

    pub(super) fn simple_max_cells(&self) -> Option<u32> {
        match &self.content {
            Content::Recorded { held, .. } => held.simple_max_cells(),
            Content::Plain { .. } => None,
        }
    }

    /// The accepted record this block is a fragment of.
    pub(super) fn recorded(&self) -> Option<Recorded> {
        match &self.content {
            Content::Recorded { index, .. } => Some(index.recorded),
            Content::Plain { .. } => None,
        }
    }

    pub(super) fn recorded_reserve(&self) -> Option<Reserve> {
        self.recorded().map(|recorded| recorded.reserve)
    }

    /// Held lines `places` of this block, which has no record, to read apart
    /// from it, the last up to cell `clip` when it is told: they share its
    /// closed body, and take a copy of their own from its open one, which
    /// goes on changing.
    pub(super) fn held_part(&self, places: Range<usize>, clip: Option<u32>) -> HeldPart {
        let Content::Plain { headers, body } = &self.content else {
            unreachable!("a recorded block's lines are read from its record");
        };
        let shapes = headers[places.clone()].iter().map(LineHeader::shape).collect();
        let first = places.start;
        let (base, places, body) = match body {
            Body::Open(builder) => (
                self.number(first),
                0..places.len(),
                Body::Open(Box::new(builder.text_of(places))),
            ),
            Body::Closed(bytes) => (self.base, places, Body::Closed(Arc::clone(bytes))),
            Body::Packed(packed) => (self.base, places, Body::Packed(Arc::clone(packed))),
        };
        HeldPart::stored(base, places, clip, shapes, body)
    }

    fn packed_plain(&self) -> Option<(&[LineHeader], &Arc<PackedBody>)> {
        let Content::Plain { headers, body } = &self.content else {
            return None;
        };
        let Body::Packed(packed) = body else {
            return None;
        };
        Some((headers, packed))
    }

    /// The full original geometry and packed body, when this block is packed:
    /// every line in `0..len()`, including lines outside `front..end`.
    pub(super) fn spill_parts(&self) -> Option<(Box<[GeometryLine]>, Arc<PackedBody>)> {
        let (headers, packed) = self.packed_plain()?;
        let geometry = headers
            .iter()
            .map(GeometryLine::from)
            .collect::<Vec<_>>()
            .into_boxed_slice();
        Some((geometry, Arc::clone(packed)))
    }

    /// Whether this block carries an accepted record.
    pub(super) fn has_record(&self) -> bool {
        matches!(&self.content, Content::Recorded { .. })
    }

    /// This recorded block's descriptor when its record has exactly `reserve`.
    pub(super) fn recorded_descriptor(&self, reserve: Reserve) -> Option<Descriptor> {
        match &self.content {
            Content::Recorded { index, .. } if index.recorded.reserve == reserve => {
                Some(index.recorded.descriptor)
            }
            _ => None,
        }
    }

    /// Whether every original line of this recorded block arrived in one row.
    pub(super) fn arrival_is_ones(&self) -> bool {
        match &self.content {
            Content::Recorded { index, .. } => matches!(index.arrival, Arrival::Ones),
            Content::Plain { .. } => false,
        }
    }

    /// Whether this block is a held fragment of the record `recorded` with
    /// serial `made`.
    pub(super) fn holds_recorded(&self, made: u64, recorded: Recorded) -> bool {
        self.made == made
            && self.base == recorded.descriptor.base
            && matches!(
                &self.content,
                Content::Recorded { index, .. } if index.recorded == recorded
            )
    }

    /// Whether discarding this block leaves its record index without an owner.
    pub(super) fn releases_record(&self) -> bool {
        match &self.content {
            Content::Plain { .. } => true,
            Content::Recorded { index, .. } => Arc::strong_count(index) == 1,
        }
    }

    /// Whether this block was permanently refused for spilling.
    pub(super) fn refused(&self) -> bool {
        self.refused
    }

    /// Marks this spillable block as permanently unspillable.
    pub(super) fn refuse(&mut self) -> bool {
        if !self.spillable() {
            return false;
        }
        self.refused = true;
        true
    }

    /// Whether this block is packed without an accepted record and has not
    /// been refused.
    pub(super) fn spillable(&self) -> bool {
        self.packed_plain().is_some() && !self.refused
    }

    /// Records `recorded` when this block has no record and accepts its
    /// descriptor; returns whether it was stored.
    pub(super) fn record(&mut self, recorded: Recorded) -> bool {
        let Some((headers, packed)) = self.packed_plain() else {
            return false;
        };
        if recorded.descriptor.base != self.base
            || usize::from(recorded.descriptor.lines) != headers.len()
        {
            return false;
        }
        let index = Arc::new(Index::new(headers, recorded));
        let held = Held::new(headers, self.laid, Arc::clone(packed));
        self.content = Content::Recorded { index, held };
        true
    }

    /// Splits this recorded block into ordered fragments for `ranges`,
    /// sharing its record and packed body: the last moves the original
    /// owners, the others clone them. Their lines' rows stay at its width.
    pub(super) fn fragment(self, ranges: &[Range<usize>]) -> Vec<Self> {
        let Self {
            base,
            made,
            out,
            content,
            refused,
            laid,
            ..
        } = self;
        let Content::Recorded { index, held } = content else {
            unreachable!("only a recorded block is split into fragments");
        };
        let Some((last, rest)) = ranges.split_last() else {
            unreachable!("a recorded block yields at least one fragment");
        };
        let mut fragments = Vec::with_capacity(ranges.len());
        let make = |index: Arc<Index>, held: Held, range: &Range<usize>, units: usize| Self {
            base,
            made,
            out,
            front: range.start,
            end: range.end,
            content: Content::Recorded { index, held },
            refused,
            laid,
            rows: 0,
            unit_lines: units,
            other: Cell::new(None),
        };
        for range in rest {
            let units = held.unit_count(range.start, range.end);
            fragments.push(make(
                Arc::clone(&index),
                held.slice(range.start, range.end),
                range,
                units,
            ));
        }
        let units = held.unit_count(last.start, last.end);
        fragments.push(make(
            index,
            held.into_slice(last.start, last.end),
            last,
            units,
        ));
        fragments
    }

    /// Line `index`'s hash, for `index` in `0..self.len()`.
    pub(super) fn hash(&self, index: usize) -> u64 {
        match &self.content {
            Content::Plain { headers, .. } => headers[index].hash,
            Content::Recorded { index: record, .. } => record.hash(index),
        }
    }

    /// Line `index`'s arrival rows, for `index` in `0..self.len()`.
    pub(super) fn arrival(&self, index: usize) -> u32 {
        match &self.content {
            Content::Plain { headers, .. } => headers[index].arrival,
            Content::Recorded { index: record, .. } => record.arrival(index),
        }
    }

    /// Line `index`'s shape, only for held `index` in `self.front..self.end`.
    pub(super) fn shape(&self, index: usize) -> Shape {
        match &self.content {
            Content::Plain { headers, .. } => headers[index].shape(),
            Content::Recorded { held, .. } => held.shape(index),
        }
    }

    /// Line `index`'s shape when it can be read without holding the forms:
    /// a Simple record takes it only from the forms cached with its body.
    pub(super) fn shape_cached(&self, cache: &Cache, index: usize) -> Option<Shape> {
        if self.simple_max_cells().is_some() {
            cache.resident(self.made).map(|(_, shapes)| shapes[index])
        } else {
            Some(self.shape(index))
        }
    }

    /// Line `index`'s bytes in `view` and shape, from one index.
    pub(super) fn line<'a>(&self, view: &BlockView<'a>, index: usize) -> (Encoded<'a>, Shape) {
        (view.line(index), self.shape(index))
    }

    pub(super) fn encode_prefix(&self, index: usize, end: u32, arrival: u32) -> Option<Prefix> {
        let Content::Plain { headers, body } = &self.content else {
            return None;
        };
        let Body::Open(builder) = body else {
            return None;
        };
        if index.checked_add(1) != Some(self.end)
            || self.end != headers.len()
            || self.end != builder.lines()
        {
            return None;
        }
        Some(builder.encode_prefix(index, self.shape(index), end, arrival))
    }

    /// Line `index`'s rows at the block's width, only for held `index` in
    /// `self.front..self.end`.
    pub(super) fn rows(&self, index: usize) -> u32 {
        match &self.content {
            Content::Plain { headers, .. } => headers[index].rows,
            Content::Recorded { held, .. } => held.rows(index, self.laid),
        }
    }

    /// Sets the newest held line's displayed rows after a part of its tail
    /// has left or come back, adjusting the block's row sum and dropping its
    /// other-width count.
    pub(super) fn set_last_rows(&mut self, rows: u32) {
        let index = self.end - 1;
        let before = self.rows(index);
        match &mut self.content {
            Content::Plain { headers, .. } => headers[index].rows = rows,
            Content::Recorded { held, .. } => held.lay(index, self.laid, &[rows]),
        }
        self.rows = self.rows - u64::from(before) + u64::from(rows);
        self.other.set(None);
    }

    /// Encodes `input` as the next held line at its width, updating `end`,
    /// the block's row sum and closing the block when full. Returns the
    /// line's contribution to `(rows, arrival)`.
    pub(super) fn push_line(&mut self, input: Input<'_>) -> (u64, u32) {
        let (end, width) = (self.end, self.laid);
        let rows = match &input {
            Input::Rows(rows, _) | Input::Again(rows, _) => Some(rows.len() as u32),
            Input::Stored { .. } | Input::Encoded(_) => None,
        };
        let (header, full) = {
            let Content::Plain { body, .. } = &mut self.content else {
                unreachable!("the block that takes a line is open")
            };
            let Body::Open(builder) = body else {
                unreachable!("the block that takes a line is open")
            };
            let mut header = builder.push(input);
            let full = builder.is_full();
            header.rows = match rows {
                Some(rows) if usize::from(header.width) == width => rows,
                _ => {
                    let view = builder.view();
                    rows_at(
                        LinePrefix::all(header.shape()),
                        view.line(end).layout,
                        width,
                    )
                }
            };
            (header, full)
        };
        let unit = header.shape().has_unit();
        let rows = u64::from(header.rows);
        let arrival = header.arrival;
        self.hold(header);
        if unit {
            self.unit_lines += 1;
        }
        if full {
            self.close();
        }
        (rows, arrival)
    }

    fn hold(&mut self, header: LineHeader) {
        let Self {
            content, end, rows, ..
        } = self;
        let Content::Plain { headers, .. } = content else {
            unreachable!("the block that takes a line is open")
        };
        headers.push(header);
        *end += 1;
        *rows += u64::from(header.rows);
    }

    /// This closed block's body while it is not packed, out to be packed or
    /// not.
    pub(super) fn closed_body(&self) -> Option<&Arc<[u8]>> {
        match &self.content {
            Content::Plain {
                body: Body::Closed(body),
                ..
            } => Some(body),
            _ => None,
        }
    }

    fn pack_body<'a>(&'a self, shown: impl FnOnce(&Block) -> bool) -> Option<&'a Arc<[u8]>> {
        let body = self.closed_body()?;
        if self.out || shown(self) {
            return None;
        }
        Some(body)
    }

    /// The raw length of this closed block when packing could take it now.
    pub(super) fn pack_body_len(&self, shown: impl FnOnce(&Block) -> bool) -> Option<usize> {
        self.pack_body(shown).map(|body| body.len())
    }

    /// Takes this closed block for packing when it is not out and `shown`
    /// says it is not visible; `shown` is called only after those checks.
    pub(super) fn pack_job(&mut self, shown: impl FnOnce(&Block) -> bool) -> Option<PackJob> {
        let body = Arc::clone(self.pack_body(shown)?);
        self.out = true;
        Some(PackJob {
            key: self.key(),
            body,
        })
    }

    /// Takes back a packing result for this block: only a closed block
    /// clears `out`, and installs the packed body when it is not shown.
    /// Whether it did.
    pub(super) fn install(&mut self, packed: Packed, shown: bool) -> bool {
        let Self { content, out, .. } = self;
        let Content::Plain { body, .. } = content else {
            return false;
        };
        if !matches!(body, Body::Closed(_)) {
            return false;
        }
        *out = false;
        if !shown {
            *body = Body::Packed(Arc::new(PackedBody {
                bytes: packed.bytes,
            }));
        }
        !shown
    }

    /// Drops the oldest held line, returning its rows and arrival.
    pub(super) fn drop_front(&mut self) -> (u64, u32) {
        let unit = self.unit_at(self.front);
        let rows = u64::from(self.rows(self.front));
        let arrival = self.arrival(self.front);
        self.front += 1;
        if unit {
            self.unit_lines -= 1;
        }
        self.rows -= rows;
        (rows, arrival)
    }

    /// Drops the newest held line, returning its rows and arrival.
    pub(super) fn drop_back(&mut self) -> (u64, u32) {
        let rows = self.rows(self.end - 1);
        self.drop_back_with_rows(rows)
    }

    /// Drops the newest held line whose exact rows at the block's width are
    /// already known.
    pub(super) fn drop_back_with_rows(&mut self, rows: u32) -> (u64, u32) {
        let index = self.end - 1;
        let unit = self.unit_at(index);
        let arrival = self.arrival(index);
        self.end -= 1;
        if unit {
            self.unit_lines -= 1;
        }
        self.rows -= u64::from(rows);
        self.trim_open();
        self.other.set(None);
        (u64::from(rows), arrival)
    }

    /// Lays the held lines out at `width`, where each takes its `rows`, the
    /// oldest's first. Returns their sum.
    pub(super) fn lay_lines(&mut self, width: usize, rows: &[u32]) -> u64 {
        debug_assert_eq!(rows.len(), self.end - self.front, "each held line's rows");
        match &mut self.content {
            Content::Plain { headers, .. } => {
                for (header, &rows) in headers[self.front..self.end].iter_mut().zip(rows) {
                    header.rows = rows;
                }
            }
            Content::Recorded { held, .. } => held.lay(self.front, width, rows),
        }
        self.laid = width;
        self.rows = rows.iter().copied().map(u64::from).sum();
        self.rows
    }

    /// The same for a Simple record, which keeps no line's rows: they take
    /// `rows` together. The sum at the width it leaves is kept as the one
    /// other count, unless it was not `exact`.
    pub(super) fn lay_sum(&mut self, width: usize, rows: u64, exact: bool) {
        self.other.set(None);
        if exact {
            self.keep_count(self.laid, self.rows);
        }
        (self.laid, self.rows) = (width, rows);
    }

    /// Whether a held line in `self.front..self.end` holds a unit.
    pub(super) fn has_units(&self) -> bool {
        self.unit_lines > 0
    }

    /// Closes the block if it is open, keeping only its held headers.
    pub(super) fn close(&mut self) {
        let Content::Plain { headers, body } = &mut self.content else {
            return;
        };
        let Body::Open(builder) = body else {
            return;
        };
        let builder = std::mem::take(&mut **builder);
        *body = Body::Closed(builder.close());
        headers.shrink_to_fit();
    }

    /// The open block that takes line `number` next: open, not full, laid
    /// out at `width` as the line is to be, and holding every line it was
    /// given.
    pub(super) fn takes(&self, number: u64, width: usize) -> bool {
        let Content::Plain { headers, body } = &self.content else {
            return false;
        };
        let Body::Open(builder) = body else {
            return false;
        };
        self.laid == width
            && !builder.is_full()
            && self.end == headers.len()
            && self.end_number() == number
    }

    /// Lines from `end` on leave an open block's builder, so it takes the
    /// next line at `end`; its count at another width goes with them, as
    /// the line it takes there may lay out otherwise.
    pub(super) fn trim_open(&mut self) {
        let end = self.end;
        let Content::Plain { headers, body } = &mut self.content else {
            return;
        };
        let Body::Open(builder) = body else {
            return;
        };
        builder.truncate(end);
        headers.truncate(end);
        self.other.set(None);
    }

    #[cfg(test)]
    pub(super) fn check_refused(&self, at: usize) -> Result<(), String> {
        if !self.refused {
            return Ok(());
        }
        match &self.content {
            Content::Plain {
                body: Body::Packed(_),
                ..
            } => Ok(()),
            Content::Plain { .. } => Err(format!("block {at} is refused without a packed body")),
            Content::Recorded { .. } => Err(format!("block {at} is refused after recording")),
        }
    }

    #[cfg(test)]
    pub(super) fn check(&self, at: usize, last: bool) -> Result<(), String> {
        self.check_refused(at)?;
        match &self.content {
            Content::Plain { headers, body } => {
                let len = headers.len();
                if self.front >= self.end || self.end > len {
                    return Err(format!(
                        "block {at} holds {}..{} of {len}",
                        self.front, self.end
                    ));
                }
                if len > BLOCK_LINES {
                    return Err(format!("block {at} has {len} lines"));
                }
                if !last && matches!(body, Body::Open(_)) {
                    return Err(format!("block {at} is open before the last"));
                }
            }
            Content::Recorded { index, held } => {
                let record = index.recorded;
                if record.reserve.id != record.descriptor.id {
                    return Err(format!(
                        "block {at} records reserve {} for descriptor {}",
                        record.reserve.id, record.descriptor.id
                    ));
                }
                if record.descriptor.base != self.base {
                    return Err(format!(
                        "block {at} records base {} for block base {}",
                        record.descriptor.base, self.base
                    ));
                }
                let len = usize::from(record.descriptor.lines);
                if index.hashes.len() != len {
                    return Err(format!(
                        "block {at} has {} hashes of {len} lines",
                        index.hashes.len()
                    ));
                }
                let arrivals = match &index.arrival {
                    recorded::Arrival::Ones => None,
                    recorded::Arrival::Small(arrivals) => Some(arrivals.len()),
                    recorded::Arrival::Words(arrivals) => Some(arrivals.len()),
                };
                if let Some(arrivals) = arrivals {
                    if arrivals != len {
                        return Err(format!("block {at} has {arrivals} arrivals of {len} lines"));
                    }
                }
                if self.front >= self.end || self.end > len {
                    return Err(format!(
                        "block {at} holds {}..{} of {len}",
                        self.front, self.end
                    ));
                }
                let record_len = index.len();
                if let Some(held_len) = held.lines_len() {
                    let outside = format!(
                        "block {at} holds {}..{} outside held {}+{held_len} of {record_len}",
                        self.front, self.end, held.start
                    );
                    let Some(held_end) = held.start.checked_add(held_len) else {
                        return Err(outside);
                    };
                    if held.start > self.front || self.end > held_end || held_end > record_len {
                        return Err(outside);
                    }
                } else if held.start > self.front || self.end > record_len {
                    return Err(format!(
                        "block {at} holds {}..{} outside held {}+simple of {record_len}",
                        self.front, self.end, held.start
                    ));
                }
                if len > BLOCK_LINES {
                    return Err(format!("block {at} has {len} lines"));
                }
            }
        }
        Ok(())
    }
}
