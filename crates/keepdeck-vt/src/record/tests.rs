use super::*;

const REFERENCE_BYTES: [u8; PREFIX_LEN] = [
    0x4b, 0x44, 0x48, 0x31, 0x01, 0x00, 0x00, 0x00, 0x08, 0x07, 0x06, 0x05, 0x04, 0x03, 0x02, 0x01,
    0x18, 0x17, 0x16, 0x15, 0x14, 0x13, 0x12, 0x11, 0x03, 0x00, 0x24, 0x00, 0x80, 0x00, 0x00, 0x00,
    0x40, 0x00, 0x00, 0x00, 0xd4, 0xc3, 0xb2, 0xa1, 0x18, 0x07, 0xf6, 0xe5, 0x91, 0xbe, 0x7b, 0xe7,
];

const GEOM_CRC: u32 = 0xa1b2c3d4;
const BODY_CRC: u32 = 0xe5f60718;

fn reference_descriptor() -> Descriptor {
    Descriptor {
        id: 0x0102030405060708,
        base: 0x1112131415161718,
        lines: 3,
        raw_len: 128,
        packed_len: 64,
        record_len: 148,
        geom_crc: GEOM_CRC,
        body_crc: BODY_CRC,
    }
}

fn reference_prefix() -> Prefix {
    Prefix {
        id: 0x0102030405060708,
        base: 0x1112131415161718,
        lines: 3,
        geom_len: 36,
        raw_len: 128,
        packed_len: 64,
        geom_crc: GEOM_CRC,
        body_crc: BODY_CRC,
    }
}

fn with_crc(mut bytes: [u8; PREFIX_LEN]) -> [u8; PREFIX_LEN] {
    let crc = crc32fast::hash(&bytes[..44]);
    bytes[44..48].copy_from_slice(&crc.to_le_bytes());
    bytes
}

#[test]
fn the_reference_prefix_writes_and_reads_back() {
    let descriptor = reference_descriptor();
    let bytes = write_prefix(&descriptor).expect("the reference record");
    assert_eq!(bytes, REFERENCE_BYTES);
    assert_eq!(
        read_prefix(&REFERENCE_BYTES, &descriptor),
        Ok(reference_prefix())
    );
    let mut with_body = REFERENCE_BYTES.to_vec();
    with_body.extend_from_slice(&[0; 64]);
    assert_eq!(read_prefix(&with_body, &descriptor), Ok(reference_prefix()));
}

#[test]
fn read_prefix_rejects_truncation_constants_and_corruption() {
    let descriptor = reference_descriptor();
    for len in 0..PREFIX_LEN {
        assert_eq!(
            read_prefix(&REFERENCE_BYTES[..len], &descriptor),
            Err(Error::Truncated),
            "length {len}"
        );
    }
    for (at, value, expected) in [
        (0, b'X', Error::Magic),
        (1, b'X', Error::Magic),
        (2, b'X', Error::Magic),
        (3, b'X', Error::Magic),
        (4, 2, Error::Version),
        (5, 1, Error::Version),
        (6, 1, Error::Reserved),
        (7, 1, Error::Reserved),
    ] {
        let mut bytes = REFERENCE_BYTES;
        bytes[at] = value;
        assert_eq!(read_prefix(&bytes, &descriptor), Err(expected), "byte {at}");
        let bytes = with_crc(bytes);
        assert_eq!(
            read_prefix(&bytes, &descriptor),
            Err(expected),
            "byte {at} with crc"
        );
    }
    for at in 8..PREFIX_LEN {
        let mut bytes = REFERENCE_BYTES;
        bytes[at] ^= 0x80;
        assert_eq!(
            read_prefix(&bytes, &descriptor),
            Err(Error::PrefixCrc),
            "corrupt byte {at}"
        );
    }
}

fn corrupted(patch: impl FnOnce(&mut [u8; PREFIX_LEN])) -> [u8; PREFIX_LEN] {
    let mut bytes = REFERENCE_BYTES;
    patch(&mut bytes);
    with_crc(bytes)
}

fn read_reference(bytes: [u8; PREFIX_LEN]) -> Result<Prefix, Error> {
    read_prefix(&bytes, &reference_descriptor())
}

#[test]
fn read_prefix_rejects_invalid_fields_even_with_a_fresh_crc() {
    assert_eq!(
        read_reference(corrupted(
            |b| b[24..26].copy_from_slice(&0_u16.to_le_bytes())
        )),
        Err(Error::Size)
    );
    assert_eq!(
        read_reference(corrupted(
            |b| b[24..26].copy_from_slice(&257_u16.to_le_bytes())
        )),
        Err(Error::Size)
    );
    assert_eq!(
        read_reference(corrupted(
            |b| b[26..28].copy_from_slice(&35_u16.to_le_bytes())
        )),
        Err(Error::Size)
    );
    assert_eq!(
        read_reference(corrupted(
            |b| b[28..32].copy_from_slice(&59_u32.to_le_bytes())
        )),
        Err(Error::Size)
    );
    assert_eq!(
        read_reference(corrupted(|b| {
            b[28..32].copy_from_slice(&(MAX_RAW_LEN + 1).to_le_bytes());
        })),
        Err(Error::Size)
    );
    assert_eq!(
        read_reference(corrupted(
            |b| b[32..36].copy_from_slice(&4_u32.to_le_bytes())
        )),
        Err(Error::Size)
    );
    assert_eq!(
        read_reference(corrupted(
            |b| b[32..36].copy_from_slice(&165_u32.to_le_bytes())
        )),
        Err(Error::Size)
    );
    assert_eq!(
        read_reference(corrupted(|b| {
            b[16..24].copy_from_slice(&(u64::MAX - 2).to_le_bytes());
        })),
        Err(Error::Range)
    );
}

#[test]
fn write_prefix_enforces_the_same_bounds_on_the_descriptor() {
    let descriptor = reference_descriptor();
    for (changed, expected) in [
        (
            Descriptor {
                lines: 0,
                ..descriptor
            },
            Error::Size,
        ),
        (
            Descriptor {
                lines: 257,
                ..descriptor
            },
            Error::Size,
        ),
        (
            Descriptor {
                raw_len: 59,
                ..descriptor
            },
            Error::Size,
        ),
        (
            Descriptor {
                raw_len: MAX_RAW_LEN + 1,
                ..descriptor
            },
            Error::Size,
        ),
        (
            Descriptor {
                packed_len: 4,
                ..descriptor
            },
            Error::Size,
        ),
        (
            Descriptor {
                packed_len: 165,
                ..descriptor
            },
            Error::Size,
        ),
        (
            Descriptor {
                base: u64::MAX - 2,
                ..descriptor
            },
            Error::Range,
        ),
        (
            Descriptor {
                record_len: 149,
                ..descriptor
            },
            Error::WrongRecord,
        ),
    ] {
        assert_eq!(write_prefix(&changed), Err(expected));
    }
    let edge = Descriptor {
        base: u64::MAX - 3,
        ..descriptor
    };
    let bytes = write_prefix(&edge).expect("the last valid line range");
    assert_eq!(
        read_prefix(&bytes, &edge),
        Ok(Prefix {
            base: edge.base,
            ..reference_prefix()
        })
    );
}

#[test]
fn write_prefix_accepts_the_record_size_limits_without_a_body() {
    assert_eq!(MAX_RAW_LEN, 67_108_864);
    let min = Descriptor {
        lines: 1,
        raw_len: 36,
        packed_len: 5,
        record_len: 65,
        ..reference_descriptor()
    };
    let bytes = write_prefix(&min).expect("the smallest record");
    assert_eq!(
        read_prefix(&bytes, &min),
        Ok(Prefix {
            lines: 1,
            geom_len: 12,
            raw_len: 36,
            packed_len: 5,
            ..reference_prefix()
        })
    );

    let max = Descriptor {
        lines: 256,
        raw_len: MAX_RAW_LEN,
        packed_len: 73_819_774,
        record_len: 73_822_894,
        ..reference_descriptor()
    };
    let bytes = write_prefix(&max).expect("the largest record");
    assert_eq!(
        read_prefix(&bytes, &max),
        Ok(Prefix {
            lines: 256,
            geom_len: 3072,
            raw_len: MAX_RAW_LEN,
            packed_len: 73_819_774,
            ..reference_prefix()
        })
    );
    assert_eq!(
        write_prefix(&Descriptor {
            packed_len: 73_819_775,
            record_len: 73_822_895,
            ..max
        }),
        Err(Error::Size)
    );
    assert_eq!(
        write_prefix(&Descriptor {
            raw_len: MAX_RAW_LEN + 1,
            record_len: 73_822_873,
            ..max
        }),
        Err(Error::Size)
    );
}

#[test]
fn read_prefix_requires_the_full_record_descriptor() {
    let descriptor = reference_descriptor();
    let bytes = REFERENCE_BYTES;
    let mismatches = [
        Descriptor {
            id: descriptor.id + 1,
            ..descriptor
        },
        Descriptor {
            base: descriptor.base + 1,
            ..descriptor
        },
        Descriptor {
            lines: 2,
            record_len: 136,
            ..descriptor
        },
        Descriptor {
            raw_len: 129,
            ..descriptor
        },
        Descriptor {
            packed_len: 65,
            record_len: 149,
            ..descriptor
        },
        Descriptor {
            record_len: 149,
            ..descriptor
        },
        Descriptor {
            record_len: PREFIX_LEN as u64,
            ..descriptor
        },
        Descriptor {
            geom_crc: descriptor.geom_crc ^ 1,
            ..descriptor
        },
        Descriptor {
            body_crc: descriptor.body_crc ^ 1,
            ..descriptor
        },
    ];
    for expected in mismatches {
        assert_eq!(
            read_prefix(&bytes, &expected),
            Err(Error::WrongRecord),
            "{expected:?}"
        );
    }
}

mod geometry;

mod body;

mod parts;
mod spill;
pub(crate) use parts::check_parts_limit;
pub(crate) use spill::check_prepared_spill;

mod prefix;
