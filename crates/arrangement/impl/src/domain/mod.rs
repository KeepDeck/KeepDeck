//! The arrangement's rules. Pure: no IO, no clock, nothing of the
//! infrastructure — `tests/domain_is_pure.rs` holds it to that.
//!
//! - [`chrome`] — the numbers of the page's chrome a frame is laid in, and
//!   the reference window;
//! - [`even`] — the even grid: how many tiles stand in each row, its tree,
//!   and whether a shape is it;
//! - [`fix`] — a team's first arrangement: the picture the person sees,
//!   fixed as a tree, the members hidden kept a place;
//! - [`frame`] — the frame of a team: its tiles, and the lines they stand on
//!   as forms of the box's size, and each tile's hole as a form of the
//!   stage's area;
//! - [`machine`] — the one arrangement of the app: the chrome the page fed
//!   it, the reference window, and the number of the last message it took;
//! - [`reconcile`] — a team's shape reconciled with its members: who left
//!   goes, each newcomer stands where its rule puts it;
//! - [`shape`] — a team's shape: the even grid, the tree of splits the
//!   person made, or a row this build cannot read;
//! - [`tile`] — a tile's first size: the cells of its hole, where it is
//!   first shown, at the stage's area of its workspace.

pub mod chrome;
pub mod even;
pub mod fix;
pub mod frame;
pub mod machine;
pub mod reconcile;
pub mod shape;
pub mod tile;
