use super::{line_layout, RealBlock};
use crate::lines::{
    gap_overwrite_record_block, narrowed_cluster_record_block, pack_record_body, put_varint,
};
use crate::record::*;
use crate::test_raw::raw;

fn layout_entry(delta: u64, kind: u8, value: u64, style: Option<u64>) -> Vec<u8> {
    let mut bytes = Vec::new();
    put_varint(&mut bytes, delta);
    bytes.push(kind);
    put_varint(&mut bytes, value);
    if let Some(style) = style {
        put_varint(&mut bytes, style);
    }
    bytes
}

fn synthetic_block(raw: Vec<u8>, lines: &[GeometryLine]) -> RealBlock {
    let packed = pack_record_body(raw.clone());
    RealBlock::new(raw, packed, lines)
}

fn unit_block(cells: u32, width: u16, unit: u64) -> RealBlock {
    let layout = layout_entry(0, 2, unit, None);
    let raw = raw(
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
            filled: false,
            arrival: 1,
        }],
    )
}

fn gap_cluster_block(gap: u64, width: u16) -> RealBlock {
    let mut layout = layout_entry(0, 3, gap, Some(0));
    layout.extend(layout_entry(0, 2, 2, None));
    layout.extend(layout_entry(0, 1, 3, None));
    let text = "कोः".as_bytes();
    let raw = raw(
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
            filled: false,
            arrival: 1,
        }],
    )
}

fn control_parts() -> (Vec<u8>, Vec<GeometryLine>) {
    let layout = [0, 3, 1, 0, 0, 2, 2];
    let raw = raw(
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
            filled: false,
            arrival: 1,
        },
        GeometryLine {
            cells: 2 | WIDE_BIT,
            width: 4,
            continues: false,
            filled: false,
            arrival: 1,
        },
    ];
    (raw, lines.to_vec())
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
    let valid = unit_block(2, 2, 2);
    assert_eq!(valid.read(), Ok(valid.raw));
    assert_eq!(unit_block(65, 2, 65).read(), Err(Error::Line(0)));
    assert_eq!(unit_block(3, 2, 3).read(), Err(Error::Line(0)));

    let span = crate::width::span("कोः", usize::MAX);
    assert_eq!(span, 3);
    let valid = gap_cluster_block(1, 2);
    assert_eq!(valid.read(), Ok(valid.raw));
    assert_eq!(gap_cluster_block(2, 2).read(), Err(Error::Line(0)));
    let valid = gap_cluster_block(2, 4);
    assert_eq!(valid.read(), Ok(valid.raw));
    assert_eq!(
        gap_cluster_block(span as u64, 4).read(),
        Err(Error::Line(0))
    );
}

#[test]
fn read_body_validates_layout_against_geometry_and_reports_line() {
    let (control_raw, lines) = control_parts();
    let control = synthetic_block(control_raw.clone(), &lines);
    assert_eq!(control.read(), Ok(control_raw.clone()));

    let mut wrong_gap_style = control_raw.clone();
    let layout = line_layout(&wrong_gap_style, 1);
    let style_at = layout.start + 3;
    assert_eq!(wrong_gap_style[style_at], 0);
    wrong_gap_style[style_at] = 1;
    assert_eq!(&wrong_gap_style[..style_at], &control_raw[..style_at]);
    assert_eq!(
        &wrong_gap_style[style_at + 1..],
        &control_raw[style_at + 1..]
    );
    assert_eq!(
        synthetic_block(wrong_gap_style, &lines).read(),
        Err(Error::Line(1))
    );

    let mut no_unit_geometry = lines.clone();
    no_unit_geometry[1].cells = 2;
    assert_eq!(
        synthetic_block(control_raw.clone(), &no_unit_geometry).read(),
        Err(Error::Line(1))
    );

    let raw_without_unit = raw(
        2,
        1,
        &[0],
        &[0; 6],
        &[[1, 0, 0], [4, 0, 0]],
        "a中".as_bytes(),
        b"",
        b"",
    );
    let geometry_without_unit = [
        GeometryLine {
            cells: 1,
            width: 4,
            continues: false,
            filled: false,
            arrival: 1,
        },
        GeometryLine {
            cells: 1,
            width: 4,
            continues: false,
            filled: false,
            arrival: 1,
        },
    ];
    assert!(!geometry_without_unit[1].has_unit());
    let without_unit = synthetic_block(raw_without_unit.clone(), &geometry_without_unit);
    assert_eq!(without_unit.read(), Ok(raw_without_unit.clone()));

    let mut geometry_with_unit = geometry_without_unit;
    geometry_with_unit[1].cells |= WIDE_BIT;
    assert!(geometry_with_unit[1].has_unit());
    assert_eq!(
        synthetic_block(raw_without_unit, &geometry_with_unit).read(),
        Err(Error::Line(1))
    );

    let mut bad_exception = control_raw.clone();
    let layout = line_layout(&bad_exception, 1);
    let unit_kind_at = layout.start + 5;
    assert_eq!(bad_exception[unit_kind_at], 2);
    bad_exception[unit_kind_at] = 4;
    assert_eq!(&bad_exception[..unit_kind_at], &control_raw[..unit_kind_at]);
    assert_eq!(
        &bad_exception[unit_kind_at + 1..],
        &control_raw[unit_kind_at + 1..]
    );
    assert_eq!(
        synthetic_block(bad_exception, &lines).read(),
        Err(Error::Line(1))
    );

    let missing_text = raw(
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

    let trailing_exception = raw(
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
