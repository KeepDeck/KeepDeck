//! The awards: what they are for, how far the ledger has come, which were won
//! and which the user was told of.
//!
//! - [`catalogue`] — every award there is, by ladders;
//! - [`measures`] — what the ledger counts of each, and when a step was
//!   reached;
//! - [`standing`] — how all of them stand, for whoever shows them;
//! - [`machine`] — what was won and told, and what becomes of the files that
//!   say so;
//! - [`filed`] — what such a file says, and what an older one means.

pub mod catalogue;
pub mod filed;
pub mod machine;
pub mod measures;
pub mod standing;
