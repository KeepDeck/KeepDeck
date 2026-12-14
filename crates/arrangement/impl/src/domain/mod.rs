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
//!   stage's area; the dividers in the gaps between them;
//! - [`gesture`] — a divider's gesture: the track its boundary follows the
//!   cursor by — the stop, the least size, the release that minimizes a
//!   side past it, the boundaries linked to it, each moving tile's grid —
//!   and the tree its release or its double-click lays; a corner's, two
//!   such tracks at once;
//! - [`lead`] — lead + others: the team's lead, and its shape around it —
//!   the lead at the left, the others stacked at the right;
//! - [`machine`] — the one arrangement of the app: the chrome the page fed
//!   it, the cell the window's display told it, the reference window, and
//!   the number of the last message it took; each team's members, its shape
//!   and its Undo step, and the forks heard arriving — kept in the shapes'
//!   file behind its store port, written as its work;
//! - [`offers`] — what a team's ⋯ offers of its shape: whether each item can
//!   be chosen now, and why not;
//! - [`reconcile`] — a team's shape reconciled with its members: who left
//!   goes, each newcomer stands where its rule puts it;
//! - [`shape`] — a team's shape: the even grid, the tree of splits the
//!   person made, or a row this build cannot read;
//! - [`tile`] — a tile's first size: the cells of its hole, where it is
//!   first shown, at the stage's area of its workspace;
//! - [`zones`] — a tile moved by its header: the zones of each other tile a
//!   release swaps the two in or stands it beside, and what each lays.

pub mod chrome;
pub mod even;
pub mod fix;
pub mod frame;
pub mod gesture;
pub mod lead;
pub mod machine;
pub mod offers;
pub mod reconcile;
pub mod shape;
pub mod tile;
pub mod zones;
