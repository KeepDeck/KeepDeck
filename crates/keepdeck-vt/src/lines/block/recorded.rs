use std::sync::Arc;

use super::super::line::{LineHeader, Shape};
use super::super::pack::{Cache, Packed, Source, Unpacked};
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

pub(super) struct Held {
    body: HeldBody,
    pub(super) lines: Box<[HeldLine]>,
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
            lines,
            start: 0,
        }
    }

    pub(super) fn source(&self, reserve: Reserve) -> Result<Source<'_>, Need> {
        match &self.body {
            HeldBody::Packed(packed) => Ok(Source::Packed(&packed.bytes)),
            HeldBody::Released => Err(Need { reserve }),
        }
    }

    #[cfg(test)]
    pub(super) fn packed(&self) -> Option<&Arc<Packed>> {
        match &self.body {
            HeldBody::Packed(packed) => Some(packed),
            HeldBody::Released => None,
        }
    }

    pub(super) fn release_body(&mut self) {
        self.body = HeldBody::Released;
    }

    fn offset(&self, index: usize) -> usize {
        index - self.start
    }

    fn copy_lines(&self, from: usize, to: usize) -> Box<[HeldLine]> {
        self.lines[from..to]
            .iter()
            .map(|line| HeldLine {
                shape: line.shape,
                rows: line.rows,
            })
            .collect::<Vec<_>>()
            .into_boxed_slice()
    }

    pub(super) fn slice(&self, front: usize, end: usize) -> Self {
        let lines = self.copy_lines(self.offset(front), self.offset(end));
        Self {
            body: self.body.clone(),
            lines,
            start: front,
        }
    }

    pub(super) fn into_slice(mut self, front: usize, end: usize) -> Self {
        let from = self.offset(front);
        let to = self.offset(end);
        self.lines = self.copy_lines(from, to);
        self.start = front;
        self
    }

    pub(super) fn shape(&self, index: usize) -> Shape {
        self.lines[self.offset(index)].shape
    }

    pub(super) fn rows(&self, index: usize) -> u32 {
        self.lines[self.offset(index)].rows
    }

    pub(super) fn set_rows(&mut self, index: usize, rows: u32) {
        self.lines[self.offset(index)].rows = rows;
    }

    pub(super) fn has_units(&self, front: usize, end: usize) -> bool {
        self.lines[self.offset(front)..self.offset(end)]
            .iter()
            .any(|line| line.shape.has_unit())
    }

    pub(super) fn recount(
        &mut self,
        made: u64,
        reserve: Reserve,
        first: usize,
        last: usize,
        width: usize,
        cache: &mut Cache,
        units: bool,
    ) -> Result<u64, Need> {
        let start = self.offset(first);
        let end = self.offset(last);
        let Self { body, lines, .. } = self;
        let bytes = if units {
            match body {
                HeldBody::Packed(packed) => Some(cache.take(made, Source::Packed(&packed.bytes))),
                HeldBody::Released => Some(Unpacked::Bytes(
                    cache.get(made).ok_or(Need { reserve })?,
                )),
            }
        } else {
            None
        };
        let view = bytes.as_ref().map(Unpacked::view);
        Ok(super::recount_lines(
            lines[start..end]
                .iter_mut()
                .map(|line| (line.shape, &mut line.rows)),
            first,
            width,
            view.as_ref(),
        ))
    }
}

pub(super) struct HeldLine {
    pub(super) shape: Shape,
    pub(super) rows: u32,
}
