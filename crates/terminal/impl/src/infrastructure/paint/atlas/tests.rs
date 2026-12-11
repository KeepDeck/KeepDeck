//! From ClaudeWrapper term_gpu tests/atlas.rs at b44ab96d (Apache-2.0): the
//! packer's tests, bodies verbatim, beside the packer now that it is private;
//! and the eviction's test on a real device.

use cosmic_text::{fontdb, CacheKey, CacheKeyFlags};

use super::*;
use crate::infrastructure::paint::Gpu;

/// Drawing ticks after which the atlas has forgotten a glyph none of them
/// drew: what the paint tests age it by.
pub(in crate::infrastructure::paint) const TICKS_TO_FORGET: u32 = MAX_UNUSED_TICKS + 1;

/// The key of glyph `glyph` of no font: no text draws it.
pub(in crate::infrastructure::paint) fn filler(glyph: u16) -> CacheKey {
    CacheKey::new(
        fontdb::ID::dummy(),
        glyph,
        26.0,
        (0.0, 0.0),
        CacheKeyFlags::empty(),
    )
    .0
}

/// A 4 × 4 glyph.
pub(in crate::infrastructure::paint) fn square() -> Option<RasterizedGlyph> {
    Some(RasterizedGlyph {
        data: vec![255; 4 * 4],
        width: 4,
        height: 4,
        left: 0,
        top: 4,
        format: GlyphFormat::Alpha,
    })
}

/// A glyph as big as a layer, its padding included: it fills an empty layer
/// and fits in no other.
pub(in crate::infrastructure::paint) fn whole_layer() -> Option<RasterizedGlyph> {
    let side = ATLAS_SIZE - 2 * GLYPH_PAD;
    Some(RasterizedGlyph {
        data: vec![0; (side * side) as usize],
        width: side,
        height: side,
        left: 0,
        top: 0,
        format: GlyphFormat::Alpha,
    })
}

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
    let gpu = Gpu::new(std::sync::Arc::new(|_| {})).expect("a Metal device");
    let mut atlas = GlyphAtlas::new(&gpu.device);
    let (used, unused) = (filler(1), filler(2));
    assert!(matches!(atlas.get_or_insert(used, square), Ok(Some(_))));
    assert!(matches!(atlas.get_or_insert(unused, square), Ok(Some(_))));

    for _ in 0..10 {
        assert!(matches!(atlas.get_or_insert(used, || None), Ok(Some(_))));
        atlas.end_tick();
    }
    assert!(
        atlas.entries.contains_key(&unused),
        "ten ticks unused: kept"
    );

    assert!(matches!(atlas.get_or_insert(used, || None), Ok(Some(_))));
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
    let key = filler(7);
    assert!(matches!(
        painter.atlas.get_or_insert(key, square),
        Ok(Some(_))
    ));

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

#[test]
fn a_full_layer_sends_packing_to_the_next_and_past_the_last_the_atlas_is_full() {
    let gpu = Gpu::new(std::sync::Arc::new(|_| {})).expect("a Metal device");
    let mut atlas = GlyphAtlas::new(&gpu.device);
    let mut glyphs = 0..;
    let mut place = |atlas: &mut GlyphAtlas, raster: fn() -> Option<RasterizedGlyph>| {
        atlas.get_or_insert(filler(glyphs.next().expect("a glyph")), raster)
    };

    let mut placed = place(&mut atlas, square);
    while matches!(placed, Ok(Some(PlacedGlyph { layer: 0, .. }))) {
        placed = place(&mut atlas, square);
    }
    assert!(
        matches!(placed, Ok(Some(PlacedGlyph { layer: 1, .. }))),
        "layer 0 full, the next glyph is packed into layer 1: {placed:?}"
    );
    for layer in 2..MAX_LAYERS as u32 {
        let placed = place(&mut atlas, whole_layer);
        assert!(
            matches!(placed, Ok(Some(PlacedGlyph { layer: l, .. })) if l == layer),
            "layer {layer}: {placed:?}"
        );
    }
    assert!(
        matches!(place(&mut atlas, square), Err(AtlasFull)),
        "every layer full"
    );

    atlas.end_tick();
    assert!(atlas.entries.is_empty(), "the full atlas is compacted");
    assert!(matches!(
        place(&mut atlas, square),
        Ok(Some(PlacedGlyph { layer: 0, .. }))
    ));
}

#[test]
fn clearing_a_layer_moves_the_generation_on() {
    let gpu = Gpu::new(std::sync::Arc::new(|_| {})).expect("a Metal device");
    let mut atlas = GlyphAtlas::new(&gpu.device);
    assert!(matches!(
        atlas.get_or_insert(filler(1), square),
        Ok(Some(_))
    ));
    for _ in 0..MAX_UNUSED_TICKS {
        atlas.end_tick();
    }
    assert_eq!(atlas.generation(), 0, "a tick that clears nothing");
    atlas.end_tick();
    assert_eq!(atlas.generation(), 1, "the emptied layer is cleared");

    let mut glyphs = 2..;
    while atlas
        .get_or_insert(filler(glyphs.next().expect("a glyph")), whole_layer)
        .is_ok()
    {}
    atlas.end_tick();
    assert_eq!(atlas.generation(), 2, "the full atlas is compacted, once");
    atlas.end_tick();
    assert_eq!(atlas.generation(), 2, "nothing to clear");
}

#[test]
fn touching_keeps_a_glyph_and_says_when_one_is_gone() {
    let gpu = Gpu::new(std::sync::Arc::new(|_| {})).expect("a Metal device");
    let mut atlas = GlyphAtlas::new(&gpu.device);
    let (key, other) = (filler(1), filler(2));
    assert!(matches!(atlas.get_or_insert(key, square), Ok(Some(_))));
    for _ in 0..MAX_UNUSED_TICKS + 2 {
        assert!(atlas.touch(&[key]), "in the atlas");
        atlas.end_tick();
    }
    assert!(atlas.touch(&[key]), "touched every tick: kept");
    assert!(
        !atlas.touch(&[key, other]),
        "one of them is not in the atlas"
    );
    for _ in 0..=MAX_UNUSED_TICKS {
        atlas.end_tick();
    }
    assert!(!atlas.touch(&[key]), "untouched: forgotten");
}
