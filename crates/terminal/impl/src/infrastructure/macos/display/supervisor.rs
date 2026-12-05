//! What happens to the window and the machine, forwarded to whoever it
//! concerns: occlusion and sleep to the render thread, a new screen to the
//! display link, a new backing scale to the stage. Nothing is decided here:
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
    NSApplicationDidChangeScreenParametersNotification, NSWindow,
    NSWindowDidChangeBackingPropertiesNotification, NSWindowDidChangeOcclusionStateNotification,
    NSWindowDidChangeScreenNotification, NSWindowOcclusionState, NSWorkspace,
    NSWorkspaceDidWakeNotification, NSWorkspaceWillSleepNotification,
};
use objc2_foundation::{
    NSNotification, NSNotificationCenter, NSNotificationName, NSObjectProtocol, NSOperationQueue,
};

use super::Stage;
use crate::infrastructure::render_loop::Input;

/// What a handler could not hand the stage because the stage was busy: the
/// stage takes it at its next turn.
#[derive(Default)]
pub(super) struct Flags {
    /// The window's backing scale changed.
    pub scale: Cell<bool>,
    /// The window's screen, or the screens, changed.
    pub screen: Cell<bool>,
}

/// The notification observers; dropping it removes them.
pub(super) struct Supervisor {
    observers: Vec<Observer>,
}

/// One observer, and the center it is registered with.
struct Observer {
    center: Retained<NSNotificationCenter>,
    token: Retained<ProtocolObject<dyn NSObjectProtocol>>,
}

/// Whether `window` is hidden: no part of it shows on any screen.
pub(super) fn occluded(window: &NSWindow) -> bool {
    !window
        .occlusionState()
        .contains(NSWindowOcclusionState::Visible)
}

impl Supervisor {
    /// Observe `window` and the machine for the stage `stage`, which shares
    /// `flags` and whose render thread takes `input`.
    pub fn start(
        window: &NSWindow,
        stage: Weak<RefCell<Stage>>,
        flags: Rc<Flags>,
        input: Sender<Input>,
    ) -> Supervisor {
        let mut supervisor = Supervisor {
            observers: Vec::new(),
        };
        let windows = NSNotificationCenter::defaultCenter();
        // SAFETY: AppKit's constants, set before any code runs.
        let (occlusion, backing, screen, screens) = unsafe {
            (
                NSWindowDidChangeOcclusionStateNotification,
                NSWindowDidChangeBackingPropertiesNotification,
                NSWindowDidChangeScreenNotification,
                NSApplicationDidChangeScreenParametersNotification,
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
                    let _ = occluding.send(Input::Occluded(occluded(&window)));
                }
            },
        );
        // A flag raised, and taken by the stage now unless it is busy.
        let flag = |raise: fn(&Flags)| {
            let (stage, flags) = (stage.clone(), Rc::clone(&flags));
            move |_: &NSNotification| {
                raise(&flags);
                if let Some(stage) = stage.upgrade() {
                    if let Ok(mut stage) = stage.try_borrow_mut() {
                        stage.take_flags();
                    }
                }
            }
        };
        supervisor.observe(
            &windows,
            backing,
            Some(window),
            None,
            flag(|flags| flags.scale.set(true)),
        );
        supervisor.observe(
            &windows,
            screen,
            Some(window),
            None,
            flag(|flags| flags.screen.set(true)),
        );
        supervisor.observe(
            &windows,
            screens,
            None,
            None,
            flag(|flags| flags.screen.set(true)),
        );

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
        let woken = flag(|flags| flags.screen.set(true));
        supervisor.observe(&machine, wake, None, Some(&main), move |notification| {
            let _ = input.send(Input::Asleep(false));
            woken(notification);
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
        self.observers.push(Observer {
            center: center.retain(),
            token: observer,
        });
    }
}

impl Drop for Supervisor {
    fn drop(&mut self) {
        for Observer { center, token } in self.observers.drain(..) {
            // SAFETY: an observer this center returned.
            unsafe { center.removeObserver(token.as_ref()) };
        }
    }
}

/// The window a window notification is about.
fn window_of(notification: &NSNotification) -> Option<Retained<NSWindow>> {
    notification.object()?.downcast::<NSWindow>().ok()
}
