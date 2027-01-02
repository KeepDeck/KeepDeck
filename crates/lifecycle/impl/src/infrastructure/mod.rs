//! What the lifecycle's rules need from the world, done: the journal on disk,
//! the handler that carries out the machine's effects, the requester its
//! callers wait on, and the machine started on them.

mod assignments;
mod handler;
mod journal;
pub mod machine;
pub mod memberships;
pub mod requester;
pub mod session_history;
