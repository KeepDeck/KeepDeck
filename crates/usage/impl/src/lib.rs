//! The durable usage ledger.
//!
//! Agents' plugins report the provider API calls their sessions make; this
//! crate books each call once, keeps a journal of the model makers' list
//! prices and prices the usage from it as the ledger is served. The webview's
//! stats, charts and achievements fold the rows it serves, one for each
//! quarter hour of a session on a model.
//!
//! The rules are `domain`, pure; the store is `infrastructure`.

pub mod domain;
pub mod infrastructure;

pub use domain::model::{LedgerRow, Place, UsageCall};
pub use domain::{catalogue, model, pricing};
