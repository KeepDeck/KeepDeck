//! What the store keeps in its cache, which only its own fields show.

use super::LineStore;
use crate::lines::block::{Body, BLOCK_LINES};
use crate::lines::pack::{pack, Unpacked};
use crate::{Cell, Row};

/// A store at 4 columns holding `count` lines of one row: closed blocks of
/// 256 lines, then the open one.
fn store_of(count: u64) -> LineStore {
    let mut store = LineStore::new(usize::MAX, 4);
    for number in 0..count {
        let cells = format!("{:04}", number % 10_000)
            .chars()
            .map(|c| Cell::default().holding(std::iter::once(c)))
            .collect();
        store.push(&[Row::of(cells, false)], number, None);
    }
    store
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
    store.show(5..8);
    assert!(cached(&store));
}
