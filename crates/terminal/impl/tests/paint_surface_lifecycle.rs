//! A pane's surface over a real CAMetalLayer, attached and detached again and
//! again: each layer is freed with its drawables, and the process's physical
//! footprint stays at its warm baseline. Its own binary: the footprint is the
//! whole process's.

#![cfg(target_os = "macos")]

#[path = "support/footprint.rs"]
mod footprint;
#[path = "support/frames.rs"]
mod frames;

use std::ffi::c_void;
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::Duration;

use footprint::phys_footprint;
use frames::{screen, TEXT};
use keepdeck_terminal::domain::frame::{CellText, Frame};
use keepdeck_terminal::infrastructure::macos::fonts::sf_mono;
use keepdeck_terminal::infrastructure::paint::{Acquired, Painter, PixelSize};
use objc2::rc::{autoreleasepool, Retained, Weak};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_graphics::{kCGColorSpaceSRGB, CGColorSpace};
use objc2_metal::MTLPixelFormat;
use objc2_quartz_core::{CAMetalLayer, CATransaction};

const CYCLES: u32 = 150;
const WARM_UP: u32 = 10;
const FRAMES: u32 = 3;
/// What the footprint may grow by from the warm baseline. Measured on an M2
/// Pro: +1.3 to +2.2 MB healthy; a layer kept alive with its drawables costs
/// +0.85 MB a cycle (+119 MB over 140), and wgpu 24 leaked ~24 MB an attach.
const TOLERANCE: u64 = 8 << 20;
/// 128 × 128 pt at 2×.
const SIZE: PixelSize = PixelSize {
    width: 256,
    height: 256,
};

/// What one cycle left behind.
struct Cycle {
    layer_freed: bool,
    footprint: u64,
}

#[test]
fn a_hundred_and_fifty_attaches_leave_the_footprint_at_its_warm_baseline() {
    let (sender, cycles) = mpsc::channel();
    // The painting thread owns the painter and every layer, as the render
    // thread will: it has no run loop, so it commits Core Animation itself.
    thread::spawn(move || {
        let mut painter = Painter::new(sf_mono(), |_| {}).expect("a painter of SF Mono");
        let frame = Arc::new(three_glyphs());
        for cycle in 1..=CYCLES {
            let layer = autoreleasepool(|_| attach_draw_detach(&mut painter, &frame, cycle == 1));
            CATransaction::flush();
            let report = Cycle {
                layer_freed: layer.load().is_none(),
                footprint: phys_footprint(),
            };
            if sender.send(report).is_err() {
                return;
            }
        }
    });

    let mut warm = 0;
    for cycle in 1..=CYCLES {
        let report = match cycles.recv_timeout(Duration::from_secs(30)) {
            Ok(report) => report,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                panic!("no cycle in 30 s: a drawable was never released (cycle {cycle})")
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                panic!("the painting thread stopped at cycle {cycle}")
            }
        };
        assert!(
            report.layer_freed,
            "cycle {cycle}: the layer outlived its surface"
        );
        if cycle == WARM_UP {
            warm = report.footprint;
        }
        if cycle == CYCLES {
            let grown = report.footprint.saturating_sub(warm);
            assert!(
                grown <= TOLERANCE,
                "the footprint grew {:.1} MB from cycle {WARM_UP} to {CYCLES}",
                grown as f64 / f64::from(1 << 20)
            );
        }
    }
}

/// One cycle: a layer gets a surface and a pane, shows a few frames, and all
/// three go. Dropping the surface waits for the GPU to finish with its
/// drawables, so once the thread commits, nothing else holds the layer.
/// Returns the layer, held weakly.
fn attach_draw_detach(
    painter: &mut Painter,
    frame: &Arc<Frame>,
    first: bool,
) -> Weak<CAMetalLayer> {
    let layer = CAMetalLayer::new();
    layer.setContentsScale(2.0);
    layer.setBounds(CGRect::new(
        CGPoint::new(0.0, 0.0),
        CGSize::new(128.0, 128.0),
    ));
    let weak = Weak::from_retained(&layer);
    let target =
        wgpu::SurfaceTargetUnsafe::CoreAnimationLayer(Retained::as_ptr(&layer) as *mut c_void);
    // SAFETY: `layer` is a live CAMetalLayer.
    let mut surface = unsafe { painter.surface(target, SIZE) }.expect("a surface on the layer");
    if first {
        // The pane's configuration, as the layer took it.
        assert!(layer.isOpaque(), "opaque");
        assert_eq!(
            layer.maximumDrawableCount(),
            3,
            "three drawables: a present per tick never waits for the next"
        );
        assert!(layer.framebufferOnly(), "only drawn into");
        assert!(layer.displaySyncEnabled(), "Fifo");
        assert_eq!(layer.pixelFormat(), MTLPixelFormat::BGRA8Unorm);
        // SAFETY: a CoreGraphics constant, set before any code runs.
        let srgb = unsafe { kCGColorSpaceSRGB };
        assert_eq!(
            CGColorSpace::name(layer.colorspace().as_deref()).as_deref(),
            Some(srgb),
            "tagged sRGB like the page"
        );
        assert_eq!(layer.drawableSize(), CGSize::new(256.0, 256.0));
        surface.resize(PixelSize {
            width: 200,
            height: 0,
        });
        assert_eq!(
            layer.drawableSize(),
            CGSize::new(200.0, 1.0),
            "a zero is one"
        );
        // The size it has: the layer is not configured again, so a drawable
        // size set behind the surface's back stays.
        layer.setDrawableSize(CGSize::new(64.0, 64.0));
        surface.resize(PixelSize {
            width: 200,
            height: 1,
        });
        assert_eq!(
            layer.drawableSize(),
            CGSize::new(64.0, 64.0),
            "an unchanged size configures nothing"
        );
        surface.resize(SIZE);
    }
    let mut pane = painter.pane(2.0, TEXT);
    for _ in 0..FRAMES {
        let Acquired::Ready(drawable) = surface.acquire().expect("a drawable") else {
            panic!("a layer of no window is neither hidden nor late");
        };
        painter.draw(&mut pane, drawable.view(), frame);
        drawable.present();
        painter.end_tick();
    }
    drop(surface);
    drop(pane);
    drop(layer);
    weak
}

/// `abc` on the theme's background.
fn three_glyphs() -> Frame {
    let mut frame = screen(3, 1, 'a');
    for (cell, ch) in frame.rows[0].cells.iter_mut().zip(['a', 'b', 'c']) {
        cell.text = CellText::Char(ch);
    }
    frame
}
