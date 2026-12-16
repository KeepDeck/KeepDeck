use crate::lines::{packed_record_block, two_packed_record_blocks};
use crate::record::*;

struct RealBlock {
    raw: Vec<u8>,
    packed: Vec<u8>,
    geometry: Vec<u8>,
    prefix: Prefix,
}

impl RealBlock {
    fn new(raw: Vec<u8>, packed: Vec<u8>, lines: &[GeometryLine]) -> Self {
        let geometry = write_geometry(lines).expect("real block geometry");
        let raw_len = u32::try_from(raw.len()).expect("raw length");
        let packed_len = u32::try_from(packed.len()).expect("packed length");
        let prefix = prefix_for(&geometry, raw_len, packed_len, crc32fast::hash(&packed));
        Self {
            raw,
            packed,
            geometry,
            prefix,
        }
    }

    fn verified_geometry(&self) -> Geometry {
        read_geometry(&self.geometry, &self.prefix).expect("verified geometry")
    }

    fn read(&self) -> Result<Vec<u8>, Error> {
        read_body(&self.packed, &self.verified_geometry())
    }
}

fn read_pair(geometry: &[u8], prefix: &Prefix, body: &[u8]) -> Result<Vec<u8>, Error> {
    let geometry = read_geometry(geometry, prefix)?;
    read_body(body, &geometry)
}

fn prefix_for(geometry: &[u8], raw_len: u32, packed_len: u32, body_crc: u32) -> Prefix {
    let lines = u16::try_from(geometry.len() / usize::from(GEOMETRY_LINE_LEN)).expect("lines");
    let descriptor = Descriptor {
        id: 9,
        base: 100,
        lines,
        raw_len,
        packed_len,
        record_len: 48
            + u64::try_from(geometry.len()).expect("geometry length")
            + u64::from(packed_len),
    };
    let prefix_bytes =
        write_prefix(&descriptor, crc32fast::hash(geometry), body_crc).expect("a valid prefix");
    read_prefix(&prefix_bytes, &descriptor).expect("a verified prefix")
}

fn verified_geometry(geometry: &[u8], raw_len: u32, packed_len: u32, body_crc: u32) -> Geometry {
    let prefix = prefix_for(geometry, raw_len, packed_len, body_crc);
    read_geometry(geometry, &prefix).expect("verified geometry")
}

fn real_block() -> RealBlock {
    let (raw, packed, lines) = packed_record_block();
    RealBlock::new(raw, packed, &lines)
}

#[test]
fn read_body_round_trips_a_real_packed_block() {
    let block = real_block();
    assert_eq!(block.read(), Ok(block.raw));
}

#[test]
fn read_body_rejects_lengths_crc_embedded_size_and_prefixes() {
    let block = real_block();
    let packed = &block.packed;
    let raw_len = u32::try_from(block.raw.len()).expect("raw length");
    let packed_len = u32::try_from(packed.len()).expect("packed length");
    let geometry = block.verified_geometry();

    for len in 0..packed.len() {
        assert_eq!(
            read_body(&packed[..len], &geometry),
            Err(Error::Truncated),
            "length {len}"
        );
    }
    let mut longer = packed.clone();
    longer.push(0);
    assert_eq!(read_body(&longer, &geometry), Err(Error::Size));

    let mut corrupt = packed.clone();
    *corrupt.last_mut().expect("a packed body") ^= 0xff;
    assert_eq!(read_body(&corrupt, &geometry), Err(Error::BodyCrc));

    let mut huge = packed.clone();
    huge[..4].copy_from_slice(&u32::MAX.to_le_bytes());
    let huge_geometry =
        verified_geometry(&block.geometry, raw_len, packed_len, crc32fast::hash(&huge));
    assert_eq!(read_body(&huge, &huge_geometry), Err(Error::Size));

    let mut small = packed.clone();
    small[..4].copy_from_slice(&(raw_len - 1).to_le_bytes());
    let small_geometry = verified_geometry(
        &block.geometry,
        raw_len,
        packed_len,
        crc32fast::hash(&small),
    );
    assert_eq!(read_body(&small, &small_geometry), Err(Error::Size));

    for (changed, expected) in [
        (
            Prefix {
                lines: 0,
                ..block.prefix
            },
            Error::Size,
        ),
        (
            Prefix {
                geom_len: 11,
                ..block.prefix
            },
            Error::Size,
        ),
        (
            Prefix {
                raw_len: u32::MAX,
                ..block.prefix
            },
            Error::Size,
        ),
        (
            Prefix {
                packed_len: 4,
                ..block.prefix
            },
            Error::Size,
        ),
        (
            Prefix {
                base: u64::MAX,
                ..block.prefix
            },
            Error::Range,
        ),
        (
            Prefix {
                packed_len: packed_len - 1,
                ..block.prefix
            },
            Error::Size,
        ),
        (
            Prefix {
                packed_len: packed_len + 1,
                ..block.prefix
            },
            Error::Truncated,
        ),
    ] {
        assert_eq!(
            read_pair(&block.geometry, &changed, packed),
            Err(expected),
            "{changed:?}"
        );
    }
}

#[test]
fn read_body_rejects_bad_streams_and_wrong_output_lengths() {
    let block = real_block();
    let packed = &block.packed;
    let raw_len = u32::try_from(block.raw.len()).expect("raw length");
    let packed_len = u32::try_from(packed.len()).expect("packed length");

    let mut corrupt = packed.clone();
    corrupt[4..].fill(0xff);
    let corrupt_geometry = verified_geometry(
        &block.geometry,
        raw_len,
        packed_len,
        crc32fast::hash(&corrupt),
    );
    assert_eq!(read_body(&corrupt, &corrupt_geometry), Err(Error::Unpack));

    let plus = raw_len + 1;
    let mut shorter = packed.clone();
    shorter[..4].copy_from_slice(&plus.to_le_bytes());
    let shorter_geometry =
        verified_geometry(&block.geometry, plus, packed_len, crc32fast::hash(&shorter));
    assert_eq!(read_body(&shorter, &shorter_geometry), Err(Error::Unpack));

    let minus = raw_len - 1;
    let mut longer = packed.clone();
    longer[..4].copy_from_slice(&minus.to_le_bytes());
    let longer_geometry =
        verified_geometry(&block.geometry, minus, packed_len, crc32fast::hash(&longer));
    assert_eq!(read_body(&longer, &longer_geometry), Err(Error::Unpack));
}

#[test]
fn read_body_rejects_a_body_from_another_block_of_the_same_size() {
    let [first, second] =
        two_packed_record_blocks().map(|(raw, packed, lines)| RealBlock::new(raw, packed, &lines));
    assert_eq!(first.raw.len(), second.raw.len());
    assert_eq!(first.packed.len(), second.packed.len());
    assert_eq!(first.geometry.len(), second.geometry.len());
    assert_ne!(first.raw, second.raw);
    assert_ne!(first.packed, second.packed);
    assert_ne!(first.geometry, second.geometry);
    assert_ne!(first.prefix.geom_crc, second.prefix.geom_crc);
    assert_ne!(first.prefix.body_crc, second.prefix.body_crc);

    let first_geometry = first.verified_geometry();
    let second_geometry = second.verified_geometry();
    assert_eq!(first_geometry.lines().len(), second_geometry.lines().len());
    assert_eq!(first_geometry.lines()[0].cells(), 4);
    assert_eq!(second_geometry.lines()[0].cells(), 4);
    assert_eq!(first_geometry.lines()[0].width, 5);
    assert_eq!(second_geometry.lines()[0].width, 20);
    assert_eq!(read_body(&first.packed, &first_geometry), Ok(first.raw));
    assert_eq!(read_body(&second.packed, &second_geometry), Ok(second.raw));
    assert_eq!(
        read_body(&second.packed, &first_geometry),
        Err(Error::BodyCrc)
    );
    assert_eq!(
        read_body(&first.packed, &second_geometry),
        Err(Error::BodyCrc)
    );
}
