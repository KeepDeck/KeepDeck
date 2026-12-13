//! The window's handler: the only one that touches the world for its
//! machine. The window is built and turned to full screen through
//! [`WindowControl`], which never blocks; the frame is read and saved
//! through [`FrameStore`] as blocking work under supervision.

use std::sync::Arc;

use keepdeck_fsm_runtime::{supervised, Effects, Events, Latest};

use super::LOG;
use crate::domain::machine::{Effect, Event};
use crate::domain::port::{FrameStore, WindowControl};

pub struct Handler {
    control: Arc<dyn WindowControl>,
    store: Arc<dyn FrameStore>,
    /// The frame's saves, latest-asked-last: unordered, a frame saved
    /// earlier could land after a later one and be the one kept.
    saves: Arc<Latest>,
    /// The saves asked for so far — each one's number in [`Latest`].
    saves_asked: u64,
}

impl Handler {
    pub fn new(control: Arc<dyn WindowControl>, store: Arc<dyn FrameStore>) -> Handler {
        Handler {
            control,
            store,
            saves: Arc::default(),
            saves_asked: 0,
        }
    }
}

impl Effects<Effect, Event> for Handler {
    fn run(&mut self, effect: Effect, events: &Events<Event>) {
        match effect {
            // A read that broke is no frame kept: the machine builds the
            // window at its default rather than wait for ever.
            Effect::Load => {
                let store = Arc::clone(&self.store);
                events.spawn(async move {
                    let frame = supervised(move || Ok(store.load())).await;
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
                self.saves_asked += 1;
                let (store, saves, asked) = (
                    Arc::clone(&self.store),
                    Arc::clone(&self.saves),
                    self.saves_asked,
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
