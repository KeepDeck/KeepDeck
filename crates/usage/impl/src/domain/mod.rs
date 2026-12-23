//! The ledger's rules. Pure: what they need to know is handed to them, and
//! what they decide is handed back — `tests/domain_is_pure.rs` holds them to
//! it.
//!
//! - [`activity`] — on which days an agent reported;
//! - [`model`] — the words of it all: calls, tokens, places;
//! - [`asks`] — asking the page to tell the user something, until it did;
//! - [`awards`] — what can be won, and how far the ledger has come;
//! - [`pricing`] — what usage cost, from a journal of the makers' prices;
//! - [`catalogue`] — what models.dev and the shipped price files say;
//! - [`key`] — how a call and a running total are remembered;
//! - [`booking`] — what a batch of calls adds to the ledger;
//! - [`bucket`] — the quarter hours all of the ledger is kept in;
//! - [`digest`] — when the user is told how last week went, and what of it;
//! - [`figures`] — what the ledger adds up to, as its readers ask;
//! - [`files`] — what the machines of the small files have in common;
//! - [`ledger`] — the machine that books, and holds what was booked;
//! - [`models`] — which model a booked key means, and its name;
//! - [`places`] — which workspace a row belongs to, and which team old usage
//!   gets;
//! - [`port`] — what it needs of the app around it;
//! - [`prices`] — the machine that says when the makers' price list is
//!   looked at;
//! - [`repair`] — what an older build counted twice, and the proof of it;
//! - [`restore`] — how a restore that was cut short is ended, and which copy of
//!   the store stays;
//! - [`room`] — when the store gives back the room it does not use;
//! - [`snapshot`] — one state of it, as all its readers have it.

pub mod activity;
pub mod asks;
pub mod awards;
pub mod booking;
pub mod bucket;
pub mod catalogue;
pub mod digest;
pub mod figures;
pub mod files;
pub mod key;
pub mod ledger;
pub mod model;
pub mod models;
pub mod places;
pub mod port;
pub mod prices;
pub mod pricing;
pub mod repair;
pub mod restore;
pub mod room;
pub mod snapshot;
