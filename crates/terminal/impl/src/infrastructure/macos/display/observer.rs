//! When the stage looks at the coming commit: a main run loop observer just
//! before Core Animation's commit observer (order 2 000 000), so WebKit has
//! applied its layer tree and our layer changes ride the same transaction;
//! and a timer that makes sure a turn runs when a waiting layout gives up.
//! Both in the common modes, so live resizes and drags run them too.

use std::cell::RefCell;
use std::rc::Weak;
use std::time::Instant;

use block2::RcBlock;
use objc2::rc::autoreleasepool;
use objc2_core_foundation::{
    kCFRunLoopCommonModes, CFAbsoluteTimeGetCurrent, CFRetained, CFRunLoop, CFRunLoopActivity,
    CFRunLoopObserver, CFRunLoopTimer,
};

use super::Stage;

/// Just before Core Animation's commit, after everything else.
const ORDER: isize = 1_999_000;

/// The observer that runs the stage's pass before every commit; dropping it
/// stops it.
pub(super) struct Observer {
    observer: CFRetained<CFRunLoopObserver>,
}

impl Observer {
    /// Runs `stage`'s pass before every commit of the main run loop, for as
    /// long as the stage lives. A pass in a turn that runs inside a borrow
    /// of the stage (a nested run loop) is skipped.
    pub fn start(stage: Weak<RefCell<Stage>>) -> Observer {
        let pass = RcBlock::new(move |_: *mut CFRunLoopObserver, _: CFRunLoopActivity| {
            let Some(stage) = stage.upgrade() else {
                return;
            };
            autoreleasepool(|_| {
                if let Ok(mut stage) = stage.try_borrow_mut() {
                    stage.pass(Instant::now());
                }
            });
        });
        let activities = CFRunLoopActivity::BeforeWaiting | CFRunLoopActivity::Exit;
        // SAFETY: the default allocator; the block takes what the observer
        // hands it and keeps only a weak stage.
        let observer = unsafe {
            CFRunLoopObserver::with_handler(None, activities.0, true, ORDER, Some(&pass))
        }
        .expect("a run loop observer");
        main_loop().add_observer(Some(&observer), common());
        Observer { observer }
    }
}

impl Drop for Observer {
    fn drop(&mut self) {
        self.observer.invalidate();
    }
}

/// A timer that wakes the main run loop at a deadline, so the pass after it
/// runs even when nothing else would; it does nothing itself.
pub(super) struct Deadline {
    timer: CFRetained<CFRunLoopTimer>,
}

/// A date that never comes.
const NEVER: f64 = f64::MAX;

/// Long enough that a timer that fired is next due never — and stays valid
/// to be armed again, as a timer that does not repeat would not.
const ONCE: f64 = 1.0e9;

impl Deadline {
    pub fn new() -> Deadline {
        let wake = RcBlock::new(|_: *mut CFRunLoopTimer| {});
        // SAFETY: the default allocator; the block does nothing.
        let timer = unsafe { CFRunLoopTimer::with_handler(None, NEVER, ONCE, 0, 0, Some(&wake)) }
            .expect("a run loop timer");
        main_loop().add_timer(Some(&timer), common());
        Deadline { timer }
    }

    /// Wake the main run loop at `at`; never, if None.
    pub fn arm(&self, at: Option<Instant>) {
        let fire = at.map_or(NEVER, |at| {
            CFAbsoluteTimeGetCurrent() + at.saturating_duration_since(Instant::now()).as_secs_f64()
        });
        self.timer.set_next_fire_date(fire);
    }
}

impl Drop for Deadline {
    fn drop(&mut self) {
        self.timer.invalidate();
    }
}

fn main_loop() -> CFRetained<CFRunLoop> {
    CFRunLoop::main().expect("the main run loop")
}

fn common() -> Option<&'static objc2_core_foundation::CFRunLoopMode> {
    // SAFETY: a Core Foundation constant, set before any code runs.
    unsafe { kCFRunLoopCommonModes }
}
