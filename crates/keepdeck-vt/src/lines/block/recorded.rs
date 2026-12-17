use std::sync::Arc;

use super::super::line::{LineHeader, Shape};
use super::super::pack::Packed;
use super::super::{Descriptor, Reserve};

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
        let arrival = if headers.iter().all(|header| header.arrival == 1) {
            Arrival::Ones
        } else {
            Arrival::Each(
                headers
                    .iter()
                    .map(|header| header.arrival)
                    .collect::<Vec<_>>()
                    .into_boxed_slice(),
            )
        };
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
    Each(Box<[u32]>),
}

impl Arrival {
    pub(super) fn get(&self, index: usize) -> u32 {
        match self {
            Self::Ones => 1,
            Self::Each(arrivals) => arrivals[index],
        }
    }
}

pub(super) struct Held {
    pub(super) packed: Arc<Packed>,
    pub(super) lines: Box<[HeldLine]>,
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
        Self { packed, lines }
    }

    pub(super) fn shape(&self, index: usize) -> Shape {
        self.lines[index].shape
    }

    pub(super) fn rows(&self, index: usize) -> u32 {
        self.lines[index].rows
    }
}

pub(super) struct HeldLine {
    pub(super) shape: Shape,
    pub(super) rows: u32,
}
