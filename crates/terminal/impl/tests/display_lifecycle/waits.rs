//! What the life-cycle checks wait for: the render thread's drawing into a
//! window, and the process's memory settling.

use std::ffi::c_void;
use std::time::{Duration, Instant};

use objc2_app_kit::{NSWindow, NSWindowOcclusionState};

use crate::footprint::phys_footprint;
use crate::window::pump;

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
