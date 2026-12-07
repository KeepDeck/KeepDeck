//! The display's refresh, as ticks for the render thread: the below host
//! view's CADisplayLink, run on a thread of its own. It follows the window's
//! display and keeps the tightest time. A tick is queued at most once, and
//! the link pauses while the render loop has nothing to draw.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::Arc;
use std::thread::{self, JoinHandle};

use block2::RcBlock;
use objc2::rc::{Allocated, Retained};
use objc2::runtime::NSObject;
use objc2::{define_class, msg_send, sel, AnyThread, DefinedClass};
use objc2_app_kit::NSView;
use objc2_core_foundation::{kCFRunLoopCommonModes, CFRetained, CFRunLoop};
use objc2_foundation::{NSObjectProtocol, NSRunLoop, NSRunLoopCommonModes};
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
    /// The link's own thread.
    thread: Option<JoinHandle<()>>,
}

/// How the render thread starts and stops the ticks.
pub(super) struct LinkSwitch {
    pausing: Arc<Pausing>,
    link: OnTickThread,
    run_loop: TickRunLoop,
}

impl DisplayLink {
    /// `view`'s CADisplayLink, made here on the main thread and run on a
    /// thread of its own, in the common modes, so it ticks through a live
    /// resize too; an error if that thread does not start.
    pub fn new(view: &NSView, queue: Arc<TickQueue>) -> Result<DisplayLink, AttachError> {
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
            .map_err(|_| AttachError::NoThread)?;
        let run_loop = run_loop.recv().map_err(|_| AttachError::NoThread)?;
        Ok(DisplayLink {
            switch: Arc::new(LinkSwitch {
                pausing,
                link: OnTickThread(link),
                run_loop,
            }),
            thread: Some(thread),
        })
    }

    /// The render thread's handle.
    pub fn switch(&self) -> Arc<LinkSwitch> {
        Arc::clone(&self.switch)
    }
}

impl Drop for DisplayLink {
    /// The link is invalidated on its thread, which then ends.
    fn drop(&mut self) {
        let link = self.switch.link.clone();
        self.switch.run_loop.perform(move || {
            link.on_tick_thread().invalidate();
            if let Some(current) = CFRunLoop::current() {
                current.stop();
            }
        });
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl LinkSwitch {
    /// Tick, or stop ticking. A paused link resumes on its own thread.
    pub fn want(&self, on: bool) {
        self.pausing.wanted.store(on, Ordering::SeqCst);
        if on && self.pausing.paused.swap(false, Ordering::SeqCst) {
            let link = self.link.clone();
            self.run_loop
                .perform(move || link.on_tick_thread().setPaused(false));
        }
    }
}

/// The link's pacing, shared by its target and the render thread.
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

/// The link thread's run loop, as other threads reach it: only to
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

#[cfg(test)]
mod tests;
