//! The ledger at work: its machine run with its handler, and the store.

#[cfg(test)]
pub(super) mod fixtures;
mod handler;
mod prices;
pub mod restore;
mod schema;
mod store;

pub use store::earlier;
pub(super) use store::has_table;

use std::path::PathBuf;
use std::sync::Arc;

use keepdeck_fsm_runtime::request::{PendingReplies, Requester};
use keepdeck_fsm_runtime::Runtime;
use keepdeck_sqlite::Error;

use crate::domain::ledger::repairs::Answer;
use crate::domain::ledger::{timer_key, update, work, Ask, Event, State, Trouble, TroubleCode};
use crate::domain::port::SessionFiles;
use crate::infrastructure::LOG;
use handler::Handler;

/// The store's name in the KeepDeck home.
pub(super) const STORE_FILE: &str = "usage.sqlite";

/// The machine, for the doors: they tell it what happened, ask it from when
/// a file is read again, hand it what was decided about double counts, and
/// read what is booked off its state.
pub type LedgerMachine = Requester<State, Event, Ask, Answer>;

/// Start the ledger on the store at `path`; `files` reads those of the
/// sessions it asks about. Call it where a tokio runtime is entered.
pub fn start(path: PathBuf, files: Arc<dyn SessionFiles>) -> LedgerMachine {
    let replies = PendingReplies::default();
    let handler = Handler::new(path, files, replies.clone());
    Requester::new(Runtime::start_with_timer_key(State::default(), update, work, handler, timer_key), replies, Ask)
}

fn trouble(error: Error) -> Trouble {
    let code = match error {
        Error::DiskFull => TroubleCode::Full,
        Error::Busy => TroubleCode::Busy,
        Error::Damaged { .. }
        | Error::NotADatabase { .. }
        | Error::Refused { .. }
        | Error::Io { .. }
        | Error::Other { .. } => TroubleCode::Refused,
    };
    Trouble { code, why: format!("{error:?}") }
}
