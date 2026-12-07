//! When the stage looks at the coming commit: a main run loop observer just
//! before Core Animation's commit observer (order 2 000 000), so WebKit has
//! applied its layer tree and our layer changes ride the same transaction;
//! and the epochs' timer, which makes sure a turn runs when a wait for the
//! marker ends.
//! Both in the common modes, so live resizes and drags run them too.

use std::cell::RefCell;
use std::rc::Weak;
use std::time::Instant;

use block2::RcBlock;
use keepdeck_fsm::Owed;
use objc2::rc::autoreleasepool;
use objc2_core_foundation::{
    kCFRunLoopCommonModes, CFAbsoluteTimeGetCurrent, CFRetained, CFRunLoop, CFRunLoopActivity,
    CFRunLoopObserver, CFRunLoopTimer,
};

use super::Stage;
use crate::domain::epochs::{Effect, Event};
use crate::infrastructure::timers::Timers;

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
    /// of the stage (a nested run loop) is skipped. None if Core Foundation
    /// makes no observer.
    pub fn start(stage: Weak<RefCell<Stage>>) -> Option<Observer> {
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
        }?;
        CFRunLoop::main()?.add_observer(Some(&observer), common());
        Some(Observer { observer })
    }
}

impl Drop for Observer {
    fn drop(&mut self) {
        self.observer.invalidate();
    }
}

/// The epochs' one timer: the end of a wait for the marker. Its run loop
/// timer only wakes the main run loop when the wait ends, so a pass runs even
/// when nothing else would; the pass then takes the timer's event. Which
/// wait is owed and when it ends is kept by the runtime's rules
/// ([`Timers`]).
pub(super) struct Deadline {
    timer: CFRetained<CFRunLoopTimer>,
    timers: Timers<Event>,
}

/// A date that never comes.
const NEVER: f64 = f64::MAX;

/// Long enough that a timer that fired is next due never — and stays valid
/// to be armed again, as a timer that does not repeat would not.
const ONCE: f64 = 1.0e9;

impl Deadline {
    /// None if Core Foundation makes no timer.
    pub fn new() -> Option<Deadline> {
        let wake = RcBlock::new(|_: *mut CFRunLoopTimer| {});
        // SAFETY: the default allocator; the block does nothing.
        let timer = unsafe { CFRunLoopTimer::with_handler(None, NEVER, ONCE, 0, 0, Some(&wake)) }?;
        CFRunLoop::main()?.add_timer(Some(&timer), common());
        Some(Deadline {
            timer,
            timers: Timers::new(),
        })
    }

    /// The timer the epochs owe now: a wait already owed goes on, a new one
    /// starts now, and one no longer owed is dropped.
    pub fn owe(&mut self, owed: Owed<Effect, Event>) {
        self.timers.owe(owed, Instant::now());
        self.wake_at_next();
    }

    /// The event of a wait that has ended by `now`.
    pub fn due(&mut self, now: Instant) -> Option<Event> {
        let ended = self.timers.due(now);
        self.wake_at_next();
        ended
    }

    /// The run loop woken when the next wait ends, or never.
    fn wake_at_next(&self) {
        let date = self.timers.next().map_or(NEVER, |at| {
            CFAbsoluteTimeGetCurrent() + at.saturating_duration_since(Instant::now()).as_secs_f64()
        });
        self.timer.set_next_fire_date(date);
    }
}

impl Drop for Deadline {
    fn drop(&mut self) {
        self.timer.invalidate();
    }
}

fn common() -> Option<&'static objc2_core_foundation::CFRunLoopMode> {
    // SAFETY: a Core Foundation constant, set before any code runs.
    unsafe { kCFRunLoopCommonModes }
}
