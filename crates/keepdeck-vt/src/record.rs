use crate::lines::{
    ReadJob, Receipt, Refusal, Reserve, SpillJob, BLOCK_LINES, ENDS_LINE_LEN, HEAD,
};

pub const PREFIX_LEN: usize = 48;
pub const MAGIC: [u8; 4] = *b"KDH1";
pub const VERSION: u16 = 1;
const RESERVED: u16 = 0;
pub const MAX_LINES: u16 = BLOCK_LINES as u16;
pub const GEOMETRY_LINE_LEN: u16 = 12;
pub const MAX_RAW_LEN: u32 = 64 * 1024 * 1024;
pub const LZ4_SIZE_LEN: u32 = 4;
pub use crate::lines::WIDE_BIT;

const PREFIX_CRC_AT: usize = 44;

mod body;
mod geometry;
mod parts;
pub use crate::lines::Descriptor;
pub use crate::lines::GeometryLine;
pub use body::read_body;
pub use geometry::{read_geometry, write_geometry, Geometry};
pub use parts::{record_parts, Parts};

/// One fully verified loaded record: its identity from the verified
/// geometry prefix and the checked raw layout bytes.
pub struct Loaded {
    id: u64,
    base: u64,
    body: Box<[u8]>,
}

impl Loaded {
    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn base(&self) -> u64 {
        self.base
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.body
    }
}

/// One read job's verified record, tied to the job that supplied its
/// identity and descriptor.
pub struct ReadDone {
    job: ReadJob,
    loaded: Loaded,
    geometry: Geometry,
}

impl ReadDone {
    /// The read job this verified record was loaded for.
    pub fn job(&self) -> &ReadJob {
        &self.job
    }

    /// The verified loaded record.
    pub fn loaded(&self) -> &Loaded {
        &self.loaded
    }

    /// The verified geometry section.
    pub fn geometry(&self) -> &Geometry {
        &self.geometry
    }

    pub(crate) fn into_verified(self) -> (ReadJob, u64, u64, Box<[u8]>, Geometry) {
        let Loaded { id, base, body } = self.loaded;
        (self.job, id, base, body, self.geometry)
    }
}

/// One geometry-only read's verified forms, tied to the job that supplied
/// their identity and descriptor.
pub struct GeometryDone {
    job: ReadJob,
    geometry: Geometry,
}

impl GeometryDone {
    /// The read job this verified geometry was loaded for.
    pub fn job(&self) -> &ReadJob {
        &self.job
    }

    /// The verified geometry section.
    pub fn geometry(&self) -> &Geometry {
        &self.geometry
    }

    pub(crate) fn into_verified(self) -> (ReadJob, u64, u64, Geometry) {
        let prefix = self.geometry.prefix();
        let (id, base) = (prefix.id, prefix.base);
        (self.job, id, base, self.geometry)
    }
}

/// Verifies one read job's prefix and geometry section and returns the
/// verified forms tied to the job, without reading or checking a body.
///
/// A failure here rejects that response only: the caller cancels its copy of
/// `job` so the same record can be issued again.
pub fn load_geometry(
    job: ReadJob,
    prefix: &[u8],
    geometry: &[u8],
) -> Result<GeometryDone, Error> {
    let prefix = read_prefix(prefix, &job.descriptor())?;
    let geometry = read_geometry(geometry, &prefix)?;
    Ok(GeometryDone { job, geometry })
}

/// Verifies one read job's prefix, geometry and packed body and returns the
/// verified record tied to the job.
///
/// A failure here rejects that response only: the caller cancels its copy
/// of `job` so the same record can be issued again.
pub fn load(job: ReadJob, prefix: &[u8], geometry: &[u8], body: &[u8]) -> Result<ReadDone, Error> {
    let prefix = read_prefix(prefix, &job.descriptor())?;
    let geometry = read_geometry(geometry, &prefix)?;
    let loaded = read_body(body, &geometry)?;
    Ok(ReadDone {
        job,
        loaded,
        geometry,
    })
}

/// One spill job's verified record parts, tied to the job's packed bytes and
/// to the job that supplied their identity.
pub struct PreparedSpill<'a> {
    job: &'a SpillJob,
    parts: Parts<'a>,
}

impl<'a> PreparedSpill<'a> {
    pub fn parts(&self) -> &Parts<'a> {
        &self.parts
    }

    pub fn reserve(&self) -> Reserve {
        self.job.reserve()
    }

    /// Finishes the preparation with a receipt for the same job and parts.
    pub fn confirm(self) -> Receipt {
        Receipt::new(self.job, *self.parts.descriptor())
    }
}

/// Builds the verified record parts of one spill job.
///
/// A failure in the pure preparation of the immutable job data is permanent
/// and returned as a [`Refusal`] for `refuse_spill` on the original emulator.
/// An I/O failure after preparation is not a refusal: cancel the job so the
/// block may be issued again.
pub fn prepare_spill<'a>(job: &'a SpillJob) -> Result<PreparedSpill<'a>, Refusal> {
    prepare_within(job, MAX_RAW_LEN)
}

pub(crate) fn prepare_within<'a>(
    job: &'a SpillJob,
    max_raw: u32,
) -> Result<PreparedSpill<'a>, Refusal> {
    let parts = parts::parts_within(
        job.reserve().id,
        job.base(),
        job.geometry(),
        job.bytes(),
        max_raw,
    )
    .map_err(|error| Refusal::new(job, error))?;
    Ok(PreparedSpill { job, parts })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Truncated,
    Magic,
    Version,
    Reserved,
    PrefixCrc,
    Size,
    TooLarge,
    Range,
    WrongRecord,
    GeometryCrc,
    Geometry(usize),
    Line(usize),
    BodyCrc,
    Unpack,
    Structure,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Prefix {
    id: u64,
    base: u64,
    lines: u16,
    geom_len: u16,
    raw_len: u32,
    packed_len: u32,
    geom_crc: u32,
    body_crc: u32,
}

struct Limits {
    geom_len: u16,
    record_len: u64,
}

/// The most bytes a packed body of raw length `raw_len` can take: the
/// four-byte compressed length and the LZ4 worst-case output.
fn max_packed_len(raw_len: usize) -> Result<u64, Error> {
    let max_output = lz4_flex::block::get_maximum_output_size(raw_len);
    u64::try_from(max_output)
        .map_err(|_| Error::Size)?
        .checked_add(u64::from(LZ4_SIZE_LEN))
        .ok_or(Error::Size)
}

/// The most bytes packing a raw body of `raw_len` can reserve: its input and
/// the worst-case packed result. The one source for the encoded body's
/// packed-length limit and the packing queue's estimate.
pub fn pack_reservation(raw_len: usize) -> Result<u64, Error> {
    let raw = u32::try_from(raw_len).map_err(|_| Error::TooLarge)?;
    if raw > MAX_RAW_LEN {
        return Err(Error::TooLarge);
    }
    let raw_len = usize::try_from(raw).map_err(|_| Error::TooLarge)?;
    let max_packed = max_packed_len(raw_len)?;
    u64::try_from(raw_len)
        .map_err(|_| Error::Size)?
        .checked_add(max_packed)
        .ok_or(Error::Size)
}

/// The bytes a geometry-only read of a record described by `descriptor`
/// holds at once: the prefix and geometry section buffers and the parsed
/// geometry result. `descriptor` must already be verified against its
/// prefix; its bounds and section length are checked again here, and every
/// sum is checked for overflow.
pub fn geometry_read_reservation(descriptor: &Descriptor) -> Result<u64, Error> {
    let checked = checked_descriptor(descriptor)?;
    let input = u64::from(checked.geom_len);
    let result = geometry_lines_len(descriptor.lines)?;
    prefix_len()?
        .checked_add(input)
        .and_then(|bytes| bytes.checked_add(result))
        .ok_or(Error::Size)
}

/// The bytes a full read of a record described by `descriptor` holds at
/// once: the prefix, geometry and packed body buffers and the decoded raw
/// body and geometry results. `descriptor` must already be verified; bounds,
/// section length and every sum are checked.
pub fn full_read_reservation(descriptor: &Descriptor) -> Result<u64, Error> {
    let checked = checked_descriptor(descriptor)?;
    let geometry_input = u64::from(checked.geom_len);
    let geometry_result = geometry_lines_len(descriptor.lines)?;
    let packed = u64::from(descriptor.packed_len);
    let raw = u64::from(descriptor.raw_len);
    prefix_len()?
        .checked_add(geometry_input)
        .and_then(|bytes| bytes.checked_add(packed))
        .and_then(|bytes| bytes.checked_add(geometry_result))
        .and_then(|bytes| bytes.checked_add(raw))
        .ok_or(Error::Size)
}

/// The bytes a spill write of a record described by `descriptor` holds at
/// once: the prepared prefix and geometry buffers, the job's geometry lines
/// and its packed body source. `descriptor` must already be verified;
/// bounds, section length and every sum are checked.
pub fn write_reservation(descriptor: &Descriptor) -> Result<u64, Error> {
    let checked = checked_descriptor(descriptor)?;
    write_bytes(checked.geom_len, descriptor.lines, descriptor.packed_len)
}

/// The sum [`write_reservation`] takes for checked sizes: the prefix, the
/// geometry section of `geom_len`, the job's `lines` geometry lines and the
/// packed body of `packed_len`, every sum checked.
fn write_bytes(geom_len: u16, lines: u16, packed_len: u32) -> Result<u64, Error> {
    let geometry_input = u64::from(geom_len);
    let geometry_job = geometry_lines_len(lines)?;
    let packed = u64::from(packed_len);
    prefix_len()?
        .checked_add(geometry_input)
        .and_then(|bytes| bytes.checked_add(geometry_job))
        .and_then(|bytes| bytes.checked_add(packed))
        .ok_or(Error::Size)
}

/// The sizes of a spill job's record from `base`, of `lines` and `packed`,
/// checked as [`prepare_spill`] checks them, its refusals the same, with
/// neither the geometry encoded nor a sum of the body or geometry taken:
/// O(lines). What a take reserves before the job goes out to be prepared.
pub(crate) fn spill_sizes(
    base: u64,
    lines: &[GeometryLine],
    packed: &[u8],
) -> Result<parts::Sizes, Error> {
    parts::sizes_within(base, lines, packed, MAX_RAW_LEN)
}

fn prefix_len() -> Result<u64, Error> {
    u64::try_from(PREFIX_LEN).map_err(|_| Error::Size)
}

fn geometry_lines_len(lines: u16) -> Result<u64, Error> {
    let line = u64::try_from(std::mem::size_of::<GeometryLine>()).map_err(|_| Error::Size)?;
    u64::from(lines)
        .checked_mul(line)
        .ok_or(Error::Size)
}

fn checked_descriptor(descriptor: &Descriptor) -> Result<Limits, Error> {
    let checked = limits(
        descriptor.base,
        descriptor.lines,
        descriptor.raw_len,
        descriptor.packed_len,
    )?;
    if checked.record_len != descriptor.record_len {
        return Err(Error::WrongRecord);
    }
    Ok(checked)
}

pub(crate) fn geometry_len(lines: u16) -> Result<u16, Error> {
    if lines == 0 || lines > MAX_LINES {
        return Err(Error::Size);
    }
    lines.checked_mul(GEOMETRY_LINE_LEN).ok_or(Error::Size)
}

fn limits(base: u64, lines: u16, raw_len: u32, packed_len: u32) -> Result<Limits, Error> {
    let geom_len = geometry_len(lines)?;
    let head = u32::try_from(HEAD).map_err(|_| Error::Size)?;
    let ends = u32::try_from(ENDS_LINE_LEN)
        .map_err(|_| Error::Size)?
        .checked_mul(u32::from(lines))
        .ok_or(Error::Size)?;
    let min_raw = head.checked_add(ends).ok_or(Error::Size)?;
    if raw_len < min_raw || raw_len > MAX_RAW_LEN {
        return Err(Error::Size);
    }
    let raw_len = usize::try_from(raw_len).map_err(|_| Error::Size)?;
    let max_packed = max_packed_len(raw_len)?;
    if packed_len <= LZ4_SIZE_LEN || u64::from(packed_len) > max_packed {
        return Err(Error::Size);
    }
    base.checked_add(u64::from(lines)).ok_or(Error::Range)?;
    let record_len = (PREFIX_LEN as u64)
        .checked_add(u64::from(geom_len))
        .ok_or(Error::Size)?
        .checked_add(u64::from(packed_len))
        .ok_or(Error::Size)?;
    Ok(Limits {
        geom_len,
        record_len,
    })
}

pub fn write_prefix(descriptor: &Descriptor) -> Result<[u8; PREFIX_LEN], Error> {
    let checked = limits(
        descriptor.base,
        descriptor.lines,
        descriptor.raw_len,
        descriptor.packed_len,
    )?;
    if checked.record_len != descriptor.record_len {
        return Err(Error::WrongRecord);
    }
    let mut bytes = [0_u8; PREFIX_LEN];
    bytes[..4].copy_from_slice(&MAGIC);
    bytes[4..6].copy_from_slice(&VERSION.to_le_bytes());
    bytes[6..8].copy_from_slice(&RESERVED.to_le_bytes());
    bytes[8..16].copy_from_slice(&descriptor.id.to_le_bytes());
    bytes[16..24].copy_from_slice(&descriptor.base.to_le_bytes());
    bytes[24..26].copy_from_slice(&descriptor.lines.to_le_bytes());
    bytes[26..28].copy_from_slice(&checked.geom_len.to_le_bytes());
    bytes[28..32].copy_from_slice(&descriptor.raw_len.to_le_bytes());
    bytes[32..36].copy_from_slice(&descriptor.packed_len.to_le_bytes());
    bytes[36..40].copy_from_slice(&descriptor.geom_crc.to_le_bytes());
    bytes[40..44].copy_from_slice(&descriptor.body_crc.to_le_bytes());
    let prefix_crc = crc32fast::hash(&bytes[..PREFIX_CRC_AT]);
    bytes[PREFIX_CRC_AT..].copy_from_slice(&prefix_crc.to_le_bytes());
    Ok(bytes)
}

pub fn read_prefix(bytes: &[u8], descriptor: &Descriptor) -> Result<Prefix, Error> {
    if bytes.len() < PREFIX_LEN {
        return Err(Error::Truncated);
    }
    let bytes: &[u8; PREFIX_LEN] = bytes[..PREFIX_LEN]
        .try_into()
        .map_err(|_| Error::Truncated)?;
    if bytes[..4] != MAGIC {
        return Err(Error::Magic);
    }
    let version = u16::from_le_bytes([bytes[4], bytes[5]]);
    if version != VERSION {
        return Err(Error::Version);
    }
    let reserved = u16::from_le_bytes([bytes[6], bytes[7]]);
    if reserved != RESERVED {
        return Err(Error::Reserved);
    }
    let prefix_crc = u32::from_le_bytes([
        bytes[PREFIX_CRC_AT],
        bytes[PREFIX_CRC_AT + 1],
        bytes[PREFIX_CRC_AT + 2],
        bytes[PREFIX_CRC_AT + 3],
    ]);
    if crc32fast::hash(&bytes[..PREFIX_CRC_AT]) != prefix_crc {
        return Err(Error::PrefixCrc);
    }
    let id = u64::from_le_bytes([
        bytes[8], bytes[9], bytes[10], bytes[11], bytes[12], bytes[13], bytes[14], bytes[15],
    ]);
    let base = u64::from_le_bytes([
        bytes[16], bytes[17], bytes[18], bytes[19], bytes[20], bytes[21], bytes[22], bytes[23],
    ]);
    let lines = u16::from_le_bytes([bytes[24], bytes[25]]);
    let geom_len = u16::from_le_bytes([bytes[26], bytes[27]]);
    let raw_len = u32::from_le_bytes([bytes[28], bytes[29], bytes[30], bytes[31]]);
    let packed_len = u32::from_le_bytes([bytes[32], bytes[33], bytes[34], bytes[35]]);
    let geom_crc = u32::from_le_bytes([bytes[36], bytes[37], bytes[38], bytes[39]]);
    let body_crc = u32::from_le_bytes([bytes[40], bytes[41], bytes[42], bytes[43]]);
    let checked = limits(base, lines, raw_len, packed_len)?;
    if geom_len != checked.geom_len {
        return Err(Error::Size);
    }
    if id != descriptor.id
        || base != descriptor.base
        || lines != descriptor.lines
        || raw_len != descriptor.raw_len
        || packed_len != descriptor.packed_len
        || checked.record_len != descriptor.record_len
        || geom_crc != descriptor.geom_crc
        || body_crc != descriptor.body_crc
    {
        return Err(Error::WrongRecord);
    }
    Ok(Prefix {
        id,
        base,
        lines,
        geom_len,
        raw_len,
        packed_len,
        geom_crc,
        body_crc,
    })
}

#[cfg(test)]
mod tests;
#[cfg(test)]
pub(crate) use tests::{check_parts_limit, check_prepared_spill};
