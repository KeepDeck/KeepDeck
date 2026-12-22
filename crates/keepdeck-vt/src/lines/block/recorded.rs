use std::ops::Range;
use std::sync::Arc;

use super::super::line::{LineHeader, Shape};
use super::super::pack::{Packed, Source};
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
    Packed(Arc<Packed>),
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
    Simple { max_cells: u32 },
}

impl HeldLines {
    fn shape(&self, at: usize) -> Shape {
        match self {
            Self::Lines(lines) => lines[at].shape,
            Self::Simple { .. } => unreachable!("simple geometry has no held shapes"),
        }
    }

    fn rows(&self, at: usize) -> u32 {
        match self {
            Self::Lines(lines) => lines[at].rows,
            Self::Simple { .. } => 1,
        }
    }

    fn set_rows(&mut self, at: usize, rows: u32) {
        match self {
            Self::Lines(lines) => lines[at].rows = rows,
            Self::Simple { .. } => {}
        }
    }

    fn unit(&self, at: usize) -> bool {
        match self {
            Self::Lines(lines) => lines[at].shape.has_unit(),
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
            Self::Simple { .. } => 0,
        }
    }
}

pub(super) struct Held {
    body: HeldBody,
    pub(super) lines: HeldLines,
    pub(super) start: usize,
}

impl Held {
    pub(super) fn new(headers: &[LineHeader], packed: Arc<Packed>) -> Self {
        let lines = headers
            .iter()
            .map(|header| HeldLine {
                shape: header.shape(),
                rows: header.rows,
            })
            .collect::<Vec<_>>()
            .into_boxed_slice();
        Self {
            body: HeldBody::Packed(packed),
            lines: HeldLines::Lines(lines),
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
            HeldLines::Lines(_) => None,
            HeldLines::Simple { max_cells } => Some(*max_cells),
        }
    }

    pub(super) fn lines_ptr(&self) -> Option<*const u8> {
        match &self.lines {
            HeldLines::Lines(lines) => Some(lines.as_ptr().cast::<u8>()),
            HeldLines::Simple { .. } => None,
        }
    }

    pub(super) fn lines_len(&self) -> Option<usize> {
        match &self.lines {
            HeldLines::Lines(lines) => Some(lines.len()),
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

    fn copy_lines(lines: &[HeldLine], from: usize, to: usize) -> Box<[HeldLine]> {
        lines[from..to]
            .iter()
            .map(|line| HeldLine {
                shape: line.shape,
                rows: line.rows,
            })
            .collect::<Vec<_>>()
            .into_boxed_slice()
    }

    pub(super) fn slice(&self, front: usize, end: usize) -> Self {
        match &self.lines {
            HeldLines::Lines(lines) => {
                let from = self.offset(front);
                let to = self.offset(end);
                Self {
                    body: self.body.clone(),
                    lines: HeldLines::Lines(Self::copy_lines(lines, from, to)),
                    start: front,
                }
            }
            HeldLines::Simple { max_cells } => Self {
                body: self.body.clone(),
                lines: HeldLines::Simple {
                    max_cells: *max_cells,
                },
                start: front,
            },
        }
    }

    pub(super) fn into_slice(mut self, front: usize, end: usize) -> Self {
        match &mut self.lines {
            HeldLines::Lines(lines) => {
                let from = front - self.start;
                let to = end - self.start;
                *lines = Self::copy_lines(lines, from, to);
                self.start = front;
                self
            }
            HeldLines::Simple { .. } => {
                self.start = front;
                self
            }
        }
    }

    pub(super) fn shape(&self, index: usize) -> Shape {
        self.lines.shape(self.offset(index))
    }

    pub(super) fn rows(&self, index: usize) -> u32 {
        self.lines.rows(self.offset(index))
    }

    pub(super) fn set_rows(&mut self, index: usize, rows: u32) {
        let at = self.offset(index);
        self.lines.set_rows(at, rows);
    }

    pub(super) fn unit(&self, index: usize) -> bool {
        self.lines.unit(self.offset(index))
    }

    pub(super) fn unit_count(&self, first: usize, last: usize) -> usize {
        self.lines.unit_count(self.offset(first)..self.offset(last))
    }

    pub(super) fn packed(&self) -> Option<&Arc<Packed>> {
        match &self.body {
            HeldBody::Packed(packed) => Some(packed),
            HeldBody::Released => None,
        }
    }
}

pub(super) struct HeldLine {
    pub(super) shape: Shape,
    pub(super) rows: u32,
}
