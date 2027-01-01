//! The price list's machine at work: its handler, and the two ways between
//! it and the ledger's. What the ledger holds tells it when the list is due;
//! what a look brought is the ledger's to write.

use std::sync::Arc;

use keepdeck_fsm_runtime::{supervised, Effects, Events, Runtime};

use super::ledger::LedgerMachine;
use super::{now, LOG};
use crate::domain::ledger::{self, Contents};
use crate::domain::port::PriceList;
use crate::domain::prices::{update, work, Answer, Effect, Event, State};

struct Handler {
    list: Arc<dyn PriceList>,
    ledger: LedgerMachine,
}

/// Start looking the list up for `ledger`, as long as the app runs.
pub fn start(ledger: &LedgerMachine, list: Arc<dyn PriceList>) {
    let handler = Handler { list, ledger: ledger.clone() };
    let prices = Runtime::start(State::default(), update, work, handler);
    let mut states = ledger.machine().state();
    tokio::spawn(async move {
        let mut read: Option<Contents> = None;
        loop {
            // Batches still waiting do not hold it back: one may wait for as
            // long as the store has no room.
            let contents = states
                .borrow_and_update()
                .value
                .contents()
                .filter(|now| !read.as_ref().is_some_and(|read| tells_the_same(read, now)))
                .cloned();
            if let Some(contents) = contents {
                prices.send(Event::Ledger {
                    looked: contents.catalogue.clone(),
                    unlisted: contents.newest_unlisted(),
                });
                read = Some(contents);
            }
            if states.changed().await.is_err() {
                return;
            }
        }
    });
}

/// The list hears changes to the rows or catalogue, including when the
/// newest unlisted date stays the same.
fn tells_the_same(read: &Contents, now: &Contents) -> bool {
    read.same_rows(now) && read.catalogue == now.catalogue
}

impl Effects<Effect, Event> for Handler {
    fn run(&mut self, effect: Effect, events: &Events<Event>) {
        match effect {
            Effect::ReadClock { ticket } => {
                events.send(Event::Clock { ticket, now: now() });
            }
            Effect::Look { ticket, etag } => {
                let list = Arc::clone(&self.list);
                events.spawn(async move {
                    Some(match supervised(move || list.look(etag.as_deref())).await {
                        Ok(answer) => Event::Looked { ticket, answer, at: now() },
                        Err(why) => {
                            log::warn!(target: LOG, "the makers' price list was not read: {why}");
                            Event::Failed(ticket)
                        }
                    })
                });
            }
            Effect::HandOver { answer: Answer { entries, etag }, at } => {
                self.ledger.send(ledger::Event::PricesLooked { entries, etag, at });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::booking::Batch;
    use crate::domain::catalogue::CatalogueEntry;
    use crate::domain::ledger::Session;
    use crate::domain::model::{CallTokens, Place, UsageCall};
    use crate::domain::pricing::{Price, Rates};
    use crate::infrastructure::ledger::fixtures;
    use crate::infrastructure::publisher::Told;
    use std::collections::BTreeMap;
    use std::time::Duration;
    use tokio::time::timeout;

    /// It lists the one model.
    struct Lists;

    impl PriceList for Lists {
        fn look(&self, etag: Option<&str>) -> Result<Answer, String> {
            assert_eq!(etag, None);
            let rates = Rates { input: 1.0, output: 2.0, cache_read: None, cache_write: None, cache_write_1h: None };
            let price = Price { rates, tiers: Vec::new(), modes: BTreeMap::new() };
            Ok(Answer { entries: Some(vec![CatalogueEntry { model: "anthropic/new".into(), name: None, price }]), etag: Some("a".into()) })
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_booked_model_without_a_price_gets_the_one_the_list_has() {
        let dir = tempfile::tempdir().unwrap();
        let machine = super::super::ledger::start(dir.path().join("usage.sqlite"), Arc::new(Told::default()));
        start(&machine, Arc::new(Lists));
        let at = now() + 1.0;
        let session = Session { agent: "claude".into(), id: "s".into() };
        machine.send(ledger::Event::Bound { session, at: at - 1.0 });
        let place = Place {
            workspace_id: "ws".into(),
            workspace_name: "Workspace".into(),
            workspace_cwd: "/w".into(),
            pane_id: "pane-1".into(),
            pane_name: "claude".into(),
            worktree: None,
            team: None,
        };
        let tokens = CallTokens { output: 5.0, ..CallTokens::default() };
        let call = UsageCall { id: "a".into(), at, provider: "anthropic".into(), model: "new".into(), mode: None, tokens, tally: None };
        let batch = Batch { agent: "claude".into(), session: "s".into(), place, captured_at: at, calls: vec![call] };
        machine.send(ledger::Event::Arrived(Box::new(batch)));
        let mut states = machine.machine().state();
        let booked = |state: &ledger::State| state.contents().is_some_and(|contents| contents.newest_unlisted().is_some());
        states.wait_for(|at| booked(&at.value)).await.unwrap();
        let state = states.wait_for(|at| at.value.contents().is_some_and(|contents| contents.catalogue.at.is_some())).await.unwrap();
        let contents = state.value.contents().unwrap();
        assert_eq!((contents.newest_unlisted(), contents.catalogue.etag.as_deref()), (None, Some("a")));
    }

    /// It lists nothing, and says when it is asked.
    struct Asked(tokio::sync::mpsc::UnboundedSender<()>);

    impl PriceList for Asked {
        fn look(&self, _: Option<&str>) -> Result<Answer, String> {
            self.0.send(()).map_err(|error| error.to_string())?;
            Ok(Answer { entries: Some(Vec::new()), etag: None })
        }
    }

    #[tokio::test(start_paused = true)]
    async fn the_list_is_asked_for_while_a_batch_waits_for_the_store() {
        let day = Duration::from_secs(24 * 60 * 60);
        let dir = tempfile::tempdir().unwrap();
        let machine = super::super::ledger::start(dir.path().join("usage.sqlite"), Arc::new(Told::default()));
        let mut states = machine.machine().state();
        timeout(day, states.wait_for(|at| at.value.contents().is_some())).await.unwrap().unwrap();
        // It takes no write from now on, and says so at once: a store that is
        // held is waited for by the real clock, at every try.
        let other = rusqlite::Connection::open(dir.path().join("usage.sqlite")).unwrap();
        other.execute_batch("CREATE TRIGGER no_write BEFORE INSERT ON meta BEGIN SELECT RAISE(ABORT, 'no write'); END").unwrap();
        machine.send(ledger::Event::Arrived(Box::new(fixtures::batch(vec![fixtures::call("a", fixtures::AT, 5.0)]))));
        timeout(day, states.wait_for(|at| at.value.status().delayed == 1)).await.unwrap().unwrap();
        let (sender, mut asked) = tokio::sync::mpsc::unbounded_channel();
        start(&machine, Arc::new(Asked(sender)));
        timeout(day, asked.recv()).await.expect("it is never asked").unwrap();
        assert_eq!(states.borrow().value.status().waiting, 1);
    }
}
