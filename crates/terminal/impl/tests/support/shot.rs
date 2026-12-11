//! What the screen shows of a window, as the window server composites it.

use std::ffi::c_void;
use std::time::Duration;

use objc2_app_kit::NSWindow;
use objc2_core_foundation::{CGPoint, CGRect};

use crate::window::pump_until;

/// Turn the main run loop until the window server's image of `window`
/// `holds` (None: a point outside it) within a few frames: 120 ms of wall
/// time, half the quarter second an implicit animation takes. What these
/// checks wait for is done on the main thread — a layer's place, colour,
/// opacity or filter, a new pane's first frame — and the image shows it
/// even while the window is covered; a wait for what the render thread
/// draws is display_lifecycle's own `pump_until_drawn`.
pub fn pump_until_shown(window: &NSWindow, what: &str, holds: impl Fn(&Shot) -> Option<bool>) {
    pump_until(what, Duration::from_millis(120), || {
        Shot::of(window).and_then(|shot| holds(&shot)) == Some(true)
    });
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
