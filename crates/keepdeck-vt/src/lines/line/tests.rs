use super::items::Items;
use super::{layout, rows_at, LinePrefix, Palette};
use crate::lines::block::Builder;
use crate::lines::tests::printed;
use crate::{Cell, Row};

fn words(values: &[u32]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect()
}

fn assert_same_rows(got: &[Row], want: &[Row]) {
    assert_eq!(got.len(), want.len(), "rows");
    for (got, want) in got.iter().zip(want) {
        assert_eq!(
            (got.cells(), got.wrapped()),
            (want.cells(), want.wrapped()),
            "row cells and wrapping"
        );
    }
}

fn check_prefixes(rows: &[Row], widths: &[usize]) {
    let mut builder = Builder::default();
    let header = builder.push(rows);
    let view = builder.view();
    let line = view.line(0);
    let shape = header.shape();
    let palette = view.palette();
    let cells = shape.cells();
    let items: Vec<_> = Items::new(line.text, line.layout, cells, cells).collect();
    let internal = |end: u32| {
        items
            .iter()
            .any(|item| item.at < end && end < item.at + item.columns)
    };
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
                assert_same_rows(&skipped_rows, &prefix_rows[1..]);
                assert_eq!(skipped_starts, prefix_starts[1..]);
            }
        }
    }
}

#[test]
fn line_prefix_layout_and_rows_at_track_the_boundary() {
    let gap_style = printed("abc\x1b[44m中\x1b[0md".as_bytes(), 4, 8);
    check_prefixes(&gap_style, &[2, 3, 4]);
    let lost = printed("aकोःb".as_bytes(), 80, 80);
    check_prefixes(&lost, &[2, 3, 80]);
    let gap_unit = printed("  कोः\x1b[2;3Hz".as_bytes(), 4, 8);
    check_prefixes(&gap_unit, &[2, 3, 4]);

    let plain_rows = printed(b"  abc", 6, 20);
    let mut builder = Builder::default();
    let header = builder.push(&plain_rows);
    let view = builder.view();
    let line = view.line(0);
    let shape = header.shape();
    let palette = view.palette();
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
