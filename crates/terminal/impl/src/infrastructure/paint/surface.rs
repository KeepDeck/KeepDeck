//! A pane's surface on screen. From ClaudeWrapper term_gpu renderer.rs at
//! b44ab96d (Apache-2.0), rewritten: term_gpu configured one window's surface
//! and acquired, drew and presented in one call; a pane's surface is
//! configured as a pane needs it — opaque, the painter's format tagged sRGB
//! like the page, Fifo, three drawables — and a frame is split into acquire,
//! draw and present, so only the thread that draws takes drawables and a
//! drawable can be presented inside the caller's Core Animation transaction.
//! A surface keeps its own handles to the painter's device and queue: taking,
//! configuring and showing a drawable needs no painter, so whoever shares the
//! painter behind a lock never holds it while a drawable is awaited.

use super::{PaintError, Painter, PixelSize};

/// A pane's surface on screen: a wgpu surface over the pane's layer.
pub struct PaneSurface {
    surface: wgpu::Surface<'static>,
    /// The painter's device and queue, which the surface is configured on and
    /// presents through.
    device: wgpu::Device,
    queue: wgpu::Queue,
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
        takes_the_painter_s_format(&surface.get_capabilities(&painter.gpu.adapter).formats)?;
        let (width, height) = sides(size);
        let mut pane_surface = PaneSurface {
            surface,
            device: painter.gpu.device.clone(),
            queue: painter.gpu.queue.clone(),
            config: wgpu::SurfaceConfiguration {
                // Only drawn into: the layer is framebuffer-only.
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                format: Painter::FORMAT,
                // Tagged sRGB like WKWebView's CSS colours, so the terminal's
                // and the page's colours match at the edge of its hole.
                color_space: wgpu::SurfaceColorSpace::Srgb,
                width,
                height,
                present_mode: wgpu::PresentMode::Fifo,
                // Three drawables. With two, the acquire after a present
                // waits until the refresh that shows it, and a pane drawn on
                // every tick then misses about one refresh in ten.
                desired_maximum_frame_latency: 2,
                alpha_mode: wgpu::CompositeAlphaMode::Opaque,
                view_formats: Vec::new(),
            },
            stale: false,
        };
        pane_surface.configure();
        Ok(pane_surface)
    }

    /// The pane's new size, configured again only if it changed: configuring
    /// costs a millisecond or two, and whoever draws asks for the size of
    /// every frame.
    pub fn resize(&mut self, size: PixelSize) {
        let (width, height) = sides(size);
        if (width, height) == (self.config.width, self.config.height) {
            return;
        }
        self.config.width = width;
        self.config.height = height;
        self.configure();
    }

    /// The drawable for this frame, or why there is none. The surface stays
    /// borrowed until the drawable is presented or dropped, so it is never
    /// configured again under a drawable.
    pub fn acquire(&mut self) -> Result<Acquired<'_>, PaintError> {
        if self.stale {
            self.configure();
        }
        let mut retried = false;
        loop {
            match next(self.surface.get_current_texture().into(), retried) {
                Next::Draw { drawable, stale } => {
                    self.stale = stale;
                    return Ok(Acquired::Ready(Drawable::new(drawable, &self.queue)));
                }
                Next::Retry => {
                    self.configure();
                    retried = true;
                }
                Next::Occluded => return Ok(Acquired::Occluded),
                Next::TimedOut => return Ok(Acquired::TimedOut),
                Next::Fail(error) => return Err(error),
            }
        }
    }

    fn configure(&mut self) {
        self.surface.configure(&self.device, &self.config);
        self.stale = false;
    }
}

/// The sides of a drawable of `size`: a side of zero is taken as one, since a
/// drawable has at least a pixel.
fn sides(size: PixelSize) -> (u32, u32) {
    (size.width.max(1), size.height.max(1))
}

/// Refused with [`PaintError::SurfaceFormat`] unless a surface offering
/// `formats` takes [`Painter::FORMAT`].
fn takes_the_painter_s_format(formats: &[wgpu::TextureFormat]) -> Result<(), PaintError> {
    if formats.contains(&Painter::FORMAT) {
        Ok(())
    } else {
        Err(PaintError::SurfaceFormat)
    }
}

/// What a surface answered when asked for a drawable `T`: wgpu's answer, the
/// drawable's type left open so that [`next`] is tested without a screen.
enum Answer<T> {
    Success(T),
    Suboptimal(T),
    Timeout,
    Occluded,
    Outdated,
    Lost,
    Validation,
}

impl From<wgpu::CurrentSurfaceTexture> for Answer<wgpu::SurfaceTexture> {
    fn from(current: wgpu::CurrentSurfaceTexture) -> Self {
        match current {
            wgpu::CurrentSurfaceTexture::Success(texture) => Answer::Success(texture),
            wgpu::CurrentSurfaceTexture::Suboptimal(texture) => Answer::Suboptimal(texture),
            wgpu::CurrentSurfaceTexture::Timeout => Answer::Timeout,
            wgpu::CurrentSurfaceTexture::Occluded => Answer::Occluded,
            wgpu::CurrentSurfaceTexture::Outdated => Answer::Outdated,
            wgpu::CurrentSurfaceTexture::Lost => Answer::Lost,
            wgpu::CurrentSurfaceTexture::Validation => Answer::Validation,
        }
    }
}

/// What [`PaneSurface::acquire`] does with an answer.
enum Next<T> {
    /// Draw into `drawable`; `stale`: configure the surface again before the
    /// next one.
    Draw {
        drawable: T,
        stale: bool,
    },
    /// Configure the surface again and ask once more.
    Retry,
    Occluded,
    TimedOut,
    Fail(PaintError),
}

/// A suboptimal drawable is drawn, and the surface configured again before
/// the next; an outdated surface is configured again and asked once more, and
/// is an error only if it is still outdated; a lost or invalid one is an
/// error; a hidden window or a late drawable skips the frame.
fn next<T>(answer: Answer<T>, retried: bool) -> Next<T> {
    match answer {
        Answer::Success(drawable) => Next::Draw {
            drawable,
            stale: false,
        },
        Answer::Suboptimal(drawable) => Next::Draw {
            drawable,
            stale: true,
        },
        Answer::Outdated if !retried => Next::Retry,
        Answer::Outdated => Next::Fail(PaintError::SurfaceOutdated),
        Answer::Lost => Next::Fail(PaintError::SurfaceLost),
        Answer::Validation => Next::Fail(PaintError::SurfaceInvalid),
        Answer::Occluded => Next::Occluded,
        Answer::Timeout => Next::TimedOut,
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
/// Dropping it instead discards it. It holds its surface borrowed, through the
/// surface's queue it is presented on.
pub struct Drawable<'s> {
    // Before the texture: a view never outlives what it views.
    view: wgpu::TextureView,
    texture: wgpu::SurfaceTexture,
    queue: &'s wgpu::Queue,
}

impl<'s> Drawable<'s> {
    fn new(texture: wgpu::SurfaceTexture, queue: &'s wgpu::Queue) -> Self {
        Drawable {
            view: texture
                .texture
                .create_view(&wgpu::TextureViewDescriptor::default()),
            texture,
            queue,
        }
    }

    /// Where to draw this frame.
    pub fn view(&self) -> &wgpu::TextureView {
        &self.view
    }

    /// Show it.
    pub fn present(self) {
        let Drawable {
            view,
            texture,
            queue,
        } = self;
        drop(view);
        queue.present(texture);
    }
}

#[cfg(test)]
mod tests;
