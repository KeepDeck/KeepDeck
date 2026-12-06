//! What the display's window tests share: an accessory app with a small
//! floating window that never takes focus, a run loop pumped until something
//! holds, and the canvas read through the public view and layer tree.

#![allow(dead_code)] // each test binary uses its own part of it

use std::mem::MaybeUninit;
use std::time::{Duration, Instant};

use keepdeck_terminal::domain::frame::{
    CellStyle, CellText, CellWidth, Frame, FrameCell, FrameRow,
};
use keepdeck_terminal::domain::theme::Rgba;
use keepdeck_vt::LineNo;
use objc2::rc::Retained;
use objc2::MainThreadMarker;
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSBackingStoreType, NSScreen, NSView, NSWindow,
    NSWindowStyleMask,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSDate, NSDefaultRunLoopMode, NSRunLoop};
use objc2_quartz_core::{CALayer, CAMetalLayer};

/// The app, as an accessory that never activates; None without a screen
/// (no GUI session), where the window tests are skipped.
pub fn app(mtm: MainThreadMarker) -> Option<Retained<NSApplication>> {
    if NSScreen::screens(mtm).is_empty() {
        println!("skipped: no screen");
        return None;
    }
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    app.finishLaunching();
    Some(app)
}

/// A small titled window at the floating level, not shown yet.
pub fn window(mtm: MainThreadMarker, width: f64, height: f64) -> Retained<NSWindow> {
    let frame = CGRect::new(CGPoint::new(80.0, 80.0), CGSize::new(width, height));
    // SAFETY: a window of a plain style with a buffered backing.
    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            mtm.alloc(),
            frame,
            NSWindowStyleMask::Titled,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    // SAFETY: the test keeps its own reference; closing releases nothing.
    unsafe { window.setReleasedWhenClosed(false) };
    window.setLevel(3);
    window
}

/// Turn the main run loop until `done` holds; a timeout fails `what`.
pub fn pump_until(what: &str, timeout: Duration, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + timeout;
    while !done() {
        assert!(Instant::now() < deadline, "timed out: {what}");
        pump(Duration::from_millis(5));
    }
}

/// Turn the main run loop for at most `limit`.
pub fn pump(limit: Duration) {
    let until = NSDate::dateWithTimeIntervalSinceNow(limit.as_secs_f64());
    // SAFETY: a Foundation constant, set before any code runs.
    let mode = unsafe { NSDefaultRunLoopMode };
    NSRunLoop::currentRunLoop().runMode_beforeDate(mode, &until);
}

/// The host view: the sibling directly below `webview`.
pub fn host(webview: &NSView) -> Option<Retained<NSView>> {
    // SAFETY: read on the main thread.
    let parent = unsafe { webview.superview() }?;
    let siblings = parent.subviews();
    let index = siblings.iter().position(|view| &*view == webview)?;
    siblings.iter().nth(index.checked_sub(1)?)
}

/// The containers on the canvas: the host's root layer's first sublayer's
/// sublayers.
pub fn containers(webview: &NSView) -> Vec<Retained<CALayer>> {
    let Some(canvas) = host(webview)
        .and_then(|host| host.layer())
        // SAFETY: read on the main thread.
        .and_then(|root| unsafe { root.sublayers() })
        .and_then(|layers| layers.firstObject())
    else {
        return Vec::new();
    };
    // SAFETY: read on the main thread.
    unsafe { canvas.sublayers() }.map_or_else(Vec::new, |layers| layers.to_vec())
}

/// The metal layer in a container.
pub fn metal(container: &CALayer) -> Retained<CAMetalLayer> {
    // SAFETY: read on the main thread.
    let layers = unsafe { container.sublayers() }.expect("a container holds its metal layer");
    layers
        .firstObject()
        .and_then(|layer| layer.downcast::<CAMetalLayer>().ok())
        .expect("a CAMetalLayer")
}

/// The visible containers.
pub fn visible(webview: &NSView) -> Vec<Retained<CALayer>> {
    containers(webview)
        .into_iter()
        .filter(|container| !container.isHidden())
        .collect()
}

/// The process's physical footprint, as Activity Monitor's Memory column
/// counts it.
pub fn phys_footprint() -> u64 {
    let mut info = MaybeUninit::<libc::rusage_info_v2>::zeroed();
    // SAFETY: RUSAGE_INFO_V2 writes a rusage_info_v2 into the buffer.
    let status = unsafe {
        libc::proc_pid_rusage(
            libc::getpid(),
            libc::RUSAGE_INFO_V2,
            info.as_mut_ptr().cast(),
        )
    };
    assert_eq!(status, 0, "proc_pid_rusage");
    // SAFETY: written above.
    unsafe { info.assume_init() }.ri_phys_footprint
}

/// `columns` × `rows` cells of `ch`.
pub fn screen(columns: usize, rows: u64, ch: char) -> Frame {
    let background = Rgba {
        r: 18,
        g: 18,
        b: 20,
        a: 255,
    };
    let cell = FrameCell {
        text: CellText::Char(ch),
        width: CellWidth::Single,
        fg: Rgba {
            r: 212,
            g: 212,
            b: 216,
            a: 255,
        },
        bg: background,
        style: CellStyle::default(),
    };
    Frame {
        rows: (0..rows)
            .map(|line| FrameRow {
                line: LineNo(line),
                cells: vec![cell.clone(); columns],
            })
            .collect(),
        offset_px: 0.0,
        cursor: None,
        highlights: Vec::new(),
        background,
    }
}
