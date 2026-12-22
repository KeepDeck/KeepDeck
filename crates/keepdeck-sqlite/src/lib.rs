//! Copies of an SQLite database that can be relied on. A copy is taken while
//! the database is in use, checked, compared with it whole, and only then
//! given its name; a restore builds and checks its candidate first, and moves
//! everything back if it cannot take the database's place.
//!
//! Each call opens the files it names by their paths, on a connection of its
//! own that only reads. How many copies are kept, under which names, when one
//! is due and what a failure means are the caller's.

mod copy;
mod error;
mod restore;

pub use copy::{check, compare, copy, free_space, place_copy, verdict, Depth, Difference};
pub use error::{Error, Result, Step};
pub use restore::{copy_durably, place_restored, set_aside, stage};
