use crate::lines::{
    gap_overwrite_record_block, narrowed_cluster_record_block, pack_record_body,
    packed_record_block, styled_two_line_record_block, two_packed_record_blocks,
};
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

fn word(bytes: &[u8], at: usize) -> usize {
    usize::try_from(u32::from_le_bytes(
        bytes[at..at + 4].try_into().expect("a u32 word"),
    ))
    .expect("a word index")
}

fn line_runs(raw: &[u8], index: usize) -> std::ops::Range<usize> {
    let lines = word(raw, 0);
    let styles = word(raw, 4);
    let palette_len = word(raw, 8);
    let text_len = word(raw, 12);
    let runs_len = word(raw, 16);
    let layout_len = word(raw, 20);
    let ends_at = crate::lines::HEAD + styles * 4 + palette_len;
    let runs_at = ends_at + lines * 12 + text_len;
    assert_eq!(runs_at + runs_len + layout_len, raw.len());
    let end = |at: usize| word(raw, ends_at + at * 12 + 4);
    let start = if index == 0 { 0 } else { end(index - 1) };
    let stop = end(index);
    runs_at + start..runs_at + stop
}

fn line_layout(raw: &[u8], index: usize) -> std::ops::Range<usize> {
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
    let end = |at: usize| word(raw, ends_at + at * 12 + 8);
    let start = if index == 0 { 0 } else { end(index - 1) };
    let stop = end(index);
    layout_at + start..layout_at + stop
}

fn words(values: &[u32]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect()
}

fn encode_ends(rows: &[[u32; 3]]) -> Vec<u8> {
    rows.iter()
        .flat_map(|row| row.iter().flat_map(|value| value.to_le_bytes()))
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn raw_body(
    lines: u32,
    styles: u32,
    offsets: &[u32],
    palette: &[u8],
    ends: &[[u32; 3]],
    text: &[u8],
    runs: &[u8],
    layout: &[u8],
) -> Vec<u8> {
    let lengths = [
        lines,
        styles,
        palette.len() as u32,
        text.len() as u32,
        runs.len() as u32,
        layout.len() as u32,
    ];
    let offsets = words(offsets);
    let ends = encode_ends(ends);
    let mut body = Vec::new();
    for length in lengths {
        body.extend_from_slice(&length.to_le_bytes());
    }
    for part in [
        offsets.as_slice(),
        palette,
        ends.as_slice(),
        text,
        runs,
        layout,
    ] {
        body.extend_from_slice(part);
    }
    body
}

fn varint(mut value: u64) -> Vec<u8> {
    let mut bytes = Vec::new();
    loop {
        let byte = (value & 0x7f) as u8;
        value >>= 7;
        if value == 0 {
            bytes.push(byte);
            return bytes;
        }
        bytes.push(byte | 0x80);
    }
}

fn layout_entry(delta: u64, kind: u8, value: u64, style: Option<u64>) -> Vec<u8> {
    let mut bytes = varint(delta);
    bytes.push(kind);
    bytes.extend(varint(value));
    if let Some(style) = style {
        bytes.extend(varint(style));
    }
    bytes
}

fn synthetic_block(raw: Vec<u8>, lines: &[GeometryLine]) -> RealBlock {
    let packed = pack_record_body(raw.clone());
    RealBlock::new(raw, packed, lines)
}

fn unit_block(cells: u32, width: u16, unit: u64) -> RealBlock {
    let layout = layout_entry(0, 2, unit, None);
    let raw = raw_body(
        1,
        0,
        &[],
        &[],
        &[[3, 0, u32::try_from(layout.len()).expect("layout length")]],
        "中".as_bytes(),
        b"",
        &layout,
    );
    synthetic_block(
        raw,
        &[GeometryLine {
            cells: cells | WIDE_BIT,
            width,
            continues: false,
            arrival: 1,
        }],
    )
}

fn gap_cluster_block(gap: u64, width: u16) -> RealBlock {
    let mut layout = layout_entry(0, 3, gap, Some(0));
    layout.extend(layout_entry(0, 2, 2, None));
    layout.extend(layout_entry(0, 1, 3, None));
    let text = "कोः".as_bytes();
    let raw = raw_body(
        1,
        1,
        &[0],
        &[0; 6],
        &[[
            u32::try_from(text.len()).expect("text length"),
            0,
            u32::try_from(layout.len()).expect("layout length"),
        ]],
        text,
        b"",
        &layout,
    );
    synthetic_block(
        raw,
        &[GeometryLine {
            cells: 2 | WIDE_BIT,
            width,
            continues: false,
            arrival: 1,
        }],
    )
}

fn control_parts() -> (Vec<u8>, Vec<GeometryLine>) {
    let layout = [0, 3, 1, 0, 0, 2, 2];
    let raw = raw_body(
        2,
        1,
        &[0],
        &[0; 6],
        &[[1, 0, 0], [4, 0, 7]],
        "a中".as_bytes(),
        b"",
        &layout,
    );
    let lines = [
        GeometryLine {
            cells: 1,
            width: 4,
            continues: false,
            arrival: 1,
        },
        GeometryLine {
            cells: 2 | WIDE_BIT,
            width: 4,
            continues: false,
            arrival: 1,
        },
    ];
    (raw, lines.to_vec())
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
    assert_eq!(read_body(&packed, &geometry), Err(Error::Line(1)));
}

#[test]
fn read_body_accepts_cluster_unit_and_gap_width_examples() {
    let (raw, packed, lines) = narrowed_cluster_record_block();
    assert_eq!(lines[0].width, 2);
    assert_eq!(lines[0].cells(), 5);
    assert!(lines[0].has_unit());
    assert_eq!(&raw[line_layout(&raw, 0)], &[1, 3, 1, 0, 0, 2, 3, 0, 1, 3]);
    let block = RealBlock::new(raw, packed, &lines);
    assert_eq!(block.read(), Ok(block.raw.clone()));

    let (raw, packed, lines) = gap_overwrite_record_block();
    assert_eq!(lines[0].width, 4);
    assert_eq!(lines[0].cells(), 5);
    assert!(lines[0].has_unit());
    assert_eq!(&raw[line_layout(&raw, 0)], &[2, 3, 2, 0, 0, 2, 2, 0, 1, 3]);
    let block = RealBlock::new(raw, packed, &lines);
    assert_eq!(block.read(), Ok(block.raw.clone()));
}

#[test]
fn read_body_rejects_unit_and_gap_width_violations() {
    assert_eq!(unit_block(65, 2, 65).read(), Err(Error::Line(0)));
    assert_eq!(unit_block(3, 2, 3).read(), Err(Error::Line(0)));

    let span = crate::width::span("कोः", usize::MAX);
    assert_eq!(span, 3);
    assert_eq!(gap_cluster_block(2, 2).read(), Err(Error::Line(0)));
    assert_eq!(
        gap_cluster_block(span as u64, 4).read(),
        Err(Error::Line(0))
    );
}

#[test]
fn read_body_validates_layout_against_geometry_and_reports_line() {
    let (raw, lines) = control_parts();
    let control = synthetic_block(raw.clone(), &lines);
    assert_eq!(control.read(), Ok(raw.clone()));

    let mut wrong_gap_style = raw.clone();
    let layout = line_layout(&wrong_gap_style, 1);
    let style_at = layout.start + 3;
    assert_eq!(wrong_gap_style[style_at], 0);
    wrong_gap_style[style_at] = 1;
    assert_eq!(&wrong_gap_style[..style_at], &raw[..style_at]);
    assert_eq!(&wrong_gap_style[style_at + 1..], &raw[style_at + 1..]);
    assert_eq!(
        synthetic_block(wrong_gap_style, &lines).read(),
        Err(Error::Line(1))
    );

    let mut no_unit_geometry = lines.clone();
    no_unit_geometry[1].cells = 2;
    assert_eq!(
        synthetic_block(raw.clone(), &no_unit_geometry).read(),
        Err(Error::Line(1))
    );

    let raw_without_unit = raw_body(
        2,
        1,
        &[0],
        &[0; 6],
        &[[1, 0, 0], [4, 0, 0]],
        "a中".as_bytes(),
        b"",
        b"",
    );
    let geometry_with_unit = [
        GeometryLine {
            cells: 1,
            width: 4,
            continues: false,
            arrival: 1,
        },
        GeometryLine {
            cells: 1 | WIDE_BIT,
            width: 4,
            continues: false,
            arrival: 1,
        },
    ];
    assert_eq!(
        synthetic_block(raw_without_unit, &geometry_with_unit).read(),
        Err(Error::Line(1))
    );

    let mut bad_exception = raw.clone();
    let layout = line_layout(&bad_exception, 1);
    let unit_kind_at = layout.start + 5;
    assert_eq!(bad_exception[unit_kind_at], 2);
    bad_exception[unit_kind_at] = 4;
    assert_eq!(&bad_exception[..unit_kind_at], &raw[..unit_kind_at]);
    assert_eq!(&bad_exception[unit_kind_at + 1..], &raw[unit_kind_at + 1..]);
    assert_eq!(
        synthetic_block(bad_exception, &lines).read(),
        Err(Error::Line(1))
    );

    let missing_text = raw_body(
        2,
        1,
        &[0],
        &[0; 6],
        &[[1, 0, 0], [1, 0, 7]],
        b"a",
        b"",
        &[0, 3, 1, 0, 0, 2, 2],
    );
    assert_eq!(
        synthetic_block(missing_text, &lines).read(),
        Err(Error::Line(1))
    );

    let trailing_exception = raw_body(
        2,
        1,
        &[0],
        &[0; 6],
        &[[1, 0, 0], [4, 0, 8]],
        "a中".as_bytes(),
        b"",
        &[0, 3, 1, 0, 0, 2, 2, 0],
    );
    assert_eq!(
        synthetic_block(trailing_exception, &lines).read(),
        Err(Error::Line(1))
    );
}
