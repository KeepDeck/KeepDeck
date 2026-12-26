//! The window's rules. Pure: no IO, no clock, nothing of the infrastructure
//! — `tests/domain_is_pure.rs` holds it to that.
//!
//! - [`frame`] — the frame in points, where a window is built from one, and
//!   what is kept of the window once it is quiet;
//! - [`machine`] — the one owner of the window's frame: loaded before the
//!   window is built, saved once the window is quiet, and never moved by
//!   KeepDeck after;
//! - [`phase`] — the window's phase as the page reads it;
//! - [`port`] — what the window needs from the world.

pub mod dock;
pub mod frame;
pub mod machine;
pub mod phase;
pub mod port;
