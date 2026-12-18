//! Packing the history: a closed block's body compressed with LZ4 (the block
//! format, its length first), on whatever thread the caller runs `pack` on,
//! and the small cache of unpacked bodies that scrolling, search and copy
//! read packed blocks through.
//!
//! A body never changes once its block closes, and a block's serial (`made`)
//! is never given to another, so a result that comes back late is right for
//! its block, or for no block at all.

use std::collections::BTreeMap;
use std::sync::Arc;

use super::block::{BlockView, Builder};
use super::line::Shape;

/// A closed block's body to pack, known by the block's serial. It is `Send`:
/// the caller hands it to another thread.
pub struct PackJob {
    pub(super) made: u64,
    pub(super) body: Arc<[u8]>,
}

/// A packed body, for the block it was made from.
pub struct Packed {
    pub(super) made: u64,
    pub(super) bytes: Box<[u8]>,
}

/// What one non-blocking attempt to take a block for packing did.
pub enum PackOutcome<R> {
    /// No closed block is eligible to be packed now.
    NoJob,
    /// The chosen candidate waits for the caller to free room; it is not
    /// out, and a later attempt offers the same candidate again.
    Waiting,
    /// The block was taken exactly once and tied to the caller's token.
    Issued { job: PackJob, token: R },
}

/// Packs a job's body. Pure; any thread may run it.
pub fn pack(job: &PackJob) -> Packed {
    Packed {
        made: job.made,
        bytes: lz4_flex::block::compress_prepend_size(&job.body).into_boxed_slice(),
    }
}

#[cfg(test)]
mod counters {
    use std::cell::Cell;

    thread_local! {
        static UNPACKS: Cell<usize> = const { Cell::new(0) };
    }

    pub(super) fn enter_unpack() {
        UNPACKS.with(|count| count.set(count.get() + 1));
    }

    pub(super) fn unpack_count() -> usize {
        UNPACKS.with(|count| count.get())
    }
}

/// A packed body, unpacked.
pub(super) fn unpack(bytes: &[u8]) -> Box<[u8]> {
    #[cfg(test)]
    counters::enter_unpack();
    lz4_flex::block::decompress_size_prepended(bytes)
        .expect("a packed body is one the store packed")
        .into_boxed_slice()
}

#[cfg(test)]
pub(super) fn unpack_count() -> usize {
    counters::unpack_count()
}

/// A borrowed block body to read through the cache.
pub(super) enum Source<'a> {
    Builder(&'a Builder),
    Closed(&'a [u8]),
    Packed(&'a [u8]),
}

/// A block's bytes as a read takes them: in place — the open block's
/// builder, a closed body, a body the cache holds — or unpacked for this read
/// alone.
pub(super) enum Unpacked<'a> {
    Builder(&'a Builder),
    Bytes(&'a [u8]),
    Owned(Box<[u8]>),
}

impl Unpacked<'_> {
    pub(super) fn view(&self) -> BlockView<'_> {
        match self {
            Unpacked::Builder(builder) => builder.view(),
            Unpacked::Bytes(bytes) => BlockView::of(bytes),
            Unpacked::Owned(bytes) => BlockView::of(bytes),
        }
    }
}

/// How many unpacked bodies the cache keeps.
const CACHED: usize = 4;

/// The unpacked bodies of the packed blocks read last, by their blocks'
/// serials, the least recently used first.
struct Protected {
    made: u64,
    shapes: Box<[Shape]>,
}

#[derive(Default)]
pub(super) struct Cache {
    bodies: Vec<(u64, Box<[u8]>)>,
    protected: Option<Protected>,
    geometry: BTreeMap<u64, Box<[Shape]>>,
}

impl Cache {
    fn position(&self, made: u64) -> Option<usize> {
        self.bodies.iter().position(|(at, _)| *at == made)
    }

    /// The installed body for block `made`, or `None` on a miss.
    pub(super) fn get(&self, made: u64) -> Option<&[u8]> {
        self.position(made).map(|at| &*self.bodies[at].1)
    }

    fn evict_unprotected(&mut self) {
        if self.bodies.len() < CACHED {
            return;
        }
        let protected = self.protected.as_ref().map(|protected| protected.made);
        let at = self
            .bodies
            .iter()
            .position(|(made, _)| protected != Some(*made))
            .expect("one of four bodies is unprotected");
        self.bodies.remove(at);
    }

    /// Block `made`'s bytes for a read that cannot fill the cache: a packed
    /// body the cache does not hold is unpacked for this read.
    pub(super) fn peek<'a>(&'a self, made: u64, source: Source<'a>) -> Unpacked<'a> {
        match source {
            Source::Builder(builder) => Unpacked::Builder(builder),
            Source::Closed(bytes) => Unpacked::Bytes(bytes),
            Source::Packed(bytes) => match self.get(made) {
                Some(bytes) => Unpacked::Bytes(bytes),
                None => Unpacked::Owned(unpack(bytes)),
            },
        }
    }

    /// Mark block `made`'s body most recently used, if it is cached.
    pub(super) fn touch(&mut self, made: u64) -> bool {
        let Some(at) = self.position(made) else {
            return false;
        };
        if at + 1 != self.bodies.len() {
            let entry = self.bodies.remove(at);
            self.bodies.push(entry);
        }
        true
    }

    /// Block `made`'s bytes, a packed body read through the cache: unpacked
    /// into it when it is not there, the least recently used unprotected
    /// body leaving past four.
    pub(super) fn take<'a>(&'a mut self, made: u64, source: Source<'a>) -> Unpacked<'a> {
        let Source::Packed(bytes) = source else {
            return self.peek(made, source);
        };
        if !self.touch(made) {
            self.admit(made, unpack(bytes));
        }
        let (_, bytes) = self.bodies.last().expect("the body just cached");
        Unpacked::Bytes(bytes)
    }

    /// Keeps an ordinary body for block `made` without unpacking or copying;
    /// the least recently used unprotected body leaves past four.
    pub(super) fn admit(&mut self, made: u64, body: Box<[u8]>) {
        self.bodies.retain(|(at, _)| *at != made);
        self.evict_unprotected();
        self.bodies.push((made, body));
    }

    /// Verified shapes for block `made`, from the protected body-shape pair
    /// when it is that record or from geometry installed without a body.
    pub(super) fn shapes(&self, made: u64) -> Option<&[Shape]> {
        if let Some(protected) = &self.protected {
            if protected.made == made {
                return Some(&protected.shapes);
            }
        }
        self.geometry.get(&made).map(|shapes| shapes.as_ref())
    }

    /// Keeps verified geometry shapes for block `made` without touching any
    /// cached body or the protected body-shape pair.
    pub(super) fn keep_shapes(&mut self, made: u64, shapes: Box<[Shape]>) {
        if self
            .protected
            .as_ref()
            .is_some_and(|protected| protected.made == made)
        {
            return;
        }
        self.geometry.insert(made, shapes);
    }

    /// The protected body and its shapes for `made`, only together while
    /// `made` is still the protected key and its body is cached.
    pub(super) fn resident(&self, made: u64) -> Option<(&[u8], &[Shape])> {
        let protected = self.protected.as_ref()?;
        if protected.made != made {
            return None;
        }
        let bytes = self.get(made)?;
        Some((bytes, &protected.shapes))
    }

    /// Keeps one verified body and its shapes for block `made`, replacing the
    /// previously protected record, without unpacking or copying the body;
    /// all bodies share the four-body limit and the least recently used
    /// unprotected leaves.
    pub(super) fn protect(&mut self, made: u64, body: Box<[u8]>, shapes: Box<[Shape]>) {
        self.bodies.retain(|(at, _)| *at != made);
        self.geometry.remove(&made);
        self.protected = Some(Protected { made, shapes });
        self.evict_unprotected();
        self.bodies.push((made, body));
    }

    /// Block `made` left the store: its body and protected pair leave the cache.
    pub(super) fn forget(&mut self, made: u64) {
        self.bodies.retain(|(at, _)| *at != made);
        self.geometry.remove(&made);
        if self
            .protected
            .as_ref()
            .is_some_and(|protected| protected.made == made)
        {
            self.protected = None;
        }
    }
}

#[cfg(test)]
mod tests;
