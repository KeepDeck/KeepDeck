//! Opening a registered record and reading its first two sections: the common
//! preparation for a full read and a geometry-only read.

use std::fs::File;
use std::io::Read;

use keepdeck_vt::record::{self, Geometry, ReadDone};
use keepdeck_vt::ReadJob;

use super::{checked_record_len, Error, SpillFile};

struct Prepared {
    file: File,
    prefix: [u8; record::PREFIX_LEN],
    geometry: Vec<u8>,
    body_len: usize,
}

fn prepare(spill: &SpillFile, job: ReadJob) -> Result<Prepared, Error> {
    spill.check_job(job)?;
    let mut file = File::open(&spill.path)?;
    let size = file.metadata()?.len();
    if size != spill.descriptor.record_len {
        return Err(Error::Record(record::Error::Size));
    }
    checked_record_len(&spill.descriptor, spill.geometry_len)?;
    let body_len = usize::try_from(spill.descriptor.packed_len)
        .expect("the checked record length has a body length");
    let mut prefix = [0u8; record::PREFIX_LEN];
    file.read_exact(&mut prefix)?;
    let mut geometry = vec![0u8; spill.geometry_len];
    file.read_exact(&mut geometry)?;
    Ok(Prepared {
        file,
        prefix,
        geometry,
        body_len,
    })
}

/// Reads the whole record and verifies every section through `record::load`
/// without decoding the prefix or geometry a second time before it.
pub(super) fn full(spill: &SpillFile, job: ReadJob) -> Result<ReadDone, Error> {
    let mut prepared = prepare(spill, job)?;
    let mut body = vec![0u8; prepared.body_len];
    prepared.file.read_exact(&mut body)?;
    Ok(record::load(
        job,
        &prepared.prefix,
        &prepared.geometry,
        &body,
    )?)
}

/// Reads only the verified prefix and geometry; the body is neither read nor
/// unpacked nor considered verified.
pub(super) fn geometry(spill: &SpillFile, job: ReadJob) -> Result<Geometry, Error> {
    let prepared = prepare(spill, job)?;
    let prefix = record::read_prefix(&prepared.prefix, &job.descriptor())?;
    Ok(record::read_geometry(&prepared.geometry, &prefix)?)
}
