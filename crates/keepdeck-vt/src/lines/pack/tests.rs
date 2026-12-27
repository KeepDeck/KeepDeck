use std::sync::Arc;

use super::super::line::Shape;
use super::{pack, unpack_count, Cache, PackJob, Source, Unpacked, CACHED, GEOMETRY_CACHED};
use crate::lines::GeometryLine;

fn shapes() -> Box<[Shape]> {
    vec![Shape::from(GeometryLine {
        cells: 1,
        width: 1,
        continues: false,
        filled: false,
        arrival: 1,
    })]
    .into_boxed_slice()
}

fn body(made: u64) -> Box<[u8]> {
    format!("body {made}").into_bytes().into_boxed_slice()
}

fn packed(made: u64) -> (Vec<u8>, Box<[u8]>) {
    let raw = format!("body {made}").into_bytes();
    let job = PackJob {
        key: (0, made),
        body: Arc::from(raw.clone()),
    };
    (raw, pack(&job).bytes)
}

#[test]
fn one_protected_body_survives_four_other_packed_reads() {
    let mut cache = Cache::default();
    let verified = b"verified response".to_vec().into_boxed_slice();
    let verified_at = verified.as_ptr();
    cache.protect(42, verified, shapes());
    for made in 0..4 {
        let (raw, bytes) = packed(made);
        assert!(matches!(
            cache.take(made, Source::Packed(&bytes)),
            Unpacked::Bytes(_)
        ));
        assert_eq!(cache.get(made), Some(raw.as_slice()));
    }
    let got = cache.get(42).expect("the protected body is still present");
    assert_eq!(got.as_ptr(), verified_at, "the body moved without a copy");
    assert_eq!(got, b"verified response");
    assert_eq!(cache.bodies.len(), CACHED, "the shared limit is kept");
    assert_eq!(
        cache.bodies.iter().filter(|body| body.made == 42).count(),
        1
    );
    assert!(cache.get(0).is_none(), "the oldest unprotected body left");
    for made in 1..4 {
        assert!(cache.get(made).is_some());
    }
    let before = unpack_count();
    assert_eq!(cache.get(42).map(|body| body.as_ptr()), Some(verified_at));
    assert!(cache.get(99).is_none(), "a miss is distinguishable");
    assert_eq!(unpack_count(), before, "get neither unpacks nor fills");
    let Unpacked::Bytes(peeked) = cache.peek(42, Source::Packed(&[])) else {
        panic!("the protected body is a cache hit");
    };
    assert_eq!(peeked.as_ptr(), verified_at);
}

#[test]
fn a_new_protected_body_replaces_the_previous_protection() {
    let mut cache = Cache::default();
    let first = b"first verified".to_vec().into_boxed_slice();
    cache.protect(1, first, shapes());
    for made in [2, 3, 4] {
        let (_, bytes) = packed(made);
        assert!(matches!(
            cache.take(made, Source::Packed(&bytes)),
            Unpacked::Bytes(_)
        ));
    }
    assert_eq!(cache.bodies.len(), CACHED);
    let second = b"second verified".to_vec().into_boxed_slice();
    let second_at = second.as_ptr();
    cache.protect(5, second, shapes());
    assert_eq!(cache.protected, Some(5));
    // The previous protected body is ordinary now, and the most recently
    // used of the ordinary ones: the oldest of the others left for the new.
    assert!(cache.get(2).is_none(), "the oldest unprotected body left");
    assert!(
        cache.resident(1).is_some(),
        "the previous protected body stays with its shapes"
    );
    let got = cache.get(5).expect("the new protected body is present");
    assert_eq!(got.as_ptr(), second_at, "the new body moved without a copy");
    assert_eq!(got, b"second verified");
    assert_eq!(cache.bodies.len(), CACHED, "no fifth body was added");
    // Three more reads fill the places: the previous protected body leaves
    // last of the ordinary ones, its shapes staying without it.
    for made in [6, 7, 8] {
        assert!(cache.get(1).is_some(), "body 1 stays before read {made}");
        let (_, bytes) = packed(made);
        assert!(matches!(
            cache.take(made, Source::Packed(&bytes)),
            Unpacked::Bytes(_)
        ));
    }
    assert!(cache.get(1).is_none(), "the previous protected body left");
    assert!(cache.peek_shapes(1).is_some(), "its shapes stay");
    let (_, bytes) = packed(9);
    assert!(matches!(
        cache.take(9, Source::Packed(&bytes)),
        Unpacked::Bytes(_)
    ));
    assert_eq!(
        cache.get(5).map(<[u8]>::as_ptr),
        Some(second_at),
        "the new protection keeps the oldest body"
    );
    assert!(cache.get(6).is_none(), "the oldest unprotected body leaves");
    assert_eq!(cache.bodies.len(), CACHED);
}

#[test]
fn the_same_made_has_no_duplicate_and_forget_clears_its_protection() {
    let mut cache = Cache::default();
    let first = b"first body".to_vec().into_boxed_slice();
    cache.protect(7, first, shapes());
    let second = b"second body".to_vec().into_boxed_slice();
    let second_at = second.as_ptr();
    cache.protect(7, second, shapes());
    assert_eq!(cache.bodies.len(), 1, "no duplicate for the same made");
    assert_eq!(cache.get(7).map(|body| body.as_ptr()), Some(second_at));
    assert_eq!(cache.get(7), Some(&b"second body"[..]));
    assert_eq!(cache.protected, Some(7));

    cache.forget(7);
    assert!(cache.get(7).is_none(), "forget removes the body");
    assert!(cache.protected.is_none(), "forget clears the protection");

    let other = b"other body".to_vec().into_boxed_slice();
    cache.protect(8, other, shapes());
    cache.forget(7);
    assert_eq!(cache.protected, Some(8));
    assert!(cache.get(8).is_some());
}

#[test]
fn without_protection_the_oldest_body_still_leaves_first() {
    let mut cache = Cache::default();
    assert!(cache.protected.is_none());
    for made in 0..5 {
        let (_, bytes) = packed(made);
        assert!(matches!(
            cache.take(made, Source::Packed(&bytes)),
            Unpacked::Bytes(_)
        ));
    }
    assert!(cache.get(0).is_none());
    for made in 1..5 {
        assert!(cache.get(made).is_some());
    }
    assert_eq!(cache.bodies.len(), CACHED);
}

/// A look at kept shapes that is no use — the store's check and its reads
/// look so — leaves the entry as old as it was: the shapes leaving for a new
/// entry are the ones that would have left without the look. A use makes the
/// same entry the most recently used, so the next oldest leaves instead.
#[test]
fn a_look_at_shapes_that_is_no_use_changes_no_eviction() {
    let kept = GEOMETRY_CACHED as u64;
    for (used, leaves) in [(false, 0), (true, 1)] {
        let mut cache = Cache::default();
        for made in 0..kept {
            cache.keep_shapes(made, shapes());
        }
        let found = if used {
            cache.shapes(0).is_some()
        } else {
            cache.peek_shapes(0).is_some()
        };
        assert!(found, "the shapes are there to look at");
        cache.keep_shapes(9, shapes());
        for made in (0..kept).chain([9]) {
            assert_eq!(
                cache.peek_shapes(made).is_some(),
                made != leaves,
                "block {made}'s shapes, block {leaves}'s left"
            );
        }
    }
}

/// Shapes read again for a block whose body has its own are not kept apart,
/// so they take no protection from the ones kept so before: those stay while
/// bodies leave their shapes behind, more of them than there are places.
#[test]
fn shapes_read_again_beside_their_body_leave_the_ones_awaited_before_protected() {
    let (awaited, beside) = (1, 2);
    let mut cache = Cache::default();
    cache.keep_shapes(awaited, shapes());
    cache.protect(beside, body(beside), shapes());
    cache.keep_shapes(beside, shapes());
    for made in 3..10 {
        cache.protect(made, body(made), shapes());
    }
    for made in beside..10 {
        assert_eq!(cache.get(made).is_some(), made >= 6, "body {made}");
    }
    assert!(cache.peek_shapes(awaited).is_some(), "the awaited stay");
    assert!(
        cache.peek_shapes(beside).is_none(),
        "the oldest of the others left in their place"
    );
    for made in 3..6 {
        assert!(
            cache.peek_shapes(made).is_some(),
            "body {made} left its shapes"
        );
    }
}

/// Shapes kept apart take the protection from the ones kept so before: as
/// bodies leave their shapes behind, those leave first, and the new ones stay
/// though they are the oldest then. A block that leaves the store takes both
/// its shapes and their protection along.
#[test]
fn the_protection_of_shapes_goes_to_the_next_kept_apart_and_with_their_block() {
    let (before, awaited) = (1, 2);
    let mut cache = Cache::default();
    cache.keep_shapes(before, shapes());
    cache.keep_shapes(awaited, shapes());
    // Bodies 3 to 6 leave their shapes: the last two find no free place.
    for made in 3..11 {
        cache.protect(made, body(made), shapes());
    }
    assert!(cache.peek_shapes(before).is_none(), "protected no more");
    assert!(cache.peek_shapes(3).is_none(), "then the next oldest");
    assert!(cache.peek_shapes(awaited).is_some(), "the awaited stay");

    cache.forget(awaited);
    assert!(cache.peek_shapes(awaited).is_none(), "forgotten");
    assert_eq!(cache.awaited, None, "nothing is protected in their place");
}
