//! Copies of an SQLite database that can be relied on. A copy is taken while
//! the database is in use, checked, compared with it whole, and only then
//! given its name; a restore builds and checks its candidate first, and moves
//! everything back if it cannot take the database's place.
//!
//! Each call opens the files it names by their paths, on a connection of its
//! own that only reads. When a copy is due, what it is named after and what a
//! failure means are the caller's, and so is how many are kept: none is ever
//! removed here.

mod copy;
mod error;
mod files;
mod keep;
mod restore;

pub use copy::{check, compare, copy, free_space, place_copy, verdict, Depth, Difference};
pub use error::{Error, Result, Step};
pub use files::remove;
pub use keep::{keep_copy, remove_half_copies, NotKept};
pub use restore::{copy_durably, hold, last_written, place_restored, put_back, set_aside, set_aside_rest, stage, Held};
