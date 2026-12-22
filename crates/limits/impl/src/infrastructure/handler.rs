//! The peaks' handler: the only one that touches the world for the machine.
//! The file is read and written through [`PeakStore`] as blocking work under
//! supervision; the machine asks for one at a time.

use std::sync::Arc;
use std::time::Duration;

use keepdeck_fsm_runtime::request::PendingReplies;
use keepdeck_fsm_runtime::{supervised, within, Effects, Events};

use super::LOG;
use crate::domain::peaks::{Ask, Effect, Event, Save};
use crate::domain::port::PeakStore;

/// How long the file's read may take before it counts as failed: whoever
/// hands readings in waits for it.
const LOAD_LIMIT: Duration = Duration::from_secs(5);

pub struct Handler {
    store: Arc<dyn PeakStore>,
    replies: PendingReplies<Ask, ()>,
}

impl Handler {
    pub fn new(store: Arc<dyn PeakStore>, replies: PendingReplies<Ask, ()>) -> Handler {
        Handler { store, replies }
    }
}

impl Effects<Effect, Event> for Handler {
    fn run(&mut self, effect: Effect, events: &Events<Event>) {
        let store = Arc::clone(&self.store);
        match effect {
            Effect::Load { attempt } => events.spawn(async move {
                let read = within(LOAD_LIMIT, supervised(move || store.load().map_err(|error| error.why))).await;
                let contents = read
                    .inspect_err(|why| log::warn!(target: LOG, "the peaks were not read, so they are only added to: {why}"))
                    .ok();
                Some(Event::Loaded { attempt, contents })
            }),
            Effect::Write { attempt, write } => events.spawn(async move {
                let written = supervised(move || {
                    match &write {
                        Save::Append(lines) => store.append(lines),
                        Save::Rewrite(contents) => store.rewrite(contents),
                    }
                    .map_err(|error| error.why)
                });
                let landed = written.await.inspect_err(|why| log::warn!(target: LOG, "the peaks were not written: {why}")).is_ok();
                Some(Event::Written { attempt, landed })
            }),
            Effect::Taken(ask) => {
                self.replies.complete(ask, ());
            }
        }
    }
}
