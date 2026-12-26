use super::{peek, take};
use crate::lines::block::tests::{closed_bytes, packed_bytes};
use crate::lines::pack::{unpack_count, Cache, Unpacked};
use crate::lines::store::release::tests::accepted_store_sections;
use crate::lines::store::tests::{row_of, store_of, SPILL};
use crate::lines::tests::pack_all;
use crate::lines::Need;

#[test]
fn a_cache_hit_avoids_the_source_and_a_miss_without_one_needs_loading() {
    let line = |number| (vec![row_of(number)], Some(1));
    let (mut store, _) = accepted_store_sections(4, line, SPILL);
    assert!(store.blocks[0].release_body(SPILL));
    let block = &store.blocks[0];
    let need = Need::full(SPILL);
    let mut cache = Cache::default();
    assert!(matches!(peek(&cache, block), Err(got) if got == need));
    assert!(matches!(take(&mut cache, block), Err(got) if got == need));
    assert!(cache.get(block.made).is_none());

    // The block still has no body of its own: what is read is the cache's.
    let verified = b"verified body".to_vec().into_boxed_slice();
    let verified_at = verified.as_ptr();
    cache.protect(block.made, verified, Box::new([]));
    let Ok(Unpacked::Bytes(peeked)) = peek(&cache, block) else {
        panic!("a cache hit is bytes");
    };
    assert_eq!(peeked.as_ptr(), verified_at);
    let Ok(Unpacked::Bytes(taken)) = take(&mut cache, block) else {
        panic!("a cache hit is bytes");
    };
    assert_eq!(taken.as_ptr(), verified_at);
}

#[test]
fn a_cache_miss_with_an_available_source_reads_it_and_only_take_keeps_it() {
    let mut store = store_of(3);
    store.blocks[0].close();
    let block = &store.blocks[0];
    let raw = closed_bytes(block).expect("a closed body").to_vec();
    let mut cache = Cache::default();
    let Ok(Unpacked::Bytes(peeked)) = peek(&cache, block) else {
        panic!("an available closed source is bytes");
    };
    assert_eq!(peeked, raw.as_slice());
    assert!(
        cache.get(block.made).is_none(),
        "peek does not fill the cache"
    );

    pack_all(&mut store);
    let block = &store.blocks[0];
    assert!(packed_bytes(block).is_some(), "the block is packed");
    let before = unpack_count();
    let Ok(Unpacked::Owned(peeked)) = peek(&cache, block) else {
        panic!("an available packed source is unpacked for the read");
    };
    assert_eq!(peeked.as_ref(), raw.as_slice());
    assert_eq!(unpack_count(), before + 1, "peek unpacks once");
    assert!(cache.get(block.made).is_none());

    let before = unpack_count();
    let Ok(Unpacked::Bytes(taken)) = take(&mut cache, block) else {
        panic!("an available packed source is bytes");
    };
    assert_eq!(taken, raw.as_slice());
    assert_eq!(unpack_count(), before + 1, "take unpacks once");
    assert_eq!(cache.get(block.made), Some(raw.as_slice()));

    let before = unpack_count();
    assert!(matches!(peek(&cache, block), Ok(Unpacked::Bytes(bytes)) if bytes == raw));
    assert!(matches!(take(&mut cache, block), Ok(Unpacked::Bytes(bytes)) if bytes == raw));
    assert_eq!(unpack_count(), before, "a cache hit unpacks nothing");
}
