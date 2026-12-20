//! What the PTY feature does in the world: the sessions machine running —
//! its handler and its doors ([`sessions`]), the table that owns every
//! process ([`table`]) and the start boundary of every launch
//! ([`boundary`]) — the reader of each session's PTY ([`reader`]), the queue
//! it hands its output on through ([`output`]), a Bytes session's delivery to
//! the page ([`delivery`]) and where a process stands to a terminal, as the
//! kernel tells it ([`standing`]). No rule lives here: the doors carry out
//! what the machine and its rules decide, and report.

pub mod boundary;
pub mod client;
pub mod delivery;
pub mod output;
pub mod reader;
mod service_pool;
pub use service_pool::Lease as ServiceLease;
pub(crate) mod service_process;
pub mod sessions;
pub mod standing;
pub mod table;
#[cfg(all(test, unix))]
mod test_support;
