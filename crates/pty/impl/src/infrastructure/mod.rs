//! What the PTY feature does in the world: the reader of each session's PTY
//! ([`reader`]), the queue it hands its output on through ([`output`]) and
//! where a process stands to a terminal, as the kernel tells it
//! ([`standing`]). No rule lives here.

pub mod output;
pub mod reader;
pub mod standing;
