//! What the display's window tests share: an accessory app with a small
//! floating window that never takes focus, a run loop pumped until something
//! holds, and the canvas read through the public view and layer tree.

#![allow(dead_code)] // each test binary uses its own part of it

use std::ffi::c_void;
use std::mem::MaybeUninit;
use std::time::{Duration, Instant};

use keepdeck_terminal::domain::frame::{
    CellStyle, CellText, CellWidth, Frame, FrameCell, FrameRow,
};
use keepdeck_terminal::domain::theme::Rgba;
use keepdeck_terminal::infrastructure::paint::TextSize;
use keepdeck_vt::LineNo;
use objc2::rc::Retained;
use objc2::MainThreadMarker;
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSBackingStoreType, NSScreen, NSView, NSWindow,
    NSWindowOcclusionState, NSWindowStyleMask,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{
    ns_string, NSDate, NSDefaultRunLoopMode, NSNumber, NSObject, NSObjectNSKeyValueCoding,
    NSRunLoop,
};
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

/// How long a check that needs its window on screen waits for it to show
/// again after anything hid it: a window above it, or a Space switch.
const HIDDEN_AT_MOST: Duration = Duration::from_secs(60);

/// Turn the main run loop until `done` holds, which takes the render thread
/// drawing into `window`; `timeout` counts only the time the window shows.
/// The render loop draws nothing for a hidden window — covered by another,
/// or on a Space not shown — so a wait for its drawing stops while the
/// window is hidden, and a window hidden for longer than [`HIDDEN_AT_MOST`]
/// fails the check saying so, not as a render thread that never drew.
pub fn pump_until_drawn(
    window: &NSWindow,
    what: &str,
    timeout: Duration,
    mut done: impl FnMut() -> bool,
) {
    let (mut shown, mut hidden) = (Duration::ZERO, Duration::ZERO);
    let mut last = Instant::now();
    while !done() {
        assert!(shown < timeout, "timed out: {what}");
        assert!(
            hidden < HIDDEN_AT_MOST,
            "{what}: the window was hidden for {hidden:?} (covered, or on a Space not shown); \
             nothing is drawn for a hidden window, so this check needs it on screen"
        );
        let showing = shows(window);
        pump(Duration::from_millis(5));
        let now = Instant::now();
        *if showing { &mut shown } else { &mut hidden } += now - last;
        last = now;
    }
}

/// Whether any part of `window` shows on a screen, as AppKit tells the
/// display.
fn shows(window: &NSWindow) -> bool {
    window
        .occlusionState()
        .contains(NSWindowOcclusionState::Visible)
}

/// Turn the main run loop until the window server's image of `window`
/// `holds` (None: a point outside it) within a few frames: 120 ms of wall
/// time, half the quarter second an implicit animation takes. What these
/// checks wait for is done on the main thread — a layer's place, colour,
/// opacity or filter, a new pane's first frame — and the image shows it
/// even while the window is covered; a wait for what the render thread
/// draws is [`pump_until_drawn`].
pub fn pump_until_shown(window: &NSWindow, what: &str, holds: impl Fn(&Shot) -> Option<bool>) {
    pump_until(what, Duration::from_millis(120), || {
        Shot::of(window).and_then(|shot| holds(&shot)) == Some(true)
    });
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
    sibling(webview, -1)
}

/// The ghost's host view: the sibling directly above `webview`.
pub fn above(webview: &NSView) -> Option<Retained<NSView>> {
    sibling(webview, 1)
}

/// The sibling `by` places from `webview` among its parent's subviews,
/// back to front.
fn sibling(webview: &NSView, by: isize) -> Option<Retained<NSView>> {
    // SAFETY: read on the main thread.
    let parent = unsafe { webview.superview() }?;
    let siblings = parent.subviews();
    let index = siblings.iter().position(|view| &*view == webview)?;
    siblings.iter().nth(index.checked_add_signed(by)?)
}

/// A host view's canvas: its root layer's first sublayer.
pub fn canvas(host: &NSView) -> Option<Retained<CALayer>> {
    // SAFETY: read on the main thread.
    unsafe { host.layer()?.sublayers() }?.firstObject()
}

/// The containers on a host view's canvas.
fn on_canvas(host: Option<Retained<NSView>>) -> Vec<Retained<CALayer>> {
    let Some(canvas) = host.and_then(|host| canvas(&host)) else {
        return Vec::new();
    };
    // SAFETY: read on the main thread.
    unsafe { canvas.sublayers() }.map_or_else(Vec::new, |layers| layers.to_vec())
}

/// The containers below the page, where the holes show.
pub fn containers(webview: &NSView) -> Vec<Retained<CALayer>> {
    on_canvas(host(webview))
}

/// The containers above the page, where the ghost shows.
pub fn ghosts(webview: &NSView) -> Vec<Retained<CALayer>> {
    on_canvas(above(webview))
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

/// The radius of each blur filter on a container, in order: none without a
/// filter.
pub fn blurs(container: &CALayer) -> Vec<f64> {
    let filters = container
        .filters()
        .map_or_else(Vec::new, |filters| filters.to_vec());
    filters
        .into_iter()
        .map(|filter| {
            let filter = filter.downcast::<NSObject>().expect("a filter object");
            filter
                .valueForKey(ns_string!("inputRadius"))
                .and_then(|radius| radius.downcast::<NSNumber>().ok())
                .map_or(f64::NAN, |radius| radius.as_f64())
        })
        .collect()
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

/// How long [`settled_footprint`] watches: three of the periods, 251 ms on
/// macOS 15, on which the system lets go of the drawables of layers gone.
const SETTLE: Duration = Duration::from_millis(3 * 251);

/// The process's physical footprint without what is only on its way out:
/// the least it reads over [`SETTLE`], the run loop turning, each reading
/// after malloc gave back its free pages. Read at once after a pane goes,
/// the footprint counts up to three of its drawables (3.75 MB each at
/// 1280 × 768), which the system lets go only at its next period, and the
/// pages malloc keeps of what was freed; neither is something that grows.
pub fn settled_footprint() -> u64 {
    let until = Instant::now() + SETTLE;
    let mut least = u64::MAX;
    loop {
        // SAFETY: every zone (null), all it can give back (goal 0).
        unsafe { malloc_zone_pressure_relief(std::ptr::null_mut(), 0) };
        least = least.min(phys_footprint());
        if Instant::now() >= until {
            return least;
        }
        pump(Duration::from_millis(5));
    }
}

extern "C" {
    /// malloc/malloc.h: gives back to the system the free pages of `zone`,
    /// or of every zone if it is null, until `goal` bytes (0: all it can).
    fn malloc_zone_pressure_relief(zone: *mut c_void, goal: usize) -> usize;
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    static CGRectNull: CGRect;
    fn CGWindowListCreateImage(rect: CGRect, options: u32, window: u32, image: u32) -> *mut c_void;
    fn CGImageGetWidth(image: *mut c_void) -> usize;
    fn CGImageGetHeight(image: *mut c_void) -> usize;
    fn CGImageGetBytesPerRow(image: *mut c_void) -> usize;
    fn CGImageGetBitsPerPixel(image: *mut c_void) -> usize;
    fn CGImageGetDataProvider(image: *mut c_void) -> *mut c_void;
    fn CGDataProviderCopyData(provider: *mut c_void) -> *mut c_void;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFDataGetBytePtr(data: *mut c_void) -> *const u8;
    fn CFDataGetLength(data: *mut c_void) -> isize;
    fn CFRelease(object: *mut c_void);
}

/// What the screen shows of one window: its pixels (BGRA), and where its
/// content view's top-left is among them.
pub struct Shot {
    width: usize,
    height: usize,
    bytes_per_row: usize,
    pixels: Vec<u8>,
    scale: f64,
    /// The content view's top below the window's top, in points.
    title: f64,
}

impl Shot {
    /// What `window` shows now, as the window server composites it: only
    /// this window, its frame without the shadow. None if Core Graphics
    /// gives no image.
    pub fn of(window: &NSWindow) -> Option<Shot> {
        /// kCGWindowListOptionIncludingWindow: this window only.
        const ONLY_THIS_WINDOW: u32 = 8;
        /// kCGWindowImageBoundsIgnoreFraming | kCGWindowImageBestResolution.
        const IMAGE: u32 = 1 | 8;
        let title = window.frame().size.height
            - window
                .contentView()
                .map_or(0.0, |content| content.frame().size.height);
        // SAFETY: Core Graphics' C API on this process's own window; every
        // object made here is released here.
        unsafe {
            let image = CGWindowListCreateImage(
                CGRectNull,
                ONLY_THIS_WINDOW,
                window.windowNumber() as u32,
                IMAGE,
            );
            if image.is_null() {
                return None;
            }
            let (width, height, bytes_per_row, bits) = (
                CGImageGetWidth(image),
                CGImageGetHeight(image),
                CGImageGetBytesPerRow(image),
                CGImageGetBitsPerPixel(image),
            );
            let data = CGDataProviderCopyData(CGImageGetDataProvider(image));
            let shot = (!data.is_null() && bits == 32).then(|| {
                let length = CFDataGetLength(data) as usize;
                Shot {
                    width,
                    height,
                    bytes_per_row,
                    pixels: std::slice::from_raw_parts(CFDataGetBytePtr(data), length).to_vec(),
                    scale: window.backingScaleFactor(),
                    title,
                }
            });
            if !data.is_null() {
                CFRelease(data);
            }
            CFRelease(image);
            shot.filter(|shot| shot.pixels.len() >= shot.bytes_per_row * shot.height)
        }
    }

    /// The colour at `point` of the canvas (the content view's coordinates,
    /// y down from its top), as the screen shows it.
    pub fn rgb(&self, point: CGPoint) -> Option<[u8; 3]> {
        let x = (point.x * self.scale).round() as usize;
        let y = ((self.title + point.y) * self.scale).round() as usize;
        if x >= self.width || y >= self.height {
            return None;
        }
        let at = y * self.bytes_per_row + x * 4;
        Some([self.pixels[at + 2], self.pixels[at + 1], self.pixels[at]])
    }
}

/// The text size the tests draw at.
pub const TEXT: TextSize = TextSize {
    size: 13.0,
    line_height: 16.0,
};

/// The background of every [`screen`].
pub const BACKGROUND: Rgba = Rgba {
    r: 18,
    g: 18,
    b: 20,
    a: 255,
};

/// `columns` × `rows` cells of `ch`.
pub fn screen(columns: usize, rows: u64, ch: char) -> Frame {
    let background = BACKGROUND;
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
