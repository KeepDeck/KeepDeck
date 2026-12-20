//! The PTY feature's rules: the sessions machine — every session of a launch
//! as a row, and stopping one — and the rule of who speaks for a pane
//! ([`sessions`]); a session's mode and what follows from it ([`mode`]); the
//! port to the screens a Pane session's output goes to ([`screens`]); and
//! what a session's doors take from the page and give it back, with the rules
//! that read the spawn request ([`wire`]). Pure — no IO, no clock, no
//! threads, nothing of the infrastructure; `tests/domain_is_pure.rs` reads
//! the source and holds it to that.

pub(crate) mod client;
pub mod mode;
pub mod screens;
pub(crate) mod service;
pub mod sessions;
pub mod wire;
