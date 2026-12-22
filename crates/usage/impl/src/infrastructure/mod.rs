//! The machines at work: their handlers and what lies between them, the store
//! and the way old stores are brought to its schema, and the price list.

pub mod doors;
pub mod ledger;
mod legacy_migration;
mod migrations;
pub mod price_list;
pub mod prices;
pub mod publisher;
pub mod store;
pub mod wire;

use std::time::{SystemTime, UNIX_EPOCH};

/// What the log files its lines under.
const LOG: &str = "usage";

/// By the wall clock, unix ms.
fn now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |since| since.as_millis() as f64)
}
