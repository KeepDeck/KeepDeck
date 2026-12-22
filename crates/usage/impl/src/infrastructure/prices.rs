//! The price list's machine at work: its handler, and the two ways between
//! it and the ledger's. What the ledger holds tells it when the list is due;
//! what a look brought is the ledger's to write.

use std::sync::Arc;

use keepdeck_fsm_runtime::{supervised, Effects, Events, Runtime};

use super::ledger::LedgerMachine;
use super::{now, LOG};
use crate::domain::ledger;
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
        let mut told = None;
        loop {
            let holds = held(&states.borrow_and_update().value);
            if holds.is_some() && holds != told {
                told.clone_from(&holds);
                holds.map(|event| prices.send(event));
            }
            if states.changed().await.is_err() {
                return;
            }
        }
    });
}

/// What the ledger holds, once it is loaded. Batches still waiting do not
/// hold it back: one may wait for as long as the store has no room.
fn held(state: &ledger::State) -> Option<Event> {
    let contents = state.contents()?;
    Some(Event::Ledger { looked: contents.catalogue.clone(), unlisted: contents.newest_unlisted() })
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
    use crate::domain::bucket::Slot;
    use crate::domain::catalogue::CatalogueEntry;
    use crate::domain::ledger::Session;
    use crate::domain::model::{CallTokens, Place, UsageCall};
    use crate::domain::port::Announce;
    use crate::domain::pricing::{Price, Rates};
    use std::collections::BTreeMap;

    struct Nobody;

    impl Announce for Nobody {
        fn booked(&self, _: Session, _: Vec<Slot>) {}
    }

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
        let machine = super::super::ledger::start(dir.path().join("usage.sqlite"), Arc::new(Nobody));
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
        machine.send(ledger::Event::Arrived(Arc::new(batch)));
        let mut states = machine.machine().state();
        let booked = |state: &ledger::State| state.contents().is_some_and(|contents| contents.newest_unlisted().is_some());
        states.wait_for(|at| booked(&at.value)).await.unwrap();
        let state = states.wait_for(|at| at.value.contents().is_some_and(|contents| contents.catalogue.at.is_some())).await.unwrap();
        let contents = state.value.contents().unwrap();
        assert_eq!((contents.newest_unlisted(), contents.catalogue.etag.as_deref()), (None, Some("a")));
    }
}
