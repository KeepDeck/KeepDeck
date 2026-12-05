//! The painter: draws a [`Frame`] into a texture on the GPU, with wgpu on
//! Metal. Derived from ClaudeWrapper's term_gpu at b44ab96d (Apache-2.0; see
//! NOTICE): its shaders, glyph atlas, instance pipelines and text shaping,
//! with term_gpu's window renderer rewritten as the process's [`Painter`] and
//! a [`Pane`] per terminal, and a [`PaneSurface`] for a pane on screen.
//!
//! It knows wgpu only — no window, no AppKit: a pane's layer reaches it as
//! wgpu's surface target. A target is any texture view of [`Painter::FORMAT`]
//! — a drawable's or an offscreen texture's. Everything is in the pane's
//! physical pixels, and every colour comes from the Frame: the painter decides
//! nothing a Frame says.

mod aging;
mod atlas;
mod block;
mod instances;
mod pane;
mod pipeline;
mod populate;
mod surface;
mod text;

use std::path::PathBuf;
use std::sync::Arc;

use cosmic_text::{FontSystem, Style, SwashCache, Weight};
use futures_executor::block_on;

pub use pane::Pane;
pub(crate) use populate::rgba;
pub use surface::{Acquired, Drawable, PaneSurface};

use self::atlas::GlyphAtlas;
use self::instances::{GlyphInstance, RectInstance, Uniforms};
use self::pane::CellLayout;
use self::pipeline::{create_atlas_bind_group_layout, create_uniform_bind_group_layout, instanced};
use self::populate::{populate, Raster, Typesetter};
use self::text::{FaceInfo, TextShapeCache};
use crate::domain::frame::Frame;
use crate::domain::metrics::CellMetrics;

/// The face every terminal is drawn in: one per process, so one glyph atlas.
#[derive(Clone, Debug, PartialEq)]
pub struct Face {
    pub family: String,
    pub files: Vec<PathBuf>,
}

/// How big a terminal's text is, in CSS px: its font size and its line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextSize {
    pub size: f32,
    pub line_height: f32,
}

/// A pane's size on screen in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PixelSize {
    pub width: u32,
    pub height: u32,
}

/// What a draw showed of its Frame.
#[must_use = "a pane drawn with glyphs missing is drawn again after the tick ends"]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Painted {
    /// All the Frame says.
    Whole,
    /// All but glyphs the atlas had no room for this tick: they show when the
    /// pane is drawn again after [`Painter::end_tick`], which compacts the
    /// atlas. Until then the pane's pixels are not its Frame's, so it is
    /// drawn again even though its Frame did not change.
    GlyphsMissing,
}

/// Codes; wgpu's own error travels as data.
#[derive(Debug)]
pub enum PaintError {
    NoAdapter(wgpu::RequestAdapterError),
    NoDevice(wgpu::RequestDeviceError),
    /// A face file did not load; the OS's error travels with it.
    FontUnreadable {
        file: PathBuf,
        error: std::io::Error,
    },
    /// No loaded face has the family, or its regular face has no advance to
    /// measure a cell by: the painter does not fall back to another font
    /// silently.
    FontMissing,
    SurfaceCreate(wgpu::CreateSurfaceError),
    /// The surface cannot take [`Painter::FORMAT`].
    SurfaceFormat,
    SurfaceLost,
    SurfaceOutdated,
    SurfaceInvalid,
}

/// What went wrong on the GPU that no call answered with, as wgpu reported
/// it. Handed to the sink given to [`Painter::new`], on whichever thread
/// wgpu found it — inside the failing call, or when the device is polled.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GpuFault {
    /// The device is gone: nothing made on it draws again, and a painter is
    /// built anew to draw at all.
    Lost(LostReason),
    /// An error no call returned; wgpu's text travels as data.
    Error { kind: ErrorKind, detail: Box<str> },
}

/// Why the device was lost.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LostReason {
    /// The driver or the system took it: a GPU removed, a reset.
    Unknown,
    /// Its `destroy` was called.
    Destroyed,
}

/// What kind of error wgpu raised.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    OutOfMemory,
    Validation,
    Internal,
}

impl From<wgpu::DeviceLostReason> for LostReason {
    fn from(reason: wgpu::DeviceLostReason) -> LostReason {
        match reason {
            wgpu::DeviceLostReason::Unknown => LostReason::Unknown,
            wgpu::DeviceLostReason::Destroyed => LostReason::Destroyed,
        }
    }
}

impl From<wgpu::Error> for GpuFault {
    fn from(error: wgpu::Error) -> GpuFault {
        let (kind, detail) = match error {
            wgpu::Error::OutOfMemory { source } => (ErrorKind::OutOfMemory, source.to_string()),
            wgpu::Error::Validation { description, .. } => (ErrorKind::Validation, description),
            wgpu::Error::Internal { description, .. } => (ErrorKind::Internal, description),
        };
        GpuFault::Error {
            kind,
            detail: detail.into(),
        }
    }
}

/// The GPU the painter draws with: the instance surfaces are made on, the
/// adapter they are checked against, the device and its queue.
struct Gpu {
    instance: wgpu::Instance,
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
}

impl Gpu {
    /// A Metal device; the low-power adapter is enough for text. Its loss and
    /// the errors no call returns go to `faults` — in place of wgpu's own
    /// handler, which panics.
    fn new(faults: Arc<dyn Fn(GpuFault) + Send + Sync>) -> Result<Gpu, PaintError> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::METAL,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::LowPower,
            compatible_surface: None,
            ..Default::default()
        }))
        .map_err(PaintError::NoAdapter)?;
        let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("keepdeck-terminal/device"),
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::default(),
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            ..Default::default()
        }))
        .map_err(PaintError::NoDevice)?;
        let lost = Arc::clone(&faults);
        device.set_device_lost_callback(move |reason, _message| {
            lost(GpuFault::Lost(reason.into()));
        });
        device.on_uncaptured_error(Arc::new(move |error| faults(error.into())));
        Ok(Gpu {
            instance,
            adapter,
            device,
            queue,
        })
    }
}

/// The process's painter: the GPU, the rect and glyph pipelines, the glyph
/// atlas and the text shaping.
pub struct Painter {
    gpu: Gpu,
    rect_pipeline: wgpu::RenderPipeline,
    glyph_pipeline: wgpu::RenderPipeline,
    /// The layout of a pane's uniforms.
    uniform_layout: wgpu::BindGroupLayout,
    atlas: GlyphAtlas,
    atlas_group: wgpu::BindGroup,
    fonts: FontSystem,
    swash: SwashCache,
    shapes: TextShapeCache,
    /// The regular face: what cells are measured from.
    face: FaceInfo,
    /// Something was drawn since the last tick's end.
    drew: bool,
}

impl Painter {
    /// Every target the painter draws into has this format: blending in gamma
    /// space, as term_gpu (and iTerm2, Windows Terminal, Warp) does.
    pub const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8Unorm;

    /// The painter of `face`: its files loaded beside the system's faces
    /// (which glyphs it lacks fall back to), and the GPU, whose faults go to
    /// `faults` as codes.
    pub fn new(
        face: Face,
        faults: impl Fn(GpuFault) + Send + Sync + 'static,
    ) -> Result<Painter, PaintError> {
        let mut fonts = FontSystem::new();
        for file in face.files {
            if let Err(error) = fonts.db_mut().load_font_file(&file) {
                return Err(PaintError::FontUnreadable { file, error });
            }
        }
        let mut shapes = TextShapeCache::new(face.family);
        let regular = shapes
            .resolve_face(&mut fonts, Weight::NORMAL, Style::Normal)
            .ok_or(PaintError::FontMissing)?;

        let gpu = Gpu::new(Arc::new(faults))?;
        let device = &gpu.device;
        let uniform_layout = create_uniform_bind_group_layout(device);
        let atlas_layout = create_atlas_bind_group_layout(device);
        let atlas = GlyphAtlas::new(device);
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("keepdeck-terminal/atlas_sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let atlas_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("keepdeck-terminal/atlas_bind_group"),
            layout: &atlas_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(atlas.view()),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        });
        let rect_pipeline = instanced(
            device,
            "keepdeck-terminal/prim",
            include_str!("shaders/prim.wgsl"),
            &[Some(&uniform_layout)],
            RectInstance::layout(),
        );
        let glyph_pipeline = instanced(
            device,
            "keepdeck-terminal/text",
            include_str!("shaders/text.wgsl"),
            &[Some(&uniform_layout), Some(&atlas_layout)],
            GlyphInstance::layout(),
        );
        Ok(Painter {
            gpu,
            rect_pipeline,
            glyph_pipeline,
            uniform_layout,
            atlas,
            atlas_group,
            fonts,
            swash: SwashCache::new(),
            shapes,
            face: regular,
            drew: false,
        })
    }

    /// One cell of `text` at `scale`, measured from the face: as wide as its
    /// advance, floored, as tall as the text's line.
    pub fn cell_metrics(&self, text: TextSize, scale: f32) -> CellMetrics {
        CellLayout::measure(&self.face, text, scale).metrics
    }

    /// A pane's GPU state for `text` at `scale`, empty until its first draw.
    /// It draws into a target of any size: the target's is the pane's.
    pub fn pane(&self, scale: f32, text: TextSize) -> Pane {
        let cell = CellLayout::measure(&self.face, text, scale);
        Pane::new(&self.gpu.device, &self.uniform_layout, cell)
    }

    /// A pane's new scale: its cell is measured again.
    pub fn rescale(&self, pane: &mut Pane, scale: f32) {
        pane.cell = CellLayout::measure(&self.face, pane.cell.text, scale);
    }

    /// A surface for a pane on screen, configured for `size`.
    ///
    /// # Safety
    /// `target` must name a live object of its kind — for
    /// `CoreAnimationLayer`, a `CAMetalLayer`. The surface retains the layer:
    /// the caller's reference may go first.
    pub unsafe fn surface(
        &self,
        target: wgpu::SurfaceTargetUnsafe,
        size: PixelSize,
    ) -> Result<PaneSurface, PaintError> {
        // SAFETY: the caller's contract above.
        let surface = unsafe { self.gpu.instance.create_surface_unsafe(target) }
            .map_err(PaintError::SurfaceCreate)?;
        PaneSurface::new(surface, self, size)
    }

    /// Draw `frame` into `target`, of [`Self::FORMAT`] and as big as the pane
    /// shows, and submit it; whether all of it was drawn. The Frame's offset
    /// is drawn rounded to whole pixels: off the pixel grid, every glyph would
    /// be blurred by the atlas's linear sampling.
    pub fn draw(&mut self, pane: &mut Pane, target: &wgpu::TextureView, frame: &Frame) -> Painted {
        self.drew = true;
        let mut typesetter = Typesetter {
            shapes: &mut self.shapes,
            raster: Raster {
                fonts: &mut self.fonts,
                swash: &mut self.swash,
                atlas: &mut self.atlas,
            },
        };
        populate(frame, &pane.cell, &mut typesetter, &mut pane.drawn);

        let Gpu { device, queue, .. } = &self.gpu;
        self.atlas.upload(queue);
        let size = target.texture().size();
        let uniforms = Uniforms {
            screen_size: [size.width, size.height].map(|side| side as f32),
            scroll_offset: [0.0, frame.offset_px.round()],
        };
        queue.write_buffer(&pane.uniforms, 0, bytemuck::bytes_of(&uniforms));
        let drawn = &pane.drawn;
        pane.rect_instances.upload(device, queue, &drawn.rects);
        pane.glyph_instances.upload(device, queue, &drawn.glyphs);

        let [r, g, b, a] = rgba(frame.background).map(f64::from);
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("keepdeck-terminal/draw"),
        });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("keepdeck-terminal/pane"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, &pane.uniform_group, &[]);
            let rects = pane.rect_instances.buffer();
            let (under, total) = (drawn.under as u32, drawn.rects.len() as u32);
            draw_range(&mut pass, &self.rect_pipeline, rects, 0..under);
            pass.set_bind_group(1, &self.atlas_group, &[]);
            draw_range(
                &mut pass,
                &self.glyph_pipeline,
                pane.glyph_instances.buffer(),
                0..drawn.glyphs.len() as u32,
            );
            draw_range(&mut pass, &self.rect_pipeline, rects, under..total);
        }
        queue.submit([encoder.finish()]);
        if drawn.glyphs_missing {
            Painted::GlyphsMissing
        } else {
            Painted::Whole
        }
    }

    /// The end of a display tick: the atlas and the shape cache age, and the
    /// atlas is compacted if it filled — when the tick drew. A tick that drew
    /// nothing ages nothing: ages count the ticks that drew, not time, so the
    /// glyphs of idle panes stay however long they stay idle. Eviction happens
    /// here, never in the middle of a tick's draws.
    pub fn end_tick(&mut self) {
        if !std::mem::take(&mut self.drew) {
            return;
        }
        self.atlas.end_tick();
        self.shapes.end_tick();
    }
}

/// Draw the instances `range` of `buffer` with `pipeline`; an empty range is
/// not drawn.
fn draw_range(
    pass: &mut wgpu::RenderPass<'_>,
    pipeline: &wgpu::RenderPipeline,
    buffer: Option<&wgpu::Buffer>,
    range: std::ops::Range<u32>,
) {
    let Some(buffer) = buffer.filter(|_| !range.is_empty()) else {
        return;
    };
    pass.set_pipeline(pipeline);
    pass.set_vertex_buffer(0, buffer.slice(..));
    pass.draw(0..6, range);
}

#[cfg(test)]
pub(crate) mod tests;
