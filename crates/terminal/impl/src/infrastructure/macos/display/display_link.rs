//! The display's refresh, as ticks for the render thread. From macOS 14 the
//! below host view's CADisplayLink, run on a thread of its own: it follows the
//! window's display and keeps the tightest time. Before 14 there is only
//! CVDisplayLink, deprecated since macOS 15 and used nowhere else. Either way
//! a tick is queued at most once, and the link pauses while the render loop
//! has nothing to draw.

use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::Arc;
use std::thread::{self, JoinHandle};

use block2::RcBlock;
use objc2::rc::{Allocated, Retained};
use objc2::runtime::NSObject;
use objc2::{define_class, msg_send, sel, AnyThread, DefinedClass};
use objc2_app_kit::{NSScreen, NSView};
use objc2_core_foundation::{kCFRunLoopCommonModes, CFRetained, CFRunLoop};
use objc2_core_graphics::{CGDirectDisplayID, CGMainDisplayID};
use objc2_core_video::{kCVReturnSuccess, CVDisplayLink, CVOptionFlags, CVReturn, CVTimeStamp};
use objc2_foundation::{ns_string, NSNumber, NSObjectProtocol, NSRunLoop, NSRunLoopCommonModes};
use objc2_quartz_core::CADisplayLink;

use super::AttachError;
use crate::infrastructure::render_loop::Input;

/// What a display link shares with the render thread: where ticks go, and
/// whether one is already queued — a tick the render thread has not taken
/// yet is not queued again.
pub(super) struct TickQueue {
    input: Sender<Input>,
    queued: AtomicBool,
}

impl TickQueue {
    pub fn new(input: Sender<Input>) -> TickQueue {
        TickQueue {
            input,
            queued: AtomicBool::new(false),
        }
    }

    fn tick(&self) {
        if !self.queued.swap(true, Ordering::AcqRel) {
            let _ = self.input.send(Input::Tick);
        }
    }

    /// The render thread took the queued tick: the next one is queued.
    pub fn taken(&self) {
        self.queued.store(false, Ordering::Release);
    }
}

/// The display link, owned by the main thread; dropping it stops it.
pub(super) struct DisplayLink {
    switch: Arc<LinkSwitch>,
    /// The view link's own thread.
    thread: Option<JoinHandle<()>>,
}

/// How the render thread starts and stops the ticks.
pub(super) enum LinkSwitch {
    View {
        pausing: Arc<Pausing>,
        link: OnTickThread,
        run_loop: TickRunLoop,
    },
    Cv {
        /// Before the queue: the link is released before its callback's
        /// context.
        link: Cv,
        /// The callback's context, held for as long as the link.
        _queue: Arc<TickQueue>,
    },
}

impl DisplayLink {
    /// The ticks of `view`'s display, from the display link the system has:
    /// the view's own from macOS 14, CVDisplayLink before.
    pub fn new(view: &NSView, queue: Arc<TickQueue>) -> Result<DisplayLink, AttachError> {
        if objc2::available!(macos = 14.0) {
            DisplayLink::view(view, queue).ok_or(AttachError::NoThread)
        } else {
            let screen = view.window().and_then(|window| window.screen());
            DisplayLink::cv(display_of(screen), queue).ok_or(AttachError::NoDisplayLink)
        }
    }

    /// `view`'s CADisplayLink, made here on the main thread and run on a
    /// thread of its own, in the common modes, so it ticks through a live
    /// resize too; None if that thread does not start.
    fn view(view: &NSView, queue: Arc<TickQueue>) -> Option<DisplayLink> {
        let pausing = Arc::new(Pausing {
            queue,
            wanted: AtomicBool::new(false),
            paused: AtomicBool::new(false),
        });
        let target = Target::new(Arc::clone(&pausing));
        // SAFETY: `target` answers `tick:` with a CADisplayLink argument.
        let link = unsafe { view.displayLinkWithTarget_selector(&target, sel!(tick:)) };
        let (started, run_loop) = mpsc::channel();
        let added = OnTickThread(link.clone());
        let thread = thread::Builder::new()
            .name("keepdeck-terminal-ticks".into())
            .spawn(move || {
                let link = added.into_inner();
                // SAFETY: a Foundation constant, set before any code runs.
                let common = unsafe { NSRunLoopCommonModes };
                // SAFETY: this thread's own run loop, in a mode it runs.
                unsafe { link.addToRunLoop_forMode(&NSRunLoop::currentRunLoop(), common) };
                drop(link);
                if let Some(current) = CFRunLoop::current() {
                    let _ = started.send(TickRunLoop(current));
                    // Until the link is invalidated and the run loop stopped.
                    CFRunLoop::run();
                }
            })
            .ok()?;
        let run_loop = run_loop.recv().ok()?;
        Some(DisplayLink {
            switch: Arc::new(LinkSwitch::View {
                pausing,
                link: OnTickThread(link),
                run_loop,
            }),
            thread: Some(thread),
        })
    }

    /// CVDisplayLink on `display`, ticking on CoreVideo's own thread; None if
    /// CoreVideo makes none.
    #[allow(deprecated)]
    pub fn cv(display: CGDirectDisplayID, queue: Arc<TickQueue>) -> Option<DisplayLink> {
        let mut raw: *mut CVDisplayLink = std::ptr::null_mut();
        // SAFETY: `raw` is a valid out-pointer.
        let created =
            unsafe { CVDisplayLink::create_with_cg_display(display, NonNull::from(&mut raw)) };
        if created != kCVReturnSuccess {
            return None;
        }
        // SAFETY: CoreVideo created it, +1, and it is handed to CFRetained.
        let link = unsafe { CFRetained::from_raw(NonNull::new(raw)?) };
        // SAFETY: `cv_tick` reads its context as the TickQueue, which the
        // LinkSwitch
        // keep alive until after the link is stopped and released.
        unsafe { link.set_output_callback(Some(cv_tick), Arc::as_ptr(&queue) as *mut c_void) };
        Some(DisplayLink {
            switch: Arc::new(LinkSwitch::Cv {
                link: Cv(link),
                _queue: queue,
            }),
            thread: None,
        })
    }

    /// The render thread's handle.
    pub fn switch(&self) -> Arc<LinkSwitch> {
        Arc::clone(&self.switch)
    }
}

impl Drop for DisplayLink {
    /// The view link is invalidated on its thread, which then ends.
    /// CVDisplayLink stops when the render thread lets its ticks go too.
    fn drop(&mut self) {
        if let LinkSwitch::View { link, run_loop, .. } = &*self.switch {
            let link = link.clone();
            run_loop.perform(move || {
                link.on_tick_thread().invalidate();
                if let Some(current) = CFRunLoop::current() {
                    current.stop();
                }
            });
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for LinkSwitch {
    #[allow(deprecated)]
    fn drop(&mut self) {
        if let LinkSwitch::Cv { link, .. } = self {
            link.0.stop();
        }
    }
}

impl LinkSwitch {
    /// The window moved to `screen`: CVDisplayLink ticks with its display.
    /// The view's link follows its view by itself.
    #[allow(deprecated)]
    pub fn follow(&self, screen: Option<Retained<NSScreen>>) {
        if let LinkSwitch::Cv { link, .. } = self {
            link.0.set_current_cg_display(display_of(screen));
        }
    }

    /// Tick, or stop ticking. A paused view link resumes on its own thread.
    #[allow(deprecated)]
    pub fn want(&self, on: bool) {
        match self {
            LinkSwitch::View {
                pausing,
                link,
                run_loop,
            } => {
                pausing.wanted.store(on, Ordering::SeqCst);
                if on && pausing.paused.swap(false, Ordering::SeqCst) {
                    let link = link.clone();
                    run_loop.perform(move || link.on_tick_thread().setPaused(false));
                }
            }
            LinkSwitch::Cv { link, .. } => {
                if on {
                    link.0.start();
                } else {
                    link.0.stop();
                }
            }
        }
    }
}

/// The view link's pacing, shared by its target and the render thread.
pub(super) struct Pausing {
    queue: Arc<TickQueue>,
    /// The render loop has something to draw.
    wanted: AtomicBool,
    /// The link paused itself.
    paused: AtomicBool,
}

impl Pausing {
    /// On the tick thread: a tick if one is wanted, else the link pauses
    /// itself. Wanted again in the meantime, it resumes at once: either this
    /// thread or the render thread takes `paused` back, never both.
    fn on_tick(&self, link: &CADisplayLink) {
        if self.wanted.load(Ordering::SeqCst) {
            self.queue.tick();
            return;
        }
        self.paused.store(true, Ordering::SeqCst);
        link.setPaused(true);
        if self.wanted.load(Ordering::SeqCst) && self.paused.swap(false, Ordering::SeqCst) {
            link.setPaused(false);
        }
    }
}

define_class!(
    /// What the view's display link calls on every refresh.
    #[unsafe(super(NSObject))]
    #[thread_kind = AnyThread]
    #[name = "KeepDeckTerminalTickTarget"]
    #[ivars = Arc<Pausing>]
    struct Target;

    unsafe impl NSObjectProtocol for Target {}

    impl Target {
        #[unsafe(method(tick:))]
        fn tick(&self, link: &CADisplayLink) {
            self.ivars().on_tick(link);
        }
    }
);

impl Target {
    fn new(pausing: Arc<Pausing>) -> Retained<Target> {
        let this: Allocated<Target> = Target::alloc();
        let this = this.set_ivars(pausing);
        // SAFETY: NSObject's init.
        unsafe { msg_send![super(this), init] }
    }
}

/// The view's display link, used only on its own thread: there it is added
/// to the run loop, paused, resumed and invalidated; other threads only
/// retain and release it, which any Objective-C object allows from any
/// thread.
#[derive(Clone)]
pub(super) struct OnTickThread(Retained<CADisplayLink>);

impl OnTickThread {
    /// The link, on the tick thread.
    fn into_inner(self) -> Retained<CADisplayLink> {
        self.0
    }

    /// The link, borrowed on the tick thread.
    fn on_tick_thread(&self) -> &CADisplayLink {
        &self.0
    }
}

// SAFETY: see the type's documentation.
unsafe impl Send for OnTickThread {}
// SAFETY: see the type's documentation.
unsafe impl Sync for OnTickThread {}

/// The view link thread's run loop, as other threads reach it: only to
/// perform a block on it and wake it, which CFRunLoop allows from any thread.
pub(super) struct TickRunLoop(CFRetained<CFRunLoop>);

// SAFETY: see the type's documentation.
unsafe impl Send for TickRunLoop {}
// SAFETY: see the type's documentation.
unsafe impl Sync for TickRunLoop {}

impl TickRunLoop {
    /// Run `block` on the tick thread, in any of its modes.
    fn perform(&self, block: impl Fn() + Send + 'static) {
        let block = RcBlock::new(block);
        // SAFETY: a CoreFoundation constant, set before any code runs.
        let common = unsafe { kCFRunLoopCommonModes };
        // SAFETY: CFRunLoopPerformBlock copies the block; any thread may call
        // it and CFRunLoopWakeUp.
        unsafe {
            self.0
                .perform_block(common.map(|mode| &**mode), Some(&block))
        };
        self.0.wake_up();
    }
}

/// A CVDisplayLink, which CoreVideo lets any thread start, stop and point at
/// a display.
pub(super) struct Cv(CFRetained<CVDisplayLink>);

// SAFETY: see the type's documentation.
unsafe impl Send for Cv {}
// SAFETY: see the type's documentation.
unsafe impl Sync for Cv {}

/// CVDisplayLink's output callback, on CoreVideo's thread.
unsafe extern "C-unwind" fn cv_tick(
    _link: NonNull<CVDisplayLink>,
    _now: NonNull<CVTimeStamp>,
    _output: NonNull<CVTimeStamp>,
    _flags: CVOptionFlags,
    _flags_out: NonNull<CVOptionFlags>,
    context: *mut c_void,
) -> CVReturn {
    // SAFETY: the TickQueue `DisplayLink::cv` gave as the context; alive while the
    // link runs.
    let queue = unsafe { &*(context as *const TickQueue) };
    queue.tick();
    kCVReturnSuccess
}

/// The CoreGraphics display of `screen`, or the main display.
fn display_of(screen: Option<Retained<NSScreen>>) -> CGDirectDisplayID {
    screen
        .and_then(|screen| {
            screen
                .deviceDescription()
                .objectForKey(ns_string!("NSScreenNumber"))
        })
        .and_then(|number| number.downcast::<NSNumber>().ok())
        .map_or_else(|| CGMainDisplayID(), |number| number.unsignedIntValue())
}

#[cfg(test)]
mod tests;
