//! The terminal's rules: what a pane shows (the Frame, and the rules that
//! build it from the VT screen), the theme it is shown in, and the size of a
//! cell. Pure — no IO, no clock, no threads, no GPU, nothing of the
//! infrastructure; `tests/domain_is_pure.rs` reads the source and holds it
//! to that.

pub mod frame;
pub mod layout;
pub mod metrics;
pub mod theme;
