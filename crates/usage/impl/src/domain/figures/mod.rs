//! The ledger's figures: what is asked of them, and how it is worked out.
//! Plain functions over an immutable index of ledger rows, `now` and the
//! reader's zone. Consecutive reports share the unchanged parts of the index.
//!
//! - [`ask`] — the questions and their answers;
//! - [`spans`] — the time a period is, what it is compared with, and how
//!   long an answer holds;
//! - [`sums`] — how anything is added up;
//! - [`compare`] — whether two sums can be compared, and how they do;
//! - [`groups`] — by what it was spent on or by whom;
//! - [`teams`] — which team's a row is;
//! - [`known`] — names and days, asked of the whole ledger;
//! - [`timeline`] — step by step;
//! - [`window`] — inside the window of a limit;
//! - [`rhythm`] — by weekday and by hour of the day;
//! - [`streak`] — how many days in a row, up to now;
//! - [`answer`] — the questions answered;
//! - [`state`] — the one state of the ledger all of it is worked out from.

pub mod answer;
pub mod ask;
pub mod compare;
pub mod groups;
pub(super) mod index;
pub mod known;
pub mod rhythm;
mod rows;
pub mod spans;
pub mod state;
pub mod streak;
pub mod sums;
pub mod teams;
pub mod timeline;
pub mod window;
