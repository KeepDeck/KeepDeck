//! The frame of a team on the stage: which of its members stand on tiles,
//! and where. Every edge is a form of the grid's box, `of·size + px`, so the
//! page's CSS resolves it against the box it has: no window's numbers are in
//! a frame, and a box that changes size needs no new one. Each tile's hole,
//! where its terminal shows, is a form of the stage's area the same way, so
//! the terminal counts its cells at whatever area the stage has.
//!
//! The rules it holds:
//!
//! - THE SHAPE LAYS THE TILES. The even grid — and a row this build cannot
//!   read — lays the members shown row by row; the person's arrangement lays
//!   them where its tree holds their places.
//! - NO PLACE IS LEFT EMPTY. A member off the tiles leaves its place: in the
//!   even grid the others share the box anew; in an arrangement its group
//!   closes up by the weights of the parts that stay, and a group with no
//!   one left goes whole, its place taken by its neighbours. The tiles shown
//!   cover the box but for the padding and the gaps.
//! - ONE LINE, ONE FORM. Boundaries whose forms are equal to the bit are one
//!   line of the frame.
//! - A VIEW SAYS WHAT IT CHANGES. Asked with the view the stage shows now, a
//!   frame names the members whose tiles change: new to the tiles, or
//!   standing at other edges or with another hole — so a tray's row that
//!   comes or goes changes every tile.
//! - AN AREA COUNTS THE CELLS. Asked at the stage's area, with the display's
//!   cell held, each tile says the cells its hole holds there — the count a
//!   first size is given by, to the bit. With no area or no cell, none.
//! - A GAP BETWEEN TWO PARTS IS A DIVIDER. Wherever the frame lays the parts
//!   of a split side by side — the rows of the even grid and the tiles of a
//!   row, each split of the person's arrangement — the gap between two
//!   neighbours is a divider, named by the members it stands between: the
//!   last place of the part before it and the first of the part after, in
//!   the tree's order. The even grid's are named in the tree [`fix`] makes
//!   of it. A frame of one tile has none.
//! - WHERE A DIVIDER ENDS ON ONE OF THE OTHER AXIS IS A CORNER. A divider
//!   the other way inside a part of a split ends on the split's divider
//!   beside the part when it reaches it: up to it in the part before, or
//!   from it in the part after. There the two meet — in a T, or in a cross
//!   where one from each side stands on one line. A corner is named by the
//!   dividers that meet in it, on one line of each axis: the one that goes
//!   through, and those that end on it. It is read off the tree, as the
//!   dividers are, never off the px. A frame of one tile has none, and a
//!   divider that ends on the padding meets nothing.
//!
//! [`fix`]: super::fix::fix

use keepdeck_lifecycle_api::{PaneId, TeamId};
use keepdeck_terminal_api::{cells_in, CellFacts, Fit, HoleForm, StageArea};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::chrome::Chrome;
use super::even;
use super::machine::State;
use super::shape::{self, Shape, Tree};

#[cfg(test)]
mod parity;
#[cfg(test)]
pub(crate) mod tests;

/// What a frame is asked for: a `team`, its `members` in the deck's order,
/// and the `view` the stage shows them in.
#[derive(Clone, Debug, PartialEq, Deserialize, TS)]
#[ts(export, export_to = "arrangement/")]
pub struct FrameAsk {
    pub team: TeamId,
    pub members: Vec<PaneId>,
    pub view: StageView,
    /// The view the stage shows the team in now, when the frame is asked of
    /// a view it would make: the frame then says which tiles change.
    #[serde(default)]
    #[ts(optional)]
    pub was: Option<StageView>,
}

/// How the stage shows a team: the members it keeps off the grid
/// (`hidden` — minimised, or asleep in the tray), and the one it shows alone
/// (`maximized`), if any.
#[derive(Clone, Debug, PartialEq, Deserialize, TS)]
#[ts(export, export_to = "arrangement/")]
pub struct StageView {
    pub hidden: Vec<PaneId>,
    pub maximized: Option<PaneId>,
}

/// A line across the grid's box: `of` its size plus `px`, from its start.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, TS)]
#[ts(export, export_to = "arrangement/")]
pub struct Line {
    pub of: f64,
    pub px: f64,
}

/// A tile's edge: `px` past the line at index `line` of its axis.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, TS)]
#[ts(export, export_to = "arrangement/")]
pub struct Edge {
    pub line: u32,
    pub px: f64,
}

/// A member's tile: its `left` and `right` edges on the lines across the
/// box, its `top` and `bottom` on the lines down, and the `hole` its
/// terminal shows through — the tile inside its border and under its
/// header — as a form of the stage's area.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, TS)]
#[ts(export, export_to = "arrangement/")]
pub struct Tile {
    pub pane: PaneId,
    pub left: Edge,
    pub right: Edge,
    pub top: Edge,
    pub bottom: Edge,
    pub hole: HoleForm,
    /// Asked at the stage's area, with the display's cell held: the cells
    /// the hole holds there. None otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub cells: Option<Fit>,
}

/// Two neighbours a divider stands between: the last place of the part
/// before it and the first place of the part after it, in the tree's order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "arrangement/")]
pub struct Between {
    pub before: PaneId,
    pub after: PaneId,
}

/// A gap between two parts of a split the person can drag: on the line
/// `line` of its `axis`'s lines — the line the part before it ends on, the
/// part after it starting a gap past it — from the edge `from` to `to`
/// across it, on the other axis's lines.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, TS)]
#[ts(export, export_to = "arrangement/")]
pub struct Divider {
    pub between: Between,
    pub axis: shape::Axis,
    pub line: u32,
    pub from: Edge,
    pub to: Edge,
}

/// Where dividers of the two axes meet: a cross, or a T where one ends on
/// the other. `across` — the dividers on one line across the box's width
/// (vertical boundaries) that meet there; `down` — those on one line down
/// its height. One axis's divider goes through the corner, the other's end
/// on it: from one side (a T) or from both (a cross). Named as the frame
/// names its dividers.
#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[ts(export, export_to = "arrangement/")]
pub struct Corner {
    pub across: Vec<Between>,
    pub down: Vec<Between>,
}

/// A team's frame: the lines `across` the box's width and `down` its height
/// — the box's own start and end first, then the boundaries between tiles —
/// the `tiles` of the members it shows, in the deck's order, the `dividers`
/// in the gaps between them and the `corners` where those of the two axes
/// meet, and whether the `tray` stands under the box:
/// while a member is off the tiles — hidden, or behind the one shown alone.
/// The page draws the tray's shelf by it, and the box gives the shelf's row
/// up from the stage's height, in every hole.
#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[ts(export, export_to = "arrangement/")]
pub struct Frame {
    pub across: Vec<Line>,
    pub down: Vec<Line>,
    pub tiles: Vec<Tile>,
    pub dividers: Vec<Divider>,
    pub corners: Vec<Corner>,
    pub tray: bool,
    /// Asked with `was`: the members whose tiles change from its frame, in
    /// the deck's order — a tile new to the frame, or one whose edges or
    /// hole differ. None otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub changed: Option<Vec<PaneId>>,
}

/// The `frames` asked for, in the order asked, as of the arrangement's state
/// `rev`.
#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[ts(export, export_to = "arrangement/")]
pub struct Framed {
    #[ts(type = "number")]
    pub rev: u64,
    pub frames: Vec<Frame>,
}

/// Why no frame is given.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "arrangement/")]
pub enum FrameRefusal {
    /// The page has not handed its chrome over yet: there are no gap and
    /// padding to lay a frame with.
    NoChrome,
}

/// The frame of the team `ask` names in `shape`, laid with `chrome`'s gap
/// and padding, each tile's hole inside `chrome`'s border and header — and,
/// asked with the view it `was` in, the members whose tiles change from the
/// frame of that view, laid in the same shape with the same chrome.
pub fn frame(chrome: &Chrome, ask: &FrameAsk, shape: &Shape) -> Frame {
    let now = lay(chrome, &ask.members, &ask.view, shape);
    match &ask.was {
        None => now,
        Some(was) => {
            let was = lay(chrome, &ask.members, was, shape);
            Frame {
                changed: Some(changed(&was, &now)),
                ..now
            }
        }
    }
}

/// The frames of `asks`, in their order, as of the arrangement's `state`
/// of version `rev`: each team in its shape as `state` reconciles it with
/// the members asked, laid with its chrome — none while there is no chrome
/// to lay them with. Asked at the stage's `area`, with `state`'s cell, each
/// tile with the cells its hole holds there.
pub fn framed(
    state: &State,
    rev: u64,
    asks: &[FrameAsk],
    area: Option<StageArea>,
) -> Result<Framed, FrameRefusal> {
    let chrome = state.chrome.as_ref().ok_or(FrameRefusal::NoChrome)?;
    let counted = area.zip(state.cell);
    Ok(Framed {
        rev,
        frames: asks
            .iter()
            .map(|ask| {
                let laid = frame(chrome, ask, &state.shape_of(&ask.team, &ask.members));
                match &counted {
                    Some((area, cell)) => cells_at(laid, area, cell),
                    None => laid,
                }
            })
            .collect(),
    })
}

/// `frame` with each tile's cells: its hole counted at the stage's `area`
/// with the display's `cell` — the one count, as a first size is counted.
pub(super) fn cells_at(frame: Frame, area: &StageArea, cell: &CellFacts) -> Frame {
    Frame {
        tiles: frame
            .tiles
            .into_iter()
            .map(|tile| Tile {
                cells: Some(cells_in(&tile.hole, area, cell)),
                ..tile
            })
            .collect(),
        ..frame
    }
}

/// The frame of a team of `members`, in the deck's order, shown in `view`
/// and arranged in `shape`: the members shown on tiles, in the deck's
/// order — in the even grid row by row (the even grid's and an unreadable
/// row's), in the places the tree holds for them (the person's) — and the
/// tray under the box while a member is off the tiles.
pub(super) fn lay(chrome: &Chrome, members: &[PaneId], view: &StageView, shape: &Shape) -> Frame {
    let shown = shown(members, view);
    let tray = shown.len() < members.len();
    let shelf = shelf_of(chrome, tray);
    let padding = chrome.padding;
    let mut across = Axis::new(padding.left, padding.right, chrome.gap);
    let mut down = Axis::new(padding.top, padding.bottom, chrome.gap);
    let Laid {
        spots,
        dividers,
        corners,
    } = match shape {
        Shape::Custom(tree) => by_tree(tree, &shown, &mut across, &mut down),
        Shape::Even | Shape::Unreadable(_) => evenly(&shown, &mut across, &mut down),
    };
    let tiles = spots
        .into_iter()
        .map(
            |Spot {
                 pane,
                 left,
                 right,
                 top,
                 bottom,
             }| Tile {
                pane,
                left,
                right,
                top,
                bottom,
                hole: hole(
                    chrome,
                    shelf,
                    span(&across.lines, left, right),
                    span(&down.lines, top, bottom),
                ),
                cells: None,
            },
        )
        .collect();
    Frame {
        across: across.lines,
        down: down.lines,
        tiles,
        dividers,
        corners,
        tray,
        changed: None,
    }
}

/// The tray's row the grid's box gives up from the stage's height, its
/// shelf: the chrome's while the `tray` stands under the box, none
/// otherwise.
pub(super) fn shelf_of(chrome: &Chrome, tray: bool) -> f64 {
    if tray {
        chrome.tray_row
    } else {
        0.0
    }
}

/// The members whose tiles change from the frame `was` to the frame `now`,
/// in `now`'s order — the deck's: a tile `was` has not, or one whose edges
/// stand at other forms or whose hole differs. Only tiles `now` has: one
/// that leaves the tiles is not drawn. Both frames are laid by [`lay`], so a
/// tile that stays is the same to the bit — and a tray's row that comes or
/// goes changes every hole.
pub(super) fn changed(was: &Frame, now: &Frame) -> Vec<PaneId> {
    now.tiles
        .iter()
        .filter(|tile| {
            was.tiles
                .iter()
                .find(|before| before.pane == tile.pane)
                .is_none_or(|before| form(was, before) != form(now, tile))
        })
        .map(|tile| tile.pane)
        .collect()
}

/// The form of `tile` of `frame`: its four edges, each at the form its line
/// and px stand at, and its hole.
fn form(frame: &Frame, tile: &Tile) -> ([Line; 4], HoleForm) {
    (
        [
            at(&frame.across, tile.left),
            at(&frame.across, tile.right),
            at(&frame.down, tile.top),
            at(&frame.down, tile.bottom),
        ],
        tile.hole,
    )
}

/// The form `edge` stands at on an axis laid with `lines`: its line's, `px`
/// past it.
fn at(lines: &[Line], edge: Edge) -> Line {
    let line = lines[edge.line as usize];
    Line {
        of: line.of,
        px: line.px + edge.px,
    }
}

/// Where a member's tile stands: its `pane`, and its edges.
#[derive(Clone, Copy)]
struct Spot {
    pane: PaneId,
    left: Edge,
    right: Edge,
    top: Edge,
    bottom: Edge,
}

/// What a shape lays: the `spots` of the members it shows, the `dividers`
/// between their parts and the `corners` where dividers meet — in the order
/// of the dividers they go through.
#[derive(Default)]
struct Laid {
    spots: Vec<Spot>,
    dividers: Vec<Divider>,
    corners: Vec<Corner>,
}

/// The members `shown` laid in the even grid: row by row in the deck's
/// order, rows of one length on the same lines — a divider between each two
/// rows, then between each two tiles of each row, as the tree [`fix`] makes
/// of it splits them. Every divider of a row is as tall as its row, so it
/// ends on the dividers above and below the row: they meet in its corners.
///
/// [`fix`]: super::fix::fix
fn evenly(shown: &[PaneId], across: &mut Axis, down: &mut Axis) -> Laid {
    let mut rest = shown;
    let rows: Vec<&[PaneId]> = even::rows(shown.len())
        .into_iter()
        .map(|k| {
            let (row, after) = rest.split_at(k);
            rest = after;
            row
        })
        .collect();
    let heights = down.split(rows.len());
    let mut laid = Laid::default();
    let whole_width = (across.box_start(), across.box_end());
    let between_rows: Vec<Option<Divider>> = rows
        .windows(2)
        .zip(&heights)
        .map(|(pair, (_, bottom))| {
            laid.divide(pair[0], pair[1], shape::Axis::Down, *bottom, whole_width)
        })
        .collect();
    // The dividers each row lays, one row's right after the one's before.
    let mut in_rows = Vec::with_capacity(rows.len());
    for (row, &(top, bottom)) in rows.iter().zip(&heights) {
        let widths = across.split(row.len());
        let first = laid.dividers.len();
        for (pair, (_, right)) in row.windows(2).zip(&widths) {
            laid.divide(
                &pair[..1],
                &pair[1..],
                shape::Axis::Across,
                *right,
                (top, bottom),
            );
        }
        in_rows.push(first..laid.dividers.len());
        for (&pane, (left, right)) in row.iter().zip(widths) {
            laid.spots.push(Spot {
                pane,
                left,
                right,
                top,
                bottom,
            });
        }
    }
    for (through, pair) in between_rows.into_iter().zip(in_rows.windows(2)) {
        if let Some(through) = through {
            let arms = laid.dividers[pair[0].start..pair[1].end].to_vec();
            laid.meet(through, &arms);
        }
    }
    laid
}

/// The members `shown` laid where `tree` holds their places, their spots
/// in the deck's order: every leaf of a member not shown gone and the tree
/// closed up (see [`Tree::keep`]), each split's span shared by its parts'
/// weights, a divider between each two of its parts. A member shown with no
/// place in the tree has no tile.
fn by_tree(tree: &Tree, shown: &[PaneId], across: &mut Axis, down: &mut Axis) -> Laid {
    let Some(tree) = tree.keep(&|pane| shown.contains(&pane)) else {
        return Laid::default();
    };
    let mut laid = Laid::default();
    let box_across = (across.box_start(), across.box_end());
    let box_down = (down.box_start(), down.box_end());
    place(&tree, box_across, box_down, across, down, &mut laid);
    let spots = shown
        .iter()
        .filter_map(|pane| laid.spots.iter().find(|spot| spot.pane == *pane).copied())
        .collect();
    Laid { spots, ..laid }
}

/// Lay `tree` from the edge `.0` to the edge `.1` of `span_across` and of
/// `span_down`: a leaf's tile on the whole span, a split's parts side by
/// side along its axis with a divider between each two, across the split's
/// span the other way — and a corner where a divider the parts lay the
/// other way ends on one of the split's: up to the end of the part before
/// it, or from the start of the part after it.
fn place(
    tree: &Tree,
    span_across: (Edge, Edge),
    span_down: (Edge, Edge),
    across: &mut Axis,
    down: &mut Axis,
    laid: &mut Laid,
) {
    match tree {
        Tree::Leaf { pane } => laid.spots.push(Spot {
            pane: *pane,
            left: span_across.0,
            right: span_across.1,
            top: span_down.0,
            bottom: span_down.1,
        }),
        Tree::Split { axis, parts } => {
            let weights: Vec<f64> = parts.iter().map(|part| part.weight).collect();
            let (spans, other) = match axis {
                shape::Axis::Across => (across.weighed(span_across, &weights), span_down),
                shape::Axis::Down => (down.weighed(span_down, &weights), span_across),
            };
            let throughs: Vec<Option<Divider>> = parts
                .windows(2)
                .zip(&spans)
                .map(|(pair, (_, end))| {
                    let (before, after) = (pair[0].tree.places(), pair[1].tree.places());
                    laid.divide(&before, &after, *axis, *end, other)
                })
                .collect();
            // The parts' corners come after the split's, as their dividers do.
            let inner = laid.corners.len();
            let mut in_parts = Vec::with_capacity(parts.len());
            for (part, &span) in parts.iter().zip(&spans) {
                let first = laid.dividers.len();
                match axis {
                    shape::Axis::Across => place(&part.tree, span, span_down, across, down, laid),
                    shape::Axis::Down => place(&part.tree, span_across, span, across, down, laid),
                }
                in_parts.push(first..laid.dividers.len());
            }
            let inner = laid.corners.split_off(inner);
            for (k, through) in throughs.into_iter().enumerate() {
                let Some(through) = through else { continue };
                let (before, after) = (&in_parts[k], &in_parts[k + 1]);
                let (end, start) = (spans[k].1, spans[k + 1].0);
                let other_way = |divider: &&Divider| divider.axis != *axis;
                let arms: Vec<Divider> = laid.dividers[before.clone()]
                    .iter()
                    .filter(other_way)
                    .filter(|divider| divider.to == end)
                    .chain(
                        laid.dividers[after.clone()]
                            .iter()
                            .filter(other_way)
                            .filter(|divider| divider.from == start),
                    )
                    .copied()
                    .collect();
                laid.meet(through, &arms);
            }
            laid.corners.extend(inner);
        }
    }
}

impl Laid {
    /// The divider between the part whose places, in the tree's order, are
    /// `before` and the part after it, whose places are `after`, laid along
    /// `axis`: on the line the part before it ends at, `end`, across the
    /// split's span the other way, `across`. Parts with no place have none.
    /// The divider laid, if any.
    fn divide(
        &mut self,
        before: &[PaneId],
        after: &[PaneId],
        axis: shape::Axis,
        end: Edge,
        across: (Edge, Edge),
    ) -> Option<Divider> {
        let (&before, &after) = before.last().zip(after.first())?;
        let divider = Divider {
            between: Between { before, after },
            axis,
            line: end.line,
            from: across.0,
            to: across.1,
        };
        self.dividers.push(divider);
        Some(divider)
    }

    /// The corners on the divider `through`, where the dividers of the other
    /// axis that end on it, `arms`, meet it: one for each line they stand on
    /// — a T for one arm, a cross for one from each side — in the order the
    /// lines first come, each with its arms in theirs.
    fn meet(&mut self, through: Divider, arms: &[Divider]) {
        let mut lines: Vec<u32> = Vec::new();
        for arm in arms {
            if !lines.contains(&arm.line) {
                lines.push(arm.line);
            }
        }
        for line in lines {
            let met = arms
                .iter()
                .filter(|arm| arm.line == line)
                .map(|arm| arm.between)
                .collect();
            let goes = vec![through.between];
            self.corners.push(match through.axis {
                shape::Axis::Across => Corner {
                    across: goes,
                    down: met,
                },
                shape::Axis::Down => Corner {
                    across: met,
                    down: goes,
                },
            });
        }
    }
}

/// The members on tiles, in the deck's order. A maximized member stands
/// alone, hidden or not: being shown alone is the stronger ask. Otherwise
/// every member that is not hidden, the hidden ones leaving no place behind.
pub(super) fn shown(members: &[PaneId], view: &StageView) -> Vec<PaneId> {
    match view.maximized {
        Some(pane) if members.contains(&pane) => vec![pane],
        _ => members
            .iter()
            .copied()
            .filter(|pane| !view.hidden.contains(pane))
            .collect(),
    }
}

/// The span from the edge `start` to the edge `end` on an axis laid with
/// `lines`, as a form of the box: the end's line and px less the start's.
fn span(lines: &[Line], start: Edge, end: Edge) -> Line {
    let (from, to) = (lines[start.line as usize], lines[end.line as usize]);
    Line {
        of: to.of - from.of,
        px: (to.px + end.px) - (from.px + start.px),
    }
}

/// How far inside a tile's edges its hole stands, px: on its `left`,
/// `top`, `right` and `bottom`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Inset {
    pub(super) left: f64,
    pub(super) top: f64,
    pub(super) right: f64,
    pub(super) bottom: f64,
}

/// Where a tile's hole stands inside it with `chrome`: inside its border
/// on each side, and under its header too at the top. The one rule of a
/// hole's place, for its form ([`hole`]) and for whatever stands in it.
pub(super) fn inset(chrome: &Chrome) -> Inset {
    Inset {
        left: chrome.border,
        top: chrome.border + chrome.header,
        right: chrome.border,
        bottom: chrome.border,
    }
}

/// The hole of a tile `width` by `height` of the box, as a form of the
/// stage's area: the tile less its [`inset`] with `chrome`. The box is the
/// stage's width, and the stage's height less the tray's row, its `shelf`
/// — none while no tray stands: a share of the box's height is that share
/// of the stage's less as much of the shelf. Every hole is made here, in
/// this order, so a hole asked twice is the same to the bit.
fn hole(chrome: &Chrome, shelf: f64, width: Line, height: Line) -> HoleForm {
    let inset = inset(chrome);
    HoleForm {
        width_of: width.of,
        width_px: width.px - (inset.left + inset.right),
        height_of: height.of,
        height_px: height.px - height.of * shelf - (inset.top + inset.bottom),
    }
}

/// One axis of the grid's box: the lines laid on it so far, and the padding
/// at its `start` and `end` and the `gap` the tiles are laid between.
struct Axis {
    start: f64,
    end: f64,
    gap: f64,
    lines: Vec<Line>,
    /// Each count of spans laid so far, with the index of its first
    /// boundary in `lines`.
    laid: Vec<(usize, usize)>,
}

impl Axis {
    fn new(start: f64, end: f64, gap: f64) -> Axis {
        let edge = |of| Line { of, px: 0.0 };
        Axis {
            start,
            end,
            gap,
            lines: vec![edge(0.0), edge(1.0)],
            laid: Vec::new(),
        }
    }

    /// The edges of `k` equal spans from the box's start to its end, `gap`
    /// apart: the first from the start's padding, the last up to the end's,
    /// the rest from and up to the boundaries between them.
    fn split(&mut self, k: usize) -> Vec<(Edge, Edge)> {
        let first = self.boundaries(k);
        let boundary = |j: usize, px| Edge {
            line: index(first + j - 1),
            px,
        };
        (0..k)
            .map(|i| {
                let from = if i == 0 {
                    self.box_start()
                } else {
                    boundary(i, self.gap)
                };
                let to = if i + 1 == k {
                    self.box_end()
                } else {
                    boundary(i + 1, 0.0)
                };
                (from, to)
            })
            .collect()
    }

    /// The edge the box's span starts at: its start line, past the padding.
    fn box_start(&self) -> Edge {
        Edge {
            line: 0,
            px: self.start,
        }
    }

    /// The edge the box's span ends at: its end line, short of the padding.
    fn box_end(&self) -> Edge {
        Edge {
            line: 1,
            px: -self.end,
        }
    }

    /// The edges of spans weighed `weights` from the edge `span.0` to the
    /// edge `span.1`, `gap` apart: the first from `span.0`, the last up to
    /// `span.1`, the rest from and up to the boundaries between them. A
    /// span's share of what the gaps leave is its weight against the sum.
    fn weighed(&mut self, span: (Edge, Edge), weights: &[f64]) -> Vec<(Edge, Edge)> {
        let (from, to) = span;
        let (a, b) = (self.form(from), self.form(to));
        let k = weights.len();
        let total: f64 = weights.iter().sum();
        let gaps = (k as f64 - 1.0) * self.gap;
        // Boundary j (1 ≤ j < k), the end of span j − 1: the share `f` of
        // the spans before it, past the start and the gaps before it.
        let mut before = 0.0;
        let mut ends = Vec::with_capacity(k.saturating_sub(1));
        for (j, weight) in weights.iter().take(k.saturating_sub(1)).enumerate() {
            before += weight;
            let f = before / total;
            ends.push(self.line(Line {
                of: a.of + f * (b.of - a.of),
                px: a.px + f * (b.px - a.px - gaps) + j as f64 * self.gap,
            }));
        }
        (0..k)
            .map(|i| {
                let start = match i {
                    0 => from,
                    _ => Edge {
                        line: ends[i - 1],
                        px: self.gap,
                    },
                };
                let end = if i + 1 == k {
                    to
                } else {
                    Edge {
                        line: ends[i],
                        px: 0.0,
                    }
                };
                (start, end)
            })
            .collect()
    }

    /// The form `edge` stands at: its line's, `px` past it.
    fn form(&self, edge: Edge) -> Line {
        at(&self.lines, edge)
    }

    /// The index of `line`: of the line laid already whose form is the same
    /// to the bit, or of `line`, laid now.
    fn line(&mut self, line: Line) -> u32 {
        let same = |laid: &Line| {
            laid.of.to_bits() == line.of.to_bits() && laid.px.to_bits() == line.px.to_bits()
        };
        if let Some(at) = self.lines.iter().position(same) {
            return index(at);
        }
        self.lines.push(line);
        index(self.lines.len() - 1)
    }

    /// The index in `lines` of boundary 1 of `k` spans. Boundary `j`
    /// (`1 ≤ j < k`) is the end of span `j − 1`: at `j/k` of the box, less
    /// the paddings and gaps that share the box with the spans. Laid once
    /// for each `k`: every run of `k` spans shares them.
    fn boundaries(&mut self, k: usize) -> usize {
        if let Some(&(_, first)) = self.laid.iter().find(|(count, _)| *count == k) {
            return first;
        }
        let first = self.lines.len();
        let (a, b, g) = (self.start, self.end, self.gap);
        let n = k as f64;
        for j in (1..k).map(|j| j as f64) {
            self.lines.push(Line {
                of: j / n,
                px: a + (j - 1.0) * g - j * (a + b + (n - 1.0) * g) / n,
            });
        }
        self.laid.push((k, first));
        first
    }
}

/// A line's index as an edge names it. A frame holds a handful of lines.
fn index(line: usize) -> u32 {
    u32::try_from(line).expect("a frame holds fewer lines than u32 counts")
}
