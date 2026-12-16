use crate::lines::packed_record_block;
use crate::record::*;

fn body_prefix(raw_len: u32, packed_len: u32, body_crc: u32) -> Prefix {
    let descriptor = Descriptor {
        id: 9,
        base: 100,
        lines: 1,
        raw_len,
        packed_len,
        record_len: 48 + 12 + u64::from(packed_len),
    };
    let prefix = write_prefix(&descriptor, 0x11223344, body_crc).expect("a valid prefix");
    read_prefix(&prefix, &descriptor).expect("a verified prefix")
}

#[test]
fn read_body_round_trips_a_real_packed_block() {
    let (raw, packed) = packed_record_block();
    let raw_len = u32::try_from(raw.len()).expect("raw length");
    let packed_len = u32::try_from(packed.len()).expect("packed length");
    let prefix = body_prefix(raw_len, packed_len, crc32fast::hash(&packed));
    assert_eq!(read_body(&packed, &prefix), Ok(raw));
}

#[test]
fn read_body_rejects_lengths_crc_embedded_size_and_prefixes() {
    let (raw, packed) = packed_record_block();
    let raw_len = u32::try_from(raw.len()).expect("raw length");
    let packed_len = u32::try_from(packed.len()).expect("packed length");
    let prefix = body_prefix(raw_len, packed_len, crc32fast::hash(&packed));

    for len in 0..packed.len() {
        assert_eq!(
            read_body(&packed[..len], &prefix),
            Err(Error::Truncated),
            "length {len}"
        );
    }
    let mut longer = packed.clone();
    longer.push(0);
    assert_eq!(read_body(&longer, &prefix), Err(Error::Size));

    let mut corrupt = packed.clone();
    *corrupt.last_mut().expect("a packed body") ^= 0xff;
    assert_eq!(read_body(&corrupt, &prefix), Err(Error::BodyCrc));

    let mut huge = packed.clone();
    huge[..4].copy_from_slice(&u32::MAX.to_le_bytes());
    let huge_prefix = body_prefix(raw_len, packed_len, crc32fast::hash(&huge));
    assert_eq!(read_body(&huge, &huge_prefix), Err(Error::Size));

    let mut small = packed.clone();
    small[..4].copy_from_slice(&(raw_len - 1).to_le_bytes());
    let small_prefix = body_prefix(raw_len, packed_len, crc32fast::hash(&small));
    assert_eq!(read_body(&small, &small_prefix), Err(Error::Size));

    for (changed, expected) in [
        (Prefix { lines: 0, ..prefix }, Error::Size),
        (
            Prefix {
                geom_len: 11,
                ..prefix
            },
            Error::Size,
        ),
        (
            Prefix {
                raw_len: u32::MAX,
                ..prefix
            },
            Error::Size,
        ),
        (
            Prefix {
                packed_len: 4,
                ..prefix
            },
            Error::Size,
        ),
        (
            Prefix {
                base: u64::MAX,
                ..prefix
            },
            Error::Range,
        ),
        (
            Prefix {
                packed_len: packed_len - 1,
                ..prefix
            },
            Error::Size,
        ),
        (
            Prefix {
                packed_len: packed_len + 1,
                ..prefix
            },
            Error::Truncated,
        ),
    ] {
        assert_eq!(read_body(&packed, &changed), Err(expected), "{changed:?}");
    }
}

#[test]
fn read_body_rejects_bad_streams_and_wrong_output_lengths() {
    let (raw, packed) = packed_record_block();
    let raw_len = u32::try_from(raw.len()).expect("raw length");
    let packed_len = u32::try_from(packed.len()).expect("packed length");

    let mut corrupt = packed.clone();
    corrupt[4..].fill(0xff);
    let corrupt_prefix = body_prefix(raw_len, packed_len, crc32fast::hash(&corrupt));
    assert_eq!(read_body(&corrupt, &corrupt_prefix), Err(Error::Unpack));

    let plus = raw_len + 1;
    let mut shorter = packed.clone();
    shorter[..4].copy_from_slice(&plus.to_le_bytes());
    let shorter_prefix = body_prefix(plus, packed_len, crc32fast::hash(&shorter));
    assert_eq!(read_body(&shorter, &shorter_prefix), Err(Error::Unpack));

    let minus = raw_len - 1;
    let mut longer = packed.clone();
    longer[..4].copy_from_slice(&minus.to_le_bytes());
    let longer_prefix = body_prefix(minus, packed_len, crc32fast::hash(&longer));
    assert_eq!(read_body(&longer, &longer_prefix), Err(Error::Unpack));
}
