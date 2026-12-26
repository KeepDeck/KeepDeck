use super::BODY_CRC;
use crate::lines::PIECE;
use crate::record::*;

fn geometry_prefix(lines: u16, bytes: &[u8]) -> Prefix {
    let geom_len = u16::try_from(bytes.len()).expect("a geometry section length");
    let geom_crc = crc32fast::hash(bytes);
    let descriptor = Descriptor {
        id: 77,
        base: 1024,
        lines,
        raw_len: 24 + 12 * u32::from(lines),
        packed_len: 5,
        record_len: 48 + u64::from(geom_len) + 5,
        geom_crc,
        body_crc: BODY_CRC,
    };
    let prefix = write_prefix(&descriptor).expect("a valid prefix");
    read_prefix(&prefix, &descriptor).expect("a verified prefix")
}

fn geometry_with_crc(bytes: &mut [u8], prefix: &Prefix) -> Prefix {
    let mut prefix = *prefix;
    prefix.geom_crc = crc32fast::hash(bytes);
    prefix
}

fn geometry_error(bytes: &[u8], prefix: &Prefix) -> Error {
    read_geometry(bytes, prefix).map(|_| ()).unwrap_err()
}

fn geometry_narrow_wide_and_wrapped() -> Vec<GeometryLine> {
    vec![
        GeometryLine {
            cells: 3,
            width: 20,
            continues: false,
            filled: false,
            arrival: 1,
        },
        GeometryLine {
            cells: 5 | WIDE_BIT,
            width: 20,
            continues: false,
            filled: true,
            arrival: 1,
        },
        GeometryLine {
            cells: 12,
            width: 7,
            continues: true,
            filled: false,
            arrival: 3,
        },
        GeometryLine {
            cells: 0,
            width: 1,
            continues: false,
            filled: false,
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
        &bytes[12..24],
        &[5, 0, 0, 0x80, 20, 0, 0, 1, 1, 0, 0, 0],
        "filled is the byte after continues"
    );
    assert_eq!(
        &bytes[24..36],
        &[12, 0, 0, 0, 7, 0, 1, 0, 3, 0, 0, 0],
        "continues, filled and arrival follow the width"
    );
    let prefix = geometry_prefix(lines.len() as u16, &bytes);
    let read = read_geometry(&bytes, &prefix).expect("geometry alone is enough");
    assert_eq!(read.lines(), lines.as_slice());
    let lines = read.lines();
    assert_eq!(lines[0].cells(), 3);
    assert!(!lines[0].has_unit());
    assert_eq!(lines[1].cells(), 5);
    assert!(lines[1].has_unit());
    assert!(lines[2].continues);
    assert!(lines[1].filled && !lines[2].filled);
    assert_eq!(lines[2].arrival, 3);
    assert_eq!(lines[3].cells(), 0);
    assert_eq!(lines[3].arrival, u32::MAX);
}

#[test]
fn geometry_covers_one_to_256_lines() {
    let lines: Vec<GeometryLine> = (0..MAX_LINES)
        .map(|at| GeometryLine {
            cells: if at % 2 == 1 { 1 | WIDE_BIT } else { 0 },
            width: at + 1,
            continues: at % 3 == 0,
            filled: at % 4 == 0,
            arrival: u32::from(at) + 1,
        })
        .collect();
    let bytes = write_geometry(&lines).expect("256 lines");
    assert_eq!(bytes.len(), 256 * 12);
    assert_eq!(
        &bytes[12..24],
        &[1, 0, 0, 0x80, 2, 0, 0, 0, 2, 0, 0, 0],
        "the second line's wide bit is the top byte of its raw cells word"
    );

    for len in 1..=usize::from(MAX_LINES) {
        let part = &lines[..len];
        let bytes = write_geometry(part).expect("1..=256 lines");
        assert_eq!(bytes.len(), len * 12, "lines {len}");
        if len >= 2 {
            assert_eq!(
                &bytes[12..24],
                &[1, 0, 0, 0x80, 2, 0, 0, 0, 2, 0, 0, 0],
                "raw second line with {len} lines"
            );
        }
        let prefix = geometry_prefix(len as u16, &bytes);
        let geometry = read_geometry(&bytes, &prefix).expect("1..=256 lines");
        assert_eq!(geometry.lines(), part);
    }

    let prefix = geometry_prefix(MAX_LINES, &bytes);
    assert_eq!(write_geometry(&[]), Err(Error::Size));
    let too_many = vec![
        GeometryLine {
            cells: 0,
            width: 1,
            continues: false,
            filled: false,
            arrival: 1,
        };
        257
    ];
    assert_eq!(write_geometry(&too_many), Err(Error::Size));

    for lines in [0, MAX_LINES + 1] {
        let mut bad = prefix;
        bad.lines = lines;
        assert_eq!(geometry_error(&bytes, &bad), Error::Size, "lines {lines}");
    }
}

#[test]
fn read_geometry_checks_lengths_crc_and_every_field_before_use() {
    let lines = geometry_narrow_wide_and_wrapped();
    let bytes = write_geometry(&lines).expect("valid geometry");
    let prefix = geometry_prefix(lines.len() as u16, &bytes);

    for len in 0..bytes.len() {
        assert_eq!(
            geometry_error(&bytes[..len], &prefix),
            Error::Truncated,
            "length {len}"
        );
    }
    let mut longer = bytes.clone();
    longer.push(0);
    assert_eq!(geometry_error(&longer, &prefix), Error::Size);
    for geom_len in [prefix.geom_len - 1, prefix.geom_len + 1] {
        let mut bad = prefix;
        bad.geom_len = geom_len;
        assert_eq!(geometry_error(&bytes, &bad), Error::Size);
    }
    let mut bad = prefix;
    bad.geom_crc ^= 1;
    assert_eq!(geometry_error(&bytes, &bad), Error::GeometryCrc);
    let mut corrupt = bytes.clone();
    corrupt[4] = 0;
    assert_eq!(geometry_error(&corrupt, &prefix), Error::GeometryCrc);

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
            2 => patched[7] = 2,
            3 => patched[8..12].copy_from_slice(&0_u32.to_le_bytes()),
            4 => patched[12 + 4..12 + 6].copy_from_slice(&0_u16.to_le_bytes()),
            _ => unreachable!(),
        }
        let patched_prefix = geometry_with_crc(&mut patched, &valid_prefix);
        assert_eq!(
            geometry_error(&patched, &patched_prefix),
            expected,
            "case {patch}"
        );
    }

    let mut wide_without_cells = bytes.clone();
    wide_without_cells[0..4].copy_from_slice(&WIDE_BIT.to_le_bytes());
    let patched_prefix = geometry_with_crc(&mut wide_without_cells, &valid_prefix);
    assert_eq!(
        geometry_error(&wide_without_cells, &patched_prefix),
        Error::Geometry(0)
    );

    let invalid = [
        GeometryLine {
            cells: WIDE_BIT,
            width: 1,
            continues: false,
            filled: false,
            arrival: 1,
        },
        GeometryLine {
            cells: 0,
            width: 0,
            continues: false,
            filled: false,
            arrival: 1,
        },
        GeometryLine {
            cells: 0,
            width: 1,
            continues: false,
            filled: false,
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

#[test]
fn geometry_limits_cells_to_width_times_piece() {
    let width = 7_u16;
    let limit =
        u32::try_from(usize::from(width) * PIECE).expect("the fragment cell limit fits u32");
    let boundary = vec![
        GeometryLine {
            cells: limit,
            width,
            continues: false,
            filled: false,
            arrival: 1,
        },
        GeometryLine {
            cells: limit | WIDE_BIT,
            width,
            continues: false,
            filled: false,
            arrival: 1,
        },
    ];
    let bytes = write_geometry(&boundary).expect("cells exactly at width * PIECE");
    let prefix = geometry_prefix(boundary.len() as u16, &bytes);
    let geometry = read_geometry(&bytes, &prefix).expect("the boundary reads");
    assert_eq!(geometry.lines(), boundary.as_slice());

    let over = GeometryLine {
        cells: limit + 1,
        width,
        continues: false,
        filled: false,
        arrival: 1,
    };
    assert_eq!(write_geometry(&[over]), Err(Error::Geometry(0)));

    let mut corrupt = bytes;
    corrupt[12..16].copy_from_slice(&(limit + 1).to_le_bytes());
    let patched_prefix = geometry_with_crc(&mut corrupt, &prefix);
    assert_eq!(
        geometry_error(&corrupt, &patched_prefix),
        Error::Geometry(1)
    );
}
