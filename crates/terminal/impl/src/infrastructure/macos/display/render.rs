//! The render thread: one per display. It runs the render loop on what it
//! is sent and carries out what the loop asks — ticks started or stopped, the
//! main thread woken after a rebuild, facts reported. It has no run loop, so
//! each input is handled inside an autorelease pool and an explicit Core
//! Animation transaction: without them its layers and drawables would never
//! be let go.

use std::sync::mpsc::Receiver;
use std::sync::Arc;
use std::thread::{self, JoinHandle};

use objc2::rc::autoreleasepool;
use objc2_core_foundation::CFRunLoop;
use objc2_quartz_core::CATransaction;

use super::ticker::{Beat, Ticks};
use super::{Fact, Facts};
use crate::infrastructure::render_loop::{Input, Output, RenderLoop};

/// The render thread, running `render` on `inputs` until it is told to stop.
pub(super) fn spawn(
    mut render: RenderLoop,
    inputs: Receiver<Input>,
    beat: Arc<Beat>,
    ticks: Arc<Ticks>,
    facts: Facts,
) -> JoinHandle<()> {
    thread::Builder::new()
        .name("keepdeck-terminal-render".into())
        .spawn(move || {
            while let Ok(input) = inputs.recv() {
                let stop = matches!(input, Input::Stop);
                if matches!(input, Input::Tick) {
                    beat.taken();
                }
                for output in committed(|| render.handle(input)) {
                    match output {
                        Output::Ticks(on) => ticks.want(on),
                        Output::NewPainter => {
                            if let Some(main) = CFRunLoop::main() {
                                main.wake_up();
                            }
                        }
                        Output::Fact(fact) => facts(Fact::Gpu(fact)),
                    }
                }
                if stop {
                    break;
                }
            }
            ticks.want(false);
            committed(|| drop(render));
        })
        .expect("the render thread starts")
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
