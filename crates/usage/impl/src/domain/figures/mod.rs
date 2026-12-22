//! The ledger's figures: what is asked of them, and how it is worked out.
//! Plain functions over the ledger's rows, `now` and the reader's zone, with
//! nothing kept between two questions.
//!
//! - [`ask`] — the questions and their answers;
//! - [`spans`] — the time a period is, what it is compared with, and how
//!   long an answer holds;
//! - [`sums`] — how anything is added up;
//! - [`compare`] — whether two sums can be compared, and how they do.

pub mod ask;
pub mod compare;
pub mod spans;
pub mod sums;
