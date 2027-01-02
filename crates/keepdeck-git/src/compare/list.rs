//! Changed files with the place of each record. Any of them is read by its
//! number, without those before it.
use super::{each, parent_raw, range::Error, raw, record, room::Held, Change, ReadError, COPIES};
use crate::{checkout::Checkout, head::is_commit_sha};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{self, Write};
use std::os::unix::fs::FileExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

const PLACE: usize = size_of::<u32>();
/// Bytes of the changes that are read from a file at once.
const BATCH: usize = 16 * 1024;

#[derive(Clone, Copy, Debug)]
enum Format {
    Pair { width: usize },
    Status,
}

pub struct LocalChange {
    pub path: Vec<u8>,
    pub staged: char,
    pub unstaged: char,
}

/// A borrowed status projection, measured before reserving space for a copy.
pub struct StatusListing<I> {
    rows: I,
    key: [u8; 32],
    size: usize,
}

impl<'a, I: Iterator<Item = (&'a [u8], char, char)> + Clone> StatusListing<I> {
    pub fn measure(version: &str, rows: I, stop: &dyn Fn() -> bool) -> Result<Self, Error> {
        // The checkout version still guards the cursor. Include the exact
        // ordered projection as well so a version is never the sole list key.
        let mut hash = Sha256::new();
        hash.update((version.len() as u64).to_le_bytes());
        hash.update(version.as_bytes());
        let mut size = PLACE;
        for (path, staged, unstaged) in rows.clone() {
            if stop() {
                return Err(Error::Stale);
            }
            if !staged.is_ascii() || !unstaged.is_ascii() {
                return Err(Error::Unavailable);
            }
            size += path.len() + 2 + PLACE;
            hash.update((path.len() as u64).to_le_bytes());
            hash.update([staged as u8, unstaged as u8]);
            hash.update(path);
        }
        Ok(Self {
            rows,
            key: hash.finalize().into(),
            size,
        })
    }

    pub fn key(&self) -> [u8; 32] {
        self.key
    }

    pub(super) fn size(&self) -> usize {
        self.size
    }

    pub(super) fn pack(self, stop: &dyn Fn() -> bool) -> Result<Listing, Error> {
        Listing::status(self.rows, stop)
    }
}

/// What Git answered, before it is known where that is kept.
pub struct Listing {
    bytes: Vec<u8>,
    /// Where each change starts, and where the last one ends.
    places: Vec<u32>,
    format: Format,
}

impl Listing {
    /// Two commits recorded earlier. No branch has to lead to them any more,
    /// so the caller answers for where the IDs came from.
    pub fn between(
        checkout: &Checkout,
        base: &str,
        target: &str,
        cancel: &AtomicBool,
    ) -> Result<Self, Error> {
        if !is_commit_sha(base) || !is_commit_sha(target) {
            return Err(Error::Unsupported);
        }
        let bytes = raw(checkout.selected(), base, target, COPIES, cancel)?;
        Ok(Self::new(bytes, target.len(), cancel)?)
    }

    /// A commit against one of its parents, or a root commit as a whole.
    pub fn commit(
        checkout: &Checkout,
        commit: &str,
        parent: Option<&str>,
        cancel: &AtomicBool,
    ) -> Result<Self, Error> {
        let (_, _, bytes) = parent_raw(checkout.selected(), commit, parent, cancel)?;
        Ok(Self::new(bytes, commit.len(), cancel)?)
    }

    /// The ordered projection of a local status observation. Names and the
    /// two ASCII porcelain codes are all a list page needs.
    fn status<'a>(
        rows: impl IntoIterator<Item = (&'a [u8], char, char)>,
        stop: &dyn Fn() -> bool,
    ) -> Result<Self, Error> {
        let rows = rows.into_iter();
        let mut places = Vec::with_capacity(rows.size_hint().0 + 1);
        let mut bytes = Vec::new();
        for (path, staged, unstaged) in rows {
            if stop() {
                return Err(Error::Stale);
            }
            if !staged.is_ascii() || !unstaged.is_ascii() {
                return Err(Error::Unavailable);
            }
            places.push(u32::try_from(bytes.len()).map_err(|_| Error::TooLarge)?);
            bytes.extend_from_slice(&[staged as u8, unstaged as u8]);
            bytes.extend_from_slice(path);
        }
        places.push(u32::try_from(bytes.len()).map_err(|_| Error::TooLarge)?);
        Ok(Self {
            bytes,
            places,
            format: Format::Status,
        })
    }

    /// Every change is checked here, so none is found malformed later.
    pub(super) fn new(
        bytes: Vec<u8>,
        width: usize,
        cancel: &AtomicBool,
    ) -> Result<Self, ReadError> {
        let end = u32::try_from(bytes.len()).map_err(|_| ReadError::TooLarge)?;
        let mut places = Vec::new();
        each(&bytes, width, cancel, |at, _| places.push(at as u32))?;
        places.push(end);
        Ok(Self {
            bytes,
            places,
            format: Format::Pair { width },
        })
    }

    /// The bytes that it takes once it is kept. What its buffers have to
    /// spare goes back before that.
    pub(super) fn size(&self) -> usize {
        self.bytes.len() + self.places.len() * PLACE
    }

    pub(super) fn in_memory(self, held: Held) -> List {
        let (len, end) = (self.places.len() - 1, self.bytes.len());
        let body = Body::Memory {
            bytes: self.bytes.into(),
            places: self.places.into(),
        };
        List::new(body, len, end, self.format, vec![held])
    }

    /// The file has no name, so it is gone with its last reader, or with the
    /// process. Only names, modes and object IDs are written to it.
    pub(super) fn in_file(&self, dir: &Path, held: Vec<Held>) -> io::Result<List> {
        let mut file = tempfile::tempfile_in(dir)?;
        file.write_all(&self.bytes)?;
        let places: Vec<u8> = self.places.iter().flat_map(|at| at.to_le_bytes()).collect();
        file.write_all(&places)?;
        let (len, end) = (self.places.len() - 1, self.bytes.len());
        Ok(List::new(Body::File(file), len, end, self.format, held))
    }
}

#[derive(Debug)]
pub(super) enum Body {
    Memory {
        bytes: Box<[u8]>,
        places: Box<[u32]>,
    },
    /// The same bytes, then the places.
    File(File),
}

#[derive(Debug)]
pub struct List {
    pub(super) body: Body,
    len: usize,
    end: usize,
    format: Format,
    broken: AtomicBool,
    _held: Vec<Held>,
}

impl List {
    fn new(body: Body, len: usize, end: usize, format: Format, held: Vec<Held>) -> Self {
        Self {
            body,
            len,
            end,
            format,
            broken: AtomicBool::new(false),
            _held: held,
        }
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The change with this number. None past the last one.
    pub fn get(&self, index: usize) -> Result<Option<Change>, Error> {
        self.rows(index, 1).next().transpose()
    }

    /// At most `count` changes from this number on. They are read as they are
    /// asked for, so one that stops early leaves the rest where it is.
    pub fn rows(
        &self,
        from: usize,
        count: usize,
    ) -> impl Iterator<Item = Result<Change, Error>> + '_ {
        self.rows_with(from, count, whole)
    }

    pub fn local_rows(
        &self,
        from: usize,
        count: usize,
    ) -> impl Iterator<Item = Result<LocalChange, Error>> + '_ {
        self.rows_with(from, count, status)
    }

    fn rows_with<T>(&self, from: usize, count: usize, decode: Decode<T>) -> Rows<'_, T> {
        Rows {
            list: self,
            decode,
            next: from,
            end: self.len.min(from.saturating_add(count)),
            first: from,
            places: Vec::new(),
            at: 0,
            bytes: Vec::new(),
        }
    }

    /// Where the changes from `first` to `last` start, and the last one ends.
    fn places(&self, file: &File, first: usize, last: usize) -> io::Result<Vec<u32>> {
        let mut bytes = vec![0; (last - first + 1) * PLACE];
        read(file, &mut bytes, self.end + first * PLACE)?;
        let (places, _) = bytes.as_chunks::<PLACE>();
        let places: Vec<u32> = places.iter().map(|at| u32::from_le_bytes(*at)).collect();
        let sorted = places.windows(2).all(|pair| pair[0] < pair[1]);
        if !sorted || places.last().is_none_or(|last| *last as usize > self.end) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(places)
    }

    /// A read of it has failed. It is not made again behind the reader's back.
    pub(super) fn is_broken(&self) -> bool {
        self.broken.load(Ordering::Acquire)
    }

    /// The bytes it takes where it is kept.
    pub(super) fn size(&self) -> usize {
        self.end + (self.len + 1) * PLACE
    }

    pub(super) fn is_file(&self) -> bool {
        matches!(self.body, Body::File(_))
    }
}

/// Changes in their order. From a file it takes the places of all of them in
/// one read, and the changes themselves in batches.
type Decode<T> = fn(&[u8], Format) -> io::Result<T>;

struct Rows<'a, T> {
    list: &'a List,
    decode: Decode<T>,
    next: usize,
    end: usize,
    /// The number of the change that `places` starts with.
    first: usize,
    places: Vec<u32>,
    /// Where in the file `bytes` are from.
    at: usize,
    bytes: Vec<u8>,
}

impl<T> Rows<'_, T> {
    fn read(&mut self) -> io::Result<T> {
        let (decode, format) = (self.decode, self.list.format);
        let file = match &self.list.body {
            Body::Memory { bytes, places } => {
                let [start, end] = [0, 1].map(|n| places[self.next + n] as usize);
                return decode(&bytes[start..end], format);
            }
            Body::File(file) => file,
        };
        if self.places.is_empty() {
            self.places = self.list.places(file, self.next, self.end)?;
        }
        let places = &self.places[self.next - self.first..];
        let [start, end] = [0, 1].map(|n| places[n] as usize);
        if end > self.at + self.bytes.len() {
            // As many whole changes as a batch holds, or a single longer one.
            let fits = places.partition_point(|place| *place as usize <= start + BATCH);
            let until = end.max(places[fits - 1] as usize);
            self.bytes.resize(until - start, 0);
            read(file, &mut self.bytes, start)?;
            self.at = start;
        }
        decode(&self.bytes[start - self.at..end - self.at], format)
    }
}

impl<T> Iterator for Rows<'_, T> {
    type Item = Result<T, Error>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.next >= self.end {
            return None;
        }
        let change = self.read();
        self.next += 1;
        if change.is_err() {
            self.list.broken.store(true, Ordering::Release);
            self.next = self.end;
        }
        Some(change.map_err(|_| Error::Unavailable))
    }
}

fn read(file: &File, into: &mut [u8], at: usize) -> io::Result<()> {
    file.read_exact_at(into, at as u64)
}

/// One change that takes up all of `bytes`.
fn whole(bytes: &[u8], format: Format) -> io::Result<Change> {
    let Format::Pair { width } = format else {
        return Err(io::ErrorKind::InvalidData.into());
    };
    match record(bytes, width) {
        Ok((change, len)) if len == bytes.len() => Ok(change),
        _ => Err(io::ErrorKind::InvalidData.into()),
    }
}

fn status(bytes: &[u8], format: Format) -> io::Result<LocalChange> {
    let (Format::Status, [staged, unstaged, path @ ..]) = (format, bytes) else {
        return Err(io::ErrorKind::InvalidData.into());
    };
    Ok(LocalChange {
        path: path.to_vec(),
        staged: char::from(*staged),
        unstaged: char::from(*unstaged),
    })
}
