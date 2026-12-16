use super::{
    limits, write_geometry, write_prefix, Descriptor, Error, GeometryLine, LZ4_SIZE_LEN,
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

pub(super) fn parts_within<'a>(
    id: u64,
    base: u64,
    lines: &[GeometryLine],
    packed: &'a [u8],
    max_raw: u32,
) -> Result<Parts<'a>, Error> {
    let size_len = usize::try_from(LZ4_SIZE_LEN).map_err(|_| Error::Size)?;
    let head = packed.get(..size_len).ok_or(Error::Size)?;
    let raw_len = u32::from_le_bytes(head.try_into().map_err(|_| Error::Size)?);
    if raw_len > max_raw {
        return Err(Error::TooLarge);
    }
    let geometry = write_geometry(lines)?;
    let line_count = u16::try_from(lines.len()).map_err(|_| Error::Size)?;
    let packed_len = u32::try_from(packed.len()).map_err(|_| Error::Size)?;
    let checked = limits(base, line_count, raw_len, packed_len)?;
    let descriptor = Descriptor {
        id,
        base,
        lines: line_count,
        raw_len,
        packed_len,
        record_len: checked.record_len,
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
