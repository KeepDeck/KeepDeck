//! A logical line, kept once: its cells read from the rows it arrived in
//! (`encode`), and the rows any width gives back (`layout`).
//!
//! The cells of a line are its rows' cells, row by row: from every row but
//! the last, those up to `wrapped_len` (the early-wrap gap a wide cluster
//! left at a row's end is not a cell of the line), and from the last row all
//! of them, less the trailing cells in the default attributes. An item is
//! what one piece of text stands in: a wide head with its spacer and its
//! padding (a unit), or one other cell. A line is three byte strings:
//!
//! - text: each item's cluster in UTF-8, an empty cell a space, a spacer and
//!   padding nothing;
//! - runs: `(cell gap, length, palette id)` varints over every cell; cells in
//!   the default attributes are the gaps;
//! - layout: what is not one narrow item of one code point, by cell offset
//!   (varint deltas): a run of empty items, a cluster of more code points, a
//!   unit of more columns, and the gap a unit left before it at its row's
//!   end, with that gap's style.
//!
//! Laid out at the width it arrived at, a line gives back the rows it came
//! from, cell for cell. At any other width it is xterm's reflow of it: a
//! unit that does not fit the rest of a row moves down whole, and one wider
//! than the row is cut to it, the columns it loses empty cells that start
//! the rows after it. Read back from such rows, those cells are the unit's
//! padding again: a line holds the same cells and text at every width.

use std::ops::Range;
use std::sync::Arc;

use super::numbers::{put_varint, read_u32_verified, read_varint_verified};

use crate::{Cell, CellFlags, Row, TermColor};

/// The flags a stored style keeps: a cell's place in a unit is the layout's.
const STYLE_FLAGS: u16 = !(CellFlags::WIDE | CellFlags::SPACER);

/// The header's cell count's top bit: the line holds a unit.
pub const WIDE_BIT: u32 = 1 << 31;

/// The layout's kinds.
const EMPTY_RUN: u8 = 0;
const CLUSTER: u8 = 1;
const UNIT: u8 = 2;
const GAP: u8 = 3;

/// What a line is known by without reading its body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LineHeader {
    /// Its cells, spacers and padding included; `WIDE_BIT` when it holds a
    /// unit.
    cells: u32,
    /// The width its rows had when it was read: laid out at it, the line
    /// gives those rows back.
    pub(crate) width: u16,
    /// The rows it took at the width it arrived at, which the history limit
    /// counts.
    pub(crate) arrival: u32,
    /// Its rows at the store's width.
    pub(crate) rows: u32,
    /// Its first row continued the row above: it is a piece of a longer
    /// line, or its start was dropped.
    pub(crate) continues: bool,
    /// FNV-1a 64 over its text, its runs with their styles, its layout but
    /// the gaps (which depend on the width) and `continues`: equal lines
    /// have equal hashes.
    pub(crate) hash: u64,
}

pub(crate) fn unpack_cells(word: u32) -> (u32, bool) {
    (word & !WIDE_BIT, word & WIDE_BIT != 0)
}

pub(crate) fn pack_cells(cells: u32, unit: bool) -> u32 {
    cells | if unit { WIDE_BIT } else { 0 }
}

impl LineHeader {
    pub(crate) fn cells(&self) -> u32 {
        unpack_cells(self.cells).0
    }

    pub(crate) fn has_unit(&self) -> bool {
        unpack_cells(self.cells).1
    }

    pub(crate) fn packed_cells(&self) -> u32 {
        self.cells
    }
}

/// Where a line's three byte strings are appended.
pub(super) struct Sink<'a> {
    pub(super) text: &'a mut Vec<u8>,
    pub(super) runs: &'a mut Vec<u8>,
    pub(super) layout: &'a mut Vec<u8>,
}

/// A line's three byte strings, as stored.
#[derive(Clone, Copy)]
pub(super) struct Encoded<'a> {
    pub(super) text: &'a str,
    pub(super) runs: &'a [u8],
    pub(super) layout: &'a [u8],
}

/// The styles a block's lines name by id: each style's bytes, and where
/// each starts (little-endian `u32`s).
#[derive(Clone, Copy)]
pub(super) struct Palette<'a> {
    pub(super) offsets: &'a [u8],
    pub(super) bytes: &'a [u8],
}

impl Palette<'_> {
    /// An empty cell in style `id`.
    fn cell(&self, id: u32) -> Cell {
        let at = usize::try_from(id)
            .ok()
            .and_then(|id| id.checked_mul(4))
            .expect("a verified style id lies in the palette offsets");
        let start = usize::try_from(read_u32_verified(self.offsets, at))
            .expect("a verified palette offset fits usize");
        let next = at
            .checked_add(4)
            .expect("a verified palette offset lies in its offsets");
        let end = if next < self.offsets.len() {
            usize::try_from(read_u32_verified(self.offsets, next))
                .expect("a verified palette offset fits usize")
        } else {
            self.bytes.len()
        };
        style_cell(&self.bytes[start..end])
    }
}

/// FNV-1a 64, written here: a line's hash is the same on every run.
pub(super) struct Fnv(u64);

impl Fnv {
    pub(super) fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }

    pub(super) fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0 ^= u64::from(byte);
            self.0 = self.0.wrapping_mul(0x0100_0000_01b3);
        }
    }

    fn number(&mut self, value: u64) {
        self.write(&value.to_le_bytes());
    }

    pub(super) fn finish(&self) -> u64 {
        self.0
    }
}

// --- Styles ---------------------------------------------------------------

fn put_color(out: &mut Vec<u8>, color: TermColor) {
    match color {
        TermColor::Default => out.push(0),
        TermColor::Indexed(index) => out.extend_from_slice(&[1, index]),
        TermColor::Rgb { r, g, b } => out.extend_from_slice(&[2, r, g, b]),
    }
}

fn read_color(bytes: &[u8], at: &mut usize) -> TermColor {
    let tag = bytes[*at];
    *at += 1;
    match tag {
        1 => {
            *at += 1;
            TermColor::Indexed(bytes[*at - 1])
        }
        2 => {
            *at += 3;
            TermColor::Rgb {
                r: bytes[*at - 3],
                g: bytes[*at - 2],
                b: bytes[*at - 1],
            }
        }
        _ => TermColor::Default,
    }
}

/// A cell's style as a stored line keeps it: its colours, its flags but
/// its place in a unit, its underline's colour and its link.
fn put_style(out: &mut Vec<u8>, cell: &Cell) {
    put_color(out, cell.fg());
    put_color(out, cell.bg());
    out.extend_from_slice(&(cell.flags().bits() & STYLE_FLAGS).to_le_bytes());
    match cell.underline_color() {
        None => out.push(0),
        Some(color) => {
            out.push(1);
            put_color(out, color);
        }
    }
    match cell.hyperlink() {
        None => put_varint(out, 0),
        Some(link) => {
            put_varint(out, link.len() as u64 + 1);
            out.extend_from_slice(link.as_bytes());
        }
    }
}

/// An empty cell in the style `bytes` hold.
fn style_cell(bytes: &[u8]) -> Cell {
    let mut at = 0;
    let fg = read_color(bytes, &mut at);
    let bg = read_color(bytes, &mut at);
    let flags = u16::from_le_bytes([bytes[at], bytes[at + 1]]);
    at += 2;
    at += 1;
    let underline = (bytes[at - 1] == 1).then(|| read_color(bytes, &mut at));
    let len = usize::try_from(read_varint_verified(bytes, &mut at))
        .expect("a verified link length fits usize");
    let link = match len {
        0 => None,
        len => {
            let link =
                std::str::from_utf8(&bytes[at..at + len - 1]).expect("a stored link is UTF-8");
            Some(Arc::from(link))
        }
    };
    Cell::new(
        Cell::EMPTY,
        fg,
        bg,
        CellFlags::from_bits(flags),
        underline,
        link,
    )
}

/// Whether two cells are drawn in one style.
fn same_style(a: &Cell, b: &Cell) -> bool {
    a.fg() == b.fg()
        && a.bg() == b.bg()
        && a.flags().bits() & STYLE_FLAGS == b.flags().bits() & STYLE_FLAGS
        && a.underline_color() == b.underline_color()
        && a.hyperlink() == b.hyperlink()
}

fn is_default_style(cell: &Cell) -> bool {
    same_style(cell, &Cell::default())
}

// --- Reading rows ---------------------------------------------------------

/// `getWrappedLineTrimmedLength`: how many cells row `i` of a wrapped line
/// gives it. A row that wrapped early before a wide cluster gives all but
/// the empty cells the cluster left at its end: one for a cluster of two
/// columns, as in xterm, and up to one less than its span for a wider one.
/// The padding of a cluster wider than two is its own, never such a cell.
pub(crate) fn wrapped_len(rows: &[Row], i: usize, cols: usize) -> usize {
    match rows.get(i + 1) {
        Some(next) => given_len(&rows[i], next, cols),
        None => rows[i].trimmed_len(),
    }
}

/// How many cells `row` gives its line when `next` continues it.
pub(crate) fn given_len(row: &Row, next: &Row, cols: usize) -> usize {
    let gap = next
        .cells()
        .first()
        .filter(|cell| cell.width() == 2)
        .map_or(0, |head| head.span(cols) - 1);
    cols - gap.min(cols - covered_len(row, cols))
}

/// The column after the row's last cluster, its padding included.
fn covered_len(row: &Row, cols: usize) -> usize {
    let cells = &row.cells()[..cols];
    cells
        .iter()
        .rposition(Cell::has_content)
        .map_or(0, |at| match &cells[at] {
            head if head.width() == 2 => (at + head.span(cols)).min(cols),
            _ => at + 1,
        })
}

/// A cell that may pad a unit: empty, no head and no spacer.
fn is_padding(cell: &Cell) -> bool {
    !cell.has_content() && !cell.is_wide() && !cell.is_spacer()
}

/// The columns of the unit whose head is at `x`: the head, its spacer, then
/// the empty cells after it, below `end`, up to its span.
fn unit_columns(cells: &[Cell], x: usize, end: usize, cols: usize) -> usize {
    let mut columns = 2.min(end - x);
    if x + columns < end && is_padding(&cells[x + columns]) {
        let span = cells[x].span(cols);
        while columns < span && x + columns < end && is_padding(&cells[x + columns]) {
            columns += 1;
        }
    }
    columns
}

/// The padding a narrowing carried off the unit that ends row `i`, short of
/// its span by `missing` columns: the empty cells that start the rows after
/// it, up to `missing`, each row's up to the cells it gives its line (the
/// last row's all of them). xterm's reflow, which knows no cluster wider
/// than two columns, leaves there the columns it cuts off one at a row's
/// end; read as the unit's, they keep the line's text and its cells what
/// they were before the narrowing.
fn carried_padding(rows: &[Row], i: usize, cols: usize, mut missing: usize) -> Vec<&Cell> {
    let mut padding = Vec::new();
    for j in i + 1..rows.len() {
        let cells = rows[j].cells();
        let given = if j + 1 < rows.len() {
            wrapped_len(rows, j, cols)
        } else {
            cells.len()
        };
        let pads = cells[..given]
            .iter()
            .take(missing)
            .take_while(|cell| is_padding(cell))
            .count();
        padding.extend(&cells[..pads]);
        missing -= pads;
        if pads < given {
            break;
        }
    }
    padding
}

/// How many of the last row's cells the line keeps: all but the trailing
/// ones in the default attributes, a unit whole; at least one when the line
/// has rows before it, so it gives that row back.
fn kept_len(cells: &[Cell], cols: usize, keep_one: bool) -> usize {
    let default = Cell::default();
    let mut end = cells.len();
    while end > 0 && cells[end - 1] == default {
        end -= 1;
    }
    // A default cell may be a unit's padding: the unit stays whole.
    for x in (0..end).rev() {
        if cells[x].is_wide() {
            end = end.max(x + unit_columns(cells, x, cells.len(), cols));
            break;
        }
        if cells[x].has_content() {
            break;
        }
    }
    if keep_one {
        end.max(1)
    } else {
        end
    }
}

/// Encodes the logical line `rows` (all of one width; the first one's
/// `wrapped` says whether it continues the line before) into `sink`, its
/// styles named by `intern`'s ids. The header's `rows` is left 0, its
/// `arrival` the rows given.
pub(super) fn encode(
    rows: &[Row],
    sink: Sink<'_>,
    intern: &mut dyn FnMut(&[u8]) -> u32,
) -> LineHeader {
    let cols = rows.first().map_or(0, |row| row.cells().len());
    let continues = rows.first().is_some_and(Row::wrapped);
    let text_start = sink.text.len();
    let mut encoder = Encoder {
        sink,
        intern,
        hash: Fnv::new(),
        at: 0,
        unit: false,
        last_at: 0,
        empties: None,
        run: None,
        run_end: 0,
        style: Vec::new(),
    };
    let last = rows.len().saturating_sub(1);
    let mut gap: Option<(usize, &Cell)> = None;
    // The cells that start the rows ahead which a cut unit holds as its
    // padding: read with the unit, skipped in their rows.
    let mut carried = 0;
    for (i, row) in rows.iter().enumerate() {
        let cells = row.cells();
        let end = if i < last {
            wrapped_len(rows, i, cols)
        } else {
            kept_len(cells, cols, last > 0)
        };
        let mut x = carried.min(end);
        carried -= x;
        while x < end {
            let plain = encoder.plain(&cells[x..end]);
            if plain > 0 {
                x += plain;
                continue;
            }
            let cell = &cells[x];
            if cell.is_wide() {
                let columns = unit_columns(cells, x, end, cols);
                // A unit a narrowing cut at the row's end keeps the columns
                // it lost, at the start of the rows after it.
                let padding = if x + columns == end {
                    let missing = cell.span(usize::MAX).saturating_sub(columns);
                    carried_padding(rows, i, cols, missing)
                } else {
                    Vec::new()
                };
                carried = padding.len();
                encoder.end_empties();
                if let Some((width, style)) = gap.filter(|_| x == 0) {
                    encoder.gap(width, style);
                }
                encoder.exception(UNIT, (columns + carried) as u64);
                encoder.cluster(cell);
                for unit_cell in cells[x..x + columns].iter().chain(padding) {
                    encoder.style(unit_cell);
                }
                encoder.unit = true;
                x += columns;
            } else {
                if cell.has_content() {
                    encoder.end_empties();
                    encoder.cluster(cell);
                } else {
                    encoder.empty();
                }
                encoder.style(cell);
                x += 1;
            }
        }
        gap = (i < last && end < cols).then(|| (cols - end, &cells[end]));
    }
    encoder.end_empties();
    encoder.end_run();
    let Encoder {
        sink,
        mut hash,
        at,
        unit,
        ..
    } = encoder;
    let text = &sink.text[text_start..];
    hash.write(b"T");
    hash.number(text.len() as u64);
    hash.write(text);
    hash.write(&[b'C', u8::from(continues)]);
    LineHeader {
        cells: pack_cells(at, unit),
        width: cols as u16,
        arrival: rows.len() as u32,
        rows: 0,
        continues,
        hash: hash.finish(),
    }
}

/// The state of one line's encoding.
struct Encoder<'i, 's, 'r> {
    sink: Sink<'s>,
    intern: &'i mut dyn FnMut(&[u8]) -> u32,
    hash: Fnv,
    /// The cell offset of the next cell.
    at: u32,
    unit: bool,
    /// The offset of the last exception written.
    last_at: u32,
    /// A run of empty items: its first offset and its length.
    empties: Option<(u32, u32)>,
    /// The run of cells in one style: its first offset, its length and a
    /// cell in its style; `None` until the first cell.
    run: Option<(u32, u32, &'r Cell)>,
    /// The offset after the last run written.
    run_end: u32,
    /// Scratch for a style's bytes.
    style: Vec<u8>,
}

impl<'r> Encoder<'_, '_, 'r> {
    fn exception(&mut self, kind: u8, value: u64) {
        let at = self.at;
        put_varint(self.sink.layout, u64::from(at - self.last_at));
        self.sink.layout.push(kind);
        put_varint(self.sink.layout, value);
        self.last_at = at;
        self.hash.write(&[b'L', kind]);
        self.hash.number(u64::from(at));
        self.hash.number(value);
    }

    /// The gap of `width` cells in `style`'s attributes the unit at the
    /// offset left before it; not part of the hash.
    fn gap(&mut self, width: usize, style: &Cell) {
        self.style.clear();
        put_style(&mut self.style, style);
        let id = (self.intern)(&self.style);
        put_varint(self.sink.layout, u64::from(self.at - self.last_at));
        self.sink.layout.push(GAP);
        put_varint(self.sink.layout, width as u64);
        put_varint(self.sink.layout, u64::from(id));
        self.last_at = self.at;
    }

    /// An item holding `cell`'s cluster: its text, and its count when it is
    /// more than one code point.
    fn cluster(&mut self, cell: &Cell) {
        let points = cell.cluster_len();
        if points > 1 {
            self.exception(CLUSTER, points as u64);
        } else if cell.base().is_ascii() {
            // Most text: one byte, with no copy of a slice to make.
            self.sink.text.push(cell.base() as u8);
            return;
        }
        let mut utf8 = [0; 4];
        for c in cell.cluster() {
            self.sink
                .text
                .extend_from_slice(c.encode_utf8(&mut utf8).as_bytes());
        }
    }

    /// The first of `cells` that are ASCII in the open run's style, with no
    /// empty run open, each its byte and one more of the run, as `cluster`
    /// and `style` write them, in one pass; how many.
    fn plain(&mut self, cells: &[Cell]) -> usize {
        let (Some((_, len, styled)), None) = (&mut self.run, self.empties) else {
            return 0;
        };
        let mut count = 0;
        for cell in cells {
            match cell.ascii() {
                Some(byte) if same_style(styled, cell) => self.sink.text.push(byte),
                _ => break,
            }
            count += 1;
        }
        *len += count as u32;
        self.at += count as u32;
        count
    }

    /// An empty item: a space in the text, and one more of the run.
    fn empty(&mut self) {
        let at = self.at;
        match &mut self.empties {
            Some((_, count)) => *count += 1,
            None => self.empties = Some((at, 1)),
        }
        self.sink.text.push(b' ');
    }

    fn end_empties(&mut self) {
        if let Some((start, count)) = self.empties.take() {
            let at = self.at;
            self.at = start;
            self.exception(EMPTY_RUN, u64::from(count));
            self.at = at;
        }
    }

    /// The next cell's style: it extends the run or starts another.
    fn style(&mut self, cell: &'r Cell) {
        let at = self.at;
        self.at += 1;
        if let Some((_, len, styled)) = &mut self.run {
            if same_style(styled, cell) {
                *len += 1;
                return;
            }
        }
        self.end_run();
        self.run = Some((at, 1, cell));
    }

    fn end_run(&mut self) {
        let Some((start, len, cell)) = self.run.take() else {
            return;
        };
        if is_default_style(cell) {
            return;
        }
        self.style.clear();
        put_style(&mut self.style, cell);
        let id = (self.intern)(&self.style);
        let gap = start - self.run_end;
        put_varint(self.sink.runs, u64::from(gap));
        put_varint(self.sink.runs, u64::from(len));
        put_varint(self.sink.runs, u64::from(id));
        self.run_end = start + len;
        self.hash.write(b"R");
        self.hash.number(u64::from(gap));
        self.hash.number(u64::from(len));
        self.hash.write(&self.style);
    }
}

// --- Reading a line back --------------------------------------------------

/// One entry of a line's layout: its offset, its kind and its values.
#[derive(Clone, Copy)]
struct Exception {
    at: u32,
    kind: u8,
    value: u32,
    style: u32,
}

/// A line's layout entries, in order.
struct Exceptions<'a> {
    bytes: &'a [u8],
    pos: usize,
    at: u32,
}

impl<'a> Exceptions<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self {
            bytes,
            pos: 0,
            at: 0,
        }
    }
}

impl Iterator for Exceptions<'_> {
    type Item = Exception;

    fn next(&mut self) -> Option<Exception> {
        if self.pos >= self.bytes.len() {
            return None;
        }
        self.at += u32::try_from(read_varint_verified(self.bytes, &mut self.pos))
            .expect("a verified exception offset fits u32");
        let kind = self.bytes[self.pos];
        self.pos += 1;
        let value = u32::try_from(read_varint_verified(self.bytes, &mut self.pos))
            .expect("a verified exception value fits u32");
        let style = if kind == GAP {
            u32::try_from(read_varint_verified(self.bytes, &mut self.pos))
                .expect("a verified exception style fits u32")
        } else {
            0
        };
        Some(Exception {
            at: self.at,
            kind,
            value,
            style,
        })
    }
}

/// One item of a line as read back.
struct Item {
    /// Its first cell's offset.
    at: u32,
    /// 1, or a unit's columns.
    columns: u32,
    unit: bool,
    empty: bool,
    /// Its text's bytes.
    text: Range<usize>,
    /// The gap the unit left before it: its width and style.
    gap: Option<(u32, u32)>,
}

impl Item {
    /// Cell `at`, a column a unit lost to a width narrower than it: laid
    /// as an empty cell in its style, at the start of the rows after the
    /// unit.
    fn lost(at: u32) -> Self {
        Self {
            at,
            columns: 1,
            unit: false,
            empty: true,
            text: 0..0,
            gap: None,
        }
    }
}

/// A line's items, in order.
struct Items<'a> {
    text: &'a str,
    pos: usize,
    exceptions: std::iter::Peekable<Exceptions<'a>>,
    at: u32,
    cells: u32,
    empties: u32,
}

impl<'a> Items<'a> {
    fn new(text: &'a str, layout: &'a [u8], cells: u32) -> Self {
        Self {
            text,
            pos: 0,
            exceptions: Exceptions::new(layout).peekable(),
            at: 0,
            cells,
            empties: 0,
        }
    }

    fn empty(&mut self) -> Item {
        self.empties -= 1;
        let item = Item {
            at: self.at,
            columns: 1,
            unit: false,
            empty: true,
            text: self.pos..self.pos + 1,
            gap: None,
        };
        self.pos += 1;
        self.at += 1;
        item
    }
}

impl Iterator for Items<'_> {
    type Item = Item;

    fn next(&mut self) -> Option<Item> {
        if self.at >= self.cells {
            return None;
        }
        if self.empties > 0 {
            return Some(self.empty());
        }
        let (mut points, mut columns, mut unit, mut gap) = (1, 1, false, None);
        while let Some(exception) = self.exceptions.next_if(|e| e.at == self.at) {
            match exception.kind {
                EMPTY_RUN => self.empties = exception.value,
                CLUSTER => points = exception.value,
                UNIT => (columns, unit) = (exception.value, true),
                _ => gap = Some((exception.value, exception.style)),
            }
        }
        if self.empties > 0 {
            return Some(self.empty());
        }
        let start = self.pos;
        let rest = &self.text[start..];
        let len = rest
            .char_indices()
            .nth(points as usize)
            .map_or(rest.len(), |(at, _)| at);
        self.pos += len;
        let item = Item {
            at: self.at,
            columns,
            unit,
            empty: false,
            text: start..self.pos,
            gap,
        };
        self.at += columns;
        Some(item)
    }
}

/// The style of each cell in turn, read from a line's runs.
struct Runs<'a> {
    bytes: &'a [u8],
    pos: usize,
    /// The current run: `start..end` in style `id`.
    start: u32,
    end: u32,
    id: u32,
}

impl<'a> Runs<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        let mut runs = Self {
            bytes,
            pos: 0,
            start: 0,
            end: 0,
            id: 0,
        };
        runs.advance();
        runs
    }

    fn advance(&mut self) {
        if self.pos >= self.bytes.len() {
            (self.start, self.end) = (u32::MAX, u32::MAX);
            return;
        }
        self.start = self.end
            + u32::try_from(read_varint_verified(self.bytes, &mut self.pos))
                .expect("a verified run gap fits u32");
        self.end = self.start
            + u32::try_from(read_varint_verified(self.bytes, &mut self.pos))
                .expect("a verified run length fits u32");
        self.id = u32::try_from(read_varint_verified(self.bytes, &mut self.pos))
            .expect("a verified run style fits u32");
    }

    /// The style id of cell `at`, `None` for the default; `at` never goes
    /// back.
    fn at(&mut self, at: u32) -> Option<u32> {
        while at >= self.end && self.end != u32::MAX {
            self.advance();
        }
        (at >= self.start && at < self.end).then_some(self.id)
    }
}

/// Empty cells in each style, the last one asked for kept.
struct Styles<'a> {
    palette: Palette<'a>,
    last: Option<(u32, Cell)>,
}

impl Styles<'_> {
    fn cell(&mut self, id: Option<u32>) -> Cell {
        let Some(id) = id else {
            return Cell::default();
        };
        match &self.last {
            Some((last, cell)) if *last == id => cell.clone(),
            _ => {
                let cell = self.palette.cell(id);
                self.last = Some((id, cell.clone()));
                cell
            }
        }
    }
}

/// Where a line's rows break at a width: the one rule `layout` lays a line
/// out by and `rows_at` counts its rows by. An item that does not fit the
/// rest of a row moves down whole; a unit wider than the row takes a row of
/// its own, and the columns it loses start the rows after it. At the width
/// the line arrived at, a unit that left a gap at the end of the row before
/// it starts a row again, as it did then, and one cut at a row's end is cut
/// there again.
struct Wrap {
    /// At least 1.
    width: usize,
    /// The width is the one the line arrived at.
    exact: bool,
    /// The columns the current row holds.
    col: usize,
}

/// Where `Wrap` put an item.
struct Placed {
    /// It starts a new row.
    breaks: bool,
    /// Its columns in its row: a unit's, cut to the width (at the width
    /// the line arrived at, to the rest of the row a unit was cut at), or
    /// 1. A unit's other columns start the rows after it.
    take: usize,
    /// The gap its unit left fills the rest of the row before it exactly.
    gap: bool,
}

impl Wrap {
    fn new(header: &LineHeader, width: usize) -> Self {
        let width = width.max(1);
        Self {
            width,
            exact: width == usize::from(header.width),
            col: 0,
        }
    }

    /// Places an item of `columns` (a unit's; 1 for any other) whose unit
    /// left a gap of `gap` cells at the end of the row before it.
    fn place(&mut self, columns: usize, unit: bool, gap: Option<usize>) -> Placed {
        let mut take = if unit { columns.min(self.width) } else { 1 };
        let room = self.width - self.col;
        let gap = gap == Some(room);
        // At the width the line arrived at, a unit that does not fit the
        // rest of the row and left no gap before it was cut there, as
        // xterm's reflow cuts a unit wider than two columns: the row holds
        // what it has room for.
        if self.exact && unit && take > room && room > 0 && !gap {
            take = room;
        }
        let breaks = take > room || (self.exact && self.col > 0 && gap);
        if breaks {
            self.col = 0;
        }
        self.col += take;
        Placed { breaks, take, gap }
    }

    /// Places `n` items that are no units, as `n` calls of `place(1, false,
    /// None)` would, in one step; returns how many of them start a row.
    fn narrow(&mut self, n: usize) -> usize {
        let total = self.col + n;
        if total <= self.width {
            self.col = total;
            return 0;
        }
        self.col = (total - 1) % self.width + 1;
        (total - 1) / self.width
    }
}

/// Lays `line` out at `width` columns (at least 1): its rows go to `rows`,
/// and the line's cell offset of each row's first cell to `starts`.
pub(super) fn layout(
    line: Encoded<'_>,
    header: &LineHeader,
    palette: Palette<'_>,
    width: usize,
    rows: &mut Vec<Row>,
    starts: &mut Vec<u32>,
) {
    let mut wrap = Wrap::new(header, width);
    let width = wrap.width;
    let mut runs = Runs::new(line.runs);
    let mut styles = Styles {
        palette,
        last: None,
    };
    let mut cells: Vec<Cell> = Vec::with_capacity(width);
    let (mut wrapped, mut start) = (header.continues, 0);
    let mut items = Items::new(line.text, line.layout, header.cells());
    // The columns the last unit lost to the width.
    let mut lost = 0..0;
    while let Some(item) = lost.next().map(Item::lost).or_else(|| items.next()) {
        let gap = item.gap.map(|(gap, _)| gap as usize);
        let placed = wrap.place(item.columns as usize, item.unit, gap);
        if placed.breaks {
            let fill = match item.gap {
                Some((_, style)) if placed.gap => styles.cell(Some(style)),
                _ => Cell::default(),
            };
            cells.resize(width, fill);
            rows.push(Row::of(
                std::mem::replace(&mut cells, Vec::with_capacity(width)),
                wrapped,
            ));
            starts.push(start);
            (wrapped, start) = (true, item.at);
        }
        let take = placed.take;
        let text = &line.text[item.text.clone()];
        let style = styles.cell(runs.at(item.at));
        if item.empty {
            cells.push(style);
        } else if !item.unit {
            cells.push(style.holding(text.chars()));
        } else {
            let mut head = style.holding(text.chars());
            head.flags_mut().set(CellFlags::WIDE, take >= 2);
            cells.push(head);
            for k in 1..take as u32 {
                let mut cell = styles.cell(runs.at(item.at + k));
                cell.flags_mut().set(CellFlags::SPACER, k == 1);
                cells.push(cell);
            }
            lost = item.at + take as u32..item.at + item.columns;
        }
    }
    cells.resize(width, Cell::default());
    rows.push(Row::of(cells, wrapped));
    starts.push(start);
}

/// How many rows `header`'s line takes at `width` (at least 1), read from
/// its layout: the header alone when it holds no unit.
pub(super) fn rows_at(header: &LineHeader, layout: &[u8], width: usize) -> u32 {
    let mut wrap = Wrap::new(header, width);
    let cells = header.cells() as usize;
    if !header.has_unit() {
        return (1 + wrap.narrow(cells)) as u32;
    }
    let (mut rows, mut at) = (1usize, 0usize);
    let mut exceptions = Exceptions::new(layout).peekable();
    while let Some(first) = exceptions.next() {
        let offset = first.at as usize;
        rows += wrap.narrow(offset - at);
        at = offset;
        let (mut unit, mut gap) = (None, None);
        for exception in std::iter::once(first).chain(std::iter::from_fn(|| {
            exceptions.next_if(|e| e.at as usize == offset)
        })) {
            match exception.kind {
                UNIT => unit = Some(exception.value as usize),
                GAP => gap = Some(exception.value as usize),
                _ => {}
            }
        }
        if let Some(columns) = unit {
            let placed = wrap.place(columns, true, gap);
            rows += usize::from(placed.breaks) + wrap.narrow(columns - placed.take);
            at = offset + columns;
        }
    }
    rows += wrap.narrow(cells - at);
    rows as u32
}

/// A line encoded outside any block, to read its text: a line of the ring.
#[derive(Default)]
pub(crate) struct Scratch {
    text: Vec<u8>,
    runs: Vec<u8>,
    layout: Vec<u8>,
}

impl Scratch {
    /// The text of the logical line `rows`.
    pub(crate) fn text(&mut self, rows: &[Row]) -> LineText<'_> {
        self.text.clear();
        self.runs.clear();
        self.layout.clear();
        let header = encode(
            rows,
            Sink {
                text: &mut self.text,
                runs: &mut self.runs,
                layout: &mut self.layout,
            },
            &mut |_| 0,
        );
        let line = Encoded {
            text: std::str::from_utf8(&self.text).expect("an encoded line's text is UTF-8"),
            runs: &self.runs,
            layout: &self.layout,
        };
        LineText::new(line, &header)
    }
}

/// A logical line's text, as search, selection and copy read it: every
/// item's cluster, an empty cell a space, a spacer and padding nothing. A
/// point in it is a cell offset, which counts the line's cells and means
/// the same text at every width.
#[derive(Clone, Copy)]
pub struct LineText<'a> {
    text: &'a str,
    layout: &'a [u8],
    cells: u32,
    continues: bool,
}

impl<'a> LineText<'a> {
    pub(super) fn new(line: Encoded<'a>, header: &LineHeader) -> Self {
        Self {
            text: line.text,
            layout: line.layout,
            cells: header.cells(),
            continues: header.continues,
        }
    }

    pub fn text(&self) -> &'a str {
        self.text
    }

    /// Whether the line continues the one before it, with no line break
    /// between: a piece of a longer line.
    pub fn continues(&self) -> bool {
        self.continues
    }

    /// The cell of the item holding byte `byte` of the text; the line's
    /// cell count past its end.
    pub fn cell_at(&self, byte: usize) -> u32 {
        Items::new(self.text, self.layout, self.cells)
            .find(|item| item.text.end > byte)
            .map_or(self.cells, |item| item.at)
    }

    /// The byte of the text cell `cell` stands at: a spacer's or padding's
    /// is its head's; the text's length past the line's cells.
    pub fn byte_at(&self, cell: u32) -> usize {
        Items::new(self.text, self.layout, self.cells)
            .find(|item| cell < item.at + item.columns)
            .map_or(self.text.len(), |item| item.text.start)
    }

    /// The line's clusters in order, in one walk: each one's bytes of the
    /// text and the cells it covers. An empty cell is a cluster of one
    /// space; a wide one covers its spacer and its padding, the columns a
    /// narrower width cut off it included, which are no clusters of their
    /// own.
    pub fn clusters(&self) -> impl Iterator<Item = Cluster> + 'a {
        Items::new(self.text, self.layout, self.cells).map(|item| Cluster {
            bytes: item.text,
            cells: item.at..item.at + item.columns,
        })
    }
}

/// One cluster of a line: its bytes of the line's text, and the cells of
/// the line it covers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cluster {
    pub bytes: Range<usize>,
    pub cells: Range<u32>,
}

impl std::fmt::Debug for LineText<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LineText")
            .field("text", &self.text)
            .field("continues", &self.continues)
            .finish()
    }
}
