use super::{limits, Error, Geometry, Loaded, LZ4_SIZE_LEN};
use crate::lines::{check_sections, LineShape, SectionError};

/// Reads one packed body section against its verified geometry, whose
/// stored prefix supplies every record detail. Checks size agreement
/// through `limits`, the exact input length, the CRC32 over the size word
/// and compressed stream, and the embedded LE raw length before allocating
/// a single buffer of the verified raw length. Decompresses into that
/// buffer, requires the returned byte count to match, and checks the
/// top-level sections, palette styles, each line's UTF-8, run ranges and
/// style ids, and layout items, widths and unit presence in the same
/// traversal, taking per-line shape details from the geometry. It does not
/// copy the input body. Only after every line and length check succeeds
/// does it turn the verified raw buffer into a boxed slice without copying,
/// returning the record's id and base from the verified geometry prefix.
pub fn read_body(bytes: &[u8], geometry: &Geometry) -> Result<Loaded, Error> {
    let prefix = geometry.prefix();
    let limits = limits(prefix.base, prefix.lines, prefix.raw_len, prefix.packed_len)?;
    if prefix.geom_len != limits.geom_len {
        return Err(Error::Size);
    }
    let packed_len = usize::try_from(prefix.packed_len).map_err(|_| Error::Size)?;
    if bytes.len() < packed_len {
        return Err(Error::Truncated);
    }
    if bytes.len() != packed_len {
        return Err(Error::Size);
    }
    if crc32fast::hash(bytes) != prefix.body_crc {
        return Err(Error::BodyCrc);
    }
    let size_len = usize::try_from(LZ4_SIZE_LEN).map_err(|_| Error::Size)?;
    let (size, compressed) = bytes.split_at_checked(size_len).ok_or(Error::Truncated)?;
    let embedded = u32::from_le_bytes(size.try_into().map_err(|_| Error::Size)?);
    if embedded != prefix.raw_len {
        return Err(Error::Size);
    }
    let raw_len = usize::try_from(prefix.raw_len).map_err(|_| Error::Size)?;
    let mut raw = vec![0_u8; raw_len];
    let written =
        lz4_flex::block::decompress_into(compressed, &mut raw).map_err(|_| Error::Unpack)?;
    if written != raw_len {
        return Err(Error::Unpack);
    }
    check_sections(&raw, usize::from(prefix.lines), |index| {
        geometry.lines().get(index).map(|line| LineShape {
            cells: line.cells(),
            has_unit: line.has_unit(),
            width: line.width,
        })
    })
    .map_err(|error| match error {
        SectionError::Line(index) => Error::Line(index),
        _ => Error::Structure,
    })?;
    let raw_at = raw.as_ptr();
    let loaded = Loaded {
        id: prefix.id,
        base: prefix.base,
        body: raw.into_boxed_slice(),
    };
    debug_assert_eq!(loaded.as_bytes().as_ptr(), raw_at);
    Ok(loaded)
}
