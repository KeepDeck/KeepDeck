//! The arrangement's handler: the only one that touches the world for its
//! machine. Every call to the shapes' store runs as blocking work under
//! supervision, bounded in time, and its outcome — a panic or the limit
//! included — comes back to the machine as an event, because the framework
//! recovers nothing. Answers go to whoever awaits them.

use std::sync::Arc;
use std::time::Duration;

use tokio::sync::Mutex;

use keepdeck_fsm_runtime::request::PendingReplies;
use keepdeck_fsm_runtime::{supervised, within, Effects, Events};

use crate::domain::machine::store::{NotWritten, Read, ShapeStore};
use crate::domain::machine::{Arrival, AskId, Effect, Event, Outcome, SaveFault};

use super::LOG;

/// How long a read, a move aside or a write may take before its outcome is
/// counted as not had. The work itself is not stopped — blocking work
/// cannot be — and what it still does lands under the store's lock like
/// any call: a write so counted is tried again, and the store takes no
/// revision older than one it wrote.
pub(super) const STEP_LIMIT: Duration = Duration::from_secs(30);

pub(super) struct Handler {
    store: Arc<dyn ShapeStore>,
    /// A timed-out physical read owns this guard until the OS call returns.
    reading: Arc<Mutex<()>>,
    answers: PendingReplies<AskId, Outcome>,
    arrivals: PendingReplies<AskId, Arrival>,
}

impl Handler {
    pub(super) fn new(
        store: Arc<dyn ShapeStore>,
        answers: PendingReplies<AskId, Outcome>,
        arrivals: PendingReplies<AskId, Arrival>,
    ) -> Handler {
        Handler {
            store,
            reading: Arc::default(),
            answers,
            arrivals,
        }
    }

    /// `call` on the store, off the machine's task, within [`STEP_LIMIT`]:
    /// its event, made by `event` from what it answered or why it has no
    /// answer.
    fn spawn<T: Send + 'static>(
        &self,
        events: &Events<Event>,
        call: impl FnOnce(&dyn ShapeStore) -> T + Send + 'static,
        event: impl FnOnce(Result<T, String>) -> Event + Send + 'static,
    ) {
        let store = Arc::clone(&self.store);
        events.spawn(async move {
            let work = supervised(move || Ok(call(store.as_ref())));
            Some(event(within(STEP_LIMIT, work).await))
        });
    }
}

impl Effects<Effect, Event> for Handler {
    fn run(&mut self, effect: Effect, events: &Events<Event>) {
        match effect {
            // A caller that stopped waiting is no one to tell.
            Effect::Answer { ask, outcome } => {
                self.answers.complete(ask, outcome);
            }
            Effect::Arrival { ask, arrival } => {
                self.arrivals.complete(ask, arrival);
            }
            Effect::Load { attempt } => {
                let Ok(guard) = self.reading.clone().try_lock_owned() else {
                    events.send(Event::Loaded { attempt, read: Read::Failed });
                    return;
                };
                self.spawn(
                    events,
                    move |store| {
                        let _guard = guard;
                        store.load()
                    },
                    move |read| Event::Loaded {
                        attempt,
                        read: read.unwrap_or_else(|detail| {
                            log::warn!(target: LOG, "the shapes' file gave no answer: {detail}");
                            Read::Failed
                        }),
                    },
                );
            }
            Effect::Quarantine => self.spawn(
                events,
                |store| store.quarantine(),
                |aside| {
                    let ok = aside.unwrap_or_else(|detail| {
                        log::warn!(target: LOG, "moving the shapes' file aside gave no answer: {detail}");
                        false
                    });
                    Event::Quarantined { ok }
                },
            ),
            Effect::Save { rev, attempt, doc } => self.spawn(
                events,
                move |store| store.save(rev, &doc),
                move |saved| match saved {
                    Ok(Ok(())) => Event::Saved { rev, attempt },
                    Ok(Err(NotWritten)) => {
                        log::warn!(target: LOG, "the shapes' revision {rev} was not written");
                        Event::SaveFailed {
                            rev,
                            attempt,
                            fault: SaveFault::Failed,
                        }
                    }
                    Err(detail) => {
                        log::warn!(target: LOG, "the write of the shapes' revision {rev} gave no answer: {detail}");
                        Event::SaveFailed {
                            rev,
                            attempt,
                            fault: SaveFault::Unknown,
                        }
                    }
                },
            ),
        }
    }
}
