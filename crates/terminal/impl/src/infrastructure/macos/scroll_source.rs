//! The window's scroll events, as the terminal's scroll gesture reads them.
//!
//! A local monitor of the app's scroll wheel events sees each one on the
//! main thread before the window handles it. Those of the terminals'
//! window are handed over as [`ScrollInput`] — the movement in points with
//! the event's own sign, positive toward older output — and every event
//! then goes on as it came: the page's lists, dialogs and board scroll as
//! before, and the gesture decides which of them a terminal's view takes.

#[cfg(test)]
mod tests;

use std::panic::{self, AssertUnwindSafe};
use std::ptr::NonNull;

use block2::RcBlock;
use keepdeck_vt::Mods;
use objc2::rc::{Retained, Weak};
use objc2::runtime::AnyObject;
use objc2_app_kit::{NSEvent, NSEventMask, NSEventModifierFlags, NSEventPhase, NSWindow};

use super::uptime;
use crate::domain::gesture::{Phase, ScrollInput};
use crate::domain::scroll::NUM_PIXELS_PER_LINE;

/// The window's scroll events going to a sink while it lives; dropping it
/// stops them. Made and dropped on the main thread.
pub struct ScrollSource {
    monitor: Retained<AnyObject>,
}

impl ScrollSource {
    /// Hands each scroll event of `window` to `sink`, on the main thread, as
    /// it comes, and lets it go on unchanged; none when AppKit gives no
    /// monitor. A panic in `sink` loses that event's input and nothing else.
    /// The window is not kept: once it is gone, nothing is handed over.
    pub fn install(
        window: &NSWindow,
        sink: impl Fn(ScrollInput) + 'static,
    ) -> Option<ScrollSource> {
        let window = Weak::new(window);
        let handler = RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
            // SAFETY: AppKit hands the monitor an event valid for the call.
            let scroll = unsafe { event.as_ref() };
            let ours = window
                .load()
                .is_some_and(|window| window.windowNumber() == scroll.windowNumber());
            if ours {
                let input = translate(Scroll::of(scroll));
                // Nothing may unwind into AppKit.
                let _ = panic::catch_unwind(AssertUnwindSafe(|| sink(input)));
            }
            event.as_ptr()
        });
        // SAFETY: the handler returns the event it is given: a valid pointer.
        let monitor = unsafe {
            NSEvent::addLocalMonitorForEventsMatchingMask_handler(
                NSEventMask::ScrollWheel,
                &handler,
            )
        }?;
        Some(ScrollSource { monitor })
    }
}

impl Drop for ScrollSource {
    fn drop(&mut self) {
        // SAFETY: the monitor is the one AppKit gave for this source, and is
        // removed once.
        unsafe { NSEvent::removeMonitor(&self.monitor) };
    }
}

/// A scroll event's values, as AppKit gives them.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Scroll {
    /// The vertical movement: points when precise, else lines.
    delta_y: f64,
    precise: bool,
    phase: NSEventPhase,
    momentum_phase: NSEventPhase,
    /// Seconds of the system's uptime.
    timestamp: f64,
    flags: NSEventModifierFlags,
}

impl Scroll {
    fn of(event: &NSEvent) -> Scroll {
        Scroll {
            delta_y: event.scrollingDeltaY(),
            precise: event.hasPreciseScrollingDeltas(),
            phase: event.phase(),
            momentum_phase: event.momentumPhase(),
            timestamp: event.timestamp(),
            flags: event.modifierFlags(),
        }
    }
}

/// A scroll event as the gesture reads it: a wheel's lines as
/// [`NUM_PIXELS_PER_LINE`] points each, its phases, its time and the
/// modifiers held — Command as `meta`, Option as `alt`.
fn translate(scroll: Scroll) -> ScrollInput {
    let flags = scroll.flags;
    ScrollInput {
        delta_px: if scroll.precise {
            scroll.delta_y
        } else {
            scroll.delta_y * NUM_PIXELS_PER_LINE
        },
        precise: scroll.precise,
        phase: phase(scroll.phase),
        momentum_phase: phase(scroll.momentum_phase),
        at: uptime(scroll.timestamp),
        mods: Mods {
            shift: flags.contains(NSEventModifierFlags::Shift),
            alt: flags.contains(NSEventModifierFlags::Option),
            ctrl: flags.contains(NSEventModifierFlags::Control),
            meta: flags.contains(NSEventModifierFlags::Command),
        },
    }
}

/// AppKit's phase as the gesture names it; one it does not name — never
/// given for a scroll — is none.
fn phase(phase: NSEventPhase) -> Phase {
    match phase {
        NSEventPhase::MayBegin => Phase::MayBegin,
        NSEventPhase::Began => Phase::Began,
        NSEventPhase::Changed => Phase::Changed,
        NSEventPhase::Stationary => Phase::Stationary,
        NSEventPhase::Ended => Phase::Ended,
        NSEventPhase::Cancelled => Phase::Cancelled,
        _ => Phase::None,
    }
}
