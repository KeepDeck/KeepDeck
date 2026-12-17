use std::sync::Arc;

use super::super::exceptions::{Exceptions, GAP, UNIT};
use super::super::items::Items;
use super::super::{given_len, layout, LinePrefix, Scratch};
use super::{encode_rows, with_encoded};
use crate::lines::style::put_style_count;
use crate::lines::tests::{assert_rows, emulator, feed, printed};
use crate::{Cell, CellFlags, Row, TermColor};

#[test]
fn encode_parts_joins_stored_prefix_and_screen_rows_across_k() {
    let screen = printed(b"ab\x1b[3Ccd", 8, 20);
    assert_eq!(screen.len(), 1);
    let cells = screen[0].cells();
    assert_eq!(cells.len(), 8);
    assert_eq!((cells[0].base(), cells[1].base()), ('a', 'b'));
    assert!(
        cells[2..=4].iter().all(|cell| *cell == Cell::default()),
        "the three cells between ab and cd are real empty cells"
    );
    assert_eq!((cells[5].base(), cells[6].base()), ('c', 'd'));

    with_encoded(&screen, |_, line, shape, palette| {
        assert_eq!(shape.width(), 8);
        assert_eq!(shape.cells(), 7);
        assert_eq!(line.text, "ab   cd");
        let mut full_rows = Vec::new();
        let mut full_starts = Vec::new();
        layout(
            line,
            LinePrefix::all(shape),
            palette,
            4,
            0,
            &mut full_rows,
            &mut full_starts,
        );
        assert_eq!(full_rows.len(), 2);
        assert_eq!(full_starts, [0, 4]);
        assert!(!full_rows[0].wrapped());
        assert!(full_rows[1].wrapped());

        let mut scratch = Scratch::default();
        let before = put_style_count();
        let (combined, text) = scratch.read_parts(
            Some((line, LinePrefix::new(shape, 4), palette)),
            &full_rows[1..],
            1,
        );
        let writes = put_style_count() - before;
        assert_eq!(writes, 0, "combined reading serialized {writes} style(s)");
        let (_, full_header, full_text, full_runs, full_layout) = encode_rows(&full_rows, false);

        assert_eq!(text.text(), "ab   cd");
        assert_eq!(text.text.as_bytes(), b"ab   cd");
        assert_eq!(text.text.as_bytes(), full_text.as_slice());
        assert_eq!(
            text.layout,
            [2, 0, 3].as_slice(),
            "one EMPTY_RUN on cells 2..5"
        );
        assert_eq!(text.layout, full_layout.as_slice());
        assert!(full_runs.is_empty());
        assert_eq!(combined.hash, full_header.hash);
        assert_eq!(combined.width, 4);
        assert_eq!(combined.width, full_header.width);
        assert_eq!(combined.continues, full_header.continues);
        assert_eq!(combined.shape().cells(), 7);
        assert_eq!(combined.shape().cells(), full_header.shape().cells());
        assert_eq!(combined.shape().has_unit(), full_header.shape().has_unit());
        assert_eq!(combined.arrival, 1);
        assert_eq!(full_header.arrival, 2);

        let items: Vec<_> = Items::new(text.text, text.layout, 7, 7).collect();
        assert_eq!(
            items
                .iter()
                .filter(|item| item.empty)
                .map(|item| item.at)
                .collect::<Vec<_>>(),
            [2, 3, 4],
            "the empty run crosses k"
        );
        assert_eq!(
            items
                .iter()
                .filter(|item| !item.empty)
                .map(|item| (item.at, item.text.clone()))
                .collect::<Vec<_>>(),
            [(0, 0..1), (1, 1..2), (5, 5..6), (6, 6..7)],
            "content positions both before and after k"
        );
        assert!(scratch.runs.is_empty(), "combined reading writes no runs");
    });
}

#[test]
fn encode_parts_keeps_a_trailing_space_from_an_empty_wrapped_tail() {
    let screen = printed(b"abcdx", 8, 20);
    with_encoded(&screen, |_, line, shape, palette| {
        assert_eq!(shape.width(), 8);
        assert_eq!(shape.cells(), 5);
        let mut full_rows = Vec::new();
        let mut full_starts = Vec::new();
        layout(
            line,
            LinePrefix::all(shape),
            palette,
            4,
            0,
            &mut full_rows,
            &mut full_starts,
        );
        assert_eq!(full_rows.len(), 2);
        assert!(full_rows[1].wrapped());
        let tail = Row::of(vec![Cell::default(); 4], true);
        let reference_rows = vec![full_rows[0].clone(), tail.clone()];
        let mut scratch = Scratch::default();
        let before = put_style_count();
        let (combined, text) = scratch.read_parts(
            Some((line, LinePrefix::new(shape, 4), palette)),
            std::slice::from_ref(&tail),
            1,
        );
        let writes = put_style_count() - before;
        assert_eq!(writes, 0, "combined reading serialized {writes} style(s)");
        let (_, full_header, full_text, full_runs, full_layout) =
            encode_rows(&reference_rows, false);

        assert_eq!(text.text.as_bytes(), b"abcd ");
        assert_eq!(text.text.as_bytes(), full_text.as_slice());
        assert_eq!(
            text.layout,
            [4, 0, 1].as_slice(),
            "the empty tail keeps one cell"
        );
        assert_eq!(text.layout, full_layout.as_slice());
        assert!(full_runs.is_empty());
        assert_eq!(combined.hash, full_header.hash);
        assert_eq!(combined.width, 4);
        assert_eq!(combined.width, full_header.width);
        assert_eq!(combined.continues, full_header.continues);
        assert_eq!(combined.shape().cells(), 5);
        assert_eq!(combined.shape().cells(), full_header.shape().cells());
        assert_eq!(combined.shape().has_unit(), full_header.shape().has_unit());
        assert_eq!(combined.arrival, 1);
        assert_eq!(full_header.arrival, 2);
        assert!(scratch.runs.is_empty(), "combined reading writes no runs");
    });
}

#[test]
fn encode_parts_reads_a_styled_tail_without_serializing_styles() {
    let link = "https://e/x";
    let input = format!("abcd\x1b]8;;{link}\x1b\\x\x1b]8;;\x1b\\");
    let screen = printed(input.as_bytes(), 8, 20);
    with_encoded(&screen, |_, line, shape, palette| {
        assert_eq!(shape.width(), 8);
        assert_eq!(shape.cells(), 5);
        let mut full_rows = Vec::new();
        let mut full_starts = Vec::new();
        layout(
            line,
            LinePrefix::all(shape),
            palette,
            4,
            0,
            &mut full_rows,
            &mut full_starts,
        );
        assert_eq!(full_rows.len(), 2);
        assert!(full_rows[1].wrapped());
        assert_eq!(full_rows[1].cells()[0].hyperlink(), Some(link));

        let mut scratch = Scratch::default();
        let before = put_style_count();
        let (combined, text) = scratch.read_parts(
            Some((line, LinePrefix::new(shape, 4), palette)),
            &full_rows[1..],
            1,
        );
        let writes = put_style_count() - before;
        assert_eq!(writes, 0, "combined reading serialized {writes} style(s)");
        let (_, full_header, full_text, full_runs, full_layout) = encode_rows(&full_rows, false);
        assert_eq!(text.text.as_bytes(), b"abcdx");
        assert_eq!(text.text.as_bytes(), full_text.as_slice());
        assert_eq!(text.layout, full_layout.as_slice());
        assert!(full_runs.is_empty());
        assert_eq!(combined.hash, full_header.hash);
        assert_eq!(combined.width, full_header.width);
        assert_eq!(combined.continues, full_header.continues);
        assert_eq!(combined.arrival, 1);
        assert_eq!(full_header.arrival, 2);

        let (full_writes, _, _, style_runs, _) = encode_rows(&full_rows, true);
        assert!(full_writes >= 1, "full encoding serializes the tail style");
        assert!(!style_runs.is_empty(), "the tail style writes runs");
        assert!(scratch.runs.is_empty(), "combined reading writes no runs");
    });
}

#[test]
fn encode_parts_early_wraps_before_a_wide_tail() {
    struct Want<'a> {
        input: &'a [u8],
        text: &'a [u8],
        layout: &'a [u8],
        cells: u32,
        wide_at: u32,
        gap: Option<(u32, u32)>,
        d_at: u32,
        given: usize,
        hash: u64,
        prefix_empty: bool,
    }

    let check = |case: &str, want: Want<'_>| {
        let original = printed(want.input, 8, 20);
        assert_eq!(original.len(), 1);
        let mut input = want.input.to_vec();
        input.extend_from_slice(b"\r\nv0\r\nv1");
        let mut em = emulator(8, 2, 10_000, &input);
        em.resize(4, 2);
        em.resize(4, 3);
        let before_rows: Vec<Row> = {
            let view = em.view();
            assert_eq!(
                (
                    view.width(),
                    view.cols(),
                    view.held(),
                    view.visible_rows(),
                    view.visible_start(),
                ),
                (4, 4, 4, 3, 1),
                "{case}: the grown screen shows the tail above v0 and v1"
            );
            let rows: Vec<Row> = view
                .rows(0..4)
                .map(|shown| shown.row.into_owned())
                .collect();
            assert!(!rows[0].wrapped());
            if want.prefix_empty {
                assert!(
                    rows[0].cells()[2..=3]
                        .iter()
                        .all(|cell| !cell.has_content()),
                    "{case}: prefix cells are empty"
                );
            } else {
                assert!(
                    rows[0].cells()[2..=3]
                        .iter()
                        .all(|cell| cell.has_content() && cell.base() == ' '),
                    "{case}: prefix cells are printed spaces"
                );
            }
            assert!(rows[1].wrapped());
            assert!(!rows[1].cells()[0].has_content());
            assert_eq!(rows[1].cells()[1].base(), 'c');
            assert_eq!(rows[1].cells()[2].base(), 'd');
            assert!(!rows[1].cells()[3].has_content());
            assert_eq!(
                (rows[2].cells()[0].base(), rows[2].cells()[1].base()),
                ('v', '0')
            );
            assert_eq!(
                (rows[3].cells()[0].base(), rows[3].cells()[1].base()),
                ('v', '1')
            );
            rows[..2].to_vec()
        };
        feed(&mut em, b"\x1b[1;1H");
        feed(&mut em, "中".as_bytes());
        let rows: Vec<Row> = {
            let view = em.view();
            let rows: Vec<Row> = view
                .rows(0..2)
                .map(|shown| shown.row.into_owned())
                .collect();
            assert_eq!(view.visible_start(), 1);
            assert_eq!(
                (rows[0].cells(), rows[0].wrapped()),
                (before_rows[0].cells(), before_rows[0].wrapped()),
                "{case}: the prefix row stays unchanged"
            );
            assert!(rows[1].wrapped());
            assert!(rows[1].cells()[0].is_wide());
            assert!(rows[1].cells()[1].is_spacer());
            assert_eq!(rows[1].cells()[0].base(), '中');
            assert_eq!(rows[1].cells()[2].base(), 'd');
            assert!(!rows[1].cells()[3].has_content());
            rows
        };
        assert_eq!(given_len(&rows[0], &rows[1], 4), want.given, "{case}");
        with_encoded(&original, |_, line, shape, palette| {
            assert_eq!(shape.width(), 8);
            let mut laid_rows = Vec::new();
            let mut starts = Vec::new();
            layout(
                line,
                LinePrefix::all(shape),
                palette,
                4,
                0,
                &mut laid_rows,
                &mut starts,
            );
            assert_eq!(laid_rows.len(), 2, "{case}: two rows at W=4");
            assert_eq!(starts, [0, 4], "{case}: prefix ends at k=4");
            assert_rows(&before_rows, &laid_rows);

            let (_, full_header, full_text, full_runs, full_layout) = encode_rows(&rows, false);
            let mut scratch = Scratch::default();
            let (combined, text) = scratch.read_parts(
                Some((line, LinePrefix::new(shape, 4), palette)),
                &rows[1..],
                1,
            );
            assert_eq!(
                (
                    combined.shape().cells(),
                    text.text.as_bytes(),
                    text.layout,
                    combined.hash,
                ),
                (
                    full_header.shape().cells(),
                    full_text.as_slice(),
                    full_layout.as_slice(),
                    full_header.hash,
                ),
                "{case}: the combined reading matches the full encoding"
            );
            assert_eq!(combined.width, full_header.width, "{case}: width");
            assert_eq!(combined.width, 4);
            assert_eq!(
                combined.continues, full_header.continues,
                "{case}: continues"
            );
            assert_eq!(combined.arrival, 1, "{case}: combined arrival");
            assert_eq!(full_header.arrival, 2, "{case}: full arrival");
            assert_eq!(combined.shape().cells(), want.cells);
            assert_eq!(full_header.shape().cells(), want.cells);
            assert_eq!(text.text.as_bytes(), want.text);
            assert_eq!(full_text.as_slice(), want.text);
            assert_eq!(text.layout, want.layout);
            assert_eq!(full_layout.as_slice(), want.layout);
            assert_eq!(combined.hash, want.hash);
            assert_eq!(full_header.hash, want.hash);

            let items: Vec<_> =
                Items::new(text.text, text.layout, want.cells, want.cells).collect();
            assert_eq!(
                items
                    .iter()
                    .filter(|item| item.empty)
                    .map(|item| item.at)
                    .collect::<Vec<_>>(),
                if want.prefix_empty {
                    vec![2]
                } else {
                    Vec::new()
                },
                "{case}: empty cell positions"
            );
            let wide = items.iter().find(|item| item.unit).expect("wide item");
            assert_eq!(
                (wide.at, wide.columns, wide.text.clone(), wide.gap),
                (
                    want.wide_at,
                    2,
                    want.wide_at as usize..want.wide_at as usize + 3,
                    want.gap,
                ),
                "{case}: wide item cells and bytes"
            );
            let d = items
                .iter()
                .find(|item| !item.unit && item.at == want.d_at)
                .expect("d item");
            assert_eq!(
                (d.columns, d.text.clone()),
                (1, want.d_at as usize + 1..want.d_at as usize + 2,),
                "{case}: d item cells and bytes"
            );
            assert_eq!(scratch.runs, full_runs, "{case}: both paths omit runs");
        });
    };

    check(
        "empty prefix cell",
        Want {
            input: b"ab\x1b[3Ccd",
            text: "ab 中d".as_bytes(),
            layout: &[2, 0, 1, 1, 3, 1, 0, 0, 2, 2],
            cells: 6,
            wide_at: 3,
            gap: Some((1, 0)),
            d_at: 5,
            given: 3,
            hash: 12320713383707901159,
            prefix_empty: true,
        },
    );
    check(
        "printed prefix spaces",
        Want {
            input: b"ab  \x1b[1Ccd",
            text: "ab  中d".as_bytes(),
            layout: &[4, 2, 2],
            cells: 7,
            wide_at: 4,
            gap: None,
            d_at: 6,
            given: 4,
            hash: 12622650709561218538,
            prefix_empty: false,
        },
    );
}

#[test]
fn encode_parts_exhausts_a_one_cell_empty_prefix_without_writing_style() {
    let base = printed(b"abc\x1b[1Cd", 8, 20);
    assert_eq!(base.len(), 1);
    let tail = printed("中d".as_bytes(), 4, 20);
    assert_eq!(tail.len(), 1);
    let changed_tail = Row::of(tail[0].cells().to_vec(), true);
    let variants = [
        ("empty", Cell::default(), false),
        (
            "styled",
            Cell::new(
                Cell::EMPTY,
                TermColor::Default,
                TermColor::Indexed(4),
                CellFlags::default(),
                None,
                None,
            ),
            true,
        ),
        (
            "linked",
            Cell::new(
                Cell::EMPTY,
                TermColor::Default,
                TermColor::Default,
                CellFlags::default(),
                None,
                Some(Arc::from("https://e/x")),
            ),
            true,
        ),
    ];

    for (case, empty_cell, styled) in variants {
        let mut cells = base[0].cells().to_vec();
        cells[3] = empty_cell;
        let original = [Row::of(cells, false)];
        with_encoded(&original[..], |_, line, shape, palette| {
            assert_eq!(shape.width(), 8);
            assert_eq!(shape.cells(), 5, "{case}: original cells");
            let mut full_rows = Vec::new();
            let mut starts = Vec::new();
            layout(
                line,
                LinePrefix::all(shape),
                palette,
                4,
                0,
                &mut full_rows,
                &mut starts,
            );
            assert_eq!(full_rows.len(), 2, "{case}: original layout rows");
            assert_eq!(starts, [0, 4]);
            assert!(!full_rows[0].cells()[3].has_content());
            let rows = [full_rows[0].clone(), changed_tail.clone()];
            let (_, full_header, full_text, full_runs, full_layout) = encode_rows(&rows, false);
            let mut scratch = Scratch::default();
            let before = put_style_count();
            let (combined, text) = scratch.read_parts(
                Some((line, LinePrefix::new(shape, 4), palette)),
                &rows[1..],
                1,
            );
            let writes = put_style_count() - before;
            assert_eq!(
                writes, 0,
                "{case}: combined reading serialized {writes} style(s)"
            );
            assert_eq!(
                (
                    combined.shape().cells(),
                    text.text.as_bytes(),
                    text.layout,
                    combined.hash,
                ),
                (
                    full_header.shape().cells(),
                    full_text.as_slice(),
                    full_layout.as_slice(),
                    full_header.hash,
                ),
                "{case}: combined reading matches full encoding"
            );
            assert_eq!(text.text.as_bytes(), "abc中d".as_bytes());
            assert_eq!(combined.shape().cells(), 6);
            assert_eq!(text.layout, [3, 3, 1, 0, 0, 2, 2].as_slice());
            assert_eq!(
                Exceptions::new(text.layout)
                    .map(|entry| (entry.at, entry.kind, entry.value, entry.style))
                    .collect::<Vec<_>>(),
                [(3, GAP, 1, 0), (3, UNIT, 2, 0)],
                "{case}: no EMPTY_RUN is written"
            );
            assert_eq!(combined.width, 4);
            assert!(!combined.continues);
            assert_eq!(combined.arrival, 1);
            assert_eq!(full_header.arrival, 2);
            assert_eq!(scratch.runs, full_runs, "{case}: both paths omit runs");
            if styled {
                let (full_writes, _, _, _, _) = encode_rows(&rows, true);
                assert!(
                    full_writes >= 1,
                    "{case}: full encoding serializes the empty prefix cell's style"
                );
            }
        });
    }
}

#[test]
fn scratch_reuses_its_buffers_for_plain_joined_and_short_lines() {
    let first_rows = printed(b"a\x1b[3Cb", 6, 20);
    let mut scratch = Scratch::default();
    {
        let first = scratch.text(&first_rows);
        assert_eq!(first.text(), "a   b");
        assert!(!first.continues());
        assert_eq!(first.layout, [1, 0, 3].as_slice());
    }

    let screen = printed(b"ab\x1b[3Ccd", 8, 20);
    let tail = printed("中d".as_bytes(), 4, 20);
    assert_eq!(tail.len(), 1);
    let tail = Row::of(tail[0].cells().to_vec(), true);
    with_encoded(&screen, |_, line, shape, palette| {
        assert_eq!(shape.width(), 8);
        let (_, text) = scratch.read_parts(
            Some((line, LinePrefix::new(shape, 4), palette)),
            std::slice::from_ref(&tail),
            1,
        );
        assert_eq!(text.text(), "ab 中d");
        assert!(!text.continues());
        assert_eq!(text.layout, [2, 0, 1, 1, 3, 1, 0, 0, 2, 2].as_slice());
        assert_eq!(
            text.clusters()
                .map(|cluster| (cluster.bytes, cluster.cells))
                .collect::<Vec<_>>(),
            vec![
                (0..1, 0..1),
                (1..2, 1..2),
                (2..3, 2..3),
                (3..6, 3..5),
                (6..7, 5..6),
            ]
        );
        assert_eq!(
            (text.cell_at(3), text.cell_at(4), text.cell_at(5)),
            (3, 3, 3)
        );
        assert_eq!(text.cell_at(6), 5);
        assert_eq!(text.cell_at(7), 6);
        assert_eq!((text.byte_at(3), text.byte_at(4)), (3, 3));
        assert_eq!(text.byte_at(5), 6);
        assert_eq!(text.byte_at(6), 7);
    });

    let short = scratch.text(&printed(b"xy", 4, 20));
    assert_eq!(short.text(), "xy");
    assert!(!short.continues());
    assert!(
        short.layout.is_empty(),
        "GAP or UNIT leaked into the short line: {:?}",
        short.layout
    );
    assert_eq!(
        short
            .clusters()
            .map(|cluster| (cluster.bytes, cluster.cells))
            .collect::<Vec<_>>(),
        vec![(0..1, 0..1), (1..2, 1..2)]
    );
    assert_eq!((short.byte_at(1), short.cell_at(1)), (1, 1));
    assert_eq!((short.byte_at(2), short.cell_at(2)), (2, 2));
}
