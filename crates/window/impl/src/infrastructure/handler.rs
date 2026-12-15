//! The window's handler: the only one that touches the world for its
//! machine. The window is built and turned to full screen through
//! [`WindowControl`], which never blocks; the frame is read and saved
//! through [`FrameStore`] as blocking work under supervision, the read
//! within [`LOAD_LIMIT`].

use std::sync::Arc;
use std::time::Duration;

use keepdeck_fsm_runtime::{supervised, within, Effects, Events, Latest};

use super::LOG;
use crate::domain::machine::{Effect, Event};
use crate::domain::port::{FrameStore, WindowControl};

/// How long the frame's read may take before it is counted as not had. No
/// window is built until it answers, so a read that hangs would leave the
/// app with none: past the limit the window is built at its default, and
/// the read's late answer meets a machine past its read and changes
/// nothing. A save has no limit: its answer goes nowhere, and a write that
/// hangs cannot be stopped, so a limit would free nothing.
pub const LOAD_LIMIT: Duration = Duration::from_secs(5);

pub struct Handler {
    control: Arc<dyn WindowControl>,
    store: Arc<dyn FrameStore>,
    /// The frame's saves, latest-asked-last: unordered, a frame saved
    /// earlier could land after a later one and be the one kept.
    saves: Arc<Latest>,
}

impl Handler {
    pub fn new(control: Arc<dyn WindowControl>, store: Arc<dyn FrameStore>) -> Handler {
        Handler {
            control,
            store,
            saves: Arc::default(),
        }
    }
}

impl Effects<Effect, Event> for Handler {
    fn run(&mut self, effect: Effect, events: &Events<Event>) {
        match effect {
            // A read that broke or ran past its limit is no frame kept: the
            // machine builds the window at its default rather than wait for
            // ever.
            Effect::Load => {
                let store = Arc::clone(&self.store);
                events.spawn(async move {
                    let frame = within(LOAD_LIMIT, supervised(move || Ok(store.load()))).await;
                    Some(Event::Loaded(frame.unwrap_or_else(|none| {
                        log::warn!(target: LOG, "the frame's read gave no answer, so none is taken as kept: {none}");
                        None
                    })))
                });
            }
            Effect::Build(frame) => self.control.build(frame),
            Effect::EnterFullscreen => self.control.enter_fullscreen(),
            // A frame that did not land costs only the next launch its
            // place: the machine has nothing to decide by it.
            Effect::Save(frame) => {
                let (store, saves, asked) = (
                    Arc::clone(&self.store),
                    Arc::clone(&self.saves),
                    self.saves.ask(),
                );
                events.spawn(async move {
                    let saved = supervised(move || {
                        let mut saved = Ok(());
                        saves.run(asked, || saved = store.save(&frame));
                        Ok(saved)
                    });
                    match saved.await {
                        Ok(Ok(())) => {}
                        Ok(Err(not_saved)) => {
                            log::warn!(target: LOG, "the frame was not saved: {not_saved:?}");
                        }
                        Err(none) => {
                            log::warn!(target: LOG, "the frame's save gave no answer: {none}");
                        }
                    }
                    None
                });
            }
        }
    }
}
