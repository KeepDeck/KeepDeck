//! What happens to the window and the machine, forwarded to whoever it
//! concerns: occlusion and sleep to the render thread, a new backing scale to
//! the stage, the window's occlusion reported too. Nothing is decided here:
//! the render loop decides what to draw, the stage where panes go.

use std::cell::{Cell, RefCell};
use std::ptr::NonNull;
use std::rc::{Rc, Weak};
use std::sync::mpsc::Sender;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::Message;
use objc2_app_kit::{
    NSWindow, NSWindowDidChangeBackingPropertiesNotification,
    NSWindowDidChangeOcclusionStateNotification, NSWindowOcclusionState, NSWorkspace,
    NSWorkspaceDidWakeNotification, NSWorkspaceWillSleepNotification,
};
use objc2_foundation::{
    NSNotification, NSNotificationCenter, NSNotificationName, NSObjectProtocol, NSOperationQueue,
};

use super::{Fact, Facts, Stage};
use crate::infrastructure::render_loop::Input;

/// The notification observers; dropping it removes them.
pub(super) struct Supervisor {
    observers: Vec<Registration>,
}

/// One observer, and the center it is registered with.
struct Registration {
    center: Retained<NSNotificationCenter>,
    token: Retained<ProtocolObject<dyn NSObjectProtocol>>,
}

/// Whether `window` is hidden: no part of it shows on any screen.
fn occluded(window: &NSWindow) -> bool {
    !window
        .occlusionState()
        .contains(NSWindowOcclusionState::Visible)
}

/// Whether `window` is hidden now, told to the render thread and reported.
fn follow_occlusion(window: &NSWindow, input: &Sender<Input>, facts: &Facts) {
    let occluded = occluded(window);
    let _ = input.send(Input::Occluded(occluded));
    facts(Fact::Occlusion(occluded));
}

impl Supervisor {
    /// Observe `window` and the machine for the stage `stage`, whose render
    /// thread takes `input`, from the window's occlusion now on; what it
    /// reports goes to `facts`. A new backing scale raises `rescaled`, which
    /// the stage takes now, or at its next turn while it is busy.
    pub fn start(
        window: &NSWindow,
        stage: Weak<RefCell<Stage>>,
        rescaled: Rc<Cell<bool>>,
        input: Sender<Input>,
        facts: Facts,
    ) -> Supervisor {
        let mut supervisor = Supervisor {
            observers: Vec::new(),
        };
        follow_occlusion(window, &input, &facts);
        let windows = NSNotificationCenter::defaultCenter();
        // SAFETY: AppKit's constants, set before any code runs.
        let (occlusion, backing) = unsafe {
            (
                NSWindowDidChangeOcclusionStateNotification,
                NSWindowDidChangeBackingPropertiesNotification,
            )
        };
        let occluding = input.clone();
        supervisor.observe(
            &windows,
            occlusion,
            Some(window),
            None,
            move |notification| {
                if let Some(window) = window_of(notification) {
                    follow_occlusion(&window, &occluding, &facts);
                }
            },
        );
        supervisor.observe(&windows, backing, Some(window), None, move |_| {
            rescaled.set(true);
            if let Some(stage) = stage.upgrade() {
                if let Ok(mut stage) = stage.try_borrow_mut() {
                    stage.follow_scale();
                }
            }
        });

        let machine = NSWorkspace::sharedWorkspace().notificationCenter();
        let main = NSOperationQueue::mainQueue();
        // SAFETY: AppKit's constants, set before any code runs.
        let (sleep, wake) = unsafe {
            (
                NSWorkspaceWillSleepNotification,
                NSWorkspaceDidWakeNotification,
            )
        };
        let sleeping = input.clone();
        supervisor.observe(&machine, sleep, None, Some(&main), move |_| {
            let _ = sleeping.send(Input::Asleep(true));
        });
        supervisor.observe(&machine, wake, None, Some(&main), move |_| {
            let _ = input.send(Input::Asleep(false));
        });
        supervisor
    }

    /// `handle` each `name` posted by `object` (any, if None) on `center`,
    /// on `queue` (the posting thread, if None).
    fn observe(
        &mut self,
        center: &NSNotificationCenter,
        name: &NSNotificationName,
        object: Option<&NSWindow>,
        queue: Option<&NSOperationQueue>,
        handle: impl Fn(&NSNotification) + 'static,
    ) {
        let block = RcBlock::new(move |notification: NonNull<NSNotification>| {
            // SAFETY: the center hands a live notification for the call.
            handle(unsafe { notification.as_ref() });
        });
        let object = object.map(|window| window as &AnyObject);
        // SAFETY: the block takes the notification as declared; the observer
        // is removed when the supervisor goes.
        let observer = unsafe {
            center.addObserverForName_object_queue_usingBlock(Some(name), object, queue, &block)
        };
        self.observers.push(Registration {
            center: center.retain(),
            token: observer,
        });
    }
}

impl Drop for Supervisor {
    fn drop(&mut self) {
        for Registration { center, token } in self.observers.drain(..) {
            // SAFETY: an observer this center returned.
            unsafe { center.removeObserver(token.as_ref()) };
        }
    }
}

/// The window a window notification is about.
fn window_of(notification: &NSNotification) -> Option<Retained<NSWindow>> {
    notification.object()?.downcast::<NSWindow>().ok()
}
