//! Reading a record where it lies in a file: the common preparation of its
//! first two sections for a full read and a geometry-only read. A record's
//! own file holds that record and nothing else.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

use keepdeck_vt::record::{self, GeometryDone, ReadDone};
use keepdeck_vt::ReadJob;

use super::{checked_record_len, Error, SpillFile};

/// Where a record lies in its file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Address {
    pub(super) offset: u64,
    /// The length of the record, all its sections together.
    pub(super) len: u64,
}

/// A file opened to read a record of, and its length then.
pub(super) struct Source {
    file: File,
    len: u64,
}

impl Source {
    pub(super) fn open(path: &Path) -> io::Result<Self> {
        let file = File::open(path)?;
        let len = file.metadata()?.len();
        Ok(Self { file, len })
    }
}

struct Prepared {
    file: File,
    prefix: [u8; record::PREFIX_LEN],
    geometry: Vec<u8>,
    body_len: usize,
}

/// Reads the first two sections of `job`'s record at `at`. Nothing is read
/// before `at` is known to be as long as the record and to lie within the
/// file; what lies around it is not read at all.
fn prepare(
    source: Source,
    at: Address,
    geometry_len: usize,
    job: ReadJob,
) -> Result<Prepared, Error> {
    let descriptor = job.descriptor();
    let record_len = checked_record_len(&descriptor, geometry_len)?;
    let within = at.offset.checked_add(at.len).is_some_and(|end| end <= source.len);
    if at.len != record_len || !within {
        return Err(Error::Record(record::Error::Size));
    }
    let body_len = usize::try_from(descriptor.packed_len)
        .expect("the checked record length has a body length");
    let mut file = source.file;
    file.seek(SeekFrom::Start(at.offset))?;
    let mut prefix = [0u8; record::PREFIX_LEN];
    file.read_exact(&mut prefix)?;
    let mut geometry = vec![0u8; geometry_len];
    file.read_exact(&mut geometry)?;
    Ok(Prepared {
        file,
        prefix,
        geometry,
        body_len,
    })
}

/// Reads `job`'s whole record at `at` and verifies every section through
/// `record::load` without decoding the prefix or geometry a second time
/// before it.
pub(super) fn full_at(
    source: Source,
    at: Address,
    geometry_len: usize,
    job: ReadJob,
) -> Result<ReadDone, Error> {
    let mut prepared = prepare(source, at, geometry_len, job)?;
    let mut body = vec![0u8; prepared.body_len];
    prepared.file.read_exact(&mut body)?;
    Ok(record::load(
        job,
        &prepared.prefix,
        &prepared.geometry,
        &body,
    )?)
}

/// Reads only the verified prefix and geometry of `job`'s record at `at`; the
/// body is neither read nor unpacked nor considered verified.
pub(super) fn geometry_at(
    source: Source,
    at: Address,
    geometry_len: usize,
    job: ReadJob,
) -> Result<GeometryDone, Error> {
    let prepared = prepare(source, at, geometry_len, job)?;
    Ok(record::load_geometry(
        job,
        &prepared.prefix,
        &prepared.geometry,
    )?)
}

/// The file of `spill`'s record opened for `job`, and the record in it: the
/// whole file, which is refused at any other length, unless it is a segment.
fn locate(spill: &SpillFile, job: ReadJob) -> Result<(Source, Address), Error> {
    spill.check_job(job)?;
    let source = Source::open(&spill.path)?;
    #[cfg(feature = "bench-window")]
    if let Some(at) = spill.at {
        return Ok((source, at));
    }
    let len = spill.descriptor.record_len;
    if source.len != len {
        return Err(Error::Record(record::Error::Size));
    }
    Ok((source, Address { offset: 0, len }))
}

/// [`full_at`] of a registered record, wherever it lies.
pub(super) fn full(spill: &SpillFile, job: ReadJob) -> Result<ReadDone, Error> {
    let (source, at) = locate(spill, job)?;
    full_at(source, at, spill.geometry_len, job)
}

/// [`geometry_at`] of a registered record, wherever it lies.
pub(super) fn geometry(spill: &SpillFile, job: ReadJob) -> Result<GeometryDone, Error> {
    let (source, at) = locate(spill, job)?;
    geometry_at(source, at, spill.geometry_len, job)
}
