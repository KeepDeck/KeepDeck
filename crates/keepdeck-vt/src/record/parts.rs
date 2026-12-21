use super::geometry::{checked_geometry_len, encode_geometry};
use super::{
    limits, write_bytes, write_prefix, Descriptor, Error, GeometryLine, LZ4_SIZE_LEN,
    MAX_RAW_LEN, PREFIX_LEN,
};

/// One record's borrowed parts: prefix, geometry and packed body.
pub struct Parts<'a> {
    prefix: [u8; PREFIX_LEN],
    geometry: Vec<u8>,
    body: &'a [u8],
    descriptor: Descriptor,
}

impl<'a> Parts<'a> {
    pub fn prefix(&self) -> &[u8; PREFIX_LEN] {
        &self.prefix
    }

    pub fn geometry(&self) -> &[u8] {
        &self.geometry
    }

    pub fn body(&self) -> &'a [u8] {
        self.body
    }

    pub fn descriptor(&self) -> &Descriptor {
        &self.descriptor
    }
}

pub fn record_parts<'a>(
    id: u64,
    base: u64,
    lines: &[GeometryLine],
    packed: &'a [u8],
) -> Result<Parts<'a>, Error> {
    parts_within(id, base, lines, packed, MAX_RAW_LEN)
}

/// A record's sizes, its parts checked as [`record_parts`] checks them —
/// the packed body's length word and its limit, every geometry line, the
/// record's bounds — with neither its geometry encoded nor any sum taken.
pub(crate) struct Sizes {
    lines: u16,
    geom_len: u16,
    raw_len: u32,
    packed_len: u32,
    record_len: u64,
}

impl Sizes {
    /// The bytes writing the record holds at once, as
    /// [`write_reservation`](super::write_reservation) counts them for its
    /// descriptor.
    pub(crate) fn write_reservation(&self) -> Result<u64, Error> {
        write_bytes(self.geom_len, self.lines, self.packed_len)
    }
}

/// The sizes of the record of `lines` and `packed` from `base`, a raw body
/// up to `max_raw`: O(lines), the body's bytes not read past its length
/// word.
pub(super) fn sizes_within(
    base: u64,
    lines: &[GeometryLine],
    packed: &[u8],
    max_raw: u32,
) -> Result<Sizes, Error> {
    let size_len = usize::try_from(LZ4_SIZE_LEN).map_err(|_| Error::Size)?;
    let head = packed.get(..size_len).ok_or(Error::Size)?;
    let raw_len = u32::from_le_bytes(head.try_into().map_err(|_| Error::Size)?);
    if raw_len > max_raw {
        return Err(Error::TooLarge);
    }
    let geom_len = checked_geometry_len(lines)?;
    let line_count = u16::try_from(lines.len()).map_err(|_| Error::Size)?;
    let packed_len = u32::try_from(packed.len()).map_err(|_| Error::Size)?;
    let checked = limits(base, line_count, raw_len, packed_len)?;
    Ok(Sizes {
        lines: line_count,
        geom_len,
        raw_len,
        packed_len,
        record_len: checked.record_len,
    })
}

pub(super) fn parts_within<'a>(
    id: u64,
    base: u64,
    lines: &[GeometryLine],
    packed: &'a [u8],
    max_raw: u32,
) -> Result<Parts<'a>, Error> {
    let sizes = sizes_within(base, lines, packed, max_raw)?;
    let geometry = encode_geometry(lines, sizes.geom_len);
    let descriptor = Descriptor {
        id,
        base,
        lines: sizes.lines,
        raw_len: sizes.raw_len,
        packed_len: sizes.packed_len,
        record_len: sizes.record_len,
        geom_crc: crc32fast::hash(&geometry),
        body_crc: crc32fast::hash(packed),
    };
    let prefix = write_prefix(&descriptor)?;
    Ok(Parts {
        prefix,
        geometry,
        body: packed,
        descriptor,
    })
}
