//! The ledger's figures: what is asked of them, and how it is worked out.
//! Plain functions over the ledger's rows, `now` and the reader's zone, with
//! nothing kept between two questions.
//!
//! - [`spans`] — the time a period is, what it is compared with, and how
//!   long an answer holds.

pub mod spans;
