//! What the PTY feature does in the world: the reader of each session's PTY
//! ([`reader`]) and the queue it hands its output on through ([`output`]).

pub mod output;
pub mod reader;
