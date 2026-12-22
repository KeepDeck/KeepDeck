//! The ledger at work: its machine run with its handler, and the store.

#[cfg(test)]
mod fixtures;
mod handler;
mod prices;
mod schema;
mod store;

use std::path::PathBuf;
use std::sync::Arc;

use keepdeck_fsm_runtime::request::{PendingReplies, Requester};
use keepdeck_fsm_runtime::Runtime;
use keepdeck_sqlite::Error;

use crate::domain::ledger::{update, work, Ask, Event, State, Trouble, TroubleCode};
use crate::domain::port::Announce;
use handler::Handler;

/// What the log files its lines under.
const LOG: &str = "usage";

/// The machine, for the doors: they tell it what happened, ask it from when
/// a file is read again, and read what is booked off its state.
pub type LedgerMachine = Requester<State, Event, Ask, f64>;

/// Start the ledger on the store at `path`. Call it where a tokio runtime is
/// entered.
pub fn start(path: PathBuf, announce: Arc<dyn Announce>) -> LedgerMachine {
    let replies = PendingReplies::default();
    let handler = Handler::new(path, replies.clone(), announce);
    Requester::new(Runtime::start(State::default(), update, work, handler), replies, Ask)
}

fn trouble(error: Error) -> Trouble {
    let code = match error {
        Error::DiskFull => TroubleCode::Full,
        Error::Busy
        | Error::Damaged { .. }
        | Error::NotADatabase { .. }
        | Error::Refused { .. }
        | Error::Io { .. }
        | Error::Other { .. } => TroubleCode::Refused,
    };
    Trouble { code, why: format!("{error:?}") }
}
