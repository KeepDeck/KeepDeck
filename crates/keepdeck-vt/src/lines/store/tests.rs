//! What the store keeps in its cache and its blocks' counts, which only its
//! own fields show.

use std::ops::ControlFlow;

use super::LineStore;
use crate::lines::block::tests::{packed_bytes, packed_owner, plain_headers};
use crate::lines::block::{Counted, BLOCK_LINES};
use crate::lines::pack::{pack, Unpacked};
use crate::lines::tests::{printed, styled_store};
use crate::lines::Toward;
use crate::record::{
    read_geometry, read_prefix, write_geometry, write_prefix, Descriptor, GeometryLine,
};
use crate::{Cell, Row};

mod accepted;
mod record;

/// A store at 4 columns holding `count` lines of one row: closed blocks of
/// 256 lines, then the open one.
pub(super) fn store_of(count: u64) -> LineStore {
    let mut store = LineStore::new(usize::MAX, 4);
    for number in 0..count {
        store.push(&[row_of(number)], number, None);
    }
    store
}

/// Line `number`'s one row: its number in 4 digits.
pub(super) fn row_of(number: u64) -> Row {
    let cells = format!("{:04}", number % 10_000)
        .chars()
        .map(|c| Cell::default().holding(std::iter::once(c)))
        .collect();
    Row::of(cells, false)
}

pub(super) fn line_texts(store: &LineStore, width: usize) -> Vec<(u64, String)> {
    let (mut rows, mut starts) = (Vec::new(), Vec::new());
    let mut texts = Vec::new();
    let mut walk = store.rows_from(0, width);
    let mut from = 0;
    while let Some((number, _)) = walk.next_line(&mut rows, &mut starts) {
        let text: String = rows[from..]
            .iter()
            .flat_map(|row| row.cells())
            .filter_map(|cell| cell.ascii())
            .map(char::from)
            .collect();
        texts.push((number, text));
        from = rows.len();
    }
    texts
}

pub(super) fn scanned(store: &mut LineStore) -> Vec<(u64, String)> {
    let mut texts = Vec::new();
    let _ = store.scan(0, Toward::Newer, &mut |line, text| {
        texts.push((line.0, text.text().to_string()));
        ControlFlow::Continue(())
    });
    texts
}

pub(super) fn assert_same_rows(left: &[Row], right: &[Row], what: &str) {
    assert_eq!(left.len(), right.len(), "{what}");
    for (left, right) in left.iter().zip(right) {
        assert_eq!(left.cells(), right.cells(), "{what}");
        assert_eq!(left.wrapped(), right.wrapped(), "{what}");
    }
}

pub(super) fn assert_same_rows_from(left: &LineStore, right: &LineStore, width: usize) {
    let mut left_rows = Vec::new();
    let mut left_starts = Vec::new();
    let mut right_rows = Vec::new();
    let mut right_starts = Vec::new();
    let mut left_walk = left.rows_from(0, width);
    let mut right_walk = right.rows_from(0, width);
    let (mut left_from, mut right_from) = (0, 0);
    loop {
        let left_next = left_walk.next_line(&mut left_rows, &mut left_starts);
        let right_next = right_walk.next_line(&mut right_rows, &mut right_starts);
        assert_eq!(left_next, right_next, "rows_from next at width {width}");
        assert_same_rows(
            &left_rows[left_from..],
            &right_rows[right_from..],
            &format!("rows_from at width {width}"),
        );
        assert_eq!(
            &left_starts[left_from..],
            &right_starts[right_from..],
            "rows_from starts at width {width}"
        );
        left_from = left_rows.len();
        right_from = right_rows.len();
        if left_next.is_none() {
            assert!(right_next.is_none());
            break;
        }
    }
}

pub(super) fn cached(store: &LineStore) -> bool {
    let block = &store.blocks[0];
    assert!(packed_bytes(block).is_some(), "the block is packed");
    matches!(
        store.cache.peek(block.made, block.source()),
        Unpacked::Bytes(_)
    )
}

#[test]
fn show_keeps_the_packed_blocks_it_shows_unpacked() {
    let mut store = store_of(2 * BLOCK_LINES as u64 + 10);
    while let Some(job) = store.take_pack_job() {
        store.install(pack(&job));
    }
    assert!(!cached(&store), "packing leaves the cache as it was");
    // The view shows rows of the first block: a frame read after it finds
    // the body unpacked.
    store.show(1, 4, 5..8);
    assert!(cached(&store));
}

#[test]
fn counting_another_width_leaves_the_cache_as_it_was() {
    // Six closed blocks of lines with wide clusters, every one packed: a
    // count at another width reads each body.
    let mut store = styled_store(6 * BLOCK_LINES as u64 + 10);
    while let Some(job) = store.take_pack_job() {
        store.install(pack(&job));
    }
    store.show(1, 20, 5..8);
    assert!(cached(&store), "the window's block");
    store.count(7);
    assert!(cached(&store), "the count read around the cache");
}

#[test]
fn a_width_is_counted_once_a_block_and_again_only_where_the_lines_moved() {
    // Three closed blocks and the open one, every line one row at 7.
    let mut store = store_of(3 * BLOCK_LINES as u64 + 10);
    let counted = |store: &LineStore| -> Vec<bool> {
        let blocks = store.blocks.iter();
        blocks.map(|block| block.counted(7).is_some()).collect()
    };
    store.count(7);
    assert_eq!(counted(&store), [true; 4], "each block's count kept");
    // A mark in a middle block's count: a block counted again loses it.
    let marked = Counted {
        rows: 999,
        ..store.blocks[1].other.expect("counted at 7")
    };
    store.blocks[1].other = Some(marked);
    // One line evicted: only the front block's lines moved.
    store.set_limit(store.arrival() as usize - 1);
    assert_eq!(store.fit(0), 0);
    assert_eq!(counted(&store), [false, true, true, true]);
    store.count(7);
    assert_eq!(store.blocks[0].counted(7), Some(BLOCK_LINES as u64 - 1));
    assert_eq!(store.blocks[1].counted(7), Some(999), "not counted again");
    // One line pushed: only the open block's.
    store.push(&[row_of(store.high())], store.high(), None);
    assert_eq!(counted(&store), [true, true, true, false]);
    store.count(7);
    assert_eq!(store.blocks[3].counted(7), Some(11));
    assert_eq!(store.blocks[1].counted(7), Some(999), "not counted again");
}

#[test]
fn geometry_is_encoded_from_real_line_headers() {
    let mut store = LineStore::new(usize::MAX, 5);
    let narrow = printed(b"abc", 5, 20);
    store.push(&narrow, 100, None);
    let wide = printed("中".as_bytes(), 5, 20);
    store.push(&wide, 101, None);
    let wrapped = printed(b"abcdefghij", 5, 20);
    assert!(wrapped.len() >= 2, "the line wraps");
    let continuation = &wrapped[1..];
    assert!(continuation[0].wrapped(), "a real continuation row");
    store.push(continuation, 102, None);
    assert_eq!(store.blocks[0].len(), 3);
    store.set_width(2);
    let headers = plain_headers(&store.blocks[0])
        .expect("plain headers")
        .to_vec();
    assert!(
        headers.iter().any(|header| header.arrival != header.rows),
        "arrival and rows at the current width differ: {headers:?}"
    );
    let lines: Vec<GeometryLine> = headers.iter().map(GeometryLine::from).collect();
    assert_eq!(lines[0].width, 5);
    assert_eq!(lines[0].arrival, 1);
    assert!(!lines[0].continues);
    assert!(!lines[0].has_unit());
    assert!(lines[1].has_unit());
    assert!(lines[2].continues);

    let bytes = write_geometry(&lines).expect("real headers");
    let geom_len = u16::try_from(bytes.len()).expect("section length");
    let descriptor = Descriptor {
        id: 1,
        base: 100,
        lines: 3,
        raw_len: 60,
        packed_len: 5,
        record_len: 48 + u64::from(geom_len) + 5,
        geom_crc: crc32fast::hash(&bytes),
        body_crc: 0,
    };
    let prefix_bytes = write_prefix(&descriptor).expect("the prefix");
    let prefix = read_prefix(&prefix_bytes, &descriptor).expect("verified prefix");
    let geometry = read_geometry(&bytes, &prefix).expect("geometry without a body");
    assert_eq!(geometry.lines(), lines.as_slice());
    for (header, line) in headers.iter().zip(geometry.lines()) {
        assert_eq!(line.cells(), header.shape().cells());
        assert_eq!(line.has_unit(), header.shape().has_unit());
        assert_eq!(line.width, header.width);
        assert_eq!(line.continues, header.continues);
        assert_eq!(line.arrival, header.arrival);
    }
}

#[test]
fn install_keeps_the_packed_bytes_address_and_all_line_texts() {
    let mut store = store_of(600);
    let before = line_texts(&store, 4);
    let mut packed_blocks = 0;
    while let Some(job) = store.take_pack_job() {
        let packed = pack(&job);
        let made = packed.made;
        let bytes_at = packed.bytes.as_ptr();
        store.install(packed);
        let at = store
            .blocks
            .iter()
            .position(|block| block.made == made)
            .expect("the packed block is still held");
        let stale = pack(&job);
        store.install(stale);
        let bytes = packed_bytes(&store.blocks[at]).expect("install leaves the block packed");
        assert_eq!(bytes.as_ptr(), bytes_at);
        let owner = packed_owner(&store.blocks[at]).expect("install leaves the block packed");
        assert_eq!(owner.made, made);
        assert_eq!(owner.bytes.as_ptr(), bytes_at);
        packed_blocks += 1;
    }
    assert_eq!(packed_blocks, 2);
    assert_eq!(line_texts(&store, 4), before);
}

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
    let view = match block.source() {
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

#[test]
fn push_stored_keeps_styles_and_arrival_across_palettes() {
    let input = "abc\x1b[44m中\x1b[0me\u{301}\x1b[4;31m\x1b]8;;https://x\x1b\\z\x1b]8;;\x1b\\";
    let source_rows = printed(input.as_bytes(), 4, 20);
    assert_eq!(source_rows.len(), 2);
    let mut source = LineStore::new(usize::MAX, 4);
    source.push(&source_rows, 0, Some(1));
    assert_eq!(source.blocks[0].arrival(0), 1);
    assert_eq!(source.blocks[0].rows(0), 2);
    assert_eq!(source.rows_at(3), 3);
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

    let previous_rows = printed(b"\x1b[35mprev", 3, 20);
    let mut dest = LineStore::new(usize::MAX, 3);
    dest.push(&previous_rows, 0, None);
    let before_arrival = dest.arrival();
    assert_eq!(before_arrival, 2);
    let prev_before = plain_line(&dest, 0);
    let mut prev_rows_before = Vec::new();
    let mut prev_starts_before = Vec::new();
    assert_eq!(
        dest.rows_from(0, 3)
            .next_line(&mut prev_rows_before, &mut prev_starts_before),
        Some((0, 0))
    );
    assert_eq!(prev_rows_before.len(), 2);
    assert!(prev_before.styles[0].is_some());

    dest.push_stored(&source.blocks[0], 0, 1);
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
            .next_line(&mut prev_rows_after, &mut prev_starts_after),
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

    let source_at3 = super::line_rows(&mut source.cache, &source.blocks[0], 0, 3);
    assert_eq!(source_at3.len(), 3);
    let dest_at3 = super::line_rows(&mut dest.cache, &dest.blocks[0], 1, 3);
    assert_eq!(dest_at3.len(), 3);
    assert_same_rows(&dest_at3, &source_at3, "transferred line at current width");
    let mut transfer_rows = Vec::new();
    let mut transfer_starts = Vec::new();
    assert_eq!(
        dest.rows_from(prev_rows_before.len() as u64, 3)
            .next_line(&mut transfer_rows, &mut transfer_starts),
        Some((1, 0))
    );
    assert_eq!(transfer_rows.len(), 3);
    assert_same_rows(&transfer_rows, &source_at3, "transferred number and rows");
    let dest_at4 = super::line_rows(&mut dest.cache, &dest.blocks[0], 1, 4);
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
