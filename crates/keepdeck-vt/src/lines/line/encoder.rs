//! Encoding one logical line into text, runs and layout, from its rows or
//! directly from a stored line's bytes.

use super::super::numbers::put_varint;
use super::super::style::put_style;
use super::exceptions::{CLUSTER, EMPTY_RUN, GAP, UNIT};
use super::items::Items;
use super::runs::Runs;
use super::{
    carried_padding, head_gap, is_default_style, kept_len, pack_cells, same_style, unit_columns,
    wrapped_len, Encoded, Fnv, LineHeader, LinePrefix, Palette, Sink,
};
use crate::{Cell, Row};

type Intern<'a> = &'a mut dyn FnMut(&[u8]) -> u32;

/// Encodes the logical line `rows` (all of one width; the first one's
/// `wrapped` says whether it continues the line before) into `sink`, its
/// styles named by `intern`'s ids. With `None` only the text, layout and the
/// header's shape are produced: styles are not serialized, runs stay empty
/// and style bytes are left out of the hash; such a header is used only for
/// its shape. The header's `rows` is left 0, its `arrival` the rows given.
pub(in crate::lines) fn encode(
    rows: &[Row],
    sink: Sink<'_>,
    intern: Option<Intern<'_>>,
) -> LineHeader {
    encode_parts(None, rows, sink, intern, rows.len() as u32)
}

/// Encodes an optional stored prefix and screen rows through one encoder.
pub(super) fn encode_parts<'r>(
    stored: Option<(Encoded<'r>, LinePrefix, Palette<'r>)>,
    rows: &'r [Row],
    sink: Sink<'_>,
    intern: Option<Intern<'_>>,
    arrival: u32,
) -> LineHeader {
    let prefix = stored.map(|(_, prefix, _)| prefix);
    let cols = rows.first().map_or_else(
        || {
            prefix.map_or(0, |prefix| {
                let LinePrefix { shape, .. } = prefix;
                usize::from(shape.width())
            })
        },
        |row| row.cells().len(),
    );
    let continues = prefix.map_or_else(
        || rows.first().is_some_and(Row::wrapped),
        |prefix| {
            let LinePrefix { shape, .. } = prefix;
            shape.continues
        },
    );
    // The line ends in the last of its rows, else where the stored one does.
    let filled = match rows.last() {
        Some(row) => row.filled(),
        None => prefix.is_some_and(|prefix| prefix.filled()),
    };
    if let (Some(prefix), Some(first)) = (prefix, rows.first()) {
        let LinePrefix { shape, end } = prefix;
        debug_assert!(intern.is_none(), "combined encoding reads without intern");
        debug_assert!(!shape.has_unit(), "combined prefix has no unit");
        debug_assert!(first.wrapped(), "combined tail starts wrapped");
        debug_assert!(
            cols > 0 && (end as usize).is_multiple_of(cols),
            "combined tail starts on a full row boundary"
        );
    }
    let text_start = sink.text.len();
    let mut encoder = Encoder::new(sink, intern);
    if let Some((line, prefix, palette)) = stored {
        encoder.stored(line, prefix, palette);
    }
    let taken = match (prefix, rows.first()) {
        (Some(_), Some(first)) => {
            let open = encoder.empties.map_or(0, |(_, count)| count as usize);
            head_gap(open.min(cols), first, cols)
        }
        _ => 0,
    };
    if taken > 0 {
        encoder.give_back(taken as u32);
        encoder.rows(rows, cols, Some((taken, Style::Stored(None))));
    } else {
        encoder.rows(rows, cols, None);
    }
    encoder.finish(text_start, cols, (continues, filled), arrival)
}

/// Encodes a stored line's bytes up to `prefix`'s boundary at the width and
/// flags in its shape, without laying its rows out again.
pub(in crate::lines) fn encode_stored<'a>(
    line: Encoded<'a>,
    prefix: LinePrefix,
    palette: Palette<'a>,
    arrival: u32,
    sink: Sink<'_>,
    intern: &mut dyn FnMut(&[u8]) -> u32,
) -> LineHeader {
    encode_parts(
        Some((line, prefix, palette)),
        &[],
        sink,
        Some(intern),
        arrival,
    )
}

fn palette_style<'a>(palette: Palette<'a>, id: u32) -> &'a [u8] {
    palette
        .style(id)
        .expect("a verified style id lies in the palette")
}

fn stored_style<'a>(palette: Palette<'a>, runs: &mut Runs<'_>, at: u32) -> Style<'a> {
    match runs.at(at) {
        None => Style::Stored(None),
        Some(id) => Style::Stored(Some((id, palette_style(palette, id)))),
    }
}

#[derive(Clone, Copy)]
enum Style<'r> {
    Cell(&'r Cell),
    Stored(Option<(u32, &'r [u8])>),
}

impl<'r> Style<'r> {
    fn same(self, other: Self) -> bool {
        match (self, other) {
            (Self::Cell(left), Self::Cell(right)) => same_style(left, right),
            (Self::Stored(left), Self::Stored(right)) => {
                left.map(|(id, _)| id) == right.map(|(id, _)| id)
            }
            _ => false,
        }
    }

    fn is_default(self) -> bool {
        match self {
            Self::Cell(cell) => is_default_style(cell),
            Self::Stored(style) => style.is_none(),
        }
    }

    fn bytes<'a>(self, scratch: &'a mut Vec<u8>) -> &'a [u8]
    where
        'r: 'a,
    {
        match self {
            Self::Cell(cell) => {
                scratch.clear();
                put_style(scratch, cell);
                scratch
            }
            Self::Stored(Some((_, bytes))) => bytes,
            Self::Stored(None) => unreachable!("a default style has no bytes"),
        }
    }
}

/// The state of one line's encoding.
struct Encoder<'i, 's, 'r> {
    sink: Sink<'s>,
    intern: Option<Intern<'i>>,
    hash: Fnv,
    /// The cell offset of the next cell.
    at: u32,
    unit: bool,
    /// The offset of the last exception written.
    last_at: u32,
    /// A run of empty items: its first offset and its length.
    empties: Option<(u32, u32)>,
    /// The run of cells in one style: its first offset, its length and its
    /// style; `None` until the first cell.
    run: Option<(u32, u32, Style<'r>)>,
    /// The offset after the last run written.
    run_end: u32,
    /// Scratch for a style's bytes.
    style: Vec<u8>,
}

impl<'i, 's, 'r> Encoder<'i, 's, 'r> {
    fn new(sink: Sink<'s>, intern: Option<Intern<'i>>) -> Self {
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

    fn rows(&mut self, rows: &'r [Row], cols: usize, mut gap: Option<(usize, Style<'r>)>) {
        let at = self.at;
        let last = rows.len().saturating_sub(1);
        // The cells that start the rows ahead which a cut unit holds as its
        // padding: read with the unit, skipped in their rows.
        let mut carried = 0;
        for (i, row) in rows.iter().enumerate() {
            let cells = row.cells();
            let end = if i < last {
                wrapped_len(rows, i, cols)
            } else {
                kept_len(cells, cols, last > 0 || at > 0).max(row.given())
            };
            let mut x = carried.min(end);
            carried -= x;
            while x < end {
                let plain = self.plain(&cells[x..end]);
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
                    self.end_empties();
                    if let Some((width, style)) = gap.filter(|_| x == 0) {
                        self.gap(width, style);
                    }
                    self.exception(UNIT, (columns + carried) as u64);
                    self.cluster(cell);
                    for unit_cell in cells[x..x + columns].iter().chain(padding) {
                        self.style(Style::Cell(unit_cell));
                    }
                    self.unit = true;
                    x += columns;
                } else {
                    if cell.has_content() {
                        self.end_empties();
                        self.cluster(cell);
                    } else {
                        self.empty();
                    }
                    self.style(Style::Cell(cell));
                    x += 1;
                }
            }
            gap = (i < last && end < cols).then(|| (cols - end, Style::Cell(&cells[end])));
        }
    }

    fn give_back(&mut self, taken: u32) {
        debug_assert!(self.intern.is_none());
        let (start, count) = self
            .empties
            .expect("give_back takes cells from an open empty run");
        debug_assert!(taken > 0 && taken <= count);
        let len = self.sink.text.len() - taken as usize;
        self.sink.text.truncate(len);
        self.at -= taken;
        self.empties = (count > taken).then_some((start, count - taken));
        self.run = None;
    }

    fn stored(&mut self, line: Encoded<'r>, prefix: LinePrefix, palette: Palette<'r>) {
        let LinePrefix { shape, end } = prefix;
        let cells = shape.cells();
        let mut runs = Runs::new(line.runs);
        for item in Items::new(line.text, line.layout, cells, end) {
            debug_assert_eq!(item.at, self.at);
            if item.empty {
                self.empty();
                self.style(stored_style(palette, &mut runs, item.at));
            } else if item.unit {
                self.end_empties();
                if let Some((width, style)) = item.gap {
                    let bytes = palette_style(palette, style);
                    self.gap(width as usize, Style::Stored(Some((style, bytes))));
                }
                self.exception(UNIT, u64::from(item.columns));
                self.cluster_text(&line.text[item.text.clone()]);
                for at in item.at..item.at + item.columns {
                    self.style(stored_style(palette, &mut runs, at));
                }
                self.unit = true;
            } else {
                self.end_empties();
                self.cluster_text(&line.text[item.text.clone()]);
                self.style(stored_style(palette, &mut runs, item.at));
            }
        }
        debug_assert_eq!(self.at, end);
    }

    fn finish(
        mut self,
        text_start: usize,
        width: usize,
        (continues, filled): (bool, bool),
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
        hash.write(&[b'C', u8::from(continues) | (u8::from(filled) << 1)]);
        LineHeader {
            cells: pack_cells(at, unit),
            width: width as u16,
            arrival,
            rows: 0,
            continues,
            filled,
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
    fn gap(&mut self, width: usize, style: Style<'r>) {
        let Self {
            sink,
            intern,
            style: scratch,
            at,
            last_at,
            ..
        } = self;
        let id = if let Some(intern) = intern {
            let bytes = style.bytes(scratch);
            (*intern)(bytes)
        } else {
            0
        };
        put_varint(sink.layout, u64::from(*at - *last_at));
        sink.layout.push(GAP);
        put_varint(sink.layout, width as u64);
        put_varint(sink.layout, u64::from(id));
        *last_at = *at;
    }

    fn cluster_count(&mut self, points: usize) {
        if points > 1 {
            self.exception(CLUSTER, points as u64);
        }
    }

    /// An item holding `cell`'s cluster: its text, and its count when it is
    /// more than one code point.
    fn cluster(&mut self, cell: &Cell) {
        let points = cell.cluster_len();
        self.cluster_count(points);
        if points == 1 && cell.base().is_ascii() {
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

    fn cluster_text(&mut self, text: &str) {
        self.cluster_count(text.chars().count());
        self.sink.text.extend_from_slice(text.as_bytes());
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
                Some(byte) if (*styled).same(Style::Cell(cell)) => self.sink.text.push(byte),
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
    fn style(&mut self, style: Style<'r>) {
        let at = self.at;
        self.at += 1;
        if let Some((_, len, styled)) = &mut self.run {
            if (*styled).same(style) {
                *len += 1;
                return;
            }
        }
        self.end_run();
        self.run = Some((at, 1, style));
    }

    fn end_run(&mut self) {
        let Some((start, len, style)) = self.run.take() else {
            return;
        };
        if style.is_default() {
            return;
        }
        let Self {
            sink,
            intern,
            hash,
            style: scratch,
            run_end,
            ..
        } = self;
        let Some(intern) = intern else {
            return;
        };
        let bytes = style.bytes(scratch);
        let id = (*intern)(bytes);
        let gap = start - *run_end;
        put_varint(sink.runs, u64::from(gap));
        put_varint(sink.runs, u64::from(len));
        put_varint(sink.runs, u64::from(id));
        *run_end = start + len;
        hash.write(b"R");
        hash.number(u64::from(gap));
        hash.number(u64::from(len));
        hash.write(bytes);
    }
}
