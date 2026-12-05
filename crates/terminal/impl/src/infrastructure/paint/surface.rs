//! A pane's surface on screen. From ClaudeWrapper term_gpu renderer.rs at
//! b44ab96d (Apache-2.0), rewritten: term_gpu configured one window's surface
//! and acquired, drew and presented in one call; a pane's surface is
//! configured as a pane needs it — opaque, the painter's format tagged sRGB
//! like the page, Fifo, two drawables — and a frame is split into acquire,
//! draw and present, so only the thread that draws takes drawables and a
//! drawable can be presented inside the caller's Core Animation transaction.

use std::marker::PhantomData;

use super::{PaintError, Painter, PixelSize};

/// A pane's surface on screen: a wgpu surface over the pane's layer.
pub struct PaneSurface {
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    /// The last drawable came back suboptimal: the surface is configured again
    /// before the next.
    stale: bool,
}

impl PaneSurface {
    /// The surface `surface` configured for `size` on `painter`'s device;
    /// refused when it cannot take [`Painter::FORMAT`].
    pub(super) fn new(
        surface: wgpu::Surface<'static>,
        painter: &Painter,
        size: PixelSize,
    ) -> Result<PaneSurface, PaintError> {
        let formats = surface.get_capabilities(&painter.gpu.adapter).formats;
        if !formats.contains(&Painter::FORMAT) {
            return Err(PaintError::SurfaceFormat);
        }
        let mut pane_surface = PaneSurface {
            surface,
            config: wgpu::SurfaceConfiguration {
                // Only drawn into: the layer is framebuffer-only.
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                format: Painter::FORMAT,
                // Tagged sRGB like WKWebView's CSS colours, so the terminal's
                // and the page's colours match at the edge of its hole.
                color_space: wgpu::SurfaceColorSpace::Srgb,
                width: 1,
                height: 1,
                present_mode: wgpu::PresentMode::Fifo,
                // Two drawables.
                desired_maximum_frame_latency: 1,
                alpha_mode: wgpu::CompositeAlphaMode::Opaque,
                view_formats: Vec::new(),
            },
            stale: false,
        };
        pane_surface.resize(painter, size);
        Ok(pane_surface)
    }

    /// The pane's new size; the surface is configured again. A side of zero
    /// is taken as one: a drawable has at least a pixel.
    pub fn resize(&mut self, painter: &Painter, size: PixelSize) {
        self.config.width = size.width.max(1);
        self.config.height = size.height.max(1);
        self.configure(painter);
    }

    /// The drawable for this frame, or why there is none. The surface stays
    /// borrowed until the drawable is presented or dropped, so it is never
    /// configured again under a drawable.
    pub fn acquire(&mut self, painter: &Painter) -> Result<Acquired<'_>, PaintError> {
        if self.stale {
            self.configure(painter);
        }
        let current = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Outdated => {
                self.configure(painter);
                self.surface.get_current_texture()
            }
            current => current,
        };
        match current {
            wgpu::CurrentSurfaceTexture::Success(texture) => {
                Ok(Acquired::Ready(Drawable::new(texture)))
            }
            wgpu::CurrentSurfaceTexture::Suboptimal(texture) => {
                self.stale = true;
                Ok(Acquired::Ready(Drawable::new(texture)))
            }
            wgpu::CurrentSurfaceTexture::Timeout => Ok(Acquired::TimedOut),
            wgpu::CurrentSurfaceTexture::Occluded => Ok(Acquired::Occluded),
            wgpu::CurrentSurfaceTexture::Outdated => Err(PaintError::SurfaceOutdated),
            wgpu::CurrentSurfaceTexture::Lost => Err(PaintError::SurfaceLost),
            wgpu::CurrentSurfaceTexture::Validation => Err(PaintError::SurfaceInvalid),
        }
    }

    fn configure(&mut self, painter: &Painter) {
        self.surface.configure(&painter.gpu.device, &self.config);
        self.stale = false;
    }
}

/// What [`PaneSurface::acquire`] gives.
pub enum Acquired<'s> {
    Ready(Drawable<'s>),
    /// The window is hidden: skip the frame.
    Occluded,
    /// No drawable came in time: skip the frame.
    TimedOut,
}

/// A drawable of a pane's surface: draw into its view, then present it.
/// Dropping it instead discards it.
pub struct Drawable<'s> {
    // Before the texture: a view never outlives what it views.
    view: wgpu::TextureView,
    texture: wgpu::SurfaceTexture,
    surface: PhantomData<&'s mut PaneSurface>,
}

impl Drawable<'_> {
    fn new(texture: wgpu::SurfaceTexture) -> Self {
        Drawable {
            view: texture
                .texture
                .create_view(&wgpu::TextureViewDescriptor::default()),
            texture,
            surface: PhantomData,
        }
    }

    /// Where to draw this frame.
    pub fn view(&self) -> &wgpu::TextureView {
        &self.view
    }

    /// Show it.
    pub fn present(self, painter: &Painter) {
        let Drawable { view, texture, .. } = self;
        drop(view);
        painter.gpu.queue.present(texture);
    }
}
