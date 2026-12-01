//! A board's handler: the only one that touches the world for its machine.
//! Every call to the store runs as blocking work under supervision, bounded
//! in time, and its outcome — a panic or the limit included — comes back to
//! the machine as the event of its own attempt, because the framework
//! recovers nothing. Replies and command answers go to whoever awaits them.

use std::sync::Arc;
use std::time::Duration;

use keepdeck_fsm_runtime::{supervised, Effects, Events};

use super::{PendingCommands, PendingReplies};
use crate::domain::machine::{BoardStore, BoardWrite, DropFault, Effect, Event, LoadFault, Read, ReadFailure, WriteOutcome};

/// How long a read or a write may take before its outcome is counted as not
/// had. The work itself is not stopped — blocking work cannot be — and what
/// it still does lands under the store's lock like any call: a write so
/// counted is not known, and is sent again or read back; a read is read
/// again. A delete has no limit: its refusal tells the lifecycle the rows
/// stay, which a delete still running could make untrue.
const STEP_LIMIT: Duration = Duration::from_secs(30);

pub struct Handler {
    ws: String,
    store: Arc<dyn BoardStore>,
    replies: PendingReplies,
    commands: PendingCommands,
}

impl Handler {
    pub fn new(ws: impl Into<String>, store: Arc<dyn BoardStore>, replies: PendingReplies, commands: PendingCommands) -> Handler {
        Handler { ws: ws.into(), store, replies, commands }
    }

    /// `call` on the store, off the machine's task, within `limit` if it has
    /// one: its event, made by `event` from what it answered or why it has
    /// no answer.
    fn spawn<T: Send + 'static>(
        &self,
        events: &Events<Event>,
        limit: Option<Duration>,
        call: impl FnOnce(&dyn BoardStore, &str) -> T + Send + 'static,
        event: impl FnOnce(Result<T, String>) -> Event + Send + 'static,
    ) {
        let (store, ws) = (Arc::clone(&self.store), self.ws.clone());
        events.spawn(async move { Some(event(bounded(limit, move || call(store.as_ref(), &ws)).await)) });
    }
}

/// `work` under supervision, or why it has no answer: a panic, or `limit`.
async fn bounded<T: Send + 'static>(limit: Option<Duration>, work: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
    let work = supervised(move || Ok(work()));
    match limit {
        None => work.await,
        Some(limit) => tokio::time::timeout(limit, work).await.unwrap_or_else(|_| Err(format!("not done within {} s", limit.as_secs()))),
    }
}

/// A read that gave no answer, as the machine reads it; why, for the log.
fn no_answer(detail: String) -> Read {
    log::warn!("tasks: a board's read gave no answer: {detail}");
    Read::Unreadable(LoadFault::Failed { cause: ReadFailure::NoAnswer })
}

impl Effects<Effect, Event> for Handler {
    fn run(&mut self, effect: Effect, events: &Events<Event>) {
        match effect {
            // A caller that stopped waiting is no one to tell.
            Effect::Reply { ask, answer } => {
                self.replies.complete(ask, answer);
            }
            Effect::AnswerCommand { command, outcome } => {
                self.commands.complete(command, outcome);
            }
            Effect::Load { generation, attempt } => self.spawn(
                events,
                Some(STEP_LIMIT),
                move |store, ws| store.load(ws, generation),
                move |read| Event::Loaded { generation, attempt, read: read.unwrap_or_else(no_answer) },
            ),
            Effect::Reread { generation, attempt } => self.spawn(
                events,
                Some(STEP_LIMIT),
                move |store, ws| store.load(ws, generation),
                move |read| Event::Reread { generation, attempt, read: read.unwrap_or_else(no_answer) },
            ),
            Effect::Write { id, attempt, generation, board, expected_rev, change } => {
                let write = BoardWrite { id: id.clone(), generation, board, expected_rev, change };
                self.spawn(
                    events,
                    Some(STEP_LIMIT),
                    move |store, ws| store.write(ws, &write),
                    // No answer is not "not written": it may have landed.
                    move |outcome| {
                        let outcome = outcome.unwrap_or_else(|detail| {
                            log::warn!("tasks: the outcome of write {id} is not known: {detail}");
                            WriteOutcome::Unknown
                        });
                        Event::Wrote { id, attempt, generation, outcome }
                    },
                );
            }
            Effect::Drop { generation, attempt } => self.spawn(
                events,
                None,
                move |store, ws| store.delete(ws, generation),
                move |result| {
                    let result = result.unwrap_or_else(|detail| {
                        log::warn!("tasks: a board's delete gave no answer: {detail}");
                        Err(DropFault::Failed)
                    });
                    Event::Dropped { generation, attempt, result }
                },
            ),
            Effect::CheckOut { attempt, .. } => file(events, Arc::clone(&self.store), move |generation| Event::CheckedOut { attempt, generation }),
            Effect::Release { attempt, .. } => file(events, Arc::clone(&self.store), move |generation| Event::Released { attempt, generation }),
        }
    }
}

/// The generation of the store's file, read under its lock: unbounded,
/// since a board waits on it to end, and it cannot fail but by a panic — said
/// in the log, as nothing else can be done with it.
fn file(events: &Events<Event>, store: Arc<dyn BoardStore>, event: impl FnOnce(u64) -> Event + Send + 'static) {
    events.spawn(async move {
        match supervised(move || Ok(store.generation())).await {
            Ok(generation) => Some(event(generation)),
            Err(detail) => {
                log::error!("tasks: the store's file could not be read under its lock: {detail}; the board waits");
                None
            }
        }
    });
}
