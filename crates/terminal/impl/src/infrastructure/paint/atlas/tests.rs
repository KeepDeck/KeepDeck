//! From ClaudeWrapper term_gpu tests/atlas.rs at b44ab96d (Apache-2.0): the
//! packer's tests, bodies verbatim, beside the packer now that it is private;
//! and the eviction's test on a real device.

use cosmic_text::{fontdb, CacheKey, CacheKeyFlags};

use super::*;
use crate::infrastructure::paint::Gpu;

#[test]
fn fresh_packer_is_empty() {
    assert!(ShelfPacker::new(64, 64).is_empty());
}

#[test]
fn pack_places_then_marks_nonempty() {
    let mut p = ShelfPacker::new(64, 64);
    // +1px padding on each side, so the interior starts at (1, 1).
    assert_eq!(p.pack(10, 10), Some((1, 1)));
    assert!(!p.is_empty());
}

#[test]
fn glyph_wider_than_atlas_never_fits() {
    let mut p = ShelfPacker::new(64, 64);
    assert_eq!(p.pack(100, 10), None);
}

#[test]
fn packer_fills_and_then_returns_none() {
    let mut p = ShelfPacker::new(64, 64);
    let mut packed = 0;
    while p.pack(10, 10).is_some() {
        packed += 1;
        assert!(packed <= 1000, "packer should fill before 1000 glyphs");
    }
    assert!(packed > 0);
    assert_eq!(p.pack(10, 10), None, "full packer rejects further glyphs");
}

#[test]
fn reset_reclaims_the_whole_packer() {
    let mut p = ShelfPacker::new(64, 64);
    while p.pack(10, 10).is_some() {}
    assert_eq!(p.pack(10, 10), None);
    p.reset();
    assert!(p.is_empty());
    assert!(p.pack(10, 10).is_some(), "reset re-enables packing");
}

#[test]
fn row_overflow_advances_to_a_new_shelf() {
    // Width 30 fits two 10px (+2px pad = 12px) glyphs per row; the third wraps.
    let mut p = ShelfPacker::new(30, 64);
    let a = p.pack(10, 10).unwrap();
    let b = p.pack(10, 10).unwrap();
    let c = p.pack(10, 10).unwrap();
    assert_eq!(a.1, b.1, "first two share a shelf (same y)");
    assert!(c.1 > a.1, "third wraps onto a new shelf (greater y)");
}

#[test]
fn an_entry_unused_for_ten_ticks_is_evicted_and_one_in_use_stays() {
    let gpu = Gpu::new().expect("a Metal device");
    let mut atlas = GlyphAtlas::new(&gpu.device);
    let key = |glyph| {
        CacheKey::new(
            fontdb::ID::dummy(),
            glyph,
            26.0,
            (0.0, 0.0),
            CacheKeyFlags::empty(),
        )
        .0
    };
    let square = || {
        Some(RasterizedGlyph {
            data: vec![255; 4 * 4],
            width: 4,
            height: 4,
            left: 0,
            top: 4,
            format: GlyphFormat::Alpha,
        })
    };
    let (used, unused) = (key(1), key(2));
    assert!(atlas.get_or_insert(used, square).is_some());
    assert!(atlas.get_or_insert(unused, square).is_some());

    for _ in 0..10 {
        atlas.get_or_insert(used, || None);
        atlas.end_tick();
    }
    assert!(
        atlas.entries.contains_key(&unused),
        "ten ticks unused: kept"
    );

    atlas.get_or_insert(used, || None);
    atlas.end_tick();
    assert!(atlas.entries.contains_key(&used), "in use: kept");
    assert!(
        !atlas.entries.contains_key(&unused),
        "eleven ticks unused: evicted"
    );
}

#[cfg(target_os = "macos")]
#[test]
fn the_painter_ages_its_atlas_on_the_ticks_that_drew_and_only_on_those() {
    use crate::infrastructure::paint::tests::{drawing_tick, painter};

    let mut painter = painter();
    // The tick another test left open ends first.
    painter.end_tick();
    let key = CacheKey::new(
        fontdb::ID::dummy(),
        7,
        26.0,
        (0.0, 0.0),
        CacheKeyFlags::empty(),
    )
    .0;
    let square = || {
        Some(RasterizedGlyph {
            data: vec![255; 4 * 4],
            width: 4,
            height: 4,
            left: 0,
            top: 4,
            format: GlyphFormat::Alpha,
        })
    };
    assert!(painter.atlas.get_or_insert(key, square).is_some());

    for _ in 0..100 {
        painter.end_tick();
    }
    assert!(
        painter.atlas.entries.contains_key(&key),
        "ticks that drew nothing age nothing"
    );
    for _ in 0..10 {
        drawing_tick(&mut painter);
    }
    assert!(
        painter.atlas.entries.contains_key(&key),
        "ten drawing ticks unused: kept"
    );
    drawing_tick(&mut painter);
    assert!(
        !painter.atlas.entries.contains_key(&key),
        "eleven drawing ticks unused: evicted"
    );
}
