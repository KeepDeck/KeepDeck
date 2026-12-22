//! The limits' rules. Pure: no IO, no clock, no calendar of its own —
//! `tests/domain_is_pure.rs` holds it to that.
//!
//! - [`reading`] — a limit window, a reading of it, and a day's highest;
//! - [`peaks`] — the machine that keeps every day's highest for good;
//! - [`port`] — what the limits need from the world.

pub mod peaks;
pub mod port;
pub mod reading;
