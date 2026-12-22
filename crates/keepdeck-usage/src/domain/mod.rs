//! The ledger's rules. Pure: what they need to know is handed to them, and
//! what they decide is handed back.
//!
//! - [`key`] — how a call and a running total are remembered;
//! - [`booking`] — what a batch of calls adds to the ledger;
//! - [`bucket`] — the quarter hours all of the ledger is kept in.

pub mod booking;
pub mod bucket;
pub mod key;
