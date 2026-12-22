//! The ledger told to the page: all of it to a page that subscribes, then
//! what each change of it changed. One page at a time, and its messages in
//! the order they were told: the channel keeps it.

use std::sync::{Arc, Mutex, PoisonError};

use keepdeck_fsm_runtime::At;
use tokio::sync::watch;

use super::wire::{Change, LedgerTold, StatusForm, TroubleForm};
use super::LOG;
use crate::domain::ledger::{Contents, State};
use crate::domain::rows;

/// The page's end of the channel. A page gone is no failure: the next one
/// subscribes anew.
pub trait Page: Send + Sync + 'static {
    fn send(&self, told: LedgerTold);
}

#[derive(Default)]
pub struct Told(Mutex<Held>);

#[derive(Default)]
struct Held {
    status: Option<StatusForm>,
    contents: Option<Contents>,
    page: Option<Arc<dyn Page>>,
}

impl Held {
    fn send(&self, change: Option<Change>) {
        let (Some(page), Some(status)) = (&self.page, &self.status) else { return };
        page.send(LedgerTold { status: status.clone(), change });
    }
}

fn all(contents: &Contents) -> Change {
    Change::All { rows: rows::rows(contents), complete: contents.complete, per_model_since: contents.per_model_since }
}

/// None when a reader of `before` has nothing to change.
fn change(before: Option<&Contents>, now: &Contents) -> Option<Change> {
    let Some(before) = before else { return Some(all(now)) };
    if (before.complete, before.per_model_since) != (now.complete, now.per_model_since) {
        return Some(all(now));
    }
    match rows::changed(before, now) {
        None => Some(all(now)),
        Some(rows) if rows.is_empty() => None,
        Some(rows) => Some(Change::Rows { rows }),
    }
}

impl Told {
    /// The page from now on, told all there is. Under the lock every message
    /// is sent under, so none is told ahead of it.
    pub fn subscribe(&self, page: Arc<dyn Page>) {
        let mut held = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        held.page = Some(page);
        held.send(held.contents.as_ref().map(all));
    }

    fn tell(&self, status: StatusForm, contents: Option<Contents>) {
        let mut held = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let change = contents.as_ref().and_then(|now| change(held.contents.as_ref(), now));
        if change.is_some() || held.status.as_ref() != Some(&status) {
            held.status = Some(status);
            held.send(change);
        }
        held.contents = contents;
    }

    fn stop(&self) {
        let mut held = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(status) = &mut held.status {
            status.trouble = Some(TroubleForm::Stopped);
        }
        held.send(None);
    }
}

/// Tell `told` each state `states` publishes, until the machine is gone.
pub async fn publish(mut states: watch::Receiver<At<State>>, told: Arc<Told>) {
    loop {
        // Taken under the borrow, told outside it: the machine goes on.
        let (status, contents) = {
            let state = &states.borrow_and_update().value;
            (state.status().into(), state.contents().cloned())
        };
        told.tell(status, contents);
        if states.changed().await.is_err() {
            log::error!(target: LOG, "the ledger's machine is gone; the figures shown stay as they are");
            told.stop();
            return;
        }
    }
}
