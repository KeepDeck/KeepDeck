//! A window to test in: an accessory app with a small floating window that
//! never takes focus, and the main run loop pumped until something holds.

use std::time::{Duration, Instant};

use objc2::rc::Retained;
use objc2::MainThreadMarker;
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSBackingStoreType, NSScreen, NSWindow,
    NSWindowStyleMask,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSDate, NSDefaultRunLoopMode, NSRunLoop};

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
