//! From ClaudeWrapper term_gpu atlas.rs at b44ab96d (Apache-2.0); changed: the
//! texture binds as a 2D array on wgpu 31 whatever its layer count; the
//! accessors nothing reads are gone; its `end_frame` is `end_tick`, run at the
//! end of each display tick that drew (the painter's `end_tick`), and ages
//! entries as the shape cache does (`aging`); its generation moves once per
//! layer whose pixels are cleared, and the row cache reads it; a row the row
//! cache keeps `touch`es its glyphs.
//!
//! Glyph atlas: an RGBA8 **texture array** + Shelf-Next-Fit packer per layer +
//! frame-counter eviction.
//!
//! Adapted from warpdotdev/warp (MIT; see NOTICE). Sources:
//! - crates/warpui/src/rendering/atlas/allocator.rs (packer)
//! - crates/warpui/src/rendering/atlas/manager.rs (grow-on-full)
//! - crates/warpui_core/src/rendering/texture_cache.rs (frame-counter eviction)
//!
//! Design choices:
//!
//! 1. **`RGBA8Unorm`, not `R8Unorm`** — one atlas holds both mono glyphs
//!    (data in the alpha channel) and colour glyphs (emoji).
//! 2. **Shelf-Next-Fit packer** — three state fields, ~50 lines.
//! 3. **Grow by LAYERS, like Warp's `Manager`.** When the current layer fills,
//!    packing advances to the next layer of the texture array; glyphs are never
//!    silently dropped while a layer is free. Warp uses a *series of textures*;
//!    we use array layers (one bind group, one sampler, a per-glyph layer
//!    index) — the same idea with simpler binding.
//! 4. **Tick-counter eviction + whole-layer reclaim.** `end_tick()` drops
//!    entries unused for `MAX_UNUSED_TICKS`, then resets any layer whose glyphs
//!    are all gone (the array analogue of Warp's whole-texture eviction) so the
//!    space is reused. Only when *every* layer fills in a single tick do we
//!    compact wholesale (reset all + redraw) as a last resort.

use cosmic_text::CacheKey;
use rustc_hash::FxHashMap;

use super::aging::{forget_unused, Kept, Tick};

const ATLAS_SIZE: u32 = 1024;
const GLYPH_PAD: u32 = 1;
/// Ticks that drew without a glyph before it is evicted.
const MAX_UNUSED_TICKS: u32 = 10;
/// Layers in the texture array. Four 1024² RGBA8 layers = 16 MiB; with
/// whole-layer reclaim this is far more than a terminal needs at steady state,
/// so the wholesale-compaction fallback effectively never fires.
const MAX_LAYERS: usize = 4;

/// Bytes in one atlas layer (1024×1024 RGBA8).
const fn layer_bytes() -> usize {
    (ATLAS_SIZE * ATLAS_SIZE * 4) as usize
}

/// Shelf-Next-Fit bin packer. Tracks three things: the Y of the current
/// shelf's top edge, the tallest item placed on it so far, and the right
/// edge of items already placed on it. When `pack` can't fit horizontally,
/// it advances to a new shelf at `row_baseline + row_tallest + padding`.
pub(super) struct ShelfPacker {
    width: u32,
    height: u32,
    row_baseline: u32,
    row_tallest: u32,
    row_extent: u32,
}

impl ShelfPacker {
    pub(super) fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            row_baseline: 0,
            row_tallest: 0,
            row_extent: 0,
        }
    }

    /// Try to allocate a `(w + 2*pad) × (h + 2*pad)` rectangle. Returns the
    /// top-left of the *padded* region's interior, i.e. the pixel where the
    /// glyph's first column lands.
    pub(super) fn pack(&mut self, w: u32, h: u32) -> Option<(u32, u32)> {
        let w = w + GLYPH_PAD * 2;
        let h = h + GLYPH_PAD * 2;
        if w > self.width {
            return None;
        }
        if self.row_extent + w > self.width {
            self.row_baseline += self.row_tallest + GLYPH_PAD;
            self.row_extent = 0;
            self.row_tallest = 0;
        }
        if self.row_baseline + h > self.height {
            return None;
        }
        let pos = (self.row_extent + GLYPH_PAD, self.row_baseline + GLYPH_PAD);
        self.row_extent += w;
        self.row_tallest = self.row_tallest.max(h);
        Some(pos)
    }

    pub(super) fn reset(&mut self) {
        self.row_baseline = 0;
        self.row_tallest = 0;
        self.row_extent = 0;
    }

    /// True if nothing has been packed since construction / `reset`.
    pub(super) fn is_empty(&self) -> bool {
        self.row_baseline == 0 && self.row_extent == 0 && self.row_tallest == 0
    }
}

/// Source format of a rasterized glyph. Mono glyphs come from outline
/// rasterization (one alpha byte per pixel); colour glyphs come from
/// CBDT/COLR/SVG fonts (premultiplied RGBA).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum GlyphFormat {
    Alpha,
    Rgba,
}

/// CPU-side rasterized glyph, ready to be inserted into the atlas.
/// `left`/`top` are the glyph's bearing relative to the pen position.
pub(super) struct RasterizedGlyph {
    pub data: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub left: i32,
    pub top: i32,
    pub format: GlyphFormat,
}

impl RasterizedGlyph {
    fn bytes_per_pixel(&self) -> usize {
        match self.format {
            GlyphFormat::Alpha => 1,
            GlyphFormat::Rgba => 4,
        }
    }
}

/// A glyph placed in the atlas. UVs are in `[0, 1]` within `layer`; size and
/// bearing are in physical pixels.
#[derive(Debug, Clone, Copy)]
pub(super) struct PlacedGlyph {
    pub uv_min: [f32; 2],
    pub uv_max: [f32; 2],
    pub offset_x: f32,
    pub offset_y: f32,
    pub width: f32,
    pub height: f32,
    /// Index of the texture-array layer this glyph lives in.
    pub layer: u32,
}

/// Every layer of the atlas is full: a glyph not in it finds no room this
/// tick. The tick's end compacts the atlas, and the next draw has room.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct AtlasFull;

/// RGBA8 glyph atlas backed by a `wgpu` texture **array** plus its CPU mirror
/// and a lookup map from cosmic-text `CacheKey` to placement.
pub(super) struct GlyphAtlas {
    /// One packer per array layer.
    packers: Vec<ShelfPacker>,
    /// Layer currently being packed into.
    current_layer: usize,
    /// Where each glyph sits, and the tick it was last drawn on. FxHash, as
    /// the shape cache's char tier: a glyph's key (a face's glyph, its size
    /// and subpixel bin) is from a bounded set, and only the glyphs of the
    /// last ticks stay.
    entries: FxHashMap<CacheKey, Kept<PlacedGlyph>>,
    /// CPU mirror of all layers, laid out layer-major (layer 0 first).
    cpu_data: Vec<u8>,
    /// Which layers changed since the last `upload` (so we re-upload only those).
    layer_dirty: [bool; MAX_LAYERS],
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    tick: Tick,
    /// Set when a glyph could not pack into ANY layer this tick.
    out_of_space: bool,
    /// One more for each layer whose pixels were cleared: an instance made
    /// before may point at pixels that are gone. A forgotten entry's region
    /// is never packed again until its layer is cleared, so this is all that
    /// makes an instance's place stale.
    generation: u64,
}

impl GlyphAtlas {
    pub(super) fn new(device: &wgpu::Device) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("keepdeck-terminal/glyph_atlas"),
            size: wgpu::Extent3d {
                width: ATLAS_SIZE,
                height: ATLAS_SIZE,
                depth_or_array_layers: MAX_LAYERS as u32,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            // An atlas of one layer still binds as the array the text shader
            // samples.
            texture_binding_view_dimension: Some(wgpu::TextureViewDimension::D2Array),
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            label: Some("keepdeck-terminal/glyph_atlas_view"),
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        Self {
            packers: (0..MAX_LAYERS)
                .map(|_| ShelfPacker::new(ATLAS_SIZE, ATLAS_SIZE))
                .collect(),
            current_layer: 0,
            entries: FxHashMap::with_capacity_and_hasher(2048, Default::default()),
            cpu_data: vec![0u8; layer_bytes() * MAX_LAYERS],
            layer_dirty: [false; MAX_LAYERS],
            texture,
            view,
            tick: Tick::default(),
            out_of_space: false,
            generation: 0,
        }
    }

    pub(super) fn view(&self) -> &wgpu::TextureView {
        &self.view
    }

    /// Look up `key` in the cache, or rasterize and insert it. The
    /// `rasterize` closure is only invoked on a miss. `Ok(None)` when the
    /// glyph has no visual representation; [`AtlasFull`] when every layer is
    /// full (`end_tick()` will compact). A hit counts as a use on this tick.
    pub(super) fn get_or_insert<F>(
        &mut self,
        key: CacheKey,
        rasterize: F,
    ) -> Result<Option<PlacedGlyph>, AtlasFull>
    where
        F: FnOnce() -> Option<RasterizedGlyph>,
    {
        if let Some(kept) = self.entries.get_mut(&key) {
            return Ok(Some(*kept.used(self.tick)));
        }
        let Some(raster) = rasterize() else {
            return Ok(None);
        };
        let Some(placed) = self.insert_raw(&raster) else {
            // Every layer is full. Flag it so `end_tick()` compacts; the
            // glyph is not drawn this tick, and the caller says so.
            self.out_of_space = true;
            return Err(AtlasFull);
        };
        self.entries.insert(key, Kept::new(placed, self.tick));
        Ok(Some(placed))
    }

    /// Each of `keys` used on this tick, as a hit of [`Self::get_or_insert`]
    /// is; false if one is not in the atlas (those before it stay used).
    pub(super) fn touch(&mut self, keys: &[CacheKey]) -> bool {
        let tick = self.tick;
        keys.iter().all(|key| match self.entries.get_mut(key) {
            Some(kept) => {
                kept.used(tick);
                true
            }
            None => false,
        })
    }

    /// How many times a layer's pixels were cleared.
    pub(super) fn generation(&self) -> u64 {
        self.generation
    }

    /// Advance the tick counter, then evict stale entries and reclaim empty
    /// layers — or, if the atlas filled this tick, compact wholesale.
    pub(super) fn end_tick(&mut self) {
        self.tick = self.tick.next();

        if self.out_of_space {
            // Every layer filled in a single tick (pathological). Reset
            // everything; the next tick re-rasterizes only what it draws.
            for p in &mut self.packers {
                p.reset();
            }
            self.cpu_data.fill(0);
            self.layer_dirty = [true; MAX_LAYERS];
            self.entries.clear();
            self.current_layer = 0;
            self.out_of_space = false;
            self.generation += 1;
            return;
        }

        // Drop entries unused for too long; their slots are now free.
        forget_unused(&mut self.entries, self.tick, MAX_UNUSED_TICKS);

        // Reclaim any layer whose glyphs are all gone — reset its packer and
        // clear its pixels (keeping the 1px-padding-is-zero invariant) so the
        // space is reused. This is the array analogue of Warp's whole-texture
        // eviction; it keeps heavy scrolling from marching to the last layer.
        let mut layer_live = [false; MAX_LAYERS];
        for kept in self.entries.values() {
            layer_live[kept.value().layer as usize] = true;
        }
        for (layer, live) in layer_live.into_iter().enumerate() {
            if !live && !self.packers[layer].is_empty() {
                self.packers[layer].reset();
                let base = layer * layer_bytes();
                self.cpu_data[base..base + layer_bytes()].fill(0);
                self.layer_dirty[layer] = true;
                self.generation += 1;
            }
        }
        // Start next tick's packing from layer 0 so partially-filled / freshly
        // reclaimed low layers get reused before climbing to higher ones.
        self.current_layer = 0;
    }

    /// Pack a rasterized glyph into the first layer (from `current_layer` up)
    /// with room, copying its pixels into the CPU mirror. Returns the placement,
    /// or `None` if no layer can fit it. Bypasses the cache.
    fn insert_raw(&mut self, raster: &RasterizedGlyph) -> Option<PlacedGlyph> {
        let (layer, x, y) = loop {
            if let Some((x, y)) = self.packers[self.current_layer].pack(raster.width, raster.height)
            {
                break (self.current_layer, x, y);
            }
            if self.current_layer + 1 >= MAX_LAYERS {
                return None;
            }
            self.current_layer += 1;
        };

        let bpp = raster.bytes_per_pixel();
        let atlas_w = ATLAS_SIZE as usize;
        let layer_base = layer * layer_bytes();
        for row in 0..raster.height {
            for col in 0..raster.width {
                let src = (row * raster.width + col) as usize * bpp;
                let dst = layer_base
                    + ((y as usize + row as usize) * atlas_w + x as usize + col as usize) * 4;
                match raster.format {
                    GlyphFormat::Alpha => {
                        // Mono glyph: zero RGB, alpha holds coverage. The text
                        // fragment shader multiplies by the text colour when it
                        // sees zero RGB.
                        self.cpu_data[dst] = 0;
                        self.cpu_data[dst + 1] = 0;
                        self.cpu_data[dst + 2] = 0;
                        self.cpu_data[dst + 3] = raster.data[src];
                    }
                    GlyphFormat::Rgba => {
                        self.cpu_data[dst..dst + 4].copy_from_slice(&raster.data[src..src + 4]);
                    }
                }
            }
        }
        self.layer_dirty[layer] = true;

        let scale = 1.0 / ATLAS_SIZE as f32;
        Some(PlacedGlyph {
            uv_min: [x as f32 * scale, y as f32 * scale],
            uv_max: [
                (x + raster.width) as f32 * scale,
                (y + raster.height) as f32 * scale,
            ],
            offset_x: raster.left as f32,
            offset_y: raster.top as f32,
            width: raster.width as f32,
            height: raster.height as f32,
            layer: layer as u32,
        })
    }

    /// Upload the dirty layers of the CPU mirror to the GPU texture. Cheap when
    /// nothing changed; uploads only the layers touched since the last call.
    pub(super) fn upload(&mut self, queue: &wgpu::Queue) {
        for layer in 0..MAX_LAYERS {
            if !self.layer_dirty[layer] {
                continue;
            }
            let base = layer * layer_bytes();
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &self.texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d {
                        x: 0,
                        y: 0,
                        z: layer as u32,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                &self.cpu_data[base..base + layer_bytes()],
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(ATLAS_SIZE * 4),
                    rows_per_image: Some(ATLAS_SIZE),
                },
                wgpu::Extent3d {
                    width: ATLAS_SIZE,
                    height: ATLAS_SIZE,
                    depth_or_array_layers: 1,
                },
            );
            self.layer_dirty[layer] = false;
        }
    }
}

#[cfg(test)]
pub(super) mod tests;
