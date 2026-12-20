//! Packing the history: a closed block's body compressed with LZ4 (the block
//! format, its length first), on whatever thread the caller runs `pack` on,
//! and the small cache of unpacked bodies that scrolling, search and copy
//! read packed blocks through. A body read from disk is kept there with its
//! verified shapes: it can be read for as long as it stays, whichever record
//! is read after it.
//!
//! A body never changes once its block closes, and a block's serial (`made`)
//! is never given to another, so a result that comes back late is right for
//! its block, or for no block at all.

use std::cell::Cell;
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

/// How many bytes a packed body unpacks to.
fn unpacked_len(bytes: &[u8]) -> usize {
    let (len, _) = lz4_flex::block::uncompressed_size(bytes)
        .expect("a packed body is one the store packed");
    len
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

impl<'a> Source<'a> {
    /// The body read with no cache: a packed one is unpacked for this read.
    pub(super) fn read(self) -> Unpacked<'a> {
        match self {
            Source::Builder(builder) => Unpacked::Builder(builder),
            Source::Closed(bytes) => Unpacked::Bytes(bytes),
            Source::Packed(bytes) => Unpacked::Owned(unpack(bytes)),
        }
    }

    /// The bytes in memory while it is read so: the body's, and those a
    /// packed one is unpacked to.
    pub(super) fn read_len(&self) -> usize {
        match self {
            Source::Builder(builder) => builder.body_len(),
            Source::Closed(bytes) => bytes.len(),
            Source::Packed(bytes) => bytes.len() + unpacked_len(bytes),
        }
    }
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
/// How many bodyless geometry entries the cache keeps.
const GEOMETRY_CACHED: usize = 4;

/// One body the cache keeps for its block.
struct Body {
    made: u64,
    bytes: Box<[u8]>,
    /// Its verified shapes, when it was read from disk; a body unpacked from
    /// memory has none here.
    shapes: Option<Box<[Shape]>>,
}

/// One verified geometry entry kept without a body, by its block serial and
/// ordered by last use. A freshly installed entry is protected from LRU
/// eviction until its first `shapes` hit or until the entry leaves the
/// cache: only another fresh one takes its place.
struct GeometryEntry {
    made: u64,
    shapes: Box<[Shape]>,
    used: Cell<u64>,
    fresh: Cell<bool>,
}

/// The unpacked bodies of the blocks read last, by their blocks' serials,
/// and the shapes read without one.
pub(super) struct Cache {
    /// The least recently used first.
    bodies: Vec<Body>,
    /// The block whose body came from disk last: its body, always here with
    /// its shapes, does not leave for another.
    protected: Option<u64>,
    geometry: Vec<GeometryEntry>,
    clock: Cell<u64>,
}

impl Default for Cache {
    fn default() -> Self {
        Self {
            bodies: Vec::new(),
            protected: None,
            geometry: Vec::new(),
            clock: Cell::new(0),
        }
    }
}

impl Cache {
    fn position(&self, made: u64) -> Option<usize> {
        self.bodies.iter().position(|body| body.made == made)
    }

    /// The installed body for block `made`, or `None` on a miss.
    pub(super) fn get(&self, made: u64) -> Option<&[u8]> {
        self.position(made).map(|at| &*self.bodies[at].bytes)
    }

    /// Makes room for one body: the least recently used unprotected one
    /// leaves past four, its shapes staying as long as no fresh ones have to
    /// leave for them.
    fn evict_unprotected(&mut self) {
        if self.bodies.len() < CACHED {
            return;
        }
        let at = self
            .bodies
            .iter()
            .position(|body| self.protected != Some(body.made))
            .expect("one of four bodies is unprotected");
        let Body { made, shapes, .. } = self.bodies.remove(at);
        if let Some(shapes) = shapes {
            self.insert_geometry(made, shapes, false);
        }
    }

    /// Block `made`'s bytes for a read that cannot fill the cache: a packed
    /// body the cache does not hold is unpacked for this read.
    pub(super) fn peek<'a>(&'a self, made: u64, source: Source<'a>) -> Unpacked<'a> {
        let cached = match source {
            Source::Packed(_) => self.get(made),
            _ => None,
        };
        match cached {
            Some(bytes) => Unpacked::Bytes(bytes),
            None => source.read(),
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
        let body = self.bodies.last().expect("the body just cached");
        Unpacked::Bytes(&body.bytes)
    }

    /// Keeps an ordinary body for block `made` without unpacking or copying;
    /// the least recently used unprotected body leaves past four. Shapes
    /// cached with a body of the block stay with it.
    pub(super) fn admit(&mut self, made: u64, bytes: Box<[u8]>) {
        let had = self.position(made).map(|at| self.bodies.remove(at));
        self.evict_unprotected();
        self.bodies.push(Body {
            made,
            bytes,
            shapes: had.and_then(|body| body.shapes),
        });
    }

    fn tick(&self) -> u64 {
        let next = self.clock.get().wrapping_add(1);
        self.clock.set(next);
        next
    }

    fn remove_geometry(&mut self, made: u64) {
        self.geometry.retain(|entry| entry.made != made);
    }

    /// Keeps `shapes` without a body, the least recently used entry leaving
    /// past four, a fresh one last. Those not `fresh` are dropped when only
    /// fresh ones could leave for them.
    fn insert_geometry(&mut self, made: u64, shapes: Box<[Shape]>, fresh: bool) {
        self.remove_geometry(made);
        while self.geometry.len() >= GEOMETRY_CACHED {
            let (victim, awaited) = self
                .geometry
                .iter()
                .enumerate()
                .min_by_key(|(_, entry)| (entry.fresh.get(), entry.used.get()))
                .map(|(at, entry)| (at, entry.fresh.get()))
                .expect("a full geometry cache has an eviction victim");
            if awaited && !fresh {
                return;
            }
            self.geometry.remove(victim);
        }
        let used = self.tick();
        self.geometry.push(GeometryEntry {
            made,
            shapes,
            used: Cell::new(used),
            fresh: Cell::new(fresh),
        });
    }

    /// The shapes kept with block `made`'s body.
    fn body_shapes(&self, made: u64) -> Option<&[Shape]> {
        self.bodies[self.position(made)?].shapes.as_deref()
    }

    /// Verified shapes for block `made`, from its body when they came with
    /// it or from the bounded geometry cache.
    pub(super) fn shapes(&self, made: u64) -> Option<&[Shape]> {
        if let Some(shapes) = self.body_shapes(made) {
            return Some(shapes);
        }
        let entry = self.geometry.iter().find(|entry| entry.made == made)?;
        entry.fresh.set(false);
        entry.used.set(self.tick());
        Some(entry.shapes.as_ref())
    }

    /// The same shapes without counting as a use: a fresh entry stays
    /// protected for the read that asked for it.
    pub(super) fn peek_shapes(&self, made: u64) -> Option<&[Shape]> {
        self.body_shapes(made).or_else(|| {
            self.geometry
                .iter()
                .find(|entry| entry.made == made)
                .map(|entry| entry.shapes.as_ref())
        })
    }

    /// Keeps verified geometry shapes for block `made` without touching any
    /// cached body; a body that has its shapes needs no others. A replacement
    /// clears the old entry's freshness before the new entry is protected.
    pub(super) fn keep_shapes(&mut self, made: u64, shapes: Box<[Shape]>) {
        self.remove_geometry(made);
        if self.body_shapes(made).is_some() {
            return;
        }
        self.insert_geometry(made, shapes, true);
    }

    /// The cached body for `made` and its shapes, only together: none for a
    /// body unpacked from memory.
    pub(super) fn resident(&self, made: u64) -> Option<(&[u8], &[Shape])> {
        let body = &self.bodies[self.position(made)?];
        Some((&body.bytes, body.shapes.as_deref()?))
    }

    /// Keeps one verified body and its shapes for block `made`, without
    /// unpacking or copying the body, and protects it in place of the one
    /// before. That one becomes the most recently used of the others, as a
    /// frame may still be reading it; all bodies share the four-body limit
    /// and the least recently used unprotected leaves.
    pub(super) fn protect(&mut self, made: u64, bytes: Box<[u8]>, shapes: Box<[Shape]>) {
        self.forget(made);
        if let Some(previous) = self.protected.replace(made) {
            self.touch(previous);
        }
        self.evict_unprotected();
        self.bodies.push(Body {
            made,
            bytes,
            shapes: Some(shapes),
        });
    }

    /// Block `made` left the store: its body, its shapes and their
    /// protection leave the cache.
    pub(super) fn forget(&mut self, made: u64) {
        self.bodies.retain(|body| body.made != made);
        self.remove_geometry(made);
        if self.protected == Some(made) {
            self.protected = None;
        }
    }
}

#[cfg(test)]
mod tests;
