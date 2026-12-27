//! The role catalog's rules. Pure: no IO, no clock, nothing of the
//! infrastructure — `tests/domain_is_pure.rs` holds it to that.
//!
//! - [`role`] — what a role is, and its parts;
//! - [`builtin`] — the roles KeepDeck ships with;
//! - [`check`] — the id grammar and the text checks, shared by the merge and
//!   every write;
//! - [`file`] — a role file's format, read and written;
//! - [`catalog`] — the files merged over the built-ins, every refusal named,
//!   and the fingerprint that names the result;
//! - [`machine`] — the one owner of the folder: read before write, one write
//!   at a time;
//! - [`roster`] — a team's addresses and its shape, judged against the
//!   catalog's roles: what every door onto a team asks;
//! - [`address`] — a mail address's grammar, and who one names on the deck;
//! - [`sections`] — which standing instructions a member is told, by the
//!   powers its role grants;
//! - [`session`] — when a conversation needs its role or a reminder.

pub mod address;
pub mod builtin;
pub mod catalog;
pub mod check;
pub mod file;
pub mod machine;
pub mod role;
pub mod roster;
pub mod sections;
pub mod session;
