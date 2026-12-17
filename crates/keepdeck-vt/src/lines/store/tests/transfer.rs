//! Moving stored lines into another store, across palettes, widths and
//! source states, with row accounting and source integrity checks.

use std::sync::Arc;

use super::super::{line_rows, LineStore};
use super::{accepted, assert_same_rows};
use crate::lines::block::tests::{
    closed_bytes, held_lines_ptr, packed_bytes, packed_owner, plain_headers, recorded_index_ptr,
    recorded_of,
};
use crate::lines::block::Recorded;
use crate::lines::line::{layout, LinePrefix, Shape};
use crate::lines::tests::{emulator, pack_all, printed, shown_rows};
use crate::lines::LineText;
use crate::{Cell, Row, TermColor};

#[derive(Debug, PartialEq, Eq)]
struct LineReading {
    text: String,
    layout: Vec<u8>,
    runs: Vec<u8>,
    cells: u32,
    has_unit: bool,
    width: u16,
    continues: bool,
    hash: u64,
    styles: [Option<Vec<u8>>; 3],
}

fn plain_line(store: &LineStore, index: usize) -> LineReading {
    let block = &store.blocks[0];
    let view = match block.source().expect("a plain block source") {
        crate::lines::pack::Source::Builder(builder) => builder.view(),
        crate::lines::pack::Source::Closed(bytes) => crate::lines::block::BlockView::of(bytes),
        crate::lines::pack::Source::Packed(_) => panic!("a plain block is expected"),
    };
    let (line, shape) = block.line(&view, index);
    let header = &plain_headers(block).expect("plain headers")[index];
    let palette = view.palette();
    LineReading {
        text: line.text.to_string(),
        layout: line.layout.to_vec(),
        runs: line.runs.to_vec(),
        cells: shape.cells(),
        has_unit: shape.has_unit(),
        width: header.width,
        continues: header.continues,
        hash: header.hash,
        styles: [0, 1, 2].map(|id| palette.style(id).map(<[u8]>::to_vec)),
    }
}

fn rich_transfer_rows() -> Vec<Row> {
    printed(
        "abc\x1b[44m中\x1b[0me\u{301}\x1b[4;31m\x1b]8;;https://x\x1b\\z\x1b]8;;\x1b\\".as_bytes(),
        4,
        20,
    )
}

/// A width-3 destination with the styled predecessor line occupying two rows.
fn destination_store() -> LineStore {
    let mut dest = LineStore::new(usize::MAX, 3);
    let previous_rows = printed(b"\x1b[35mprev", 3, 20);
    assert_eq!(previous_rows.len(), 2, "the destination is not empty");
    dest.push(&previous_rows, 0, None);
    assert_eq!(dest.rows_at(3).expect("the body is available"), 2);
    assert_eq!(dest.arrival(), 2);
    dest
}

#[test]
fn push_stored_keeps_styles_and_arrival_across_palettes() {
    let source_rows = rich_transfer_rows();
    assert_eq!(source_rows.len(), 2);
    let mut source = LineStore::new(usize::MAX, 4);
    source.push(&source_rows, 0, Some(1));
    assert_eq!(source.blocks[0].arrival(0), 1);
    assert_eq!(source.blocks[0].rows(0), 2);
    assert_eq!(source.rows_at(3).expect("the body is available"), 3);
    let source_line = plain_line(&source, 0);
    assert_eq!(source_line.text, "abc中e\u{301}z");
    assert_eq!(source_line.layout, [3, 3, 1, 0, 0, 2, 2, 2, 1, 2]);
    assert_eq!(source_line.runs, [3, 2, 0, 1, 1, 1]);
    assert_eq!(
        (
            source_line.cells,
            source_line.has_unit,
            source_line.width,
            source_line.continues,
            source_line.hash
        ),
        (7, true, 4, false, 0x8fa8_1b71_12da_7c83)
    );
    assert!(source_line.styles[0].is_some());
    assert!(source_line.styles[1].is_some());
    assert!(source_line.styles[2].is_none());

    let mut dest = destination_store();
    let before_arrival = dest.arrival();
    assert_eq!(before_arrival, 2);
    let prev_before = plain_line(&dest, 0);
    let mut prev_rows_before = Vec::new();
    let mut prev_starts_before = Vec::new();
    assert_eq!(
        dest.rows_from(0, 3)
            .expect("the body is available")
            .next_line(&mut prev_rows_before, &mut prev_starts_before)
            .expect("the body is available"),
        Some((0, 0))
    );
    assert_eq!(prev_rows_before.len(), 2);
    assert!(prev_before.styles[0].is_some());

    let source_shape = source.blocks[0].shape(0);
    dest.push_stored(&source.blocks[0], 0, 1, source_shape.cells());
    assert_eq!(dest.blocks[0].rows(1), 3);
    assert_eq!(dest.rows_at(3).expect("the body is available"), 5);
    assert_eq!(dest.arrival(), before_arrival + 1);
    assert_eq!(dest.blocks[0].arrival(0), before_arrival as u32);
    assert_eq!(dest.blocks[0].arrival(1), 1);
    assert_eq!(dest.blocks[0].number(1), 1);
    assert_eq!(source_line, plain_line(&source, 0));

    let prev_after = plain_line(&dest, 0);
    assert_eq!(
        (
            &prev_after.text,
            &prev_after.layout,
            &prev_after.runs,
            prev_after.cells,
            prev_after.has_unit,
            prev_after.width,
            prev_after.continues,
            prev_after.hash
        ),
        (
            &prev_before.text,
            &prev_before.layout,
            &prev_before.runs,
            prev_before.cells,
            prev_before.has_unit,
            prev_before.width,
            prev_before.continues,
            prev_before.hash
        )
    );
    assert_eq!(prev_after.styles[0], prev_before.styles[0]);
    let mut prev_rows_after = Vec::new();
    let mut prev_starts_after = Vec::new();
    assert_eq!(
        dest.rows_from(0, 3)
            .expect("the body is available")
            .next_line(&mut prev_rows_after, &mut prev_starts_after)
            .expect("the body is available"),
        Some((0, 0))
    );
    assert_same_rows(
        &prev_rows_after,
        &prev_rows_before,
        "previous destination line",
    );
    assert_eq!(prev_starts_after, prev_starts_before);

    let dest_line = plain_line(&dest, 1);
    assert_eq!(dest_line.text, source_line.text);
    assert_eq!(dest_line.layout, [3, 3, 1, 1, 0, 2, 2, 2, 1, 2]);
    assert_eq!(dest_line.runs, [3, 2, 1, 1, 1, 2]);
    assert_eq!(
        (
            dest_line.cells,
            dest_line.has_unit,
            dest_line.width,
            dest_line.continues,
            dest_line.hash
        ),
        (7, true, 4, false, source_line.hash)
    );
    assert_ne!(dest_line.layout, source_line.layout);
    assert_ne!(dest_line.runs, source_line.runs);
    assert_ne!(dest_line.styles[0], source_line.styles[0]);
    assert_eq!(dest_line.styles[1], source_line.styles[0]);
    assert_eq!(dest_line.styles[2], source_line.styles[1]);
    assert_eq!(dest_line.styles[0], prev_after.styles[0]);

    let source_at3 =
        line_rows(&mut source.cache, &source.blocks[0], 0, 3).expect("the body is available");
    assert_eq!(source_at3.len(), 3);
    let dest_at3 =
        line_rows(&mut dest.cache, &dest.blocks[0], 1, 3).expect("the body is available");
    assert_eq!(dest_at3.len(), 3);
    assert_same_rows(&dest_at3, &source_at3, "transferred line at current width");
    let mut transfer_rows = Vec::new();
    let mut transfer_starts = Vec::new();
    assert_eq!(
        dest.rows_from(prev_rows_before.len() as u64, 3)
            .expect("the body is available")
            .next_line(&mut transfer_rows, &mut transfer_starts)
            .expect("the body is available"),
        Some((1, 0))
    );
    assert_eq!(transfer_rows.len(), 3);
    assert_same_rows(&transfer_rows, &source_at3, "transferred number and rows");
    let dest_at4 =
        line_rows(&mut dest.cache, &dest.blocks[0], 1, 4).expect("the body is available");
    assert_eq!(dest_at4.len(), 2);
    assert_same_rows(&dest_at4, &source_rows, "transferred line at source width");
    assert_ne!(dest_at4[0].cells()[3], Cell::default());
    assert_eq!(dest_at4[0].cells()[3], source_rows[0].cells()[3]);
    assert!(
        dest_at4
            .iter()
            .flat_map(|row| row.cells())
            .any(|cell| cell.hyperlink() == Some("https://x")),
        "the short link survives the transfer"
    );

    source.check().expect("source invariants");
    dest.check().expect("destination invariants");
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SourceState {
    Closed,
    Packed,
    Recorded,
}

#[derive(Debug, PartialEq, Eq)]
struct SourceSnapshot {
    state: SourceState,
    bytes_ptr: usize,
    bytes_len: usize,
    bytes_crc: u32,
    owner_ptr: Option<usize>,
    owner_count: Option<usize>,
    recorded: Option<Recorded>,
    index_ptr: Option<usize>,
    held_ptr: Option<usize>,
    lines: Vec<(Shape, u64, u32, u32)>,
    rows_at_source_width: u64,
}

fn source_state(source: &LineStore) -> SourceState {
    let block = &source.blocks[0];
    let closed = closed_bytes(block);
    let packed = packed_bytes(block);
    let recorded = recorded_of(block);
    if recorded.is_some() {
        assert!(closed.is_none());
        assert!(packed.is_some());
        assert!(plain_headers(block).is_none());
        SourceState::Recorded
    } else if packed.is_some() {
        assert!(closed.is_none());
        assert!(plain_headers(block).is_some());
        SourceState::Packed
    } else {
        assert!(closed.is_some());
        assert!(plain_headers(block).is_some());
        SourceState::Closed
    }
}

fn snapshot_source(source: &LineStore, state: SourceState) -> SourceSnapshot {
    assert_eq!(source_state(source), state);
    let block = &source.blocks[0];
    let (bytes_ptr, bytes_len, bytes_crc, owner, recorded) = match state {
        SourceState::Closed => {
            let bytes = closed_bytes(block).expect("the source is closed");
            (
                bytes.as_ptr() as usize,
                bytes.len(),
                crc32fast::hash(bytes),
                None,
                None,
            )
        }
        SourceState::Packed | SourceState::Recorded => {
            let bytes = packed_bytes(block).expect("the source keeps packed bytes");
            let owner = packed_owner(block).expect("the packed owner");
            (
                bytes.as_ptr() as usize,
                bytes.len(),
                crc32fast::hash(bytes),
                Some((Arc::as_ptr(owner) as usize, Arc::strong_count(owner))),
                recorded_of(block),
            )
        }
    };
    let index_ptr = (state == SourceState::Recorded)
        .then(|| recorded_index_ptr(block).expect("the recorded index") as usize);
    let held_ptr = (state == SourceState::Recorded)
        .then(|| held_lines_ptr(block).expect("the recorded held lines") as usize);
    SourceSnapshot {
        state,
        bytes_ptr,
        bytes_len,
        bytes_crc,
        owner_ptr: owner.map(|(ptr, _)| ptr),
        owner_count: owner.map(|(_, count)| count),
        recorded,
        index_ptr,
        held_ptr,
        lines: (0..block.len())
            .map(|index| {
                (
                    block.shape(index),
                    block.hash(index),
                    block.arrival(index),
                    block.rows(index),
                )
            })
            .collect(),
        rows_at_source_width: source.rows_at(4).expect("the body is available"),
    }
}

struct ExpectedTransfer {
    reading: LineReading,
    shape: Shape,
    hash: u64,
    arrival: u32,
    rows_at_current: Vec<Row>,
    rows_at_source: Vec<Row>,
}

/// Takes expectations from the closed source through `line_rows`: the closed
/// source is laid out directly without populating the cache.
fn expected_transfer(
    source: &mut LineStore,
    index: usize,
    current_width: usize,
) -> ExpectedTransfer {
    let block = &source.blocks[0];
    let reading = plain_line(source, index);
    let expected_shape = block.shape(index);
    let hash = block.hash(index);
    let arrival = block.arrival(index);
    let source_width = usize::from(expected_shape.width());
    let rows_at_current = line_rows(&mut source.cache, &source.blocks[0], index, current_width)
        .expect("the body is available");
    let rows_at_source = line_rows(&mut source.cache, &source.blocks[0], index, source_width)
        .expect("the body is available");
    ExpectedTransfer {
        reading,
        shape: expected_shape,
        hash,
        arrival,
        rows_at_current,
        rows_at_source,
    }
}

fn narrowed_transfer_rows() -> Vec<Row> {
    let mut em = emulator(80, 8, 100, "aकोःb\r\n".as_bytes());
    em.resize(2, 8);
    let rows = shown_rows(&em, 0);
    assert_eq!(rows.len(), 3, "the narrowed cluster spans three rows");
    rows
}

fn ech_unit_rows() -> Vec<Row> {
    let rows = printed("कोः\x1b[1;3H\x1b[41m\x1b[X".as_bytes(), 4, 20);
    assert_eq!(rows.len(), 1, "ECH leaves one source row");
    let cells = rows[0].cells();
    assert_eq!(cells.len(), 4, "the source row has four columns");
    assert!(cells[0].is_wide(), "the unit head is wide");
    assert!(cells[1].is_spacer(), "the unit has its spacer");
    assert_eq!(cells[0].cluster().collect::<String>(), "कोः");
    assert!(
        !cells[2].has_content() && !cells[2].is_wide() && !cells[2].is_spacer(),
        "ECH leaves the unit's third column empty"
    );
    assert_eq!(cells[0].bg(), TermColor::Default);
    assert_eq!(cells[2].bg(), TermColor::Indexed(1));
    assert_ne!(cells[0].bg(), cells[2].bg());
    rows
}

/// The continuation row from the gap example: `split_off(1)` drops the first
/// row, which carries the GAP; the rich sample covers GAP itself.
fn continuation_transfer_rows() -> Vec<Row> {
    let mut rows = printed("  कोः\x1b[2;3Hz".as_bytes(), 4, 8);
    assert_eq!(
        rows.len(),
        2,
        "the full example has a GAP row and its continuation"
    );
    assert!(rows[1].wrapped(), "the source continuation row is real");
    rows.split_off(1)
}

fn transfer_samples() -> Vec<Vec<Row>> {
    vec![
        rich_transfer_rows(),
        printed(b"a\x1b[44m\x1b[K", 4, 20),
        narrowed_transfer_rows(),
        continuation_transfer_rows(),
        ech_unit_rows(),
    ]
}

#[test]
fn push_stored_reads_closed_packed_and_recorded_blocks_alike() {
    let samples = transfer_samples();
    for state in [
        SourceState::Closed,
        SourceState::Packed,
        SourceState::Recorded,
    ] {
        let mut source = LineStore::new(usize::MAX, 4);
        for (index, rows) in samples.iter().enumerate() {
            source.push(rows, index as u64, Some(1));
        }
        source.blocks[0].close();
        assert_eq!(source_state(&source), SourceState::Closed);
        let expected: Vec<ExpectedTransfer> = (0..samples.len())
            .map(|index| expected_transfer(&mut source, index, 3))
            .collect();
        for (index, (expected, rows)) in expected.iter().zip(&samples).enumerate() {
            assert_same_rows(
                &expected.rows_at_source,
                rows,
                &format!("{state:?} source line {index} at its width"),
            );
        }
        assert!(
            expected[2].reading.has_unit,
            "the narrowed sample carries unit columns"
        );
        assert!(
            expected[3].reading.continues,
            "the common set has a real continues=true line"
        );
        let ech = &expected[4];
        assert_eq!(ech.reading.text, "कोः", "the unit has no empty-cell space");
        assert_eq!(
            ech.reading.layout,
            [0, 2, 3, 0, 1, 3],
            "ONE event has value 3 and CLUSTER follows, with no EMPTY_RUN"
        );
        assert_eq!(
            (ech.reading.cells, ech.reading.has_unit, ech.reading.width),
            (3, true, 4)
        );
        let ech_cells = ech.rows_at_source[0].cells();
        assert_eq!(ech_cells[0].bg(), TermColor::Default);
        assert_eq!(ech_cells[2].bg(), TermColor::Indexed(1));
        assert_ne!(ech_cells[0].bg(), ech_cells[2].bg());
        match state {
            SourceState::Closed => {}
            SourceState::Packed => pack_all(&mut source),
            SourceState::Recorded => accepted::confirm_record(&mut source),
        }
        assert_eq!(source_state(&source), state);
        source.check().expect("source invariants before transfer");
        let before = snapshot_source(&source, state);
        let mut dest = destination_store();
        let mut moved_rows = 0u64;
        for (offset, expected) in expected.iter().enumerate() {
            let index = offset + 1;
            let number = index as u64;
            let shape = source.blocks[0].shape(offset);
            dest.push_stored(&source.blocks[0], offset, number, shape.cells());
            let rows_at_current = expected.rows_at_current.len() as u32;
            moved_rows += u64::from(rows_at_current);
            let dest_block = &dest.blocks[0];
            assert_eq!(dest_block.number(index), number);
            assert_eq!(
                dest_block.arrival(index),
                expected.arrival,
                "{state:?} line {number} arrival"
            );
            assert_eq!(
                dest_block.rows(index),
                rows_at_current,
                "{state:?} line {number} stored rows"
            );
            assert_eq!(
                dest.rows_at(3).expect("the body is available"),
                2 + moved_rows,
                "{state:?} line {number} rows at current width"
            );
            let dest_line = plain_line(&dest, index);
            assert_eq!(
                dest_line.text, expected.reading.text,
                "{state:?} line {number} text"
            );
            assert_eq!(
                dest.blocks[0].shape(index),
                expected.shape,
                "{state:?} line {number} shape"
            );
            assert_eq!(
                dest_line.hash, expected.hash,
                "{state:?} line {number} hash"
            );
            if offset == 0 {
                assert_ne!(
                    dest_line.runs, expected.reading.runs,
                    "destination palette ids differ"
                );
                assert_ne!(
                    dest_line.layout, expected.reading.layout,
                    "destination GAP style ids differ"
                );
            }
            let at_current = line_rows(&mut dest.cache, &dest.blocks[0], index, 3)
                .expect("the body is available");
            assert_same_rows(
                &at_current,
                &expected.rows_at_current,
                &format!("{state:?} line {number} cells and styles at current width"),
            );
            let at_source = line_rows(
                &mut dest.cache,
                &dest.blocks[0],
                index,
                usize::from(expected.reading.width),
            )
            .expect("the body is available");
            assert_same_rows(
                &at_source,
                &expected.rows_at_source,
                &format!("{state:?} line {number} cells, runs and GAP at source width"),
            );
            if offset == 4 {
                assert_eq!(
                    dest_line.layout,
                    [0, 2, 3, 0, 1, 3],
                    "{state:?} line {number} keeps ONE three-column unit and no empty cell"
                );
                assert_eq!(dest_line.text, "कोः");
                assert_eq!((dest_line.cells, dest_line.has_unit), (3, true));
                let source_cells = at_source[0].cells();
                let current_cells = at_current[0].cells();
                assert_eq!(source_cells[0].bg(), TermColor::Default);
                assert_eq!(source_cells[2].bg(), TermColor::Indexed(1));
                assert_ne!(source_cells[0].bg(), source_cells[2].bg());
                assert_eq!(current_cells[0].bg(), TermColor::Default);
                assert_eq!(
                    current_cells[2].bg(),
                    TermColor::Indexed(1),
                    "{state:?} line {number} keeps the third column's background"
                );
                assert_ne!(current_cells[0].bg(), current_cells[2].bg());
            }
        }
        assert_eq!(dest.arrival(), 2 + samples.len() as u64);
        dest.check().expect("destination invariants");
        assert_eq!(
            snapshot_source(&source, state),
            before,
            "the source block is unchanged"
        );
        source.check().expect("source invariants");
    }
}

#[test]
fn push_stored_prefix_stops_at_an_empty_run_boundary() {
    let rows = printed(b"x\x1b[4CY", 6, 20);
    assert_eq!(rows.len(), 1, "the source line is one screen row");
    let cells = rows[0].cells();
    assert_eq!(cells.len(), 6, "the source row has six columns");
    assert_eq!(cells[0].base(), 'x');
    assert_eq!(cells[5].base(), 'Y');
    assert!(cells[1..5].iter().all(|cell| !cell.has_content()));

    let source_arrival = 2;
    let mut source = LineStore::new(usize::MAX, 6);
    source.push(&rows, 0, Some(source_arrival));
    source.blocks[0].close();
    assert!(closed_bytes(&source.blocks[0]).is_some());
    let before = plain_line(&source, 0);
    let source_shape = source.blocks[0].shape(0);

    let mut dest = LineStore::new(usize::MAX, 2);
    dest.push_stored(&source.blocks[0], 0, 5, 3);
    let line = plain_line(&dest, 0);
    assert_eq!(line.text, "x  ");
    assert_eq!(line.layout, [1, 0, 2]);
    assert!(line.runs.is_empty());
    assert_eq!(
        (
            line.cells,
            line.has_unit,
            line.width,
            line.continues,
            line.hash
        ),
        (3, false, 6, false, 0x44ee_6b39_9946_afe0)
    );
    assert_eq!(dest.blocks[0].arrival(0), 1);
    assert_eq!(dest.blocks[0].rows(0), 2);
    assert_eq!(dest.blocks[0].number(0), 5);
    assert_eq!(dest.rows_at(2).expect("the body is available"), 2);
    let mut laid_out = Vec::new();
    let mut starts = Vec::new();
    assert_eq!(
        dest.rows_from(0, 2)
            .expect("the body is available")
            .next_line(&mut laid_out, &mut starts)
            .expect("the body is available"),
        Some((5, 0))
    );
    assert_eq!(laid_out.len(), 2);
    dest.check().expect("prefix destination invariants");

    let mut whole = LineStore::new(usize::MAX, 6);
    whole.push_stored(&source.blocks[0], 0, 1, source_shape.cells());
    assert_eq!(whole.blocks[0].arrival(0), source_arrival);
    assert_eq!(whole.blocks[0].rows(0), 1);
    whole.check().expect("full destination invariants");

    assert_eq!(
        plain_line(&source, 0),
        before,
        "the source line is unchanged"
    );
    source.check().expect("source invariants");
}

struct PrefixExpectation {
    text: String,
    cells: u32,
    has_unit: bool,
    width: u16,
    continues: bool,
    hash: u64,
    source_width: usize,
    source_rows: Vec<Row>,
    current_rows: Vec<Row>,
}

fn expected_prefix(
    source: &LineStore,
    index: usize,
    end: u32,
    current_width: usize,
) -> PrefixExpectation {
    let block = &source.blocks[0];
    let bytes = closed_bytes(block).expect("expected prefix reads a closed source");
    let view = crate::lines::block::BlockView::of(bytes);
    let (line, shape) = block.line(&view, index);
    let prefix = LinePrefix::new(shape, end);
    let text = LineText::new(line, prefix).text().to_string();
    let source_width = usize::from(shape.width());
    let rows_at = |width: usize| {
        let mut rows = Vec::new();
        layout(
            line,
            prefix,
            view.palette(),
            width,
            0,
            &mut rows,
            &mut Vec::new(),
        );
        rows
    };
    let source_rows = rows_at(source_width);
    let current_rows = rows_at(current_width);
    let reference_rows = rows_at(end as usize);
    let mut reference = LineStore::new(usize::MAX, end as usize);
    reference.push(&reference_rows, 0, None);
    let reference_line = plain_line(&reference, 0);
    assert_eq!(
        reference_line.text, text,
        "prefix read matches its encoding"
    );
    let reference_shape = reference.blocks[0].shape(0);
    assert_eq!(reference_shape.cells(), end);
    PrefixExpectation {
        text,
        cells: reference_shape.cells(),
        has_unit: reference_shape.has_unit(),
        width: shape.width(),
        continues: reference_line.continues,
        hash: reference_line.hash,
        source_width,
        source_rows,
        current_rows,
    }
}

#[test]
fn push_stored_prefix_matches_source_at_item_boundaries() {
    let mut samples = transfer_samples();
    samples.push(printed("中中".as_bytes(), 4, 20));
    samples.push(printed(
        b"\x1b[4;31m\x1b]8;;https://x\x1b\\zz\x1b]8;;\x1b\\",
        4,
        20,
    ));
    let boundaries = [
        (1, 2, "inside styled empty cells"),
        (0, 3, "before wide element with GAP"),
        (0, 5, "after wide element with GAP"),
        (5, 2, "before last unit with unit in head"),
        (2, 1, "before sole unit with no unit in head"),
        (6, 1, "inside a short-link style run"),
        (3, 2, "continues=true prefix"),
    ];

    for state in [
        SourceState::Closed,
        SourceState::Packed,
        SourceState::Recorded,
    ] {
        let mut source = LineStore::new(usize::MAX, 4);
        for (index, rows) in samples.iter().enumerate() {
            source.push(rows, index as u64, Some(1));
        }
        source.blocks[0].close();
        assert_eq!(source_state(&source), SourceState::Closed);
        let expected: Vec<PrefixExpectation> = boundaries
            .iter()
            .map(|&(sample, end, _)| expected_prefix(&source, sample, end, 3))
            .collect();
        match state {
            SourceState::Closed => {}
            SourceState::Packed => pack_all(&mut source),
            SourceState::Recorded => accepted::confirm_record(&mut source),
        }
        assert_eq!(source_state(&source), state);
        source.check().expect("source invariants before transfer");
        let before = snapshot_source(&source, state);
        let mut dest = destination_store();
        let mut moved_rows = 0u64;
        for (offset, (&(sample, end, what), expected)) in
            boundaries.iter().zip(&expected).enumerate()
        {
            let index = offset + 1;
            let number = index as u64;
            dest.push_stored(&source.blocks[0], sample, number, end);
            let rows_at_current = expected.current_rows.len() as u32;
            moved_rows += u64::from(rows_at_current);
            let dest_block = &dest.blocks[0];
            let dest_shape = dest_block.shape(index);
            assert_eq!(dest_block.number(index), number, "{state:?} {what}");
            assert_eq!(dest_shape.cells(), expected.cells, "{state:?} {what} cells");
            assert_eq!(
                dest_shape.has_unit(),
                expected.has_unit,
                "{state:?} {what} unit"
            );
            assert_eq!(dest_shape.width(), expected.width, "{state:?} {what} width");
            assert_eq!(dest_block.arrival(index), 1, "{state:?} {what} arrival");
            assert_eq!(
                dest_block.rows(index),
                rows_at_current,
                "{state:?} {what} rows"
            );
            assert_eq!(
                dest.rows_at(3).expect("the body is available"),
                2 + moved_rows,
                "{state:?} {what} destination width rows"
            );
            let dest_line = plain_line(&dest, index);
            assert_eq!(dest_line.text, expected.text, "{state:?} {what} text");
            assert_eq!(
                dest_line.continues, expected.continues,
                "{state:?} {what} continues"
            );
            assert_eq!(dest_line.hash, expected.hash, "{state:?} {what} hash");
            let at_source = line_rows(
                &mut dest.cache,
                &dest.blocks[0],
                index,
                expected.source_width,
            )
            .expect("the body is available");
            assert_same_rows(
                &at_source,
                &expected.source_rows,
                &format!("{state:?} {what} at write width"),
            );
            let at_current = line_rows(&mut dest.cache, &dest.blocks[0], index, 3)
                .expect("the body is available");
            assert_same_rows(
                &at_current,
                &expected.current_rows,
                &format!("{state:?} {what} at destination width"),
            );
            if sample == 0 && end == 5 {
                assert_eq!(expected.source_rows.len(), 2, "prefix geometry at width 4");
                assert_eq!(dest_block.arrival(index), 1, "min keeps source arrival 1");
                assert_eq!(dest_block.rows(index), 2, "rows at destination width 3");
            }
        }
        assert_eq!(dest.arrival(), 2 + boundaries.len() as u64);
        dest.check().expect("destination invariants");
        assert_eq!(
            snapshot_source(&source, state),
            before,
            "the source block is unchanged"
        );
        source.check().expect("source invariants");
    }
}

#[test]
fn push_stored_prefix_arrival_uses_prefix_height_not_full_line() {
    let samples = transfer_samples();
    let mut source = LineStore::new(usize::MAX, 4);
    source.push(&samples[0], 0, Some(2));
    source.blocks[0].close();
    assert!(closed_bytes(&source.blocks[0]).is_some());
    assert_eq!(
        source.blocks[0].rows(0),
        2,
        "the full sample occupies two rows at width 4"
    );
    assert_eq!(source.blocks[0].arrival(0), 2);

    let expected = expected_prefix(&source, 0, 3, 3);
    assert_eq!(expected.text, "abc");
    assert_eq!(
        expected.source_rows.len(),
        1,
        "the end=3 prefix occupies one row at width 4"
    );
    let before = snapshot_source(&source, SourceState::Closed);
    let mut dest = destination_store();
    dest.push_stored(&source.blocks[0], 0, 1, 3);
    let block = &dest.blocks[0];
    assert_eq!(block.number(1), 1);
    assert_eq!(
        block.arrival(1),
        1,
        "min(2, prefix rows 1) must not use the full line's 2 rows"
    );
    assert_eq!(block.rows(1), expected.current_rows.len() as u32);
    assert_eq!(block.shape(1).cells(), 3);
    assert_eq!(block.shape(1).width(), 4);
    assert_eq!(
        dest.rows_at(3).expect("the body is available"),
        2 + expected.current_rows.len() as u64
    );
    let line = plain_line(&dest, 1);
    assert_eq!(line.text, "abc");
    assert_eq!(line.hash, expected.hash);
    dest.check().expect("destination invariants");
    assert_eq!(
        snapshot_source(&source, SourceState::Closed),
        before,
        "the source block is unchanged"
    );
    source.check().expect("source invariants");
}
