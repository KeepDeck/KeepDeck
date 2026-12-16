use std::sync::Arc;

use super::super::{BlockView, Builder};
use super::{check_sections, walk_lines, SectionError};
use crate::lines::style::put_style;
use crate::lines::tests::{printed, styled_line};
use crate::lines::LineShape;
use crate::record::{
    read_body, read_geometry, read_prefix, write_geometry, write_prefix, Descriptor, Error,
    Geometry, GeometryLine,
};
use crate::Cell;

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
fn raw(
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

fn style_palette(count: usize) -> (Vec<u32>, Vec<u8>) {
    let cell = Cell::default();
    let mut offsets = Vec::new();
    let mut palette = Vec::new();
    for _ in 0..count {
        offsets.push(palette.len() as u32);
        put_style(&mut palette, &cell);
    }
    (offsets, palette)
}

fn valid_two_lines() -> Vec<u8> {
    let (offsets, palette) = style_palette(2);
    raw(
        2,
        2,
        &offsets,
        &palette,
        &[[0, 0, 0], [1, 1, 1]],
        b"x",
        b"r",
        b"l",
    )
}

fn set_word(body: &mut [u8], at: usize, value: u32) {
    body[at * 4..(at + 1) * 4].copy_from_slice(&value.to_le_bytes());
}

fn shape(cells: u32) -> LineShape {
    LineShape {
        cells,
        has_unit: false,
        width: 20,
    }
}

fn walk_isolated(body: &[u8]) -> Result<(), SectionError> {
    let sections = super::super::Sections::of(body).expect("a structurally valid body");
    walk_lines(&sections, |_, _, _| Ok(()))
}

#[test]
fn a_real_closed_block_passes_the_shared_sections() {
    let mut builder = Builder::default();
    let mut shapes = Vec::new();
    for rows in [printed(b"", 20, 40), styled_line(0), styled_line(1)] {
        let header = builder.push(&rows);
        shapes.push(LineShape {
            cells: header.cells(),
            has_unit: header.has_unit(),
            width: header.width,
        });
    }
    let raw = builder.close();
    assert_eq!(check_sections(&raw, 3, |i| shapes.get(i).copied()), Ok(()));
    let view = BlockView::of(&raw);
    assert_eq!(view.line(0).text, "");
    assert!(!view.line(1).text.is_empty());
    assert!(!view.palette().offsets.is_empty());
}

#[test]
fn zero_styles_need_an_empty_palette_and_offsets_must_cover_it() {
    let no_styles = raw(1, 0, &[], &[], &[[1, 0, 0]], b"x", b"", b"");
    assert_eq!(check_sections(&no_styles, 1, |_| Some(shape(1))), Ok(()));

    let palette = raw(1, 0, &[], b"x", &[[1, 0, 0]], b"x", b"", b"");
    assert_eq!(
        check_sections(&palette, 1, |_| Some(shape(1))),
        Err(SectionError::Palette)
    );
    for (styles, offsets, palette) in [
        (1, &[0][..], &b""[..]),
        (2, &[1, 2], &b"abc"[..]),
        (2, &[0, 0], &b"ab"[..]),
        (2, &[0, 2], &b"ab"[..]),
        (3, &[0, 2, 1], &b"abcd"[..]),
        (2, &[0, 1], &b"a"[..]),
    ] {
        let body = raw(1, styles, offsets, palette, &[[0, 0, 0]], b"", b"", b"");
        assert_eq!(
            check_sections(&body, 1, |_| Some(shape(1))),
            Err(SectionError::Palette),
            "{styles} {offsets:?} {palette:?}"
        );
    }
}

#[test]
fn lengths_lines_and_overflow_are_checked_before_slicing() {
    let base = raw(2, 0, &[], &[], &[[1, 0, 0], [2, 0, 0]], b"xy", b"", b"");
    let shapes = |index: usize| [1_u32, 1].get(index).copied().map(shape);
    assert_eq!(check_sections(&base, 2, shapes), Ok(()));
    assert_eq!(check_sections(&base, 1, shapes), Err(SectionError::Lines));

    for len in 0..base.len() {
        assert_eq!(
            check_sections(&base[..len], 2, shapes),
            Err(SectionError::Length),
            "section cut at {len}"
        );
    }
    let mut extra = base.clone();
    extra.push(0);
    assert_eq!(check_sections(&extra, 2, shapes), Err(SectionError::Length));

    for word in 0..6 {
        let mut bad = base.clone();
        set_word(&mut bad, word, u32::MAX);
        assert_eq!(
            check_sections(&bad, 2, shapes),
            Err(SectionError::Length),
            "word {word} overflows the section end"
        );
    }
    let zero_lines = raw(0, 0, &[], &[], &[], b"", b"", b"");
    assert_eq!(
        check_sections(&zero_lines, 0, shapes),
        Err(SectionError::Lines)
    );
}

#[test]
fn ends_are_three_monotone_sequences_with_exact_bounds() {
    let base = valid_two_lines();
    assert_eq!(walk_isolated(&base), Ok(()));
    let bytes_with_runs = raw(
        2,
        0,
        &[],
        &[],
        &[[0, 1, 0], [1, 1, 1]],
        b"x",
        b"\xff",
        b"\xfe",
    );
    assert_eq!(walk_isolated(&bytes_with_runs), Ok(()));

    let accepted = raw(
        3,
        0,
        &[],
        &[],
        &[[0, 0, 0], [0, 0, 0], [1, 1, 1]],
        b"x",
        b"r",
        b"l",
    );
    assert_eq!(walk_isolated(&accepted), Ok(()));
    for (stream, decreasing) in [
        (0, [[1, 0, 0], [0, 0, 0], [1, 1, 1]]),
        (1, [[0, 1, 0], [0, 0, 0], [1, 1, 1]]),
        (2, [[0, 0, 1], [0, 0, 0], [1, 1, 1]]),
    ] {
        let bad = raw(3, 0, &[], &[], &decreasing, b"x", b"r", b"l");
        assert_eq!(
            walk_isolated(&bad),
            Err(SectionError::Ends),
            "stream {stream}"
        );
    }

    let (offsets, palette) = style_palette(2);
    for bad in [
        raw(
            2,
            2,
            &offsets,
            &palette,
            &[[2, 0, 0], [2, 0, 0]],
            b"x",
            b"r",
            b"l",
        ),
        raw(
            2,
            2,
            &offsets,
            &palette,
            &[[0, 2, 0], [1, 2, 0]],
            b"x",
            b"r",
            b"l",
        ),
        raw(
            2,
            2,
            &offsets,
            &palette,
            &[[0, 0, 2], [1, 1, 2]],
            b"x",
            b"r",
            b"l",
        ),
        raw(
            2,
            2,
            &offsets,
            &palette,
            &[[0, 1, 1], [1, 1, 1]],
            b"xy",
            b"r",
            b"l",
        ),
        raw(
            2,
            2,
            &offsets,
            &palette,
            &[[0, 0, 0], [2, 0, 1]],
            b"xy",
            b"r",
            b"l",
        ),
        raw(
            2,
            2,
            &offsets,
            &palette,
            &[[0, 0, 0], [2, 1, 0]],
            b"xy",
            b"r",
            b"l",
        ),
    ] {
        assert_eq!(walk_isolated(&bad), Err(SectionError::Ends));
    }
}

#[test]
fn style_content_errors_are_checked_even_for_unused_styles() {
    let mut builder = Builder::default();
    builder.push(&printed(b"plain", 20, 40));
    assert!(builder.view().palette().offsets.is_empty());
    builder.push(&printed(b"\x1b[31mred", 20, 40));
    assert_eq!(builder.view().palette().offsets.len(), 4);
    assert!(!builder.view().palette().bytes.is_empty());

    builder.truncate(1);
    let raw = builder.close();
    let original = raw.as_ref();
    assert_eq!(check_sections(original, 1, |_| Some(shape(5))), Ok(()));
    let view = BlockView::of(original);
    assert_eq!(view.line(0).text, "plain");
    assert!(view.line(0).runs.is_empty());
    assert!(view.line(0).layout.is_empty());
    let palette = view.palette();
    assert_eq!(palette.offsets.len(), 4);
    assert!(!palette.bytes.is_empty());
    assert_eq!(palette.bytes[0], 1);

    let style_at = crate::lines::HEAD + palette.offsets.len();
    let mut bad = original.to_vec();
    assert_eq!(bad[style_at], 1);
    bad[style_at] = 3;
    assert_eq!(&bad[..style_at], &original[..style_at]);
    assert_eq!(&bad[style_at + 1..], &original[style_at + 1..]);
    assert_eq!(
        check_sections(&bad, 1, |_| Some(shape(5))),
        Err(SectionError::Style)
    );
}

#[test]
fn every_line_is_utf8_even_when_the_whole_text_is_valid() {
    let split = raw(
        2,
        0,
        &[],
        &[],
        &[[1, 0, 0], [2, 0, 0]],
        &[0xc3, 0xa9],
        b"",
        b"",
    );
    assert!(std::str::from_utf8(&[0xc3, 0xa9]).is_ok());
    assert_eq!(
        check_sections(&split, 2, |_| Some(shape(1))),
        Err(SectionError::Text)
    );

    let invalid = raw(1, 0, &[], &[], &[[1, 0, 0]], &[0xff], b"", b"");
    assert_eq!(
        check_sections(&invalid, 1, |_| Some(shape(1))),
        Err(SectionError::Text)
    );
}

fn geometry_for(lines: u16, raw_len: u32, packed_len: u32, body_crc: u32) -> Geometry {
    let lines_data = vec![
        GeometryLine {
            cells: 1,
            width: 1,
            continues: false,
            arrival: 1,
        };
        usize::from(lines)
    ];
    let geometry = write_geometry(&lines_data).expect("valid geometry");
    let descriptor = Descriptor {
        id: 1,
        base: 0,
        lines,
        raw_len,
        packed_len,
        record_len: 48
            + u64::try_from(geometry.len()).expect("geometry length")
            + u64::from(packed_len),
    };
    let prefix = write_prefix(&descriptor, crc32fast::hash(&geometry), body_crc).expect("prefix");
    let prefix = read_prefix(&prefix, &descriptor).expect("verified prefix");
    read_geometry(&geometry, &prefix).expect("verified geometry")
}

#[test]
fn read_body_returns_structure_for_a_packed_bad_body() {
    let assert_structure = |bad: Vec<u8>, lines: u16| {
        let job = crate::PackJob {
            made: 1,
            body: Arc::from(bad.as_slice()),
        };
        let packed = crate::pack(&job);
        let packed = packed.bytes.to_vec();
        let raw_len = u32::try_from(bad.len()).expect("raw length");
        let packed_len = u32::try_from(packed.len()).expect("packed length");
        let geometry = geometry_for(lines, raw_len, packed_len, crc32fast::hash(&packed));
        assert_eq!(read_body(&packed, &geometry), Err(Error::Structure));
    };
    let bad = raw(
        2,
        0,
        &[],
        &[],
        &[[1, 0, 0], [2, 0, 0]],
        &[0xc3, 0xa9],
        b"",
        b"",
    );
    assert_structure(bad, 2);
    let (offsets, mut palette) = style_palette(1);
    palette[0] = 3;
    let bad_style = raw(1, 1, &offsets, &palette, &[[0, 0, 0]], b"", b"", b"");
    assert_structure(bad_style, 1);
}

#[test]
fn the_shared_line_walk_passes_index_borrowed_parts_and_styles_without_semantics() {
    let (offsets, palette) = style_palette(2);
    let body = raw(
        2,
        2,
        &offsets,
        &palette,
        &[[1, 1, 1], [2, 2, 2]],
        b"xy",
        b"rl",
        b"uv",
    );
    let sections = super::super::Sections::of(&body).expect("body");
    let mut seen = Vec::new();
    walk_lines(&sections, |index, line, styles| {
        seen.push((
            index,
            line.text.to_owned(),
            line.runs.to_vec(),
            line.layout.to_vec(),
            styles,
        ));
        Ok(())
    })
    .expect("the walk");
    assert_eq!(
        seen,
        [
            (0, "x".to_owned(), b"r".to_vec(), b"u".to_vec(), 2),
            (1, "y".to_owned(), b"l".to_vec(), b"v".to_vec(), 2),
        ]
    );
}

#[test]
fn runs_past_the_second_lines_cells_report_line_one() {
    let (offsets, palette) = style_palette(1);
    let runs = b"\x00\x02\x00\x00\x01\x00";
    let body = raw(
        2,
        1,
        &offsets,
        &palette,
        &[[4, 3, 0], [5, 6, 0]],
        b"longx",
        runs,
        b"",
    );
    let shapes = |index: usize| [4_u32, 1].get(index).copied().map(shape);
    assert_eq!(check_sections(&body, 2, shapes), Ok(()));

    let mut bad = body.clone();
    let runs_at = crate::lines::HEAD + offsets.len() * 4 + palette.len() + 2 * 12 + b"longx".len();
    assert_eq!(bad[runs_at + 4], 1);
    bad[runs_at + 4] = 2;
    assert_eq!(&bad[..runs_at + 4], &body[..runs_at + 4]);
    assert_eq!(&bad[runs_at + 5..], &body[runs_at + 5..]);
    assert_eq!(check_sections(&bad, 2, shapes), Err(SectionError::Line(1)));
}

#[test]
fn missing_cell_count_is_an_error_and_the_walk_is_not_truncated() {
    let (offsets, palette) = style_palette(1);
    let runs = b"\x00\x01\x00\x00\x01\x00";
    let body = raw(
        2,
        1,
        &offsets,
        &palette,
        &[[1, 3, 0], [2, 6, 0]],
        b"xy",
        runs,
        b"",
    );
    let shapes = |index: usize| [1_u32, 1].get(index).copied().map(shape);
    assert_eq!(check_sections(&body, 2, shapes), Ok(()));
    let shapes = |index: usize| [1_u32].get(index).copied().map(shape);
    assert_eq!(check_sections(&body, 2, shapes), Err(SectionError::Line(1)));
}
