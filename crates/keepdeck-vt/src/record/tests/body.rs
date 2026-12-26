use super::prefix::{compose, read_record};
use crate::lines::{
    pack_record_body, packed_record_block, styled_two_line_record_block, two_packed_record_blocks,
};
use crate::record::*;

struct RealBlock {
    raw: Vec<u8>,
    packed: Vec<u8>,
    geometry: Vec<u8>,
    prefix: Prefix,
}

fn read_bytes(bytes: &[u8], geometry: &Geometry) -> Result<Vec<u8>, Error> {
    read_body(bytes, geometry).map(|loaded| loaded.body.into_vec())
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
        read_bytes(&self.packed, &self.verified_geometry())
    }
}

fn read_pair(geometry: &[u8], prefix: &Prefix, body: &[u8]) -> Result<Vec<u8>, Error> {
    let geometry = read_geometry(geometry, prefix)?;
    read_bytes(body, &geometry)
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
        geom_crc: crc32fast::hash(geometry),
        body_crc,
    };
    let prefix_bytes = write_prefix(&descriptor).expect("a valid prefix");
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
fn read_body_returns_loaded_from_real_record_parts() {
    let (raw, packed, lines) = packed_record_block();
    let parts = record_parts(7, 42, &lines, &packed).expect("parts");
    let file = compose(parts.prefix(), parts.geometry(), parts.body());
    let loaded = read_record(&file, parts.descriptor()).expect("loaded");
    assert_eq!(loaded.id(), parts.descriptor().id);
    assert_eq!(loaded.base(), parts.descriptor().base);
    assert_eq!(loaded.as_bytes(), raw.as_slice());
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
            read_bytes(&packed[..len], &geometry),
            Err(Error::Truncated),
            "length {len}"
        );
    }
    let mut longer = packed.clone();
    longer.push(0);
    assert_eq!(read_bytes(&longer, &geometry), Err(Error::Size));

    let mut corrupt = packed.clone();
    *corrupt.last_mut().expect("a packed body") ^= 0xff;
    assert_eq!(read_bytes(&corrupt, &geometry), Err(Error::BodyCrc));

    let mut huge = packed.clone();
    huge[..4].copy_from_slice(&u32::MAX.to_le_bytes());
    let huge_geometry =
        verified_geometry(&block.geometry, raw_len, packed_len, crc32fast::hash(&huge));
    assert_eq!(read_bytes(&huge, &huge_geometry), Err(Error::Size));

    let mut small = packed.clone();
    small[..4].copy_from_slice(&(raw_len - 1).to_le_bytes());
    let small_geometry = verified_geometry(
        &block.geometry,
        raw_len,
        packed_len,
        crc32fast::hash(&small),
    );
    assert_eq!(read_bytes(&small, &small_geometry), Err(Error::Size));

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
fn read_body_rejects_both_limits_before_other_checks() {
    let block = real_block();
    let raw_len = u32::try_from(block.raw.len()).expect("raw length");
    let packed_len = u32::try_from(block.packed.len()).expect("packed length");
    assert_eq!(block.prefix.raw_len, raw_len);
    assert_eq!(block.prefix.packed_len, packed_len);

    let mut oversized_raw = block.packed.clone();
    oversized_raw[..4].copy_from_slice(&(MAX_RAW_LEN + 1).to_le_bytes());
    let oversized_prefix = Prefix {
        raw_len: MAX_RAW_LEN + 1,
        body_crc: crc32fast::hash(&oversized_raw),
        ..block.prefix
    };
    assert_eq!(
        u32::from_le_bytes(
            oversized_raw[..4]
                .try_into()
                .expect("an embedded raw length")
        ),
        oversized_prefix.raw_len
    );
    assert_eq!(
        usize::try_from(oversized_prefix.packed_len).expect("packed length"),
        oversized_raw.len()
    );
    assert_eq!(
        read_pair(&block.geometry, &oversized_prefix, &oversized_raw),
        Err(Error::Size)
    );

    let four = raw_len.to_le_bytes();
    let four_prefix = Prefix {
        packed_len: 4,
        body_crc: crc32fast::hash(&four),
        ..block.prefix
    };
    assert!(raw_len <= MAX_RAW_LEN, "the raw length is acceptable");
    assert_eq!(
        usize::try_from(four_prefix.packed_len).expect("packed length"),
        four.len()
    );
    assert_eq!(u32::from_le_bytes(four), four_prefix.raw_len);
    assert_eq!(
        read_pair(&block.geometry, &four_prefix, &four),
        Err(Error::Size)
    );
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
    assert_eq!(read_bytes(&corrupt, &corrupt_geometry), Err(Error::Unpack));

    let plus = raw_len + 1;
    let mut shorter = packed.clone();
    shorter[..4].copy_from_slice(&plus.to_le_bytes());
    let shorter_geometry =
        verified_geometry(&block.geometry, plus, packed_len, crc32fast::hash(&shorter));
    assert_eq!(read_bytes(&shorter, &shorter_geometry), Err(Error::Unpack));

    let minus = raw_len - 1;
    let mut longer = packed.clone();
    longer[..4].copy_from_slice(&minus.to_le_bytes());
    let longer_geometry =
        verified_geometry(&block.geometry, minus, packed_len, crc32fast::hash(&longer));
    assert_eq!(read_bytes(&longer, &longer_geometry), Err(Error::Unpack));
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
    assert_eq!(read_bytes(&first.packed, &first_geometry), Ok(first.raw));
    assert_eq!(read_bytes(&second.packed, &second_geometry), Ok(second.raw));
    assert_eq!(
        read_bytes(&second.packed, &first_geometry),
        Err(Error::BodyCrc)
    );
    assert_eq!(
        read_bytes(&first.packed, &second_geometry),
        Err(Error::BodyCrc)
    );
}

fn word(bytes: &[u8], at: usize) -> usize {
    usize::try_from(u32::from_le_bytes(
        bytes[at..at + 4].try_into().expect("a u32 word"),
    ))
    .expect("a word index")
}

fn line_ranges(raw: &[u8], index: usize) -> (std::ops::Range<usize>, std::ops::Range<usize>) {
    let lines = word(raw, 0);
    let styles = word(raw, 4);
    let palette_len = word(raw, 8);
    let text_len = word(raw, 12);
    let runs_len = word(raw, 16);
    let layout_len = word(raw, 20);
    let ends_at = crate::lines::HEAD + styles * 4 + palette_len;
    let runs_at = ends_at + lines * 12 + text_len;
    let layout_at = runs_at + runs_len;
    assert_eq!(layout_at + layout_len, raw.len());
    let end = |at: usize, field: usize| word(raw, ends_at + at * 12 + field);
    let start = |field: usize| if index == 0 { 0 } else { end(index - 1, field) };
    (
        runs_at + start(4)..runs_at + end(index, 4),
        layout_at + start(8)..layout_at + end(index, 8),
    )
}

fn line_runs(raw: &[u8], index: usize) -> std::ops::Range<usize> {
    line_ranges(raw, index).0
}

fn line_layout(raw: &[u8], index: usize) -> std::ops::Range<usize> {
    line_ranges(raw, index).1
}

#[test]
fn read_body_reports_a_missing_style_id_on_the_second_line() {
    let (raw, packed, lines) = styled_two_line_record_block();
    let block = RealBlock::new(raw, packed, &lines);
    assert_ne!(block.prefix.base, 0);
    assert_eq!(block.read(), Ok(block.raw.clone()));
    let geometry = block.verified_geometry();
    assert_eq!(geometry.lines().len(), 2);
    assert_eq!(geometry.lines()[0].cells(), 4);
    assert_eq!(geometry.lines()[1].cells(), 2);

    let second = line_runs(&block.raw, 1);
    assert_eq!(&block.raw[second.clone()], &[0, 2, 0]);
    let styles = word(&block.raw, 4);
    assert_eq!(styles, 1);
    let id_at = second.start + 2;
    let mut bad = block.raw.clone();
    bad[id_at] = u8::try_from(styles).expect("the missing style id fits u8");
    assert_eq!(&bad[..id_at], &block.raw[..id_at]);
    assert_eq!(&bad[id_at + 1..], &block.raw[id_at + 1..]);

    let packed = pack_record_body(bad.clone());
    let geometry = write_geometry(&lines).expect("real geometry");
    let raw_len = u32::try_from(bad.len()).expect("raw length");
    let packed_len = u32::try_from(packed.len()).expect("packed length");
    let prefix = prefix_for(&geometry, raw_len, packed_len, crc32fast::hash(&packed));
    let geometry = read_geometry(&geometry, &prefix).expect("verified geometry");
    assert_eq!(read_bytes(&packed, &geometry), Err(Error::Line(1)));
}

mod layout;
