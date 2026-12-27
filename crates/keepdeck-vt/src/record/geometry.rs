use super::{geometry_len, Error, Prefix, GEOMETRY_LINE_LEN};
use crate::lines::{GeometryLine, PIECE};

/// One record's geometry tied to the prefix it was read against.
pub struct Geometry {
    prefix: Prefix,
    lines: Vec<GeometryLine>,
}

impl Geometry {
    /// The geometry lines, in record order.
    pub fn lines(&self) -> &[GeometryLine] {
        &self.lines
    }

    pub(super) fn prefix(&self) -> &Prefix {
        &self.prefix
    }
}

fn check_line(line: GeometryLine, at: usize) -> Result<(), Error> {
    if line.width == 0 || line.arrival == 0 || (line.has_unit() && line.cells() == 0) {
        return Err(Error::Geometry(at));
    }
    let cells = usize::try_from(line.cells()).map_err(|_| Error::Geometry(at))?;
    let limit = usize::from(line.width)
        .checked_mul(PIECE)
        .ok_or(Error::Geometry(at))?;
    if cells > limit {
        return Err(Error::Geometry(at));
    }
    Ok(())
}

/// Encodes one record's geometry section as 12-byte LE entries. Checks
/// 1..=256 lines, positive width and arrival, `WIDE_BIT` only with a
/// non-zero cell count, and cells without that bit at most `width * PIECE`.
/// It does not serialize current rows, the hash or the compressed body.
pub fn write_geometry(lines: &[GeometryLine]) -> Result<Vec<u8>, Error> {
    let len = checked_geometry_len(lines)?;
    Ok(encode_geometry(lines, len))
}

/// The length of the geometry section of `lines`, checked as
/// [`write_geometry`] checks it, without encoding it: O(lines).
pub(super) fn checked_geometry_len(lines: &[GeometryLine]) -> Result<u16, Error> {
    let count = u16::try_from(lines.len()).map_err(|_| Error::Size)?;
    let len = geometry_len(count)?;
    for (at, &line) in lines.iter().enumerate() {
        check_line(line, at)?;
    }
    Ok(len)
}

/// The geometry section of `lines`, already checked to take `len` bytes.
pub(super) fn encode_geometry(lines: &[GeometryLine], len: u16) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(usize::from(len));
    for line in lines {
        bytes.extend_from_slice(&line.cells.to_le_bytes());
        bytes.extend_from_slice(&line.width.to_le_bytes());
        bytes.push(u8::from(line.continues));
        bytes.push(u8::from(line.filled));
        bytes.extend_from_slice(&line.arrival.to_le_bytes());
    }
    bytes
}

/// Reads exactly one geometry section against verified prefix details and
/// ties the parsed lines to that prefix. Before allocating or decoding
/// entries it checks 1..=256 lines, the section length through the record
/// calculation, the exact slice length and its CRC32. It then checks each
/// line's positive width and arrival, continues and filled flags, each 0 or
/// 1, `WIDE_BIT` only with cells, and cells without that bit at most
/// `width * PIECE`. It does not read the compressed body or rebuild a
/// `LineHeader`.
pub fn read_geometry(bytes: &[u8], prefix: &Prefix) -> Result<Geometry, Error> {
    let len = geometry_len(prefix.lines)?;
    if prefix.geom_len != len {
        return Err(Error::Size);
    }
    let len = usize::from(len);
    if bytes.len() < len {
        return Err(Error::Truncated);
    }
    if bytes.len() != len {
        return Err(Error::Size);
    }
    if crc32fast::hash(bytes) != prefix.geom_crc {
        return Err(Error::GeometryCrc);
    }
    let mut lines = Vec::with_capacity(usize::from(prefix.lines));
    for (at, chunk) in bytes
        .chunks_exact(usize::from(GEOMETRY_LINE_LEN))
        .enumerate()
    {
        let cells = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        let width = u16::from_le_bytes([chunk[4], chunk[5]]);
        let continues = chunk[6];
        let filled = chunk[7];
        let arrival = u32::from_le_bytes([chunk[8], chunk[9], chunk[10], chunk[11]]);
        if continues > 1 || filled > 1 {
            return Err(Error::Geometry(at));
        }
        let line = GeometryLine {
            cells,
            width,
            continues: continues != 0,
            filled: filled != 0,
            arrival,
        };
        check_line(line, at)?;
        lines.push(line);
    }
    Ok(Geometry {
        prefix: *prefix,
        lines,
    })
}
