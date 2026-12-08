//! One pane on the GPU. From ClaudeWrapper term_gpu renderer.rs at b44ab96d
//! (Apache-2.0), rewritten: term_gpu held one window's uniforms and made new
//! instance buffers for every frame; a pane keeps its own uniforms and
//! buffers across frames, and its cell is measured from the face at its text
//! size and scale.

use std::sync::Arc;

use super::instances::{GlyphInstance, Instances, RectInstance};
use super::populate::Drawn;
use super::rows::RowCache;
use super::text::FaceInfo;
use super::PixelSize;
use crate::domain::frame::Frame;
use crate::domain::metrics::{CellMetrics, TextSize};

/// One pane on the GPU: its cell, its uniforms and its instance buffers, kept
/// across frames, and what it drew last. The [`super::Painter`] draws it into
/// a target, whose size is the pane's.
pub struct Pane {
    pub(super) cell: CellLayout,
    pub(super) uniforms: wgpu::Buffer,
    pub(super) uniform_group: wgpu::BindGroup,
    pub(super) rect_instances: Instances<RectInstance>,
    pub(super) glyph_instances: Instances<GlyphInstance>,
    pub(super) drawn: Drawn,
    pub(super) rows: RowCache,
}

impl Pane {
    pub(super) fn new(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        cell: CellLayout,
    ) -> Pane {
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("keepdeck-terminal/pane_uniforms"),
            size: size_of::<super::instances::Uniforms>() as wgpu::BufferAddress,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let uniform_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("keepdeck-terminal/pane_uniforms"),
            layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniforms.as_entire_binding(),
            }],
        });
        Pane {
            cell,
            uniforms,
            uniform_group,
            rect_instances: Instances::new("keepdeck-terminal/pane_rects"),
            glyph_instances: Instances::new("keepdeck-terminal/pane_glyphs"),
            drawn: Drawn::default(),
            rows: RowCache::default(),
        }
    }

    /// The Frame the pane shows: the one it last drew whole, at its current
    /// cell. None before its first whole draw and after a new scale, until
    /// it is drawn again.
    pub(crate) fn shows(&self) -> Option<&Arc<Frame>> {
        self.rows.shows(&self.cell)
    }

    /// The size of a drawable that shows `frame` in this pane: its grid, in
    /// whole cells — the columns of its first row by the rows of the screen,
    /// without the extra row a sub-row offset adds — and the scrollbar's
    /// track right of it. A drawable follows the grid, never the hole it is
    /// shown in, so a hole that changes size redraws nothing and is never
    /// stretched.
    pub fn size_for(&self, frame: &Frame) -> PixelSize {
        let columns = frame.rows.first().map_or(0, |row| row.cells.len());
        let extra = usize::from(frame.offset_px > 0.0);
        let rows = frame.rows.len().saturating_sub(extra);
        let CellMetrics { width, height } = self.cell.metrics;
        PixelSize {
            width: columns as u32 * width + frame.bar.track_px,
            height: rows as u32 * height,
        }
    }
}

/// A pane's cell as the painter lays it out, in the pane's physical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct CellLayout {
    /// The text size and the scale the cell is measured at.
    pub text: TextSize,
    pub scale: f32,
    pub metrics: CellMetrics,
    /// From the cell's top to its glyphs' baseline, whole pixels.
    pub baseline: f32,
    /// A decoration's and a bar cursor's thickness: one CSS px, whole pixels.
    pub stroke: f32,
}

impl CellLayout {
    /// The cell of `text` at `scale` in `face`. As wide as the face's advance,
    /// floored — as xterm.js measures it; as tall as the text's line; its
    /// glyphs on the baseline that centres the face's ascent and descent in
    /// the line, as CSS's half-leading does.
    pub(super) fn measure(face: &FaceInfo, text: TextSize, scale: f32) -> CellLayout {
        let size_px = text.size * scale;
        let height = (text.line_height * scale).round().max(1.0);
        let ascent = face.ascent_em * size_px;
        let descent = face.descent_em * size_px;
        CellLayout {
            text,
            scale,
            metrics: CellMetrics {
                width: (face.em_width * size_px).floor().max(1.0) as u32,
                height: height as u32,
            },
            baseline: ((height - (ascent + descent)) / 2.0 + ascent).round(),
            stroke: scale.round().max(1.0),
        }
    }

    /// The cell's width and height, physical px, as the shaders take them.
    pub(super) fn size_px(&self) -> (f32, f32) {
        (self.metrics.width as f32, self.metrics.height as f32)
    }
}

#[cfg(test)]
mod tests;
