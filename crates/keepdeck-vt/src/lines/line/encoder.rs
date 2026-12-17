//! Encoding one logical line from its rows into text, runs and layout.

use super::super::numbers::put_varint;
use super::super::style::put_style;
use super::exceptions::{CLUSTER, EMPTY_RUN, GAP, UNIT};
use super::{
    carried_padding, is_default_style, kept_len, pack_cells, same_style, unit_columns, wrapped_len,
    Fnv, LineHeader, Sink,
};
use crate::{Cell, Row};

/// Encodes the logical line `rows` (all of one width; the first one's
/// `wrapped` says whether it continues the line before) into `sink`, its
/// styles named by `intern`'s ids. The header's `rows` is left 0, its
/// `arrival` the rows given.
pub(in crate::lines) fn encode(
    rows: &[Row],
    sink: Sink<'_>,
    intern: &mut dyn FnMut(&[u8]) -> u32,
) -> LineHeader {
    let cols = rows.first().map_or(0, |row| row.cells().len());
    let continues = rows.first().is_some_and(Row::wrapped);
    let text_start = sink.text.len();
    let mut encoder = Encoder::new(sink, intern);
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
    encoder.finish(text_start, cols, continues, rows.len() as u32)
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

impl<'i, 's, 'r> Encoder<'i, 's, 'r> {
    fn new(sink: Sink<'s>, intern: &'i mut dyn FnMut(&[u8]) -> u32) -> Self {
        Self {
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
        }
    }

    fn finish(
        mut self,
        text_start: usize,
        width: usize,
        continues: bool,
        arrival: u32,
    ) -> LineHeader {
        self.end_empties();
        self.end_run();
        let Encoder {
            sink,
            mut hash,
            at,
            unit,
            ..
        } = self;
        let text = &sink.text[text_start..];
        hash.write(b"T");
        hash.number(text.len() as u64);
        hash.write(text);
        hash.write(&[b'C', u8::from(continues)]);
        LineHeader {
            cells: pack_cells(at, unit),
            width: width as u16,
            arrival,
            rows: 0,
            continues,
            hash: hash.finish(),
        }
    }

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
