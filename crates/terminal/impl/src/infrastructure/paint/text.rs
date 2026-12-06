//! From ClaudeWrapper term_gpu text.rs at b44ab96d (Apache-2.0); changed: the
//! primary family is a name (no `FontFamily` enum); `shape` has no wrap width
//! and keeps a cluster's glyphs without cosmic-text's line, and `shape_char`
//! reports no baseline — both glyph paths sit on the cell's baseline, which the
//! painter measures from the face's em metrics (`resolve_face`), where
//! term_gpu's `FaceMetrics` made the cell; a face with no advance for "M" is
//! not resolved; both tiers age as the atlas does (`aging`), `end_frame` being
//! `end_tick`; a subpixel mask folds through `as_chunks`.
//!
//! Bridge between `cosmic-text` and our glyph atlas.
//!
//! Owns nothing but its caches — the caller passes in `&mut FontSystem` and
//! `&mut SwashCache`, which the painter keeps for the process.
//!
//! ## Subpixel positioning
//!
//! `cosmic_text::CacheKey` already includes `x_bin` and `y_bin` of type
//! `SubpixelBin` (4 variants each: `Zero`, `One`, `Two`, `Three`). When the
//! shaper computes `glyph.physical(offset, scale)`, the fractional part of
//! the position bins into one of 16 combinations, and the rasterizer
//! produces the glyph image aligned to that subpixel offset.
//!
//! So **subpixel positioning is automatic for us** — we cache by the full
//! `CacheKey` (which includes both bins) and the right image lands in the
//! atlas. Memory cost is ×16 per glyph variant vs Warp's ×3 (Warp does
//! 3 X-bins and snaps Y in the vertex shader); we accept the extra memory
//! for crisper Y positioning and zero hand-rolled code.
//!
//! ## Font fallback
//!
//! cosmic-text's `FontSystem` scans the OS font database on construction
//! (`fontdb` under the hood) and resolves missing glyphs by walking the
//! database — so colour emoji (`Apple Color Emoji`), CJK, and other scripts
//! work out of the box on a system with the corresponding fonts installed. We
//! do not configure an explicit fallback chain — the OS already provides one,
//! and overriding it tends to make things worse, not better.
//!
//! What we **do** choose is the *primary* family, by name.

use std::collections::HashMap;

use cosmic_text::{
    fontdb, Attrs, Buffer, CacheKey, Family, FontSystem, LayoutGlyph, Metrics, Shaping, Style,
    SwashCache, SwashContent, Weight,
};
use rustc_hash::FxHashMap;

use super::aging::{forget_unused, Kept, Tick};
use super::atlas::{GlyphFormat, RasterizedGlyph};

/// Single-codepoint glyph resolved via direct cmap lookup, bypassing
/// cosmic-text's shaper. Mirrors Warp's `glyph_for_char` hot path: caller
/// gets enough state to construct a `CacheKey` without paying for `String`
/// allocation, BiDi analysis, or `ShapeBuffer` reuse.
#[derive(Debug, Clone, Copy)]
pub(super) struct CharGlyph {
    pub font_id: fontdb::ID,
    pub glyph_id: u16,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct FaceKey {
    weight: Weight,
    style: Style,
}

/// A primary face and its metrics in em units: what a cell is measured from.
#[derive(Debug, Clone, Copy)]
pub(super) struct FaceInfo {
    pub font_id: fontdb::ID,
    /// Ascender in em-units (font units / units_per_em). Multiply by
    /// `font_size_physical` to get pixels above the baseline.
    pub ascent_em: f32,
    /// Absolute descender depth in em-units (always positive).
    pub descent_em: f32,
    /// Advance width of the canonical "M" glyph in em-units, used to
    /// derive the monospace cell width. A face without it is not resolved.
    pub em_width: f32,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct CharGlyphKey {
    ch: char,
    font_id: fontdb::ID,
}

/// Drop entries from the shape cache after this many consecutive ticks that
/// drew without a hit. Cheap to keep entries around (text is small), but
/// unbounded growth becomes a problem when callers shape unique text per row.
const SHAPE_CACHE_MAX_UNUSED_TICKS: u32 = 60;

/// Output of shaping one cluster — reusable across origins. Each glyph's
/// `x`/`y` are in physical pixels relative to the cluster's pen on its
/// baseline (cosmic-text shapes at `font_size * scale_factor`); callers do the
/// final `glyph.physical((pen_x, baseline_y), 1.0)` to bin into subpixel cache
/// keys.
#[derive(Debug, Clone)]
pub(super) struct ShapedText {
    pub glyphs: Vec<LayoutGlyph>,
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct ShapeKey {
    text: String,
    font_size_bits: u32,
    scale_factor_bits: u32,
    weight: Weight,
    style: Style,
}

/// Caches shaped text in two tiers:
///
/// 1. **Char fast-path** (`shape_char`): single-codepoint cells (the 99%
///    case for terminal grids) resolve directly through `ttf_parser`'s
///    `cmap`, bypassing cosmic-text's `Buffer`. Key is `(char, font_id)`,
///    no `String` allocation, no BiDi/shaping cost. Mirrors Warp's
///    `CellGlyphCache.glyph_cache: HashMap<(char, FontId), …>`.
///
/// 2. **String slow-path** (`shape`): combining clusters, ligatures, mixed
///    scripts. Goes through full cosmic-text shaping with a `String` cache
///    key — the unavoidable cost when shaping is actually needed. Mirrors
///    Warp's `string_cache: HashMap<(String, FontId), …>`.
///
/// Both tiers are evicted by tick counter — `end_tick()` at the end of each
/// display tick that drew, so entries unused for `SHAPE_CACHE_MAX_UNUSED_TICKS`
/// drop out. Primary face lookups (`FaceKey → FaceInfo`) are kept for the
/// lifetime of the cache (handful of entries, no growth concern).
pub(super) struct TextShapeCache {
    /// Keyed by the terminal's text, strings of any length, an unbounded
    /// set: hashed with std's keyed hasher, so no text can pile its keys
    /// into a few buckets.
    entries: HashMap<ShapeKey, Kept<ShapedText>>,
    /// The face's glyph for a char, `None` when it has none. Hashed with the
    /// text stack's FxHash, which no key guards: the terminal's text chooses
    /// the chars, but a char and a face are a bounded set (Unicode's chars
    /// times a few faces) and only those drawn in the last ticks stay, so
    /// text can crowd its buckets with no more than the last ticks drew.
    char_entries: FxHashMap<CharGlyphKey, Kept<Option<u16>>>,
    face_cache: FxHashMap<FaceKey, Option<FaceInfo>>,
    tick: Tick,
    family: String,
}

impl TextShapeCache {
    /// A cache whose primary faces are `family`'s.
    pub(super) fn new(family: String) -> Self {
        Self {
            entries: HashMap::new(),
            char_entries: FxHashMap::default(),
            face_cache: FxHashMap::default(),
            tick: Tick::default(),
            family,
        }
    }

    /// Look up or shape. Sizes are in **logical** pixels; the cache shapes
    /// internally at `font_size * scale_factor` so swash rasterizes at the
    /// display's physical density.
    ///
    /// `weight` and `style` are forwarded to cosmic-text's `Attrs` and form
    /// part of the cache key — bold vs regular, italic vs upright cache
    /// separately and may resolve to different font faces.
    pub(super) fn shape(
        &mut self,
        font_system: &mut FontSystem,
        text: &str,
        font_size: f32,
        scale_factor: f32,
        weight: Weight,
        style: Style,
    ) -> &ShapedText {
        let key = ShapeKey {
            text: text.to_string(),
            font_size_bits: font_size.to_bits(),
            scale_factor_bits: scale_factor.to_bits(),
            weight,
            style,
        };
        let tick = self.tick;
        let family = &self.family;
        self.entries
            .entry(key)
            .or_insert_with(|| {
                let shaped = shape_text_inline(
                    font_system,
                    text,
                    font_size * scale_factor,
                    family,
                    weight,
                    style,
                );
                Kept::new(shaped, tick)
            })
            .used(tick)
    }

    /// Fast-path for single-codepoint cells: resolve `ch` to a glyph via
    /// the primary font face's `cmap` table directly, with no shaping.
    /// Returns `None` when the resolved face has no glyph for `ch` —
    /// callers should fall back to [`Self::shape`] (which engages
    /// cosmic-text's font fallback).
    ///
    /// `weight` and `style` select among faces in the primary family
    /// (e.g. bold/italic variants). The chosen face is cached per
    /// `(weight, style)` pair for the lifetime of the cache.
    pub(super) fn shape_char(
        &mut self,
        font_system: &mut FontSystem,
        ch: char,
        weight: Weight,
        style: Style,
    ) -> Option<CharGlyph> {
        let face_info = self.resolve_face(font_system, weight, style)?;
        let key = CharGlyphKey {
            ch,
            font_id: face_info.font_id,
        };
        let tick = self.tick;
        let glyph_id = *self
            .char_entries
            .entry(key)
            .or_insert_with(|| {
                let glyph_id = font_system
                    .get_font(face_info.font_id)
                    .and_then(|font| font.rustybuzz().glyph_index(ch).map(|g| g.0));
                Kept::new(glyph_id, tick)
            })
            .used(tick);
        let glyph_id = glyph_id?;
        Some(CharGlyph {
            font_id: face_info.font_id,
            glyph_id,
        })
    }

    /// The primary face for `(weight, style)` and its em metrics; `None` when
    /// no loaded face has the family, or the face has no units-per-em or no
    /// advance for "M" to measure a cell by.
    pub(super) fn resolve_face(
        &mut self,
        font_system: &mut FontSystem,
        weight: Weight,
        style: Style,
    ) -> Option<FaceInfo> {
        let key = FaceKey { weight, style };
        if let Some(cached) = self.face_cache.get(&key) {
            return *cached;
        }
        let info = resolve_primary_face(font_system, &self.family, weight, style);
        self.face_cache.insert(key, info);
        info
    }

    /// Advance the tick counter and evict entries that have not been
    /// requested in the last `SHAPE_CACHE_MAX_UNUSED_TICKS` ticks.
    /// Evicts both string and char caches. Face cache is kept for the
    /// lifetime of the cache — there are at most a handful of entries
    /// (one per `(weight, style)`), so unbounded growth is not a concern.
    pub(super) fn end_tick(&mut self) {
        self.tick = self.tick.next();
        forget_unused(&mut self.entries, self.tick, SHAPE_CACHE_MAX_UNUSED_TICKS);
        forget_unused(
            &mut self.char_entries,
            self.tick,
            SHAPE_CACHE_MAX_UNUSED_TICKS,
        );
    }
}

/// Query the primary font face for the given `(family, weight, style)`
/// via `fontdb`. Reads `ascender / units_per_em` from the face's
/// `ttf_parser` view so callers can compute baseline offsets without a
/// shape pass.
fn resolve_primary_face(
    font_system: &mut FontSystem,
    family: &str,
    weight: Weight,
    style: Style,
) -> Option<FaceInfo> {
    let query = fontdb::Query {
        families: &[Family::Name(family)],
        weight,
        stretch: fontdb::Stretch::Normal,
        style,
    };
    let id = font_system.db().query(&query)?;
    let font = font_system.get_font(id)?;
    let face = font.rustybuzz();
    let upem = face.units_per_em() as f32;
    if upem <= 0.0 {
        return None;
    }
    let ascent_em = face.ascender() as f32 / upem;
    // `descender()` is signed and conventionally negative — store its
    // absolute value so callers can add it cleanly to the ascent.
    let descent_em = -(face.descender() as f32) / upem;
    let em_width = face
        .glyph_index('M')
        .and_then(|g| face.glyph_hor_advance(g))
        .map(|adv| adv as f32 / upem)?;
    Some(FaceInfo {
        font_id: id,
        ascent_em,
        descent_em,
        em_width,
    })
}

fn shape_text_inline(
    font_system: &mut FontSystem,
    text: &str,
    font_size_physical: f32,
    family: &str,
    weight: Weight,
    style: Style,
) -> ShapedText {
    let line_height = font_size_physical * 1.3;
    let metrics = Metrics::new(font_size_physical, line_height);
    let mut buffer = Buffer::new_empty(metrics);
    buffer.set_size(font_system, None, None);
    let attrs = Attrs::new()
        .family(Family::Name(family))
        .weight(weight)
        .style(style);
    buffer.set_text(font_system, text, &attrs, Shaping::Advanced);

    ShapedText {
        glyphs: buffer
            .layout_runs()
            .flat_map(|run| run.glyphs.iter().cloned())
            .collect(),
    }
}

/// Rasterize the glyph identified by `cache_key`. Returns `None` for
/// glyphs that have no visual representation (zero-width characters,
/// missing glyph in the chosen font, etc.) — this is an expected outcome,
/// not an error.
pub(super) fn rasterize_glyph(
    font_system: &mut FontSystem,
    swash_cache: &mut SwashCache,
    cache_key: CacheKey,
) -> Option<RasterizedGlyph> {
    let image = swash_cache.get_image_uncached(font_system, cache_key)?;
    if image.placement.width == 0 || image.placement.height == 0 {
        return None;
    }
    match image.content {
        SwashContent::Color => Some(RasterizedGlyph {
            data: image.data,
            width: image.placement.width,
            height: image.placement.height,
            left: image.placement.left,
            top: image.placement.top,
            format: GlyphFormat::Rgba,
        }),
        SwashContent::Mask => Some(RasterizedGlyph {
            // 1 byte/pixel of alpha coverage — the atlas Alpha path reads it
            // directly.
            data: image.data,
            width: image.placement.width,
            height: image.placement.height,
            left: image.placement.left,
            top: image.placement.top,
            format: GlyphFormat::Alpha,
        }),
        SwashContent::SubpixelMask => {
            // 3 bytes/pixel of RGB subpixel coverage. We don't do LCD subpixel
            // AA, so fold the three channels into a single alpha byte (max
            // coverage) and feed the Alpha path. Reading this as Alpha (1 bpp)
            // without folding would mis-stride the buffer and render garbage.
            let px = (image.placement.width * image.placement.height) as usize;
            let mut alpha = Vec::with_capacity(px);
            for &[r, g, b] in image.data.as_chunks::<3>().0 {
                alpha.push(r.max(g).max(b));
            }
            Some(RasterizedGlyph {
                data: alpha,
                width: image.placement.width,
                height: image.placement.height,
                left: image.placement.left,
                top: image.placement.top,
                format: GlyphFormat::Alpha,
            })
        }
    }
}

#[cfg(test)]
mod tests;
