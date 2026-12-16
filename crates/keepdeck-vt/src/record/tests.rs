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
    let bytes = write_prefix(&descriptor, GEOM_CRC, BODY_CRC).expect("the reference record");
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
        assert_eq!(write_prefix(&changed, GEOM_CRC, BODY_CRC), Err(expected));
    }
    let edge = Descriptor {
        base: u64::MAX - 3,
        ..descriptor
    };
    let bytes = write_prefix(&edge, GEOM_CRC, BODY_CRC).expect("the last valid line range");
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
    let bytes = write_prefix(&min, GEOM_CRC, BODY_CRC).expect("the smallest record");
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
    let bytes = write_prefix(&max, GEOM_CRC, BODY_CRC).expect("the largest record");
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
        write_prefix(
            &Descriptor {
                packed_len: 73_819_775,
                record_len: 73_822_895,
                ..max
            },
            GEOM_CRC,
            BODY_CRC
        ),
        Err(Error::Size)
    );
    assert_eq!(
        write_prefix(
            &Descriptor {
                raw_len: MAX_RAW_LEN + 1,
                record_len: 73_822_873,
                ..max
            },
            GEOM_CRC,
            BODY_CRC
        ),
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
    ];
    for expected in mismatches {
        assert_eq!(
            read_prefix(&bytes, &expected),
            Err(Error::WrongRecord),
            "{expected:?}"
        );
    }
}

fn geometry_prefix(lines: u16, bytes: &[u8]) -> Prefix {
    let geom_len = u16::try_from(bytes.len()).expect("a geometry section length");
    let descriptor = Descriptor {
        id: 77,
        base: 1024,
        lines,
        raw_len: 24 + 12 * u32::from(lines),
        packed_len: 5,
        record_len: 48 + u64::from(geom_len) + 5,
    };
    let geom_crc = crc32fast::hash(bytes);
    let prefix = write_prefix(&descriptor, geom_crc, BODY_CRC).expect("a valid prefix");
    read_prefix(&prefix, &descriptor).expect("a verified prefix")
}

fn geometry_with_crc(bytes: &mut [u8], prefix: &Prefix) -> Prefix {
    let mut prefix = *prefix;
    prefix.geom_crc = crc32fast::hash(bytes);
    prefix
}

fn geometry_narrow_wide_and_wrapped() -> Vec<GeometryLine> {
    vec![
        GeometryLine {
            cells: 3,
            width: 20,
            continues: false,
            arrival: 1,
        },
        GeometryLine {
            cells: 5 | WIDE_BIT,
            width: 20,
            continues: false,
            arrival: 1,
        },
        GeometryLine {
            cells: 12,
            width: 7,
            continues: true,
            arrival: 3,
        },
        GeometryLine {
            cells: 0,
            width: 1,
            continues: false,
            arrival: u32::MAX,
        },
    ]
}

#[test]
fn geometry_reads_a_section_without_a_body_and_keeps_arrival_apart() {
    let lines = geometry_narrow_wide_and_wrapped();
    let bytes = write_geometry(&lines).expect("valid geometry");
    assert_eq!(bytes.len(), 4 * 12);
    assert_eq!(
        &bytes[..12],
        &[3, 0, 0, 0, 20, 0, 0, 0, 1, 0, 0, 0],
        "the first line is 12 LE bytes"
    );
    assert_eq!(
        &bytes[24..36],
        &[12, 0, 0, 0, 7, 0, 1, 0, 3, 0, 0, 0],
        "continues and arrival follow the width and reserved byte"
    );
    let prefix = geometry_prefix(lines.len() as u16, &bytes);
    let read = read_geometry(&bytes, &prefix).expect("geometry alone is enough");
    assert_eq!(read, lines);
    assert_eq!(read[0].cells(), 3);
    assert!(!read[0].has_unit());
    assert_eq!(read[1].cells(), 5);
    assert!(read[1].has_unit());
    assert!(read[2].continues);
    assert_eq!(read[2].arrival, 3);
    assert_eq!(read[3].cells(), 0);
    assert_eq!(read[3].arrival, u32::MAX);
}

#[test]
fn geometry_covers_one_to_256_lines() {
    let lines: Vec<GeometryLine> = (0..MAX_LINES)
        .map(|at| GeometryLine {
            cells: if at % 2 == 0 { 1 | WIDE_BIT } else { 0 },
            width: at + 1,
            continues: at % 3 == 0,
            arrival: u32::from(at) + 1,
        })
        .collect();
    let bytes = write_geometry(&lines).expect("256 lines");
    assert_eq!(bytes.len(), 256 * 12);
    let prefix = geometry_prefix(MAX_LINES, &bytes);
    assert_eq!(read_geometry(&bytes, &prefix), Ok(lines));

    assert_eq!(write_geometry(&[]), Err(Error::Size));
    let too_many = vec![
        GeometryLine {
            cells: 0,
            width: 1,
            continues: false,
            arrival: 1,
        };
        257
    ];
    assert_eq!(write_geometry(&too_many), Err(Error::Size));

    for lines in [0, MAX_LINES + 1] {
        let mut bad = prefix;
        bad.lines = lines;
        assert_eq!(
            read_geometry(&bytes, &bad),
            Err(Error::Size),
            "lines {lines}"
        );
    }
}

#[test]
fn read_geometry_checks_lengths_crc_and_every_field_before_use() {
    let lines = geometry_narrow_wide_and_wrapped();
    let bytes = write_geometry(&lines).expect("valid geometry");
    let prefix = geometry_prefix(lines.len() as u16, &bytes);

    for len in 0..bytes.len() {
        assert_eq!(
            read_geometry(&bytes[..len], &prefix),
            Err(Error::Truncated),
            "length {len}"
        );
    }
    let mut longer = bytes.clone();
    longer.push(0);
    assert_eq!(read_geometry(&longer, &prefix), Err(Error::Size));
    for geom_len in [prefix.geom_len - 1, prefix.geom_len + 1] {
        let mut bad = prefix;
        bad.geom_len = geom_len;
        assert_eq!(read_geometry(&bytes, &bad), Err(Error::Size));
    }
    let mut bad = prefix;
    bad.geom_crc ^= 1;
    assert_eq!(read_geometry(&bytes, &bad), Err(Error::GeometryCrc));
    let mut corrupt = bytes.clone();
    corrupt[4] = 0;
    assert_eq!(read_geometry(&corrupt, &prefix), Err(Error::GeometryCrc));

    let valid_prefix = prefix;
    for (patch, expected) in [
        (0, Error::Geometry(0)),
        (1, Error::Geometry(0)),
        (2, Error::Geometry(0)),
        (3, Error::Geometry(0)),
        (4, Error::Geometry(1)),
    ] {
        let mut patched = bytes.clone();
        match patch {
            0 => patched[4..6].copy_from_slice(&0_u16.to_le_bytes()),
            1 => patched[6] = 2,
            2 => patched[7] = 1,
            3 => patched[8..12].copy_from_slice(&0_u32.to_le_bytes()),
            4 => patched[12 + 4..12 + 6].copy_from_slice(&0_u16.to_le_bytes()),
            _ => unreachable!(),
        }
        let patched_prefix = geometry_with_crc(&mut patched, &valid_prefix);
        assert_eq!(
            read_geometry(&patched, &patched_prefix),
            Err(expected),
            "case {patch}"
        );
    }

    let mut wide_without_cells = bytes.clone();
    wide_without_cells[0..4].copy_from_slice(&WIDE_BIT.to_le_bytes());
    let patched_prefix = geometry_with_crc(&mut wide_without_cells, &valid_prefix);
    assert_eq!(
        read_geometry(&wide_without_cells, &patched_prefix),
        Err(Error::Geometry(0))
    );

    let invalid = [
        GeometryLine {
            cells: WIDE_BIT,
            width: 1,
            continues: false,
            arrival: 1,
        },
        GeometryLine {
            cells: 0,
            width: 0,
            continues: false,
            arrival: 1,
        },
        GeometryLine {
            cells: 0,
            width: 1,
            continues: false,
            arrival: 0,
        },
    ];
    for (at, line) in invalid.into_iter().enumerate() {
        let mut lines = geometry_narrow_wide_and_wrapped();
        lines[at] = line;
        assert_eq!(
            write_geometry(&lines),
            Err(Error::Geometry(at)),
            "invalid line {at}"
        );
    }
}
