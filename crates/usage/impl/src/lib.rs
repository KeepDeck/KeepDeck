//! The durable usage ledger.
//!
//! Agents' plugins report the provider API calls their sessions make; this
//! crate books each call once, keeps a journal of the model makers' list
//! prices and prices the usage from it whenever figures are asked for. What is
//! booked stays here: the webview hears how the ledger stands and asks for the
//! figures it shows.
//!
//! The rules are `domain`, pure; the store is `infrastructure`.

pub mod domain;
pub mod infrastructure;

pub use domain::model::{Place, UsageCall};
pub use domain::{catalogue, model, pricing};
