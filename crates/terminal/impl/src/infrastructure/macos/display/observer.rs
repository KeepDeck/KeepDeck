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
use keepdeck_fsm::{Owed, Work};
use objc2::rc::autoreleasepool;
use objc2_core_foundation::{
    kCFRunLoopCommonModes, CFAbsoluteTimeGetCurrent, CFRetained, CFRunLoop, CFRunLoopActivity,
    CFRunLoopObserver, CFRunLoopTimer,
};

use super::Stage;
use crate::domain::epochs::{Effect, Event};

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

/// The epochs' one timer: the end of a wait for the marker. Its run loop
/// timer only wakes the main run loop when the wait ends, so a pass runs even
/// when nothing else would; the pass then takes the timer's event.
pub(super) struct Deadline {
    timer: CFRetained<CFRunLoopTimer>,
    /// When the wait the epochs owe ends, and the event that says so.
    armed: Option<(Instant, Event)>,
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
        Deadline { timer, armed: None }
    }

    /// The timer the epochs owe now, as the framework runs a machine's work:
    /// a wait already armed for the same event goes on, a new one starts now,
    /// and one no longer owed is dropped. The epochs owe nothing but timers.
    pub fn owe(&mut self, owed: Owed<Effect, Event>) {
        let wanted = owed.into_iter().find_map(|work| match work {
            Work::After(delay, event) => Some((delay, event)),
            Work::Run(_) => None,
        });
        match wanted {
            Some((_, event))
                if self
                    .armed
                    .as_ref()
                    .is_some_and(|(_, armed)| *armed == event) => {}
            Some((delay, event)) => {
                self.timer
                    .set_next_fire_date(CFAbsoluteTimeGetCurrent() + delay.as_secs_f64());
                self.armed = Some((Instant::now() + delay, event));
            }
            None => {
                self.timer.set_next_fire_date(NEVER);
                self.armed = None;
            }
        }
    }

    /// The event of a wait that has ended by `now`.
    pub fn due(&mut self, now: Instant) -> Option<Event> {
        if !self.armed.as_ref().is_some_and(|(at, _)| now >= *at) {
            return None;
        }
        self.timer.set_next_fire_date(NEVER);
        self.armed.take().map(|(_, event)| event)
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
