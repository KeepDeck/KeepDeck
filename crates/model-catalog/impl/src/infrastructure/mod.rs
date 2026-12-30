//! The lists at work: the machine run with its handler, the page it asks, and
//! what the app holds of it — one [`doors::ModelCatalogs`].

pub mod doors;
mod handler;
pub mod page;
pub mod wire;

use std::time::{SystemTime, UNIX_EPOCH};

/// The time by the clock, in milliseconds since the epoch.
fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_millis() as i64)
}
