//! Where a thumb dragged to a share of its way puts a view: the one rule
//! from the share and the rows held to the row at the view's top. A view put
//! there stands at that row's top, with no part of it above the edge.

/// How much of the history's height the share takes to be placed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Jump {
    /// The oldest row held. Only whether the view has any way to go is
    /// needed: `land` tells it from the rows held, counted no further than
    /// one more than the view shows.
    Start,
    /// The bottom, whatever is held: the view follows.
    Follow,
    /// A row between them: `land` takes every row held, counted to the end.
    /// No estimate stands in for it.
    Counted,
}

impl Jump {
    /// Sorts `down`, the share of the way from the top; out of its bounds
    /// it is the nearer one, and one that is no number is the top.
    pub(crate) fn to(down: f64) -> Self {
        if down >= 1.0 {
            Self::Follow
        } else if down > 0.0 {
            Self::Counted
        } else {
            Self::Start
        }
    }
}

/// Where the share puts the view among the rows held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Landing {
    /// At the bottom's top, or with no way to go: it follows the output.
    Follow,
    /// Pinned to this row from the oldest, at its top.
    Row(u64),
}

/// Where `down` puts a view of `rows` rows over the `held` ones.
pub(crate) fn land(down: f64, held: u64, rows: u16) -> Landing {
    let bottom = bottom(held, rows);
    let index = index(down, bottom);
    if index < bottom {
        Landing::Row(index)
    } else {
        Landing::Follow
    }
}

/// The row a view of `rows` rows at the bottom of `held` ones has at its
/// top: 0 when it shows them all.
pub(super) fn bottom(held: u64, rows: u16) -> u64 {
    held.saturating_sub(u64::from(rows.max(1)))
}

/// The row `down` of the way from the oldest to `bottom`.
pub(super) fn index(down: f64, bottom: u64) -> u64 {
    (down.clamp(0.0, 1.0) * bottom as f64).round() as u64
}
