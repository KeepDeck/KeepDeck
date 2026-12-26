use std::ops::Range;
use std::sync::Arc;

use super::super::line::{pack_cells, rows_at, LineHeader, LinePrefix, Shape};
use super::super::pack::{PackedBody, Source};
use super::super::{Descriptor, Need, Reserve};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::lines) struct Recorded {
    pub(in crate::lines) reserve: Reserve,
    pub(in crate::lines) descriptor: Descriptor,
}

pub(super) struct Index {
    pub(super) recorded: Recorded,
    pub(super) hashes: Box<[u64]>,
    pub(super) arrival: Arrival,
}

impl Index {
    pub(super) fn new(headers: &[LineHeader], recorded: Recorded) -> Self {
        let hashes = headers
            .iter()
            .map(|header| header.hash)
            .collect::<Vec<_>>()
            .into_boxed_slice();
        let arrival = Arrival::of(headers.iter().map(|header| &header.arrival));
        Self {
            recorded,
            hashes,
            arrival,
        }
    }

    pub(super) fn len(&self) -> usize {
        usize::from(self.recorded.descriptor.lines)
    }

    pub(super) fn hash(&self, index: usize) -> u64 {
        self.hashes[index]
    }

    pub(super) fn arrival(&self, index: usize) -> u32 {
        self.arrival.get(index)
    }
}

pub(super) enum Arrival {
    Ones,
    Small(Box<[u8]>),
    Words(Box<[u32]>),
}

impl Arrival {
    pub(super) fn of<'a>(values: impl IntoIterator<Item = &'a u32> + Clone) -> Self {
        if values.clone().into_iter().all(|&value| value == 1) {
            return Self::Ones;
        }
        let small = values
            .clone()
            .into_iter()
            .map(|&value| {
                value
                    .checked_sub(1)
                    .and_then(|decremented| u8::try_from(decremented).ok())
            })
            .collect::<Option<Vec<u8>>>();
        match small {
            Some(bytes) => Self::Small(bytes.into_boxed_slice()),
            None => Self::Words(values.into_iter().copied().collect()),
        }
    }

    pub(super) fn get(&self, index: usize) -> u32 {
        match self {
            Self::Ones => 1,
            Self::Small(arrivals) => u32::from(arrivals[index]) + 1,
            Self::Words(arrivals) => arrivals[index],
        }
    }
}

pub(super) enum HeldBody {
    Packed(Arc<PackedBody>),
    Released,
}

impl Clone for HeldBody {
    fn clone(&self) -> Self {
        match self {
            Self::Packed(packed) => Self::Packed(Arc::clone(packed)),
            Self::Released => Self::Released,
        }
    }
}

/// The geometry of a fragment's lines, read and laid by their places in the
/// fragment: where that starts in its record is [`Held`]'s to know.
pub(super) enum HeldLines {
    Lines(Box<[HeldLine]>),
    Compact(Compact),
    Simple { max_cells: u32 },
}

impl HeldLines {
    /// The lines of `headers`, whose rows are those at `laid`: compact when
    /// that loses nothing of any of them.
    fn new(headers: &[LineHeader], laid: usize) -> Self {
        if let Some(compact) = Compact::of(headers, laid) {
            return Self::Compact(compact);
        }
        let lines = headers.iter().map(|header| HeldLine {
            shape: header.shape(),
            rows: header.rows,
        });
        Self::Lines(lines.collect())
    }

    fn shape(&self, at: usize) -> Shape {
        match self {
            Self::Lines(lines) => lines[at].shape,
            Self::Compact(compact) => compact.shape(at),
            Self::Simple { .. } => unreachable!("simple geometry has no held shapes"),
        }
    }

    /// Line `at`'s rows at `laid`, the width the lines are laid out at.
    fn rows(&self, at: usize, laid: usize) -> u32 {
        match self {
            Self::Lines(lines) => lines[at].rows,
            Self::Compact(compact) => compact.rows(at, laid),
            Self::Simple { .. } => 1,
        }
    }

    /// Lays the lines out at `width`, where those from `from` on take `rows`.
    /// Compact lines whose cells do not tell these are held whole from now
    /// on.
    fn lay(&mut self, from: usize, width: usize, rows: &[u32]) {
        if let Self::Compact(compact) = self {
            if (from..)
                .zip(rows)
                .all(|(at, &rows)| compact.rows(at, width) == rows)
            {
                return;
            }
            *self = Self::Lines(compact.lines(width));
        }
        if let Self::Lines(lines) = self {
            for (line, &rows) in lines[from..from + rows.len()].iter_mut().zip(rows) {
                line.rows = rows;
            }
        }
    }

    fn unit(&self, at: usize) -> bool {
        match self {
            Self::Lines(lines) => lines[at].shape.has_unit(),
            Self::Compact(compact) => compact.cells[at] & Compact::UNIT != 0,
            Self::Simple { .. } => false,
        }
    }

    /// How many of the lines in `range` hold a unit.
    fn unit_count(&self, range: Range<usize>) -> usize {
        match self {
            Self::Lines(lines) => lines[range]
                .iter()
                .filter(|line| line.shape.has_unit())
                .count(),
            Self::Compact(compact) => compact.cells[range]
                .iter()
                .filter(|&&cells| cells & Compact::UNIT != 0)
                .count(),
            Self::Simple { .. } => 0,
        }
    }

    /// The lines in `range` alone, kept the same way.
    fn slice(&self, range: Range<usize>) -> Self {
        match self {
            Self::Lines(lines) => Self::Lines(lines[range].into()),
            Self::Compact(compact) => Self::Compact(Compact {
                width: compact.width,
                cells: compact.cells[range].into(),
            }),
            Self::Simple { max_cells } => Self::Simple {
                max_cells: *max_cells,
            },
        }
    }
}

/// Lines that arrived at one width, none continuing the line before, each in
/// as many rows as its cells alone tell ([`rows_of_cells`]) at the width
/// they are laid out at.
pub(super) struct Compact {
    width: u16,
    /// Each line's cells, with `UNIT` when it holds a unit and `FILLED` when
    /// its last row was full.
    pub(super) cells: Box<[u16]>,
}

impl Compact {
    const UNIT: u16 = 1 << 15;
    const FILLED: u16 = 1 << 14;
    /// The most cells a line has beside the two.
    const CELLS: u16 = Self::FILLED - 1;

    fn of(headers: &[LineHeader], laid: usize) -> Option<Self> {
        let width = headers.first()?.width;
        let cells = headers
            .iter()
            .map(|header| {
                let shape = header.shape();
                let told = shape.width() == width
                    && !shape.continues()
                    && rows_of_cells(shape, laid) == header.rows;
                told.then(|| Self::pack(shape)).flatten()
            })
            .collect::<Option<Vec<u16>>>()?
            .into_boxed_slice();
        Some(Self { width, cells })
    }

    fn pack(shape: Shape) -> Option<u16> {
        let cells = u16::try_from(shape.cells()).ok()?;
        let unit = if shape.has_unit() { Self::UNIT } else { 0 };
        let filled = if shape.filled() { Self::FILLED } else { 0 };
        (cells <= Self::CELLS).then_some(cells | unit | filled)
    }

    fn shape(&self, at: usize) -> Shape {
        let word = self.cells[at];
        let cells = u32::from(word & Self::CELLS);
        let cells = pack_cells(cells, word & Self::UNIT != 0);
        Shape::of(cells, self.width, false, word & Self::FILLED != 0)
    }

    fn rows(&self, at: usize, laid: usize) -> u32 {
        rows_of_cells(self.shape(at), laid)
    }

    /// Each line whole, with the rows its cells tell at `laid`.
    fn lines(&self, laid: usize) -> Box<[HeldLine]> {
        let line = |at| {
            let shape = self.shape(at);
            let rows = rows_of_cells(shape, laid);
            HeldLine { shape, rows }
        };
        (0..self.cells.len()).map(line).collect()
    }
}

/// The rows a line takes at `width` as its cells alone tell: all it takes
/// but for what its units add where they leave a gap or are cut.
fn rows_of_cells(shape: Shape, width: usize) -> u32 {
    rows_at(LinePrefix::all(shape), &[], width)
}

pub(super) struct Held {
    body: HeldBody,
    pub(super) lines: HeldLines,
    pub(super) start: usize,
}

impl Held {
    /// The lines of `headers`, laid out at `laid`, and their body.
    pub(super) fn new(headers: &[LineHeader], laid: usize, packed: Arc<PackedBody>) -> Self {
        Self {
            body: HeldBody::Packed(packed),
            lines: HeldLines::new(headers, laid),
            start: 0,
        }
    }

    pub(super) fn body_released(&self) -> bool {
        matches!(self.body, HeldBody::Released)
    }

    pub(super) fn release_geometry(&mut self, max_cells: u32) -> bool {
        if !self.body_released() {
            return false;
        }
        if matches!(self.lines, HeldLines::Simple { .. }) {
            return true;
        }
        self.lines = HeldLines::Simple { max_cells };
        true
    }

    pub(super) fn simple_max_cells(&self) -> Option<u32> {
        match &self.lines {
            HeldLines::Lines(_) | HeldLines::Compact(_) => None,
            HeldLines::Simple { max_cells } => Some(*max_cells),
        }
    }

    #[cfg(test)]
    pub(super) fn lines_ptr(&self) -> Option<*const u8> {
        match &self.lines {
            HeldLines::Lines(lines) => Some(lines.as_ptr().cast::<u8>()),
            HeldLines::Compact(compact) => Some(compact.cells.as_ptr().cast::<u8>()),
            HeldLines::Simple { .. } => None,
        }
    }

    #[cfg(test)]
    pub(super) fn lines_len(&self) -> Option<usize> {
        match &self.lines {
            HeldLines::Lines(lines) => Some(lines.len()),
            HeldLines::Compact(compact) => Some(compact.cells.len()),
            HeldLines::Simple { .. } => None,
        }
    }

    pub(super) fn source(&self, reserve: Reserve) -> Result<Source<'_>, Need> {
        match &self.body {
            HeldBody::Packed(packed) => Ok(Source::Packed(&packed.bytes)),
            HeldBody::Released => Err(Need::full(reserve)),
        }
    }

    pub(super) fn release_body(&mut self) {
        self.body = HeldBody::Released;
    }

    fn offset(&self, index: usize) -> usize {
        index - self.start
    }

    pub(super) fn slice(&self, front: usize, end: usize) -> Self {
        Self {
            body: self.body.clone(),
            lines: self.lines.slice(self.offset(front)..self.offset(end)),
            start: front,
        }
    }

    pub(super) fn into_slice(self, front: usize, end: usize) -> Self {
        Self {
            lines: self.lines.slice(self.offset(front)..self.offset(end)),
            start: front,
            ..self
        }
    }

    pub(super) fn shape(&self, index: usize) -> Shape {
        self.lines.shape(self.offset(index))
    }

    pub(super) fn rows(&self, index: usize, laid: usize) -> u32 {
        self.lines.rows(self.offset(index), laid)
    }

    /// Lays the lines out at `width`, where those from `first` on take
    /// `rows`.
    pub(super) fn lay(&mut self, first: usize, width: usize, rows: &[u32]) {
        let from = self.offset(first);
        self.lines.lay(from, width, rows);
    }

    pub(super) fn unit(&self, index: usize) -> bool {
        self.lines.unit(self.offset(index))
    }

    pub(super) fn unit_count(&self, first: usize, last: usize) -> usize {
        self.lines.unit_count(self.offset(first)..self.offset(last))
    }

    pub(super) fn packed(&self) -> Option<&Arc<PackedBody>> {
        match &self.body {
            HeldBody::Packed(packed) => Some(packed),
            HeldBody::Released => None,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct HeldLine {
    pub(super) shape: Shape,
    pub(super) rows: u32,
}
