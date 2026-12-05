//! The display's refresh, as ticks for the render thread. From macOS 14 the
//! host view's CADisplayLink, run on a thread of its own: it follows the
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

use crate::infrastructure::render_loop::Input;

/// Which display link ticks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    /// The host view's CADisplayLink.
    View,
    /// CVDisplayLink.
    Cv,
}

/// The view's display link where the system has it (`view_link`: macOS 14
/// and later), CVDisplayLink before.
pub(super) fn kind(view_link: bool) -> Kind {
    if view_link {
        Kind::View
    } else {
        Kind::Cv
    }
}

/// What a display link shares with the render thread: where ticks go, and
/// whether one is already queued — a tick the render thread has not taken
/// yet is not queued again.
pub(super) struct Beat {
    input: Sender<Input>,
    queued: AtomicBool,
}

impl Beat {
    pub fn new(input: Sender<Input>) -> Beat {
        Beat {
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
pub(super) struct Ticker {
    ticks: Arc<Ticks>,
    /// The view link's own thread.
    thread: Option<JoinHandle<()>>,
}

/// How the render thread starts and stops the ticks.
pub(super) enum Ticks {
    View {
        pace: Arc<Pace>,
        link: OnTickThread<Retained<CADisplayLink>>,
        run_loop: TickRunLoop,
    },
    Cv {
        /// Before the beat: the link is released before its callback's
        /// context.
        link: Cv,
        /// The callback's context, held for as long as the link.
        _beat: Arc<Beat>,
    },
}

impl Ticker {
    /// The ticks of `view`'s display, from the display link the system has.
    pub fn new(view: &NSView, beat: Arc<Beat>) -> Option<Ticker> {
        match kind(objc2::available!(macos = 14.0)) {
            Kind::View => Some(Ticker::view(view, beat)),
            Kind::Cv => Ticker::cv(display_of(view.window()?.screen()), beat),
        }
    }

    /// `view`'s CADisplayLink, made here on the main thread and run on a
    /// thread of its own, in the common modes, so it ticks through a live
    /// resize too.
    fn view(view: &NSView, beat: Arc<Beat>) -> Ticker {
        let pace = Arc::new(Pace {
            beat,
            wanted: AtomicBool::new(false),
            paused: AtomicBool::new(false),
        });
        let target = Target::new(Arc::clone(&pace));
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
                let current = CFRunLoop::current().expect("a thread has a run loop");
                let _ = started.send(TickRunLoop(current));
                // Until the link is invalidated and the run loop stopped.
                CFRunLoop::run();
            })
            .expect("the tick thread starts");
        let run_loop = run_loop
            .recv()
            .expect("the tick thread reports its run loop");
        Ticker {
            ticks: Arc::new(Ticks::View {
                pace,
                link: OnTickThread(link),
                run_loop,
            }),
            thread: Some(thread),
        }
    }

    /// CVDisplayLink on `display`, ticking on CoreVideo's own thread; None if
    /// CoreVideo makes none.
    #[allow(deprecated)]
    pub fn cv(display: CGDirectDisplayID, beat: Arc<Beat>) -> Option<Ticker> {
        let mut raw: *mut CVDisplayLink = std::ptr::null_mut();
        // SAFETY: `raw` is a valid out-pointer.
        let created =
            unsafe { CVDisplayLink::create_with_cg_display(display, NonNull::from(&mut raw)) };
        if created != kCVReturnSuccess {
            return None;
        }
        // SAFETY: CoreVideo created it, +1, and it is handed to CFRetained.
        let link = unsafe { CFRetained::from_raw(NonNull::new(raw)?) };
        // SAFETY: `cv_tick` reads its context as the Beat, which the Ticks
        // keep alive until after the link is stopped and released.
        unsafe { link.set_output_callback(Some(cv_tick), Arc::as_ptr(&beat) as *mut c_void) };
        Some(Ticker {
            ticks: Arc::new(Ticks::Cv {
                link: Cv(link),
                _beat: beat,
            }),
            thread: None,
        })
    }

    /// The render thread's handle.
    pub fn ticks(&self) -> Arc<Ticks> {
        Arc::clone(&self.ticks)
    }

    /// The window moved to `screen`: CVDisplayLink ticks with its display.
    /// The view's link follows its view by itself.
    #[allow(deprecated)]
    pub fn follow(&self, screen: Option<Retained<NSScreen>>) {
        if let Ticks::Cv { link, .. } = &*self.ticks {
            link.0.set_current_cg_display(display_of(screen));
        }
    }
}

impl Drop for Ticker {
    /// The view link is invalidated on its thread, which then ends.
    /// CVDisplayLink stops when the render thread lets its ticks go too.
    fn drop(&mut self) {
        if let Ticks::View { link, run_loop, .. } = &*self.ticks {
            let link = link.clone();
            run_loop.perform(move || {
                link.0.invalidate();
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

impl Drop for Ticks {
    #[allow(deprecated)]
    fn drop(&mut self) {
        if let Ticks::Cv { link, .. } = self {
            link.0.stop();
        }
    }
}

impl Ticks {
    /// Tick, or stop ticking. A paused view link resumes on its own thread.
    #[allow(deprecated)]
    pub fn want(&self, on: bool) {
        match self {
            Ticks::View {
                pace,
                link,
                run_loop,
            } => {
                pace.wanted.store(on, Ordering::SeqCst);
                if on && pace.paused.swap(false, Ordering::SeqCst) {
                    let link = link.clone();
                    run_loop.perform(move || link.0.setPaused(false));
                }
            }
            Ticks::Cv { link, .. } => {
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
pub(super) struct Pace {
    beat: Arc<Beat>,
    /// The render loop has something to draw.
    wanted: AtomicBool,
    /// The link paused itself.
    paused: AtomicBool,
}

impl Pace {
    /// On the tick thread: a tick if one is wanted, else the link pauses
    /// itself. Wanted again in the meantime, it resumes at once: either this
    /// thread or the render thread takes `paused` back, never both.
    fn on_tick(&self, link: &CADisplayLink) {
        if self.wanted.load(Ordering::SeqCst) {
            self.beat.tick();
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
    #[ivars = Arc<Pace>]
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
    fn new(pace: Arc<Pace>) -> Retained<Target> {
        let this: Allocated<Target> = Target::alloc();
        let this = this.set_ivars(pace);
        // SAFETY: NSObject's init.
        unsafe { msg_send![super(this), init] }
    }
}

/// A value used only on the view link's thread: there it is added to the run
/// loop, paused, resumed and invalidated; other threads only retain and
/// release it, which any Objective-C object allows from any thread.
pub(super) struct OnTickThread<T>(T);

impl<T> OnTickThread<T> {
    /// The value, on the tick thread.
    fn into_inner(self) -> T {
        self.0
    }
}

impl<T: Clone> Clone for OnTickThread<T> {
    fn clone(&self) -> Self {
        OnTickThread(self.0.clone())
    }
}

// SAFETY: see the type's documentation.
unsafe impl<T> Send for OnTickThread<T> {}
// SAFETY: see the type's documentation.
unsafe impl<T> Sync for OnTickThread<T> {}

/// The view link thread's run loop, as other threads reach it: only to
/// perform a block on it and wake it, which CFRunLoop allows from any thread.
pub(super) struct TickRunLoop(CFRetained<CFRunLoop>);

// SAFETY: see the type's documentation.
unsafe impl Send for TickRunLoop {}
// SAFETY: see the type's documentation.
unsafe impl Sync for TickRunLoop {}

impl TickRunLoop {
    /// Run `block` on the tick thread, in any of its modes.
    fn perform(&self, block: impl Fn() + 'static) {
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
    // SAFETY: the Beat `Ticker::cv` gave as the context; alive while the
    // link runs.
    let beat = unsafe { &*(context as *const Beat) };
    beat.tick();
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
