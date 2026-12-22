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

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroUsize;
use std::ops::Range;

use super::numbers::read_u32;
use super::style::{display_cell, links_to, style_cell, style_cell_within};

mod encoder;
mod exceptions;
mod items;
mod runs;
pub(super) use encoder::{encode, encode_stored};
use exceptions::{Exceptions, GAP, UNIT};
pub(super) use items::check_layout;
use items::{Item, Items};
pub(super) use runs::check_runs;
use runs::Runs;

use crate::{Cell, CellFlags, Row};

/// The header's cell count's top bit: the line holds a unit.
pub const WIDE_BIT: u32 = 1 << 31;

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
    /// Its last row was full ([`fills`]) when its rows were read.
    pub(crate) filled: bool,
    /// FNV-1a 64 over its text, its runs with their styles, its layout but
    /// the gaps (which depend on the width) and `continues`: equal lines
    /// have equal hashes, whatever `filled` says of them.
    pub(crate) hash: u64,
}

pub(crate) fn unpack_cells(word: u32) -> (u32, bool) {
    (word & !WIDE_BIT, word & WIDE_BIT != 0)
}

pub(crate) fn pack_cells(cells: u32, unit: bool) -> u32 {
    cells | if unit { WIDE_BIT } else { 0 }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Shape {
    cells: u32,
    width: u16,
    continues: bool,
    filled: bool,
}

impl Shape {
    pub(super) fn of(cells: u32, width: u16, continues: bool, filled: bool) -> Self {
        Self {
            cells,
            width,
            continues,
            filled,
        }
    }

    pub(super) fn cells(&self) -> u32 {
        unpack_cells(self.cells).0
    }

    pub(super) fn width(&self) -> u16 {
        self.width
    }

    pub(super) fn has_unit(&self) -> bool {
        unpack_cells(self.cells).1
    }

    pub(super) fn continues(&self) -> bool {
        self.continues
    }

    pub(super) fn filled(&self) -> bool {
        self.filled
    }
}

/// A line's shape together with the excluding cell boundary to read it up to.
/// This is a temporary reading value, never stored in a block or index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct LinePrefix {
    shape: Shape,
    end: u32,
}

impl LinePrefix {
    /// Reads the whole line.
    pub(super) fn all(shape: Shape) -> Self {
        Self::new(shape, shape.cells())
    }

    /// Reads the line up to the item boundary `end`.
    pub(super) fn new(shape: Shape, end: u32) -> Self {
        Self { shape, end }
    }

    pub(super) fn has_unit(&self) -> bool {
        self.shape.has_unit()
    }

    /// Whether the line's last row was full. A head cut off the line is not
    /// told so: what comes after it is the rest of the same line.
    fn filled(&self) -> bool {
        self.shape.filled && self.end == self.shape.cells()
    }

    /// Whether its cells alone tell that it takes one row at `width`. At the
    /// width it arrived at they do not for a line with a unit: the unit may
    /// start a row again after the gap it left, though the row has room.
    pub(super) fn fits(&self, width: usize) -> bool {
        self.end as usize <= width
            && !(self.has_unit() && width == usize::from(self.shape.width()))
    }
}

impl LineHeader {
    pub(super) fn shape(&self) -> Shape {
        Shape::of(self.cells, self.width, self.continues, self.filled)
    }

    pub(crate) fn packed_cells(&self) -> u32 {
        self.cells
    }
}

/// One line's stored geometry: its cells with `WIDE_BIT`, the width it
/// arrived at, whether it continues the line before, whether its last row
/// was full, and the rows it arrived in. Current rows and the hash are not
/// part of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GeometryLine {
    pub cells: u32,
    pub width: u16,
    pub continues: bool,
    pub filled: bool,
    pub arrival: u32,
}

impl GeometryLine {
    /// The line's cell count, without `WIDE_BIT`.
    pub fn cells(&self) -> u32 {
        unpack_cells(self.cells).0
    }

    /// Whether the line holds a unit.
    pub fn has_unit(&self) -> bool {
        unpack_cells(self.cells).1
    }
}

impl From<GeometryLine> for Shape {
    fn from(line: GeometryLine) -> Self {
        Shape::of(line.cells, line.width, line.continues, line.filled)
    }
}

impl From<&LineHeader> for GeometryLine {
    fn from(header: &LineHeader) -> Self {
        Self {
            cells: header.packed_cells(),
            width: header.width,
            continues: header.continues,
            filled: header.filled,
            arrival: header.arrival,
        }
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

impl<'a> Palette<'a> {
    /// The bytes of style `id`, when the palette holds its range.
    pub(super) fn style(&self, id: u32) -> Option<&'a [u8]> {
        let at = usize::try_from(id).ok()?.checked_mul(4)?;
        let start = usize::try_from(read_u32(self.offsets, at).ok()?).ok()?;
        let next = at.checked_add(4)?;
        let end = if next < self.offsets.len() {
            usize::try_from(read_u32(self.offsets, next).ok()?).ok()?
        } else {
            self.bytes.len()
        };
        let bytes = self.bytes;
        bytes.get(start..end)
    }

    /// An empty cell in style `id`.
    fn cell(&self, id: u32, links: Links) -> Cell {
        let bytes = self
            .style(id)
            .expect("a verified style id lies in the palette offsets");
        match links {
            Links::Full => style_cell(bytes),
            Links::Within(longest) => style_cell_within(bytes, longest),
            Links::Presence => display_cell(bytes),
        }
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

/// Whether two cells are drawn in one style.
fn same_style(a: &Cell, b: &Cell) -> bool {
    a.fg() == b.fg()
        && a.bg() == b.bg()
        && a.flags().style_bits() == b.flags().style_bits()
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

/// How many cells a wide cluster at the start of `next` leaves empty at the
/// end of the row before it, up to `free`.
fn head_gap(free: usize, next: &Row, cols: usize) -> usize {
    let gap = next
        .cells()
        .first()
        .filter(|cell| cell.width() == 2)
        .map_or(0, |head| head.span(cols) - 1);
    gap.min(free)
}

/// How many cells `row` gives its line when `next` continues it.
pub(crate) fn given_len(row: &Row, next: &Row, cols: usize) -> usize {
    cols - head_gap(cols - covered_len(row, cols), next, cols)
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

/// Whether the row's last cluster, its padding included, ends at the row's
/// last column.
fn fills(row: &Row) -> bool {
    let cols = row.cells().len();
    cols > 0 && covered_len(row, cols) == cols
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

// --- Reading a line back --------------------------------------------------

/// How much of an OSC 8 link to restore for one layout.
#[derive(Clone, Copy)]
pub(super) enum Links {
    Full,
    /// Whole up to so many bytes of its address; of a longer one its presence.
    Within(usize),
    Presence,
}

/// Empty cells in each style, kept only within one layout and link mode: the
/// last one, and each with a link's address. An address may be long and its
/// styles may take turns at every cell: it is copied out of the palette once
/// for each style, and the cells share it.
struct Styles<'a> {
    palette: Palette<'a>,
    links: Links,
    last: Option<(u32, Cell)>,
    linked: BTreeMap<u32, Cell>,
}

impl Styles<'_> {
    fn cell(&mut self, id: Option<u32>) -> Cell {
        let Some(id) = id else {
            return Cell::default();
        };
        match &self.last {
            Some((last, cell)) if *last == id => cell.clone(),
            _ => {
                let cell = self.other(id);
                self.last = Some((id, cell.clone()));
                cell
            }
        }
    }

    /// The cell of a style other than the last.
    fn other(&mut self, id: u32) -> Cell {
        if let Some(cell) = self.linked.get(&id) {
            return cell.clone();
        }
        let cell = self.palette.cell(id, self.links);
        if cell.hyperlink().is_some() {
            self.linked.insert(id, cell.clone());
        }
        cell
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
    fn new(shape: Shape, width: usize) -> Self {
        let width = width.max(1);
        Self {
            width,
            exact: width == usize::from(shape.width),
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

/// A line's items in order, each where `Wrap` puts it at a width. The columns
/// a unit loses to the width come after it as empty items of their own.
struct PlacedItems<'a> {
    items: Items<'a>,
    wrap: Wrap,
    /// The columns the last unit lost.
    lost: Range<u32>,
}

impl<'a> PlacedItems<'a> {
    fn new(line: Encoded<'a>, prefix: LinePrefix, width: usize) -> Self {
        let LinePrefix { shape, end } = prefix;
        Self {
            items: Items::new(line.text, line.layout, shape.cells(), end),
            wrap: Wrap::new(shape, width),
            lost: 0..0,
        }
    }
}

impl Iterator for PlacedItems<'_> {
    type Item = (Item, Placed);

    fn next(&mut self) -> Option<Self::Item> {
        let item = match self.lost.next() {
            Some(at) => Item::lost(at),
            None => self.items.next()?,
        };
        let gap = item.gap.map(|(gap, _)| gap as usize);
        let placed = self.wrap.place(item.columns as usize, item.unit, gap);
        if item.unit {
            self.lost = item.at + placed.take as u32..item.at + item.columns;
        }
        Some((item, placed))
    }
}

/// The cell offset of each row's first cell of `line` at `width`, as `layout`
/// gives them, without building the rows.
pub(super) fn row_starts<'a>(
    line: Encoded<'a>,
    prefix: LinePrefix,
    width: usize,
) -> impl Iterator<Item = u32> + 'a {
    let breaks = PlacedItems::new(line, prefix, width).filter(|(_, placed)| placed.breaks);
    std::iter::once(0).chain(breaks.map(|(item, _)| item.at))
}

/// The row of `line` at `width` that holds its cell `cell` — its last for a
/// cell past its end — and the offset of that row's first cell.
pub(super) fn row_holding(
    line: Encoded<'_>,
    prefix: LinePrefix,
    cell: u32,
    width: usize,
) -> (u32, u32) {
    (0..)
        .zip(row_starts(line, prefix, width))
        .take_while(|&(_, start)| start <= cell)
        .last()
        .expect("a line's first row starts at its cell 0")
}

/// The same for a line without a unit, whose rows but the last are full at
/// every width: read from its shape alone.
pub(super) fn row_holding_simple(prefix: LinePrefix, cell: u32, width: usize) -> (u32, u32) {
    let width = u32::try_from(width.max(1)).unwrap_or(u32::MAX);
    let row = cell.min(prefix.end.saturating_sub(1)) / width;
    (row, row * width)
}

/// The row at `width` that holds the first cell of row `row` of `line` as it
/// arrived; none when it arrived in fewer rows.
pub(super) fn rearrived(
    line: Encoded<'_>,
    prefix: LinePrefix,
    row: u32,
    width: usize,
) -> Option<u32> {
    let arrived = usize::from(prefix.shape.width());
    let first = row_starts(line, prefix, arrived).nth(row as usize)?;
    Some(row_holding(line, prefix, first, width).0)
}

/// The same for a line without a unit, read from its shape alone.
pub(super) fn rearrived_simple(prefix: LinePrefix, row: u32, width: usize) -> Option<u32> {
    let LinePrefix { shape, end } = prefix;
    let first = u64::from(row) * u64::from(shape.width());
    if row > 0 && first >= u64::from(end) {
        return None;
    }
    let first = u32::try_from(first).ok()?;
    Some(row_holding_simple(prefix, first, width).0)
}

/// Lays `line` out at `width` columns (at least 1) up to `prefix`'s boundary:
/// its rows from `skip` on go to `rows`, and the line's cell offset of each
/// row's first cell to `starts`. Rows before `skip` are followed through their
/// items but not built.
pub(super) fn layout(
    line: Encoded<'_>,
    prefix: LinePrefix,
    palette: Palette<'_>,
    width: usize,
    skip: u32,
    rows: &mut Vec<Row>,
    starts: &mut Vec<u32>,
) {
    let _ = layout_until(line, prefix, palette, Links::Full, width, skip, None, rows, starts);
}

/// Lays out at most `limit` rows of `line` from `skip` on. Returns the
/// line's cell offset of the row after them when `limit` rows were built
/// before the line's end; none when it was laid out to its end.
pub(super) fn layout_until(
    line: Encoded<'_>,
    prefix: LinePrefix,
    palette: Palette<'_>,
    links: Links,
    width: usize,
    skip: u32,
    limit: Option<NonZeroUsize>,
    rows: &mut Vec<Row>,
    starts: &mut Vec<u32>,
) -> Option<u32> {
    let width = width.max(1);
    let mut runs = None;
    let start_rows = rows.len();
    let mut styles = Styles {
        palette,
        links,
        last: None,
        linked: BTreeMap::new(),
    };
    let mut cells: Vec<Cell> = if skip == 0 {
        Vec::with_capacity(width)
    } else {
        Vec::new()
    };
    let (mut wrapped, mut start) = (prefix.shape.continues, 0);
    let mut row = 0u32;
    for (item, placed) in PlacedItems::new(line, prefix, width) {
        if placed.breaks {
            if row >= skip {
                let fill = match item.gap {
                    Some((_, style)) if placed.gap => styles.cell(Some(style)),
                    _ => Cell::default(),
                };
                cells.resize(width, fill);
                rows.push(Row::of(std::mem::take(&mut cells), wrapped));
                starts.push(start);
                if let Some(limit) = limit {
                    if rows.len() - start_rows >= limit.get() {
                        return Some(item.at);
                    }
                }
            }
            row += 1;
            (wrapped, start) = (true, item.at);
            if row >= skip {
                cells = Vec::with_capacity(width);
            }
        }
        let take = placed.take;
        if row >= skip {
            // The first visible item advances past all skipped style runs.
            let runs = runs.get_or_insert_with(|| Runs::new(line.runs));
            let style = styles.cell(runs.at(item.at));
            let text = &line.text[item.text.clone()];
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
            }
        }
    }
    if row >= skip {
        cells.resize(width, Cell::default());
        rows.push(Row::of(cells, wrapped));
        starts.push(start);
    }
    None
}

/// Whether each link on `rows` goes where the one laid out there from `line`
/// does: the rows start at its cells `starts`, and the last ends before cell
/// `end`. Only addresses are told apart here, where both have a link. The gap
/// a unit left at a row's end is on no cell of the line: its style stands in
/// the layout at the unit, which may have another. An address is read through
/// once for each style and each place in memory it is met at, however many
/// cells have it.
pub(super) fn same_links(
    line: Encoded<'_>,
    palette: Palette<'_>,
    starts: &[u32],
    end: u32,
    rows: &[Row],
) -> bool {
    let mut runs = Runs::new(line.runs);
    let mut exceptions = Exceptions::new(line.layout);
    // The rows are borrowed throughout: a place holds one address.
    let mut met = BTreeSet::new();
    let ends = starts.iter().skip(1).copied().chain([end]);
    for ((&start, end), row) in starts.iter().zip(ends).zip(rows) {
        let mut gap = None;
        for (at, cell) in (start..).zip(row.cells()) {
            let Some(address) = cell.hyperlink() else {
                continue;
            };
            let id = if at < end {
                runs.at(at)
            } else {
                *gap.get_or_insert_with(|| {
                    let left = exceptions.find(|entry| entry.at == end && entry.kind == GAP);
                    left.map(|entry| entry.style)
                })
            };
            let Some(id) = id else {
                return false;
            };
            // The first that differs ends it, so those met are the same.
            if met.insert((id, address.as_ptr(), address.len())) {
                let style = palette
                    .style(id)
                    .expect("a verified style id lies in the palette offsets");
                if !links_to(style, address) {
                    return false;
                }
            }
        }
    }
    true
}

/// How many rows `prefix`'s line takes at `width` (at least 1), read from its
/// layout: the shape alone when it holds no unit.
pub(super) fn rows_at(prefix: LinePrefix, layout: &[u8], width: usize) -> u32 {
    let LinePrefix { shape, end } = prefix;
    let mut wrap = Wrap::new(shape, width);
    let cells = end as usize;
    if !shape.has_unit() {
        return (1 + wrap.narrow(cells)) as u32;
    }
    let (mut rows, mut at) = (1usize, 0usize);
    let mut exceptions = Exceptions::new(layout).peekable();
    while let Some(first) = exceptions.next() {
        let offset = first.at as usize;
        if offset >= cells {
            break;
        }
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
    /// Reads a logical line from an optional stored prefix and screen rows.
    pub(super) fn read_parts<'a, 'r>(
        &'a mut self,
        stored: Option<(Encoded<'r>, LinePrefix, Palette<'r>)>,
        rows: &'r [Row],
        arrival: u32,
    ) -> (LineHeader, LineText<'a>) {
        self.text.clear();
        self.runs.clear();
        self.layout.clear();
        let header = encoder::encode_parts(
            stored,
            rows,
            Sink {
                text: &mut self.text,
                runs: &mut self.runs,
                layout: &mut self.layout,
            },
            None,
            arrival,
        );
        let line = Encoded {
            text: std::str::from_utf8(&self.text).expect("an encoded line's text is UTF-8"),
            runs: &self.runs,
            layout: &self.layout,
        };
        let text = LineText::new(line, LinePrefix::all(header.shape()));
        (header, text)
    }

    /// The text of the logical line `rows`.
    pub(crate) fn text(&mut self, rows: &[Row]) -> LineText<'_> {
        self.read_parts(None, rows, rows.len() as u32).1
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
    end: u32,
    visible: usize,
    continues: bool,
    filled: bool,
}

impl<'a> LineText<'a> {
    pub(super) fn new(line: Encoded<'a>, prefix: LinePrefix) -> Self {
        let LinePrefix { shape, end } = prefix;
        let cells = shape.cells();
        let visible = if end == cells {
            line.text.len()
        } else {
            let mut visible = 0;
            for item in Items::new(line.text, line.layout, cells, end) {
                visible = item.text.end;
            }
            visible
        };
        Self {
            text: line.text,
            layout: line.layout,
            cells,
            end,
            visible,
            continues: shape.continues,
            filled: prefix.filled(),
        }
    }

    pub fn text(&self) -> &'a str {
        &self.text[..self.visible]
    }

    /// Whether the line continues the one before it, with no line break
    /// between: a piece of a longer line.
    pub fn continues(&self) -> bool {
        self.continues
    }

    /// Whether the line's last row was full: its last cluster ended at the
    /// row's last column.
    pub fn filled(&self) -> bool {
        self.filled
    }

    /// The cell of the item holding byte `byte` of the text. At or past the
    /// visible prefix's end, returns the logical prefix end.
    pub fn cell_at(&self, byte: usize) -> u32 {
        Items::new(self.text, self.layout, self.cells, self.end)
            .find(|item| item.text.end > byte)
            .map_or(self.end, |item| item.at)
    }

    /// The byte of the text cell `cell` stands at: a spacer's or padding's
    /// is its head's; at or past the visible prefix's end, returns its
    /// visible byte length.
    pub fn byte_at(&self, cell: u32) -> usize {
        Items::new(self.text, self.layout, self.cells, self.end)
            .find(|item| cell < item.at + item.columns)
            .map_or(self.visible, |item| item.text.start)
    }

    /// The line's clusters in order, in one walk: each one's bytes of the
    /// text and the cells it covers. An empty cell is a cluster of one
    /// space; a wide one covers its spacer and its padding, the columns a
    /// narrower width cut off it included, which are no clusters of their
    /// own.
    pub fn clusters(&self) -> impl Iterator<Item = Cluster> + 'a {
        Items::new(self.text, self.layout, self.cells, self.end).map(|item| Cluster {
            bytes: item.text,
            cells: item.at..item.at + item.columns,
        })
    }

    /// The consecutive empty cells immediately before `k`, when an item
    /// starts there; `None` when `k` falls inside a unit or past the last
    /// item.
    pub(super) fn boundary(&self, k: u32) -> Option<u32> {
        let mut empties = 0;
        for item in Items::new(self.text, self.layout, self.cells, self.end) {
            if item.at == k {
                return Some(empties);
            }
            if item.at > k {
                return None;
            }
            if item.empty {
                empties += item.columns;
            } else {
                empties = 0;
            }
        }
        None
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
            .field("text", &self.text())
            .field("continues", &self.continues)
            .finish()
    }
}

#[cfg(test)]
mod tests;
