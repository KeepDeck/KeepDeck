//! From ClaudeWrapper term_gpu instances.rs at b44ab96d (Apache-2.0); changed:
//! positions and sizes are the pane's physical pixels, no clip rect, the bytes
//! are bytemuck's (no hand casts, no `unsafe`), the shadow, round-rect and
//! render-layer kinds are gone, and [`Instances`] keeps a kind's GPU buffer
//! across frames where term_gpu made one per frame.
//!
//! The instance and uniform data the two pipelines read.

use std::marker::PhantomData;
use std::mem::size_of;

use bytemuck::{Pod, Zeroable};

/// One solid rectangle: a cell's background, a decoration, a block element, a
/// highlight, a bar cursor.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub(super) struct RectInstance {
    pub pos: [f32; 2],
    pub size: [f32; 2],
    pub color: [f32; 4],
}

impl RectInstance {
    const ATTRIBS: [wgpu::VertexAttribute; 3] = [
        wgpu::VertexAttribute {
            offset: 0,
            shader_location: 0,
            format: wgpu::VertexFormat::Float32x2,
        },
        wgpu::VertexAttribute {
            offset: 8,
            shader_location: 1,
            format: wgpu::VertexFormat::Float32x2,
        },
        wgpu::VertexAttribute {
            offset: 16,
            shader_location: 2,
            format: wgpu::VertexFormat::Float32x4,
        },
    ];

    pub(super) const fn layout() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: size_of::<Self>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &Self::ATTRIBS,
        }
    }
}

/// Per-glyph instance data for the text pipeline. `color` is the tint
/// applied to monochrome glyphs; colour glyphs (emoji) ignore it and use
/// their atlas RGBA verbatim.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub(super) struct GlyphInstance {
    pub pos: [f32; 2],
    pub size: [f32; 2],
    pub uv_min: [f32; 2],
    pub uv_max: [f32; 2],
    pub color: [f32; 4],
    /// Texture-array layer this glyph's atlas slot lives in.
    pub layer: u32,
}

impl GlyphInstance {
    const ATTRIBS: [wgpu::VertexAttribute; 6] = [
        wgpu::VertexAttribute {
            offset: 0,
            shader_location: 0,
            format: wgpu::VertexFormat::Float32x2,
        },
        wgpu::VertexAttribute {
            offset: 8,
            shader_location: 1,
            format: wgpu::VertexFormat::Float32x2,
        },
        wgpu::VertexAttribute {
            offset: 16,
            shader_location: 2,
            format: wgpu::VertexFormat::Float32x2,
        },
        wgpu::VertexAttribute {
            offset: 24,
            shader_location: 3,
            format: wgpu::VertexFormat::Float32x2,
        },
        wgpu::VertexAttribute {
            offset: 32,
            shader_location: 4,
            format: wgpu::VertexFormat::Float32x4,
        },
        wgpu::VertexAttribute {
            offset: 48,
            shader_location: 5,
            format: wgpu::VertexFormat::Uint32,
        },
    ];

    pub(super) const fn layout() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: size_of::<Self>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &Self::ATTRIBS,
        }
    }
}

/// A pane's uniforms, shared by both pipelines: the pane's size and how far
/// its content is moved up, physical pixels.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub(super) struct Uniforms {
    pub screen_size: [f32; 2],
    pub scroll_offset: [f32; 2],
}

/// One kind of a pane's instances on the GPU: a buffer kept across frames and
/// grown only when a frame needs more than it holds.
pub(super) struct Instances<T> {
    label: &'static str,
    buffer: Option<wgpu::Buffer>,
    kind: PhantomData<T>,
}

impl<T: Pod> Instances<T> {
    pub(super) fn new(label: &'static str) -> Self {
        Self {
            label,
            buffer: None,
            kind: PhantomData,
        }
    }

    /// Write `items` into the kept buffer, growing it first when they do not
    /// fit. No items create no buffer.
    pub(super) fn upload(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, items: &[T]) {
        let held = self
            .buffer
            .as_ref()
            .map_or(0, |buffer| buffer.size() as usize / size_of::<T>());
        if let Some(capacity) = capacity_for(held, items.len()) {
            self.buffer = Some(device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(self.label),
                size: (capacity * size_of::<T>()) as wgpu::BufferAddress,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
        }
        if let Some(buffer) = self.buffer.as_ref().filter(|_| !items.is_empty()) {
            queue.write_buffer(buffer, 0, bytemuck::cast_slice(items));
        }
    }

    /// The buffer the uploads write into; none before the first non-empty one.
    pub(super) fn buffer(&self) -> Option<&wgpu::Buffer> {
        self.buffer.as_ref()
    }
}

/// How many instances a buffer holding `current` is grown to so that `needed`
/// fit: `None` while they fit; otherwise the next power of two, at least 1024.
/// A buffer never shrinks.
pub(super) fn capacity_for(current: usize, needed: usize) -> Option<usize> {
    (needed > current).then(|| needed.next_power_of_two().max(1024))
}

#[cfg(test)]
mod tests;
