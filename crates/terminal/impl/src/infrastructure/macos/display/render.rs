//! The render thread: one per display. It runs the render loop on what it
//! is sent and carries out what the loop asks — ticks started or stopped, the
//! main thread woken after a rebuild, facts reported (a lost device as the
//! port's own code). It has no run loop, so
//! each input is handled inside an autorelease pool and an explicit Core
//! Animation transaction: without them its layers and drawables would never
//! be let go.
//!
//! It is started before the display changes anything, and waits for the
//! loop it runs: a display that cannot start it fails to attach and leaves
//! the window as it was.

use std::io;
use std::panic::{self, AssertUnwindSafe};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread::{self, JoinHandle};

use objc2::rc::autoreleasepool;
use objc2_quartz_core::CATransaction;

use super::display_link::{LinkSwitch, TickQueue};
use super::{wake_main, Fact, Facts};
use crate::domain::display::DisplayFact;
use crate::infrastructure::paint::GpuFault;
use crate::infrastructure::render_loop::{GpuFact, Input, Output, RenderLoop};

/// The render thread, started and waiting for what it runs; dropped before
/// [`Started::run`], it ends.
pub(super) struct Started {
    hand: Sender<Running>,
    thread: JoinHandle<()>,
}

/// What the render thread runs: the loop on `inputs`, its ticks from `queue`,
/// started and stopped through `switch`, its facts to `facts`.
pub(super) struct Running {
    pub render: RenderLoop,
    pub inputs: Receiver<Input>,
    pub queue: Arc<TickQueue>,
    pub switch: Arc<LinkSwitch>,
    pub facts: Facts,
}

/// A render thread, waiting.
pub(super) fn start() -> io::Result<Started> {
    let (hand, taken) = mpsc::channel::<Running>();
    let thread = thread::Builder::new()
        .name("keepdeck-terminal-render".into())
        .spawn(move || {
            if let Ok(running) = taken.recv() {
                running.run();
            }
        })?;
    Ok(Started { hand, thread })
}

impl Started {
    /// The thread runs `running` until it is told to stop.
    pub fn run(self, running: Running) -> JoinHandle<()> {
        let _ = self.hand.send(running);
        self.thread
    }
}

impl Running {
    fn run(self) {
        let Running {
            mut render,
            inputs,
            queue,
            switch,
            facts,
        } = self;
        reporting_a_panic(&facts, || {
            while let Ok(input) = inputs.recv() {
                let stop = matches!(input, Input::Stop);
                let input = match input {
                    Input::Tick(_) => Input::Tick(queue.taken()),
                    input => input,
                };
                for output in committed(|| render.handle(input)) {
                    match output {
                        Output::Ticks(on) => switch.want(on),
                        Output::NewPainter => wake_main(),
                        Output::Fact(fact) => facts(reported(fact)),
                    }
                }
                if stop {
                    break;
                }
            }
        });
        switch.want(false);
        committed(|| drop(render));
    }
}

/// What the loop tells of the GPU, as the display reports it: a lost device
/// as the port's own code, the rest in wgpu's detail.
fn reported(fact: GpuFact) -> Fact {
    match fact {
        GpuFact::Fault(GpuFault::Lost(_)) => Fact::Display(DisplayFact::DeviceLost),
        fact => Fact::Gpu(fact),
    }
}

/// `work`, and [`Fact::RenderStopped`] reported if it panicked: no pane is
/// drawn any more, and the glue knows why.
fn reporting_a_panic(facts: &Facts, work: impl FnOnce()) {
    if panic::catch_unwind(AssertUnwindSafe(work)).is_err() {
        facts(Fact::RenderStopped);
    }
}

/// `work` inside an autorelease pool and a Core Animation transaction of its
/// own, committed after it.
fn committed<R>(work: impl FnOnce() -> R) -> R {
    autoreleasepool(|_| {
        CATransaction::begin();
        let done = work();
        CATransaction::commit();
        done
    })
}

#[cfg(test)]
mod tests;
