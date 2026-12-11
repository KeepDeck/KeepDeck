//! What the store keeps in its cache and its blocks' counts, which only its
//! own fields show.

use super::LineStore;
use crate::lines::block::{Body, Counted, BLOCK_LINES};
use crate::lines::pack::{pack, Unpacked};
use crate::lines::tests::styled_store;
use crate::{Cell, Row};

/// A store at 4 columns holding `count` lines of one row: closed blocks of
/// 256 lines, then the open one.
fn store_of(count: u64) -> LineStore {
    let mut store = LineStore::new(usize::MAX, 4);
    for number in 0..count {
        store.push(&[row_of(number)], number, None);
    }
    store
}

/// Line `number`'s one row: its number in 4 digits.
fn row_of(number: u64) -> Row {
    let cells = format!("{:04}", number % 10_000)
        .chars()
        .map(|c| Cell::default().holding(std::iter::once(c)))
        .collect();
    Row::of(cells, false)
}

#[test]
fn show_keeps_the_packed_blocks_it_shows_unpacked() {
    let mut store = store_of(2 * BLOCK_LINES as u64 + 10);
    while let Some(job) = store.take_pack_job() {
        store.install(pack(&job));
    }
    let cached = |store: &LineStore| {
        let block = &store.blocks[0];
        assert!(matches!(block.body, Body::Packed(_)), "the block is packed");
        matches!(
            store.cache.peek(block.made, &block.body),
            Unpacked::Bytes(_)
        )
    };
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
    let cached = |store: &LineStore| {
        let block = &store.blocks[0];
        assert!(matches!(block.body, Body::Packed(_)), "the block is packed");
        matches!(
            store.cache.peek(block.made, &block.body),
            Unpacked::Bytes(_)
        )
    };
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
