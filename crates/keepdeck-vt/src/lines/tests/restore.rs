use std::sync::Arc;

use super::super::block::{BlockView, Builder, Input};
use super::super::line::{layout, LineHeader, LinePrefix, LineText};
use super::super::pack::{pack, PackJob};
use super::printed;
use crate::record::{read_body, read_geometry, read_prefix, record_parts, GeometryLine, Loaded};
use crate::{Cell, Row, TermColor};

mod large;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CellField {
    Fg,
    Bg,
    Flags,
    Underline,
    Hyperlink,
    Content,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Diff {
    Text,
    Cluster(usize),
    Rows,
    Cells(usize),
    Cell {
        row: usize,
        cell: usize,
        field: CellField,
    },
    Wrapped(usize),
    Starts,
    PackedCells,
    Width,
    Continues,
    Filled,
}

fn text_diff(first: LineText<'_>, second: LineText<'_>) -> Option<Diff> {
    if first.text() != second.text() {
        return Some(Diff::Text);
    }
    let mut first_clusters = first.clusters();
    let mut second_clusters = second.clusters();
    let mut at = 0;
    loop {
        match (first_clusters.next(), second_clusters.next()) {
            (None, None) => return None,
            (Some(first), Some(second)) if first == second => at += 1,
            _ => return Some(Diff::Cluster(at)),
        }
    }
}

fn rows_diff(original: &[Row], restored: &[Row]) -> Option<Diff> {
    if original.len() != restored.len() {
        return Some(Diff::Rows);
    }
    for (row, (original, restored)) in original.iter().zip(restored).enumerate() {
        if original.cells().len() != restored.cells().len() {
            return Some(Diff::Cells(row));
        }
        for (cell, (original, restored)) in
            original.cells().iter().zip(restored.cells()).enumerate()
        {
            let field = if original.fg() != restored.fg() {
                Some(CellField::Fg)
            } else if original.bg() != restored.bg() {
                Some(CellField::Bg)
            } else if original.flags() != restored.flags() {
                Some(CellField::Flags)
            } else if original.underline_color() != restored.underline_color() {
                Some(CellField::Underline)
            } else if original.hyperlink() != restored.hyperlink() {
                Some(CellField::Hyperlink)
            } else if original.has_content() != restored.has_content()
                || original.base() != restored.base()
                || original.joined() != restored.joined()
            {
                Some(CellField::Content)
            } else {
                None
            };
            if let Some(field) = field {
                return Some(Diff::Cell { row, cell, field });
            }
        }
        if original.wrapped() != restored.wrapped() {
            return Some(Diff::Wrapped(row));
        }
    }
    None
}

fn restored_diff(original: &[Row], body: &[u8], index: usize, header: &LineHeader) -> Option<Diff> {
    let view = BlockView::of(body);
    let line = view.line(index);
    let width = usize::from(header.width);
    let mut rows = Vec::new();
    let mut starts = Vec::new();
    layout(
        line,
        LinePrefix::all(header.shape()),
        view.palette(),
        width,
        0,
        &mut rows,
        &mut starts,
    );

    let mut builder = Builder::default();
    let header2 = builder.push(Input::Rows(&rows, None));
    assert_eq!(header.hash, header2.hash);
    let view2 = builder.view();
    let line2 = view2.line(0);
    let mut rows2 = Vec::new();
    let mut starts2 = Vec::new();
    layout(
        line2,
        LinePrefix::all(header2.shape()),
        view2.palette(),
        width,
        0,
        &mut rows2,
        &mut starts2,
    );

    if let Some(diff) = text_diff(
        LineText::new(line, LinePrefix::all(header.shape())),
        LineText::new(line2, LinePrefix::all(header2.shape())),
    ) {
        return Some(diff);
    }
    if let Some(diff) = rows_diff(original, &rows) {
        return Some(diff);
    }
    if let Some(diff) = rows_diff(original, &rows2) {
        return Some(diff);
    }
    if starts != starts2 {
        return Some(Diff::Starts);
    }
    if header.packed_cells() != header2.packed_cells() {
        return Some(Diff::PackedCells);
    }
    if header.width != header2.width {
        return Some(Diff::Width);
    }
    if header.continues != header2.continues {
        return Some(Diff::Continues);
    }
    if header.filled != header2.filled {
        return Some(Diff::Filled);
    }
    None
}

pub(crate) fn assert_restored(original: &[Row], body: &[u8], index: usize, header: &LineHeader) {
    assert!(restored_diff(original, body, index, header).is_none());
}

struct Recorded {
    headers: Vec<LineHeader>,
    loaded: Loaded,
    raw_len: usize,
    packed_len: usize,
    geometry_len: usize,
    record_len: u64,
}

fn recorded(lines: &[&[Row]], id: u64, base: u64) -> Recorded {
    let mut builder = Builder::default();
    let headers: Vec<LineHeader> = lines
        .iter()
        .map(|rows| builder.push(Input::Rows(rows, None)))
        .collect();
    let raw = builder.close();
    let geometry_lines: Vec<GeometryLine> = headers.iter().map(GeometryLine::from).collect();
    let job = PackJob {
        key: (0, 1),
        body: raw.clone(),
    };
    let packed = pack(&job);
    let parts = record_parts(id, base, &geometry_lines, &packed.bytes).expect("parts");
    let prefix = read_prefix(parts.prefix(), parts.descriptor()).expect("prefix");
    let geometry = read_geometry(parts.geometry(), &prefix).expect("geometry");
    let loaded = read_body(parts.body(), &geometry).expect("loaded");
    assert_eq!(loaded.as_bytes(), raw.as_ref());
    let geometry_len = parts.geometry().len();
    let packed_len = parts.body().len();
    let raw_len = loaded.as_bytes().len();
    let record_len = parts.descriptor().record_len;
    assert_eq!(
        u64::try_from(parts.prefix().len() + geometry_len + packed_len).expect("record length"),
        record_len
    );
    assert_eq!(
        usize::try_from(parts.descriptor().raw_len).expect("raw length"),
        raw_len
    );
    assert_eq!(
        usize::try_from(parts.descriptor().packed_len).expect("packed length"),
        packed_len
    );
    Recorded {
        headers,
        loaded,
        raw_len,
        packed_len,
        geometry_len,
        record_len,
    }
}

pub(crate) fn with_background(cell: &Cell, bg: TermColor) -> Cell {
    let ch = if cell.has_content() {
        cell.base()
    } else {
        Cell::EMPTY
    };
    let mut recolored = Cell::new(
        ch,
        cell.fg(),
        bg,
        cell.flags(),
        cell.underline_color(),
        cell.hyperlink().map(Arc::from),
    );
    for &joined in cell.joined() {
        recolored.join(joined);
    }
    recolored
}

#[test]
fn restored_rows_match_complex_vt_line_with_continuation_and_links() {
    let bytes = "\x1b[31mhello\x1b[0m \x1b[44m\x1b[3Xok\t中文\u{2764}\u{fe0f}e\u{301}\x1b]8;;u\x1b\\link\x1b]8;;\x1b\\ end".as_bytes();
    let mut rows = printed(bytes, 7, 80);
    assert!(rows.len() > 1, "the line wraps");
    rows[0].set_wrapped(true);
    let recorded = recorded(&[rows.as_slice()], 1, 2);
    assert_restored(&rows, recorded.loaded.as_bytes(), 0, &recorded.headers[0]);
}

#[test]
fn restored_rows_match_colored_gap_and_hash_ignores_changed_background() {
    let rows = printed("abc\x1b[44m中\x1b[0md".as_bytes(), 4, 8);
    assert_eq!(rows.len(), 2);
    let gap = &rows[0].cells()[3];
    assert!(!gap.has_content());
    assert_ne!(gap.bg(), TermColor::Default);

    let recorded = recorded(&[rows.as_slice()], 3, 4);
    assert_restored(&rows, recorded.loaded.as_bytes(), 0, &recorded.headers[0]);

    let mut altered = rows.clone();
    let other = TermColor::Rgb { r: 1, g: 2, b: 3 };
    let changed = with_background(&rows[0].cells()[3], other);
    altered[0].cells_mut()[3] = changed;
    assert_ne!(altered[0].cells()[3].bg(), rows[0].cells()[3].bg());

    let mut original_builder = Builder::default();
    let original_header = original_builder.push(Input::Rows(&rows, None));
    let mut altered_builder = Builder::default();
    let altered_header = altered_builder.push(Input::Rows(&altered, None));
    let altered_body = altered_builder.close();
    assert_eq!(original_header.hash, altered_header.hash);
    assert_eq!(
        restored_diff(&rows, &altered_body, 0, &altered_header),
        Some(Diff::Cell {
            row: 0,
            cell: 3,
            field: CellField::Bg,
        })
    );
}

#[test]
fn restored_rows_match_fragment_with_renumbered_palette() {
    let rows = printed(b"\x1b[31mR\x1b[34mB\r\n\x1b[34mB", 20, 40);
    assert_eq!(rows.len(), 2);
    let lines = [&rows[..1], &rows[1..]];
    let recorded = recorded(&lines, 5, 6);
    assert_restored(
        &rows[1..],
        recorded.loaded.as_bytes(),
        1,
        &recorded.headers[1],
    );
}
