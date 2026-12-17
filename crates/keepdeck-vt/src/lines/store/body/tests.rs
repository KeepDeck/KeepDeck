use std::sync::Arc;

use super::{peek_with, take_with};
use crate::lines::pack::{pack, unpack_count, Cache, PackJob, Source, Unpacked};
use crate::lines::{Need, Reserve};

fn need() -> Need {
    Need {
        reserve: Reserve {
            session: 1,
            generation: 2,
            id: 3,
        },
    }
}

#[test]
fn a_cache_hit_avoids_the_source_and_a_miss_without_one_needs_loading() {
    let need = need();
    let mut cache = Cache::default();
    assert!(matches!(peek_with(&cache, 7, || Err(need)), Err(got) if got == need));
    assert!(matches!(take_with(&mut cache, 7, || Err(need)), Err(got) if got == need));
    assert!(cache.get(7).is_none());

    let verified = b"verified body".to_vec().into_boxed_slice();
    let verified_at = verified.as_ptr();
    cache.protect(7, verified, Box::new([]));
    let Ok(Unpacked::Bytes(peeked)) = peek_with(&cache, 7, || panic!("source read on cache hit"))
    else {
        panic!("a cache hit is bytes");
    };
    assert_eq!(peeked.as_ptr(), verified_at);
    let Ok(Unpacked::Bytes(taken)) =
        take_with(&mut cache, 7, || panic!("source read on cache hit"))
    else {
        panic!("a cache hit is bytes");
    };
    assert_eq!(taken.as_ptr(), verified_at);
}

#[test]
fn a_cache_miss_with_an_available_source_reads_it_as_before() {
    let mut cache = Cache::default();
    let closed: &[u8] = b"closed body";
    let Ok(Unpacked::Bytes(peeked)) = peek_with(&cache, 8, || Ok(Source::Closed(closed))) else {
        panic!("an available closed source is bytes");
    };
    assert_eq!(peeked, closed);
    assert!(cache.get(8).is_none(), "peek does not fill the cache");

    let raw = b"packed body".to_vec();
    let job = PackJob {
        made: 9,
        body: Arc::from(raw.clone()),
    };
    let packed = pack(&job);
    let before = unpack_count();
    let Ok(Unpacked::Owned(peeked)) = peek_with(&cache, 9, || Ok(Source::Packed(&packed.bytes)))
    else {
        panic!("an available packed source is unpacked for the read");
    };
    assert_eq!(peeked.as_ref(), raw.as_slice());
    assert_eq!(unpack_count(), before + 1, "peek unpacks once");
    assert!(cache.get(9).is_none());

    let before = unpack_count();
    let Ok(Unpacked::Bytes(taken)) = take_with(&mut cache, 9, || Ok(Source::Packed(&packed.bytes)))
    else {
        panic!("an available packed source is bytes");
    };
    assert_eq!(taken, raw.as_slice());
    assert_eq!(unpack_count(), before + 1, "take unpacks once");
    assert_eq!(cache.get(9), Some(raw.as_slice()));
}
