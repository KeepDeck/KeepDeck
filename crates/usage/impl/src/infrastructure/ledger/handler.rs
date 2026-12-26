//! The ledger's handler: the only one that touches the world for its
//! machine. The store has one connection, and what is done on it is blocking
//! work under supervision, one piece at a time: a load asked for after a
//! write that was given up on waits behind it.

#[cfg(test)]
mod tests;

use std::future::Future;
use std::path::PathBuf;
use std::pin::pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use keepdeck_fsm_runtime::request::PendingReplies;
use keepdeck_fsm_runtime::{supervised, Effects, Events};
use keepdeck_sqlite::{Error, Result};

use super::store::Store;
use super::{schema, trouble, LOG};
use crate::domain::catalogue;
use crate::domain::ledger::repairs::Answer;
use crate::domain::ledger::{Ask, CopyFor, Effect, Event, NoBackup, Trouble, TroubleCode};
use crate::domain::port::SessionFiles;
use crate::infrastructure::now;

/// How long preparing or loading may go unmentioned. A large store may take
/// longer, so it is waited for all the same.
const NOTICED: Duration = Duration::from_secs(60);

pub struct Handler {
    held: Arc<Mutex<Held>>,
    files: Arc<dyn SessionFiles>,
    replies: PendingReplies<Ask, Answer>,
}

/// The store's one connection.
struct Held {
    path: PathBuf,
    store: Option<Store>,
    /// How many connections this run opened.
    opened: i64,
    /// The copy made for the change of the store in this run.
    copy: Option<PathBuf>,
}

impl Held {
    /// Carry `work` out on the store. The connection stays only if that went
    /// well: after an error, or a panic, the next work starts on a new one,
    /// which holds none of what this one had begun.
    fn on_store<T>(&mut self, work: impl FnOnce(&mut Store) -> Result<T>) -> Result<T> {
        let mut store = match self.store.take() {
            Some(store) => store,
            None => {
                let number = self.next();
                Store::open(&self.path, number)?
            }
        };
        let done = work(&mut store)?;
        self.store = Some(store);
        Ok(done)
    }

    fn next(&mut self) -> i64 {
        self.opened += 1;
        self.opened
    }

    fn prepare(&mut self) -> std::result::Result<(), Trouble> {
        self.store = None;
        let seed = catalogue::seed().map_err(|why| Trouble { code: TroubleCode::Refused, why })?;
        let number = self.next();
        let (store, copy) = schema::prepare(&self.path, &seed, number, now())?;
        (self.store, self.copy) = (Some(store), copy);
        Ok(())
    }

    /// What to tell of work that failed: whether it is the store that takes
    /// no writes, or only this one.
    fn failed(&mut self, ticket: u64, error: Error) -> Event {
        log::warn!(target: LOG, "an operation on the store failed: {error:?}");
        let store = match error {
            // A small write may still find room where a booking does not.
            Error::DiskFull => Some(error),
            _ => self.on_store(|store| store.takes_writes()).err(),
        };
        Event::Failed { ticket, store: store.map(trouble) }
    }
}

impl Handler {
    pub fn new(path: PathBuf, files: Arc<dyn SessionFiles>, replies: PendingReplies<Ask, Answer>) -> Handler {
        Handler { held: Arc::new(Mutex::new(Held { path, store: None, opened: 0, copy: None })), files, replies }
    }

    /// `work` on the store, off the machine's task; what it tells the machine
    /// when it panicked is `lost`.
    fn spawn(&self, events: &Events<Event>, noticed: Option<&'static str>, lost: Event, work: impl FnOnce(&mut Held) -> Event + Send + 'static) {
        let held = Arc::clone(&self.held);
        events.spawn(async move {
            let done = supervised(move || Ok(work(&mut held.lock().unwrap_or_else(PoisonError::into_inner))));
            let done = match noticed {
                Some(what) => mentioned(what, done).await,
                None => done.await,
            };
            Some(done.unwrap_or_else(|why| {
                log::error!(target: LOG, "work on the store died: {why}");
                lost
            }))
        });
    }
}

/// `work`, with a line in the log once it takes long.
async fn mentioned<T>(what: &str, work: impl Future<Output = T>) -> T {
    let mut work = pin!(work);
    if let Ok(done) = tokio::time::timeout(NOTICED, &mut work).await {
        return done;
    }
    log::warn!(target: LOG, "{what} the store takes more than {} s; it is waited for", NOTICED.as_secs());
    work.await
}

impl Effects<Effect, Event> for Handler {
    fn run(&mut self, effect: Effect, events: &Events<Event>) {
        let died = || Trouble { code: TroubleCode::Refused, why: "the work died".into() };
        match effect {
            Effect::Prepare { ticket } => {
                self.spawn(events, Some("preparing"), Event::NotLoaded { ticket, trouble: died() }, move |held| match held.prepare() {
                    Ok(()) => Event::Prepared { ticket },
                    Err(trouble) => not_loaded(ticket, trouble),
                });
            }
            Effect::Load { ticket } => {
                self.spawn(events, Some("loading"), Event::NotLoaded { ticket, trouble: died() }, move |held| {
                    match held.on_store(|store| store.load()) {
                        Ok((mark, contents)) => Event::Loaded { ticket, mark, contents: Box::new(contents) },
                        Err(error) => not_loaded(ticket, trouble(error)),
                    }
                });
            }
            Effect::ReadFacts { ticket, session, needs } => {
                self.spawn(events, None, Event::Failed { ticket, store: None }, move |held| {
                    match held.on_store(|store| store.facts(&session, &needs)) {
                        Ok(facts) => Event::Facts { ticket, facts },
                        Err(error) => held.failed(ticket, error),
                    }
                });
            }
            Effect::Write { ticket, mark, write } => {
                self.spawn(events, None, Event::Failed { ticket, store: None }, move |held| {
                    match held.on_store(|store| store.write(mark, &write)) {
                        Ok(Some(mark)) => Event::Landed { ticket, mark },
                        Ok(None) => Event::Refused { ticket },
                        Err(error) => held.failed(ticket, error),
                    }
                });
            }
            Effect::ReadCalls { ticket, of } => {
                self.spawn(events, None, Event::Failed { ticket, store: None }, move |held| match held.on_store(|store| store.calls(&of)) {
                    Ok(calls) => Event::Calls { ticket, calls },
                    Err(error) => held.failed(ticket, error),
                });
            }
            Effect::KeepCopy { ticket, before } => {
                let died = NoBackup::Refused { why: "the work died".into() };
                self.spawn(events, Some("copying"), Event::Copied { ticket, kept: Err(died) }, move |held| {
                    let kept = match before {
                        CopyFor::Teams => schema::see_to_a_copy(&held.path),
                        CopyFor::Repair => schema::copy_before_a_repair(&held.path),
                    };
                    if let Err(why) = &kept {
                        log::warn!(target: LOG, "there is no good copy of the store, so it is not changed ({before:?}): {why:?}");
                    }
                    Event::Copied { ticket, kept }
                });
            }
            Effect::LeaveOneCopy => {
                let held = Arc::clone(&self.held);
                // On the store's turn: no copy is made meanwhile.
                events.spawn(async move {
                    let left = supervised(move || {
                        let held = held.lock().unwrap_or_else(PoisonError::into_inner);
                        Ok(schema::leave_one_copy(&held.path, held.copy.as_deref()))
                    });
                    match left.await {
                        Ok(Ok(())) => {}
                        Ok(Err(why)) => log::warn!(target: LOG, "the older copies of the store stay: {why:?}"),
                        Err(why) => log::error!(target: LOG, "leaving one copy of the store died: {why}"),
                    }
                    None
                });
            }
            Effect::ReadFiles { attempt, session } => self.files.read(attempt, &session),
            Effect::ReadEnd { attempt, session, file, from } => self.files.read_end(attempt, &session, file.as_deref(), from),
            Effect::Reply { ask, reply } => {
                self.replies.complete(ask, reply);
            }
        }
    }
}

fn not_loaded(ticket: u64, trouble: Trouble) -> Event {
    log::error!(target: LOG, "the store cannot be used: {trouble:?}");
    Event::NotLoaded { ticket, trouble }
}
