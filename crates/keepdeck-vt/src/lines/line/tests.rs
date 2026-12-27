use std::sync::Arc;

use super::items::Items;
use super::{
    encode, layout, rows_at, Encoded, LineHeader, LinePrefix, LineText, Palette, Scratch, Shape,
    Sink,
};
use crate::lines::block::{Builder, Input};
use crate::lines::style::put_style_count;
use crate::lines::tests::{assert_rows, printed, shown_rows};
use crate::{Cell, CellFlags, Row, TermColor};

mod joined;

fn encode_rows(rows: &[Row], serialize: bool) -> (usize, LineHeader, Vec<u8>, Vec<u8>, Vec<u8>) {
    let mut text = Vec::new();
    let mut runs = Vec::new();
    let mut layout = Vec::new();
    let before = put_style_count();
    let sink = Sink {
        text: &mut text,
        runs: &mut runs,
        layout: &mut layout,
    };
    let header = if serialize {
        encode(rows, sink, Some(&mut |_| 0))
    } else {
        encode(rows, sink, None)
    };
    let writes = put_style_count() - before;
    (writes, header, text, runs, layout)
}

fn run_link_rows() -> Vec<Row> {
    printed(b"\x1b]8;;https://e/x\x1b\\ab\x1b]8;;\x1b\\", 4, 20)
}

fn gap_link_rows() -> Vec<Row> {
    let top = printed(b"abc", 4, 20);
    let mut cells = top[0].cells().to_vec();
    assert_eq!(cells.len(), 4);
    cells[3] = Cell::new(
        Cell::EMPTY,
        TermColor::Default,
        TermColor::Default,
        CellFlags::default(),
        None,
        Some(Arc::from("https://e/x")),
    );
    let bottom = printed("中".as_bytes(), 4, 20);
    let bottom_cells = bottom[0].cells().to_vec();
    assert!(bottom_cells[0].is_wide());
    assert!(bottom_cells[1].is_spacer());
    assert_eq!(bottom_cells.len(), 4, "the second row keeps its width");
    vec![Row::of(cells, false), Row::of(bottom_cells, true)]
}

#[test]
fn scratch_text_does_not_serialize_a_run_style() {
    let rows = run_link_rows();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].cells()[0].hyperlink(), Some("https://e/x"));
    assert_eq!(rows[0].cells()[1].hyperlink(), Some("https://e/x"));

    let mut scratch = Scratch::default();
    let before = put_style_count();
    let text = scratch.text(&rows);
    let writes = put_style_count() - before;
    assert_eq!(text.text(), "ab");
    assert_eq!(writes, 0, "Scratch::text serialized {writes} run style(s)");
    let (full_writes, _, _, runs, _) = encode_rows(&rows, true);
    assert!(
        full_writes >= 1,
        "the full encoding serializes the run style"
    );
    assert!(!runs.is_empty(), "the full run writes its style bytes");
}

#[test]
fn scratch_text_does_not_serialize_a_gap_style() {
    let rows = gap_link_rows();
    assert_eq!(rows.len(), 2);
    assert_eq!(
        rows.iter().map(|row| row.cells().len()).collect::<Vec<_>>(),
        [4, 4],
        "both rows have the width they arrived at"
    );
    assert_eq!(
        rows[0].cells()[0..3]
            .iter()
            .map(|cell| cell.base())
            .collect::<String>(),
        "abc"
    );
    assert_eq!(rows[0].cells()[3].hyperlink(), Some("https://e/x"));
    assert!(!rows[0].cells()[3].has_content());
    assert!(rows[0].cells()[0..3]
        .iter()
        .all(|cell| cell.hyperlink().is_none()));
    assert!(rows[1].wrapped());
    assert_eq!(rows[1].cells()[0].base(), '中');
    assert!(rows[1].cells()[1].is_spacer());
    assert!(!rows[1].cells()[1].has_content());
    assert!(
        rows[1]
            .cells()
            .iter()
            .all(|cell| cell.hyperlink().is_none()),
        "only the empty last cell of the first row is linked"
    );

    let mut scratch = Scratch::default();
    let before = put_style_count();
    let text = scratch.text(&rows);
    let writes = put_style_count() - before;
    assert_eq!(text.text(), "abc中");
    assert_eq!(writes, 0, "Scratch::text serialized {writes} gap style(s)");
    let (full_writes, _, _, runs, _) = encode_rows(&rows, true);
    assert_eq!(full_writes, 1, "the gap serializes one style");
    assert!(runs.is_empty(), "the gap writes no run style");
}

fn words(values: &[u32]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect()
}

fn with_encoded<R>(
    rows: &[Row],
    read: impl for<'a> FnOnce(LineHeader, Encoded<'a>, Shape, Palette<'a>) -> R,
) -> R {
    let mut builder = Builder::default();
    let header = builder.push(Input::Rows(rows, None));
    let view = builder.view();
    read(header, view.line(0), header.shape(), view.palette())
}

fn gap_style_rows() -> Vec<Row> {
    printed("abc\x1b[44m中\x1b[0md".as_bytes(), 4, 8)
}

fn lost_rows() -> Vec<Row> {
    printed("aकोःb".as_bytes(), 80, 80)
}

fn gap_unit_rows() -> Vec<Row> {
    printed("  कोः\x1b[2;3Hz".as_bytes(), 4, 8)
}

fn plain_rows() -> Vec<Row> {
    printed(b"  abc", 6, 20)
}

fn empty_run_rows() -> Vec<Row> {
    printed(b"a\x1b[3Cb", 6, 20)
}

fn check_prefixes(rows: &[Row], widths: &[usize]) {
    with_encoded(rows, |_, line, shape, palette| {
        let cells = shape.cells();
        let items: Vec<_> = Items::new(line.text, line.layout, cells, cells).collect();
        let internal = |end: u32| {
            items
                .iter()
                .any(|item| item.at < end && end < item.at + item.columns)
        };
        for end in 0..=cells {
            if internal(end) {
                continue;
            }
            let prefix = LinePrefix::new(shape, end);
            let text = LineText::new(line, prefix);
            let included: Vec<_> = items.iter().filter(|item| item.at < end).collect();
            let visible = included.last().map_or(0, |item| item.text.end);
            assert_eq!(
                text.text(),
                &line.text[..visible],
                "LineText text at end {end}"
            );
            let got_clusters: Vec<_> = text
                .clusters()
                .map(|cluster| (cluster.bytes, cluster.cells))
                .collect();
            let want_clusters: Vec<_> = included
                .iter()
                .map(|item| (item.text.clone(), item.at..item.at + item.columns))
                .collect();
            assert_eq!(got_clusters, want_clusters, "clusters at end {end}");
            for byte in 0..=line.text.len() {
                let want = included
                    .iter()
                    .find(|item| item.text.end > byte)
                    .map_or(end, |item| item.at);
                assert_eq!(text.cell_at(byte), want, "cell_at({byte}) at end {end}");
            }
            for cell in 0..=cells {
                let want = included
                    .iter()
                    .find(|item| cell < item.at + item.columns)
                    .map_or(visible, |item| item.text.start);
                assert_eq!(text.byte_at(cell), want, "byte_at({cell}) at end {end}");
            }
        }
        for &width in widths {
            let mut full_rows = Vec::new();
            let mut full_starts = Vec::new();
            layout(
                line,
                LinePrefix::all(shape),
                palette,
                width,
                0,
                &mut full_rows,
                &mut full_starts,
            );
            assert_eq!(
                rows_at(LinePrefix::all(shape), line.layout, width) as usize,
                full_rows.len(),
                "full rows at width {width}"
            );
            for (r, &end) in full_starts.iter().enumerate().skip(1) {
                if internal(end) {
                    continue;
                }
                assert_eq!(
                    rows_at(LinePrefix::new(shape, end), line.layout, width),
                    r as u32,
                    "rows at starts[{r}]={end}, width {width}"
                );
            }
            for end in 0..=cells {
                if internal(end) {
                    continue;
                }
                let prefix = LinePrefix::new(shape, end);
                let (mut prefix_rows, mut prefix_starts) = (Vec::new(), Vec::new());
                layout(
                    line,
                    prefix,
                    palette,
                    width,
                    0,
                    &mut prefix_rows,
                    &mut prefix_starts,
                );
                assert_eq!(
                    rows_at(prefix, line.layout, width) as usize,
                    prefix_rows.len(),
                    "rows_at/layout at width {width}, end {end}"
                );
                if end == 0 {
                    assert_eq!(prefix_rows.len(), 1, "empty prefix at width {width}");
                    assert_eq!(prefix_starts, [0]);
                    assert!(prefix_rows[0]
                        .cells()
                        .iter()
                        .all(|cell| *cell == Cell::default()));
                    let (mut skipped_rows, mut skipped_starts) = (Vec::new(), Vec::new());
                    layout(
                        line,
                        prefix,
                        palette,
                        width,
                        1,
                        &mut skipped_rows,
                        &mut skipped_starts,
                    );
                    assert!(skipped_rows.is_empty() && skipped_starts.is_empty());
                }
                assert_eq!(
                    &prefix_starts[..],
                    &full_starts[..prefix_starts.len()],
                    "prefix starts at width {width}, end {end}"
                );
                for r in 0..prefix_starts.len() {
                    assert_eq!(
                        prefix_rows[r].wrapped(),
                        full_rows[r].wrapped(),
                        "row {r} wrapping at width {width}, end {end}"
                    );
                    for c in 0..width {
                        let offset = prefix_starts[r] + c as u32;
                        if offset < end {
                            assert_eq!(
                                prefix_rows[r].cells()[c],
                                full_rows[r].cells()[c],
                                "cell {offset} at width {width}, end {end}"
                            );
                        } else {
                            assert_eq!(
                                prefix_rows[r].cells()[c],
                                Cell::default(),
                                "padding beyond {end} at width {width}"
                            );
                        }
                    }
                }
                if prefix_rows.len() > 1 {
                    let (mut skipped_rows, mut skipped_starts) = (Vec::new(), Vec::new());
                    layout(
                        line,
                        prefix,
                        palette,
                        width,
                        1,
                        &mut skipped_rows,
                        &mut skipped_starts,
                    );
                    assert_rows(&skipped_rows, &prefix_rows[1..]);
                    assert_eq!(skipped_starts, prefix_starts[1..]);
                }
            }
        }
    });
}

#[test]
fn line_prefix_layout_and_rows_at_track_the_boundary() {
    check_prefixes(&gap_style_rows(), &[2, 3, 4]);
    check_prefixes(&lost_rows(), &[2, 3, 80]);
    check_prefixes(&gap_unit_rows(), &[2, 3, 4]);
    check_prefixes(&empty_run_rows(), &[2, 3, 6]);

    with_encoded(&plain_rows(), |_, line, shape, palette| {
        assert!(!shape.has_unit(), "the plain sample has no unit");
        for width in [2, 3, 6] {
            for end in 0..=shape.cells() {
                let prefix = LinePrefix::new(shape, end);
                let (mut rows, mut starts) = (Vec::new(), Vec::new());
                layout(line, prefix, palette, width, 0, &mut rows, &mut starts);
                assert_eq!(
                    rows_at(prefix, &[], width) as usize,
                    rows.len(),
                    "width {width}, end {end} without a body"
                );
            }
        }
    });
}

#[test]
fn line_text_prefix_keeps_expected_offsets_and_hides_the_tail() {
    with_encoded(&plain_rows(), |_, line, shape, _| {
        let first_space = LineText::new(line, LinePrefix::new(shape, 1));
        assert_eq!(first_space.text(), " ");
        assert_eq!(
            first_space
                .clusters()
                .map(|cluster| (cluster.bytes, cluster.cells))
                .collect::<Vec<_>>(),
            [(0..1, 0..1)]
        );
        assert_eq!(first_space.byte_at(0), 0);
        assert_eq!(first_space.byte_at(1), 1);
        assert_eq!(first_space.byte_at(2), 1);
        assert_eq!(first_space.cell_at(0), 0);
        assert_eq!(first_space.cell_at(1), 1);
        assert_eq!(first_space.cell_at(2), 1);
        let two_spaces = LineText::new(line, LinePrefix::new(shape, 2));
        assert_eq!(two_spaces.text(), "  ");
        assert_eq!(
            two_spaces
                .clusters()
                .map(|cluster| (cluster.bytes, cluster.cells))
                .collect::<Vec<_>>(),
            [(0..1, 0..1), (1..2, 1..2)]
        );
        assert_eq!(two_spaces.byte_at(2), 2);
        assert_eq!(two_spaces.cell_at(2), 2);
        assert!(!two_spaces.text().contains("abc"));
        assert!(!two_spaces.text().contains("  a"));
    });

    with_encoded(&gap_unit_rows(), |_, line, shape, _| {
        let full = LineText::new(line, LinePrefix::all(shape));
        assert_eq!(full.text(), "  कोःz");
        let before_unit = LineText::new(line, LinePrefix::new(shape, 2));
        assert_eq!(before_unit.text(), "  ");
        assert_eq!(before_unit.byte_at(2), 2);
        assert_eq!(before_unit.cell_at(2), 2);
        assert!(!before_unit.text().contains("कोःz"));
        let with_unit = LineText::new(line, LinePrefix::new(shape, 4));
        let prefix = "  कोः";
        assert_eq!(with_unit.text(), prefix);
        assert_eq!(
            with_unit
                .clusters()
                .map(|cluster| (cluster.bytes, cluster.cells))
                .collect::<Vec<_>>(),
            [(0..1, 0..1), (1..2, 1..2), (2..prefix.len(), 2..4)]
        );
        assert_eq!(with_unit.byte_at(2), 2);
        assert_eq!(with_unit.byte_at(3), 2);
        assert_eq!(with_unit.byte_at(4), prefix.len());
        assert_eq!(with_unit.cell_at(prefix.len() - 1), 2);
        assert_eq!(with_unit.cell_at(prefix.len()), 4);
        assert!(!with_unit.text().contains("z"));
        assert!(!with_unit.text().contains("ःz"));
    });

    with_encoded(&gap_style_rows(), |_, line, shape, _| {
        let before_wide = LineText::new(line, LinePrefix::new(shape, 3));
        assert_eq!(before_wide.text(), "abc");
        assert_eq!(before_wide.byte_at(2), 2);
        assert_eq!(before_wide.byte_at(3), 3);
        assert_eq!(before_wide.cell_at(2), 2);
        assert_eq!(before_wide.cell_at(3), 3);
        assert!(!before_wide.text().contains("中"));
        assert!(!before_wide.text().contains("c中"));
        let with_wide = LineText::new(line, LinePrefix::new(shape, 5));
        let prefix = "abc中";
        assert_eq!(with_wide.text(), prefix);
        assert_eq!(
            with_wide
                .clusters()
                .map(|cluster| (cluster.bytes, cluster.cells))
                .collect::<Vec<_>>(),
            [
                (0..1, 0..1),
                (1..2, 1..2),
                (2..3, 2..3),
                (3..prefix.len(), 3..5)
            ]
        );
        assert_eq!(with_wide.byte_at(3), 3);
        assert_eq!(with_wide.byte_at(4), 3);
        assert_eq!(with_wide.byte_at(5), prefix.len());
        assert_eq!(with_wide.cell_at(3), 3);
        assert_eq!(with_wide.cell_at(prefix.len() - 1), 3);
        assert_eq!(with_wide.cell_at(prefix.len()), 5);
        assert!(!with_wide.text().contains("d"));
        assert!(!with_wide.text().contains("中d"));
        let debug = format!("{with_wide:?}");
        assert!(debug.contains("text: \"abc中\""), "{debug}");
        assert!(!debug.contains("abc中d"), "{debug}");
    });

    with_encoded(&empty_run_rows(), |_, line, shape, _| {
        let cells = shape.cells();
        let items: Vec<_> = Items::new(line.text, line.layout, cells, cells).collect();
        assert_eq!(
            items
                .iter()
                .filter(|item| item.empty)
                .map(|item| item.at)
                .collect::<Vec<_>>(),
            [1, 2, 3],
            "printed cursor motion leaves three empty cells"
        );
        let prefix = LineText::new(line, LinePrefix::new(shape, 3));
        assert_eq!(prefix.text(), "a  ");
        assert_eq!(prefix.byte_at(3), 3);
        assert_eq!(prefix.cell_at(3), 3);
        assert_eq!(
            prefix
                .clusters()
                .map(|cluster| (cluster.bytes, cluster.cells))
                .collect::<Vec<_>>(),
            [(0..1, 0..1), (1..2, 1..2), (2..3, 2..3)]
        );
        assert!(!prefix.text().contains('b'));
    });
}

#[test]
fn a_line_is_filled_when_a_cluster_ends_its_last_row_and_a_copy_of_it_stays_so() {
    // At four columns; `कोः` takes three, the last of them empty.
    let cases = [
        ("abcd", true),
        ("abc", false),
        ("abcdefgh", true),
        ("abcdef", false),
        ("ab中", true),
        ("a中", false),
        ("abc中", false),
        ("aकोः", true),
        ("कोः", false),
        ("ab\x1b[44m\x1b[K", false),
        ("", false),
    ];
    for (bytes, filled) in cases {
        let rows = printed(bytes.as_bytes(), 4, 8);
        assert_eq!(Scratch::default().text(&rows).filled(), filled, "{bytes:?}");
        let mut builder = Builder::default();
        let shape = builder.push(Input::Rows(&rows, None)).shape();
        let view = builder.view();
        let whole = LinePrefix::all(shape);
        let text = LineText::new(view.line(0), whole);
        assert_eq!(text.filled(), filled, "{bytes:?} stored");

        let copy = Builder::default().push(Input::Stored {
            line: view.line(0),
            prefix: whole,
            palette: view.palette(),
            arrival: 1,
        });
        assert_eq!(copy.filled, filled, "{bytes:?} stored again");
        let encoded = builder.encode_prefix(0, shape, shape.cells(), 1);
        let copy = Builder::default().push(Input::Encoded(&encoded));
        assert_eq!(copy.filled, filled, "{bytes:?} encoded and stored");
    }
}

#[test]
fn the_hash_tells_a_full_last_row_and_a_line_laid_out_anywhere_keeps_it() {
    let hash = |rows: &[Row]| with_encoded(rows, |header, _, _, _| header.hash);
    let full = printed(b"abcd", 4, 8);
    let short = hash(&printed(b"abcd", 5, 8));
    assert_ne!(hash(&full), short);
    assert_eq!(
        hash(&printed(b"abcd", 8, 8)),
        short,
        "the width is not in it"
    );

    let laid = |width| {
        with_encoded(&full, |_, line, shape, palette| {
            let (mut rows, mut starts) = (Vec::new(), Vec::new());
            let whole = LinePrefix::all(shape);
            layout(line, whole, palette, width, 0, &mut rows, &mut starts);
            rows
        })
    };
    for width in [3, 4, 8] {
        assert_eq!(hash(&laid(width)), hash(&full), "at {width} columns");
    }
}

#[test]
fn a_head_cut_off_a_line_is_not_filled_and_with_rows_the_last_of_them_tells() {
    let full = printed(b"abcdefgh", 4, 8);
    let mut builder = Builder::default();
    let shape = builder.push(Input::Rows(&full, None)).shape();
    let view = builder.view();
    let (line, palette) = (view.line(0), view.palette());
    assert!(LineText::new(line, LinePrefix::all(shape)).filled());

    // The first row alone, full too.
    let head = LinePrefix::new(shape, 4);
    assert!(!LineText::new(line, head).filled());
    let stored = Builder::default().push(Input::Stored {
        line,
        prefix: head,
        palette,
        arrival: 1,
    });
    assert!(!stored.filled);
    let encoded = builder.encode_prefix(0, shape, 4, 1);
    assert!(!Builder::default().push(Input::Encoded(&encoded)).filled);

    for (bytes, filled) in [("abcdefgh", true), ("abcdef", false)] {
        let rows = printed(bytes.as_bytes(), 4, 8);
        let mut scratch = Scratch::default();
        let (_, text) = scratch.read_parts(Some((line, head, palette)), &rows[1..], 2);
        assert_eq!(text.text(), bytes);
        assert_eq!(text.filled(), filled, "{bytes:?}");
    }
}

#[test]
fn palette_style_access_reads_first_last_and_rejects_missing_ids() {
    let offsets = words(&[0, 2, 5]);
    let palette = Palette {
        offsets: &offsets,
        bytes: b"aa12b3",
    };
    assert_eq!(palette.style(0), Some(&b"aa"[..]));
    assert_eq!(palette.style(1), Some(&b"12b"[..]));
    assert_eq!(palette.style(2), Some(&b"3"[..]));
    assert_eq!(palette.style(3), None);
    assert_eq!(palette.style(u32::MAX), None);

    let beyond = words(&[0, 4]);
    let palette = Palette {
        offsets: &beyond,
        bytes: b"abc",
    };
    assert_eq!(palette.style(0), None);
    assert_eq!(palette.style(1), None);
}

#[test]
fn encoded_line_bytes_and_hash_match_the_format() {
    with_encoded(&printed(b"a\x1b[3Cb", 6, 20), |header, line, shape, _| {
        assert_eq!(line.text, "a   b");
        assert_eq!(line.layout, [1, 0, 3]);
        assert!(line.runs.is_empty());
        assert_eq!(
            (
                shape.cells(),
                shape.has_unit(),
                header.width,
                header.continues
            ),
            (5, false, 6, false)
        );
        assert_eq!(header.hash, 0x68a1_55e0_117c_f63a);
    });

    with_encoded(
        &printed(
            "abc\x1b[44m中\x1b[0me\u{301}\x1b[4;31m\x1b]8;;https://x\x1b\\z\x1b]8;;\x1b\\"
                .as_bytes(),
            4,
            20,
        ),
        |header, line, shape, _| {
            assert_eq!(line.text, "abc中e\u{301}z");
            assert_eq!(line.layout, [3, 3, 1, 0, 0, 2, 2, 2, 1, 2]);
            assert_eq!(line.runs, [3, 2, 0, 1, 1, 1]);
            assert_eq!(
                (
                    shape.cells(),
                    shape.has_unit(),
                    header.width,
                    header.continues
                ),
                (7, true, 4, false)
            );
            assert_eq!(header.hash, 0x8fa8_1d71_12da_7fe9);
        },
    );

    let mut em = crate::lines::tests::emulator(80, 8, 100, "aकोःb\r\n".as_bytes());
    em.resize(2, 8);
    let narrow = shown_rows(&em, 0);
    assert_eq!(narrow.len(), 3);
    with_encoded(&narrow, |header, line, shape, _| {
        assert_eq!(line.text, "aकोःb");
        assert_eq!(line.layout, [1, 3, 1, 0, 0, 2, 3, 0, 1, 3]);
        assert!(line.runs.is_empty());
        assert_eq!(
            (
                shape.cells(),
                shape.has_unit(),
                header.width,
                header.continues
            ),
            (5, true, 2, false)
        );
        assert_eq!(header.hash, 0x4b33_ac09_24e4_8a79);
    });

    let red = with_encoded(&printed(b"\x1b[31mx", 4, 20), |header, line, _, _| {
        (header.hash, line.runs.to_vec(), line.layout.to_vec())
    });
    let green = with_encoded(&printed(b"\x1b[32mx", 4, 20), |header, line, _, _| {
        (header.hash, line.runs.to_vec(), line.layout.to_vec())
    });
    assert_eq!(red.1, [0, 1, 0]);
    assert_eq!(red.1, green.1, "both styles get the same local id");
    assert!(red.2.is_empty());
    assert_eq!(red.2, green.2);
    assert_eq!(red.0, 0x067d_6dfb_28e8_17d6);
    assert_eq!(green.0, 0x1b89_6ff6_36fe_89b5);
}

#[test]
fn encoded_background_empties_and_continues_hashes_match() {
    let rows = printed(b"a\x1b[44m\x1b[K", 4, 20);
    with_encoded(&rows, |header, line, shape, _| {
        assert_eq!(line.text, "a   ");
        assert_eq!(line.layout, [1, 0, 3]);
        assert_eq!(line.runs, [1, 3, 0]);
        assert_eq!(
            (
                shape.cells(),
                shape.has_unit(),
                header.width,
                header.continues
            ),
            (4, false, 4, false)
        );
        assert_eq!(header.hash, 0x072f_3c55_acb4_f960);
    });

    let mut continued = rows;
    continued[0].set_wrapped(true);
    with_encoded(&continued, |header, line, shape, _| {
        assert_eq!(line.text, "a   ");
        assert_eq!(line.layout, [1, 0, 3]);
        assert_eq!(line.runs, [1, 3, 0]);
        assert_eq!(
            (
                shape.cells(),
                shape.has_unit(),
                header.width,
                header.continues
            ),
            (4, false, 4, true)
        );
        assert_eq!(header.hash, 0x072f_3d55_acb4_fb13);
    });
}

#[test]
fn scratch_text_matches_full_encoding_and_coordinates() {
    let trailing_empty = printed(b"a\x1b[44m\x1b[K", 4, 20);
    let mut continued = plain_rows();
    continued[0].set_wrapped(true);
    let cases: Vec<(&str, Vec<Row>)> = vec![
        ("ascii", plain_rows()),
        ("empty-run", empty_run_rows()),
        ("trailing-empty", trailing_empty),
        ("clusters", lost_rows()),
        ("wide-padding", gap_unit_rows()),
        ("gap-style", gap_style_rows()),
        ("run-link", run_link_rows()),
        ("gap-link", gap_link_rows()),
        ("continued", continued),
        ("short-after-long", run_link_rows()),
        ("empty-string", printed(b"", 4, 20)),
        ("empty-rows", Vec::new()),
    ];
    let mut scratch = Scratch::default();
    for (name, rows) in &cases {
        let (_, header, reference_text, reference_runs, reference_layout) = encode_rows(rows, true);
        let reference = LineText::new(
            Encoded {
                text: std::str::from_utf8(&reference_text).expect("encoded text is UTF-8"),
                runs: &reference_runs,
                layout: &reference_layout,
            },
            LinePrefix::all(header.shape()),
        );
        if *name == "continued" {
            assert!(reference.continues(), "the continues=true input is covered");
        }

        let line = scratch.text(rows);
        assert_eq!(
            line.text().as_bytes(),
            reference_text.as_slice(),
            "{name}: text"
        );
        assert_eq!(line.layout, reference_layout.as_slice(), "{name}: layout");
        assert_eq!(line.cells, reference.cells, "{name}: logical cells");
        assert_eq!(line.continues(), reference.continues(), "{name}: continues");
        assert_eq!(
            line.clusters()
                .map(|cluster| (cluster.bytes, cluster.cells))
                .collect::<Vec<_>>(),
            reference
                .clusters()
                .map(|cluster| (cluster.bytes, cluster.cells))
                .collect::<Vec<_>>(),
            "{name}: clusters"
        );
        for byte in 0..=reference.text().len() {
            assert_eq!(
                line.cell_at(byte),
                reference.cell_at(byte),
                "{name}: cell_at({byte})"
            );
        }
        for cell in 0..=reference.cells {
            assert_eq!(
                line.byte_at(cell),
                reference.byte_at(cell),
                "{name}: byte_at({cell})"
            );
        }
        assert!(scratch.runs.is_empty(), "{name}: Scratch leaves runs empty");
    }
}
