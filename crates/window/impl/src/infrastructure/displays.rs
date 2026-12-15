//! macOS's word that the displays connected changed — one plugged in or
//! out, a resolution or an arrangement changed — told to the window's
//! machine as it happens. The app's window events name no display, and a
//! change of scale comes only with another scale: read from them, a display
//! change would be known only at the window's next change, perhaps one made
//! by hand.

use std::ptr::NonNull;

use block2::RcBlock;
use keepdeck_fsm_runtime::Runtime;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_app_kit::NSApplicationDidChangeScreenParametersNotification;
use objc2_foundation::{NSNotification, NSNotificationCenter, NSObjectProtocol};

use crate::domain::machine::{Event, State};

/// The observer that tells the machine of each change of the displays;
/// dropping it removes it, and with it the machine's handle it holds.
pub(super) struct Displays {
    center: Retained<NSNotificationCenter>,
    token: Retained<ProtocolObject<dyn NSObjectProtocol>>,
}

// SAFETY: the token is never called; it is only handed back to the center
// that gave it, and the center — Send and Sync itself — removes an observer
// from any thread.
unsafe impl Send for Displays {}
unsafe impl Sync for Displays {}

impl Displays {
    /// Each change of the displays connected told to `machine`, as
    /// `DisplaysChanged`, until the observer is dropped.
    pub(super) fn follow(machine: Runtime<State, Event>) -> Displays {
        let block = RcBlock::new(move |_: NonNull<NSNotification>| {
            machine.send(Event::DisplaysChanged);
        });
        let center = NSNotificationCenter::defaultCenter();
        // SAFETY: AppKit's constant, set before any code runs; the block
        // takes the notification as declared, runs on the thread that posts
        // it — AppKit's main thread — and goes when the observer is removed.
        let token = unsafe {
            center.addObserverForName_object_queue_usingBlock(
                Some(NSApplicationDidChangeScreenParametersNotification),
                None,
                None,
                &block,
            )
        };
        Displays { center, token }
    }
}

impl Drop for Displays {
    fn drop(&mut self) {
        // SAFETY: an observer this center returned.
        unsafe { self.center.removeObserver(self.token.as_ref()) };
    }
}
