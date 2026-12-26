//! What the store keeps in its cache and its blocks' counts, which only its
//! own fields show.

use std::ops::ControlFlow;

use super::{line_rows_until, Closed, LineStore};
use crate::lines::block::tests::{packed_bytes, packed_owner, plain_headers, recorded_of};
use crate::lines::block::{Block, Counted, BLOCK_LINES};
use crate::lines::pack::{pack, unpack, unpack_count, Cache, Source, Unpacked};
use crate::lines::tests::{pack_all, printed, styled_store};
use crate::lines::{Need, Toward};
use crate::record::{
    read_geometry, read_prefix, write_geometry, write_prefix, Descriptor, GeometryLine,
};
use crate::{Cell, Reserve, Row};

mod accepted;
mod deferred;
mod joined;
mod partial;
mod partial_open;
mod record;
mod transfer;
mod weight;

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

pub(super) const SPILL: Reserve = Reserve {
    session: 41,
    generation: 42,
    id: 43,
};

/// A reference line: its number and `abcde` printed at the initial width.
pub(super) fn reference_line(number: u64) -> Vec<Row> {
    let text = format!("{number:03}abcde");
    let rows = printed(text.as_bytes(), 2, 20);
    assert_eq!(rows.len(), 4, "line {number}");
    rows
}

/// Reprints `numbers` in one ED3 cycle and closes the frame unchanged.
pub(super) fn close_reprint(
    store: &mut LineStore,
    numbers: &[u64],
    line_for: &mut impl FnMut(u64) -> (Vec<Row>, u32),
) {
    store.set_aside(256);
    for (at, &number) in numbers.iter().enumerate() {
        let (rows, arrival) = line_for(number);
        store.push(&rows, 256 + at as u64, Some(arrival));
    }
    assert_eq!(
        store.close_frame(10),
        Closed::Matched {
            next: 256,
            changed: Vec::new(),
        }
    );
}

/// An accepted store split into fragments 10..21 and 30..41, with an
/// independent plain store that went through the same reprint.
pub(super) fn fragment_stores() -> (LineStore, LineStore) {
    fragment_stores_with(
        accepted::reference_store(),
        accepted::reference_store(),
        |number| (reference_line(number), 2),
    )
}

pub(super) fn fragment_stores_with(
    mut plain: LineStore,
    mut accepted: LineStore,
    mut line_for: impl FnMut(u64) -> (Vec<Row>, u32),
) -> (LineStore, LineStore) {
    accepted::confirm_record(&mut accepted);
    assert!(recorded_of(&accepted.blocks[0]).is_some());
    assert!(recorded_of(&plain.blocks[0]).is_none());

    let numbers: Vec<u64> = (10..=20).chain(30..=40).collect();
    for store in [&mut plain, &mut accepted] {
        close_reprint(store, &numbers, &mut line_for);
    }
    (accepted, plain)
}

pub(super) fn pair_store(arrival: u32, state: usize) -> LineStore {
    let mut store = LineStore::new(usize::MAX, 4);
    store.push(&printed(b"ab", 4, 20), 0, Some(1));
    store.push(&printed(b"abcdefghij", 4, 20), 1, Some(arrival));
    match state {
        0 => {}
        1 => store.blocks[0].close(),
        2 => {
            store.blocks[0].close();
            pack_all(&mut store);
        }
        _ => {
            store.blocks[0].close();
            accepted::confirm_record(&mut store);
        }
    }
    store
}

/// The whole of line `index` of `block` laid out at `width`.
pub(super) fn line_rows(
    cache: &mut Cache,
    block: &Block,
    index: usize,
    width: usize,
) -> Result<Vec<Row>, Need> {
    line_rows_until(cache, block, index, None, width)
}

pub(super) fn line_texts(store: &LineStore, width: usize) -> Vec<(u64, String)> {
    let (mut rows, mut starts) = (Vec::new(), Vec::new());
    let mut texts = Vec::new();
    let mut walk = store.rows_from(0, width).expect("the body is available");
    let mut from = 0;
    while let Some((number, _)) = walk
        .next_line(&mut rows, &mut starts)
        .expect("the body is available")
    {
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

pub(super) fn line_bytes(block: &Block, index: usize) -> (String, Vec<u8>, Vec<u8>) {
    let bytes = match block.source().expect("the body is available") {
        Source::Builder(builder) => Unpacked::Builder(builder),
        Source::Closed(bytes) => Unpacked::Bytes(bytes),
        Source::Packed(bytes) => Unpacked::Owned(unpack(bytes)),
    };
    let view = bytes.view();
    let line = view.line(index);
    (
        line.text.to_string(),
        line.runs.to_vec(),
        line.layout.to_vec(),
    )
}

pub(super) fn scanned_toward(
    store: &mut LineStore,
    from: u64,
    toward: Toward,
) -> Vec<(u64, String)> {
    let mut texts = Vec::new();
    let _ = store.scan(from, toward, &mut |line, text| {
        texts.push((line.0, text.text().to_string()));
        ControlFlow::Continue(())
    });
    texts
}

pub(super) fn scanned(store: &mut LineStore) -> Vec<(u64, String)> {
    scanned_toward(store, 0, Toward::Newer)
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
    let mut left_walk = left.rows_from(0, width).expect("the body is available");
    let mut right_walk = right.rows_from(0, width).expect("the body is available");
    let (mut left_from, mut right_from) = (0, 0);
    loop {
        let left_next = left_walk
            .next_line(&mut left_rows, &mut left_starts)
            .expect("the body is available");
        let right_next = right_walk
            .next_line(&mut right_rows, &mut right_starts)
            .expect("the body is available");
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
        store
            .cache
            .peek(block.made, block.source().expect("the body is available")),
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
    store.show(1, 4, 5..8).expect("the body is available");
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
    store.show(1, 20, 5..8).expect("the body is available");
    assert!(cached(&store), "the window's block");
    store.count(7).expect("the body is available");
    assert!(cached(&store), "the count read around the cache");
}

#[test]
fn counting_another_width_unpacks_packed_bodies_only_when_the_block_has_units() {
    for (has_units, mut store) in [
        (false, store_of(BLOCK_LINES as u64)),
        (true, styled_store(BLOCK_LINES as u64)),
    ] {
        pack_all(&mut store);
        assert_eq!(store.blocks.len(), 1);
        assert!(
            packed_bytes(&store.blocks[0]).is_some(),
            "the single block is packed"
        );
        let headers = plain_headers(&store.blocks[0]).expect("plain headers");
        assert_eq!(headers.len(), BLOCK_LINES);
        assert_eq!(
            headers.iter().any(|header| header.shape().has_unit()),
            has_units,
            "the headers decide whether the block has a unit"
        );

        let before_first = unpack_count();
        store.count(7).expect("the body is available");
        let after_first = unpack_count();
        assert_eq!(
            after_first - before_first,
            usize::from(has_units),
            "the first count(7) unpack delta"
        );
        let before_second = unpack_count();
        store.count(7).expect("the body is available");
        let after_second = unpack_count();
        assert_eq!(
            after_second - before_second,
            0,
            "a repeated count(7) must reuse Counted"
        );

        let expected_rows = if has_units {
            (0..BLOCK_LINES)
                .map(|index| {
                    line_rows(&mut store.cache, &store.blocks[0], index, 7)
                        .expect("the body is available")
                        .len() as u64
                })
                .sum()
        } else {
            BLOCK_LINES as u64
        };
        let counted = store.blocks[0]
            .other
            .get()
            .expect("Counted is stored for width 7");
        assert_eq!(
            (counted.width, counted.front, counted.end),
            (7, 0, BLOCK_LINES),
            "the stored width-7 Counted range"
        );
        assert_eq!(counted.rows, expected_rows, "the width-7 Counted row count");
        assert_eq!(store.blocks[0].counted(7), Some(expected_rows));
    }
}

#[test]
fn split_last_unpacks_a_cold_packed_source_once() {
    let mut store = LineStore::new(usize::MAX, 4);
    store.push(&printed(b"ab", 4, 20), 0, Some(1));
    store.push(&printed(b"abcdefghij", 4, 20), 1, Some(5));
    store.blocks[0].close();
    pack_all(&mut store);
    assert!(
        packed_bytes(&store.blocks[0]).is_some(),
        "the source is packed"
    );

    let before = unpack_count();
    let tail = store
        .split_last(1)
        .expect("a cold packed source splits at an item boundary");
    assert!(store.resolve_clip(), "the prefix is written");
    let after = unpack_count();
    assert_eq!(
        after - before,
        1,
        "the split and the write of its prefix unpack once together"
    );
    assert_eq!((tail.number, tail.rows.len(), tail.arrival), (2, 1, None));
    let text: String = tail.rows[0]
        .cells()
        .iter()
        .filter_map(|cell| cell.ascii())
        .map(char::from)
        .collect();
    assert_eq!(text, "ij");
    store.check().expect("the split store is valid");
}

#[test]
fn a_width_is_counted_once_a_block_and_again_only_where_the_lines_moved() {
    // Three closed blocks and the open one, every line one row at 7.
    let mut store = store_of(3 * BLOCK_LINES as u64 + 10);
    let counted = |store: &LineStore| -> Vec<bool> {
        let blocks = store.blocks.iter();
        blocks.map(|block| block.counted(7).is_some()).collect()
    };
    store.count(7).expect("the body is available");
    assert_eq!(counted(&store), [true; 4], "each block's count kept");
    // A mark in a middle block's count: a block counted again loses it.
    let marked = Counted {
        rows: 999,
        ..store.blocks[1].other.get().expect("counted at 7")
    };
    store.blocks[1].other.set(Some(marked));
    store.count(6).expect("a second view");
    assert_eq!(store.blocks[1].counted(7), Some(999), "the first view stays counted");
    // One line evicted: only the front block's lines moved.
    store.set_limit(store.arrival() as usize - 1);
    assert_eq!(store.fit(0), 0);
    assert_eq!(counted(&store), [false, true, true, true]);
    store.count(7).expect("the body is available");
    assert_eq!(store.blocks[0].counted(7), Some(BLOCK_LINES as u64 - 1));
    assert_eq!(store.blocks[1].counted(7), Some(999), "not counted again");
    // One line pushed: only the open block's.
    store.push(&[row_of(store.high())], store.high(), None);
    assert_eq!(counted(&store), [true, true, true, false]);
    store.count(7).expect("the body is available");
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
    store.set_width(2).expect("the body is available");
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
    let filled: Vec<bool> = lines.iter().map(|line| line.filled).collect();
    assert_eq!(filled, [false, false, true], "at the width they came at");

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
        assert_eq!(line.filled, header.filled);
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
        let key = packed.key;
        let bytes_at = packed.bytes.as_ptr();
        store.install(packed);
        let at = store
            .blocks
            .iter()
            .position(|block| block.made == key.1)
            .expect("the packed block is still held");
        let stale = pack(&job);
        store.install(stale);
        let bytes = packed_bytes(&store.blocks[at]).expect("install leaves the block packed");
        assert_eq!(bytes.as_ptr(), bytes_at);
        let owner = packed_owner(&store.blocks[at]).expect("install leaves the block packed");
        assert_eq!(store.blocks[at].key(), key);
        assert_eq!(owner.bytes.as_ptr(), bytes_at);
        packed_blocks += 1;
    }
    assert_eq!(packed_blocks, 2);
    assert_eq!(line_texts(&store, 4), before);
}

/// The text of a block closes it, not the addresses its lines link to, and
/// each line keeps its own once the block is packed.
#[test]
fn a_long_address_of_its_own_on_each_line_closes_no_block_early_and_is_kept_packed() {
    let address = |number: usize| format!("https://e/{number:04}/{}", "x".repeat(2_000));
    let mut store = LineStore::new(usize::MAX, 4);
    for number in 0..BLOCK_LINES {
        assert!(store.take_pack_job().is_none(), "closed by {number} lines");
        let line = format!("\x1b]8;;{}\x1b\\{number:04}", address(number));
        store.push(&printed(line.as_bytes(), 4, 4), number as u64, None);
    }
    pack_all(&mut store);
    assert_eq!(store.blocks.len(), 1);
    assert!(
        packed_bytes(&store.blocks[0]).is_some(),
        "closed by its last line"
    );

    let (mut rows, mut starts) = (Vec::new(), Vec::new());
    let mut walk = store.rows_from(0, 4).expect("the body is available");
    while walk
        .next_line(&mut rows, &mut starts)
        .expect("the body is available")
        .is_some()
    {}
    assert_eq!(rows.len(), BLOCK_LINES);
    for (number, row) in rows.iter().enumerate() {
        let address = address(number);
        let linked = |cell: &Cell| cell.hyperlink() == Some(address.as_str());
        assert!(row.cells().iter().all(linked), "line {number}");
    }
}
