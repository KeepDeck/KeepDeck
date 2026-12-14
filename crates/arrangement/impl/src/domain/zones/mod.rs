//! A tile moved by its header: where on each other tile a release swaps the
//! two or stands the moved one beside it, and what each release lays — laid
//! once at the press for the page to find the cursor's zone in at every
//! frame of the drag; and the same outcome for the machine, laid again on
//! the shape as it stands when the release is written.
//!
//! The rules it holds:
//!
//! - THE ZONES ARE THE PRESS'S. They are laid in the picture the stage shows
//!   at the press — the one a divider's gesture is laid in ([`gesture`]) —
//!   in CSS px of the grid's box at the stage's area, each edge where the
//!   tiles' CSS draws it: on its line's form at the box's size, its px past
//!   it.
//! - A TILE IS SIX ZONES. Its header and its centre swap; a strip along each
//!   edge of its hole, [`STRIP_SHARE`] of the hole deep from the hole's edge
//!   but never deeper than [`STRIP`], its border with it, stands the moved
//!   tile beside it on that side. The left and right strips run the body's
//!   whole height, the top and bottom ones lie between them. The six cover
//!   the tile with no gap and no overlap — a tile too small for its border
//!   and header too, its hole of no size inside it; the moved tile has none,
//!   nor have the grid's gaps and padding.
//! - A SWAP TRADES TWO LEAVES: the two panes trade places, each share stays
//!   where it was.
//! - BESIDE HALVES THE TARGET. The moved tile leaves its place, its group
//!   closing up, and the target is split along the side's axis with it on
//!   that side ([`Tree::split_with`]).
//! - BESIDE WHERE IT STANDS STAYS. A moved tile that stands on that side of
//!   the target already — the part next to it in its group along that axis,
//!   as the frame shows the tree — changes nothing. Any other release lays
//!   another tree: a swap of two panes, or one beside a tile it is not next
//!   to on that side.
//! - A RELEASE LAYS WHAT THE MACHINE WRITES. The tree a release lays is
//!   the team's shape once the machine reconciles it with the members, as
//!   it reconciles every tree a gesture lays — the even grid, if that is
//!   what it is — and is laid as that shape. One that leaves the shape as
//!   it stands changes nothing.
//! - NO HALF UNDER THE LEAST SIZE. Beside, a release that leaves either half
//!   — the target or the moved tile — fewer columns or rows than [`LEAST`]
//!   at the stage's area has no room, and changes nothing.
//! - A ZONE SAYS WHAT IT CHANGES: each tile a release lays at other edges or
//!   with another hole ([`changed`]), where it lands and the grid it holds
//!   there.
//! - THE MACHINE ASKS THE SAME. [`moved`] lays a release by the rules above on
//!   the shape as it stands; a pair no longer on two tiles of its picture is
//!   gone.
//!
//! [`gesture`]: super::gesture
//! [`LEAST`]: super::gesture::LEAST
//! [`changed`]: super::frame::changed

#[cfg(test)]
pub(crate) mod tests;

use keepdeck_lifecycle_api::PaneId;
use keepdeck_terminal_api::{cells_in, CellFacts, Grid, StageArea};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::chrome::Chrome;
use super::frame::{cells_at, changed, inset, lay, Frame, FrameAsk, Tile};
use super::gesture::{lines_of, picture, px, Picture, LEAST};
use super::machine::State;
use super::shape::{Axis, Shape, Side, Tree};

/// The deepest a strip along a hole's edge goes, px.
const STRIP: f64 = 32.0;

/// The share of the hole's extent across it a strip goes, short of
/// [`STRIP`].
const STRIP_SHARE: f64 = 0.25;

/// What the page asks of a tile pressed by its header: the team's `frame`
/// as the stage shows it, the stage's `area`, and the tile moved, its
/// `source`.
#[derive(Clone, Debug, PartialEq, Deserialize, TS)]
#[ts(export, export_to = "arrangement/")]
pub struct ZonesAsk {
    pub frame: FrameAsk,
    pub area: StageArea,
    pub source: PaneId,
}

/// A move's zones: the picture of the press — its `frame`, each tile with
/// its cells at the area asked — the tile moved, its `source`, where it
/// stands (`source_tile`), and the zones of each other tile of the frame,
/// its `targets`, in the frame's order.
#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "arrangement/")]
pub struct Zones {
    pub frame: Frame,
    pub source: PaneId,
    pub source_tile: BoxRect,
    pub targets: Vec<Target>,
}

/// A tile a move may be released on: the tile of `pane`, where it stands
/// (`tile`), and its `zones`, which cover it.
#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[ts(export, export_to = "arrangement/")]
pub struct Target {
    pub pane: PaneId,
    pub tile: BoxRect,
    pub zones: Vec<Zone>,
}

/// Where on a target a release does one thing: `how` it moves the source,
/// the `rects` it is released in — a swap's header and centre, a strip
/// beside — and what it `lands`.
#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[ts(export, export_to = "arrangement/")]
pub struct Zone {
    pub how: How,
    pub rects: Vec<BoxRect>,
    pub lands: Lands,
}

/// How a release moves the source: trades places with the target
/// (`swap`), or stands beside it on its `left`, `right`, `above` or
/// `below`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "arrangement/")]
pub enum How {
    Swap,
    Left,
    Right,
    Above,
    Below,
}

impl How {
    /// The axis a release beside splits the target along, and the side of
    /// it the source stands on — none for a swap.
    fn beside(self) -> Option<(Axis, Side)> {
        match self {
            How::Swap => None,
            How::Left => Some((Axis::Across, Side::Before)),
            How::Right => Some((Axis::Across, Side::After)),
            How::Above => Some((Axis::Down, Side::Before)),
            How::Below => Some((Axis::Down, Side::After)),
        }
    }
}

/// What a release in a zone does: lays the `tiles` that change anew
/// (`moves`), changes nothing (`stays`), or has no room for a half
/// (`noRoom`) and changes nothing.
#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "arrangement/")]
pub enum Lands {
    Moves { tiles: Vec<Landed> },
    Stays,
    NoRoom,
}

/// A tile a release lays anew: the tile of `pane`, where it lands
/// (`rect`), and the `grid` it holds there.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, TS)]
#[ts(export, export_to = "arrangement/")]
pub struct Landed {
    pub pane: PaneId,
    pub rect: BoxRect,
    pub grid: Grid,
}

/// A rectangle in CSS px of the grid's box at the stage's area, from its
/// top left: its left and right edges across, its top and bottom down. A
/// point on its left or top edge is in it, one on its right or bottom edge
/// is not.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, TS)]
#[ts(export, export_to = "arrangement/")]
pub struct BoxRect {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}

/// Why no zones are given.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "arrangement/")]
pub enum ZonesRefusal {
    /// The page has not handed its chrome over yet: there is no frame.
    NoChrome,
    /// The display has not told the cell: no grid can be counted.
    NoCell,
    /// The tile asked to move stands on no tile of a picture a move is
    /// laid in.
    NoSource,
}

/// What a release of a move lays on the shape as it stands: the team's
/// `Shape` as the machine writes it; nothing (`Stays`); nothing, as a half
/// would be under the least size (`NoRoom`); or nothing, as the source or
/// the target stands on no tile of its picture, or they are one
/// (`PairGone`).
#[derive(Clone, Debug, PartialEq)]
pub enum Moved {
    Shape(Shape),
    Stays,
    NoRoom,
    PairGone,
}

/// A team's shape as a move is laid on it: as it stands (`shape`), and
/// how the machine writes a tree a release lays (`settle`) — reconciled
/// with the team's members, the even grid if that is what it is.
pub struct Standing<'a> {
    pub shape: &'a Shape,
    pub settle: &'a dyn Fn(Tree) -> Shape,
}

/// The zones of the tile `ask` names, as of the arrangement's `state`: laid
/// in the picture the stage shows the team in — its shape as `state`
/// reconciles it with the members asked, with its chrome — at the stage's
/// area, each grid counted with `state`'s cell.
pub fn zones(state: &State, ask: &ZonesAsk) -> Result<Zones, ZonesRefusal> {
    let chrome = state.chrome.as_ref().ok_or(ZonesRefusal::NoChrome)?;
    let cell = state.cell.as_ref().ok_or(ZonesRefusal::NoCell)?;
    let (team, members) = (&ask.frame.team, &ask.frame.members);
    let shape = state.shape_of(team, members);
    let settle = |tree| state.reconciled(team, &Shape::Custom(tree), members);
    let standing = Standing {
        shape: &shape,
        settle: &settle,
    };
    let picture = picture(chrome, &shape, &ask.frame).ok_or(ZonesRefusal::NoSource)?;
    let source = tile_of(&picture.frame, ask.source).ok_or(ZonesRefusal::NoSource)?;
    let rect = |tile: &Tile| rect_of(&picture.frame, tile, &ask.area, picture.shelf);
    let source_tile = rect(source);
    let targets = picture
        .frame
        .tiles
        .iter()
        .filter(|tile| tile.pane != ask.source)
        .map(|tile| {
            let at = rect(tile);
            Target {
                pane: tile.pane,
                tile: at,
                zones: six(at, chrome)
                    .into_iter()
                    .map(|(how, rects)| Zone {
                        how,
                        rects,
                        lands: lands(&picture, &standing, chrome, cell, ask, tile.pane, how),
                    })
                    .collect(),
            }
        })
        .collect();
    Ok(Zones {
        frame: cells_at(picture.frame, &ask.area, cell),
        source: ask.source,
        source_tile,
        targets,
    })
}

/// What a release of the move `ask` names on `target`, `how`, lays on a
/// team `standing` so — laid with `chrome` in the picture the stage shows,
/// counted at the stage's area with `cell` — by the rules its zone was laid
/// by.
pub fn moved(
    standing: &Standing,
    chrome: &Chrome,
    cell: &CellFacts,
    ask: &ZonesAsk,
    target: PaneId,
    how: How,
) -> Moved {
    let Some(picture) = picture(chrome, standing.shape, &ask.frame) else {
        return Moved::PairGone;
    };
    let on = |pane| tile_of(&picture.frame, pane).is_some();
    if target == ask.source || !on(ask.source) || !on(target) {
        return Moved::PairGone;
    }
    match landing(&picture, standing, chrome, cell, ask, target, how) {
        Landing::Lays { shape, .. } => Moved::Shape(shape),
        Landing::Stays => Moved::Stays,
        Landing::NoRoom => Moved::NoRoom,
    }
}

/// What a release lays: the team's `shape` as the machine writes it, and
/// the frame `after` it, laid as the picture was; nothing; or nothing,
/// there being no room for a half.
enum Landing {
    Lays { shape: Shape, after: Frame },
    Stays,
    NoRoom,
}

/// What a release of the source `ask` names on `target`, `how`, lays on
/// the tree of `picture`, of a team `standing` so: the two traded, or the
/// source standing beside the target — written as the machine writes it,
/// laid with `chrome` as the picture was, each half counted at the stage's
/// area with `cell`. The one rule for the zones and for the machine; the
/// source and the target stand on two tiles of the picture.
fn landing(
    picture: &Picture,
    standing: &Standing,
    chrome: &Chrome,
    cell: &CellFacts,
    ask: &ZonesAsk,
    target: PaneId,
    how: How,
) -> Landing {
    let source = ask.source;
    let mut tree = picture.tree.clone();
    match how.beside() {
        None => tree.swap(source, target),
        Some((axis, side)) => {
            if stands_beside(&picture.shown, target, source, axis, side) {
                return Landing::Stays;
            }
            let Some(kept) = tree.keep(&|pane| pane != source) else {
                return Landing::Stays;
            };
            tree = kept;
            tree.split_with(target, source, axis, side);
        }
    }
    let shape = (standing.settle)(tree);
    if shape == *standing.shape {
        return Landing::Stays;
    }
    let after = lay(chrome, &ask.frame.members, &ask.frame.view, &shape);
    let under_least = |pane| {
        tile_of(&after, pane).is_some_and(|tile| {
            let grid = cells_in(&tile.hole, &ask.area, cell).grid;
            grid.cols < LEAST.cols || grid.rows < LEAST.rows
        })
    };
    if how.beside().is_some() && (under_least(target) || under_least(source)) {
        return Landing::NoRoom;
    }
    Landing::Lays { shape, after }
}

/// What a release of the move `ask` names on `target`, `how`, lands on a
/// team `standing` so, for the zone: each tile it lays at other edges or
/// with another hole than `picture`'s frame — in the deck's order — where
/// it lands at the stage's area and the grid it holds there, counted with
/// `cell`.
fn lands(
    picture: &Picture,
    standing: &Standing,
    chrome: &Chrome,
    cell: &CellFacts,
    ask: &ZonesAsk,
    target: PaneId,
    how: How,
) -> Lands {
    match landing(picture, standing, chrome, cell, ask, target, how) {
        Landing::Lays { after, .. } => {
            let moved = changed(&picture.frame, &after);
            Lands::Moves {
                tiles: after
                    .tiles
                    .iter()
                    .filter(|tile| moved.contains(&tile.pane))
                    .map(|tile| Landed {
                        pane: tile.pane,
                        rect: rect_of(&after, tile, &ask.area, picture.shelf),
                        grid: cells_in(&tile.hole, &ask.area, cell).grid,
                    })
                    .collect(),
            }
        }
        Landing::Stays => Lands::Stays,
        Landing::NoRoom => Lands::NoRoom,
    }
}

/// Whether `source` stands on `side` of `target` along `axis` in `tree`
/// already: `target`'s group is a split along `axis`, and the part next to
/// `target`'s on that side is `source`'s leaf.
fn stands_beside(tree: &Tree, target: PaneId, source: PaneId, axis: Axis, side: Side) -> bool {
    let Some(Tree::Split { axis: along, parts }) = tree.group_of(target) else {
        return false;
    };
    let leaf = |pane| Tree::Leaf { pane };
    let Some(at) = parts.iter().position(|part| part.tree == leaf(target)) else {
        return false;
    };
    let next = match side {
        Side::Before => at.checked_sub(1),
        Side::After => Some(at + 1),
    };
    *along == axis
        && next
            .and_then(|k| parts.get(k))
            .is_some_and(|part| part.tree == leaf(source))
}

/// The tile of `pane` in `frame`, if it stands on one.
fn tile_of(frame: &Frame, pane: PaneId) -> Option<&Tile> {
    frame.tiles.iter().find(|tile| tile.pane == pane)
}

/// Where `tile` of `frame` stands in the grid's box at the stage's `area`
/// — the box the stage less the tray's row, its `shelf`, down: each edge on
/// its line's form at the box's size, its px past it, as its CSS draws it.
fn rect_of(frame: &Frame, tile: &Tile, area: &StageArea, shelf: f64) -> BoxRect {
    let (across, width) = lines_of(frame, Axis::Across, area, shelf);
    let (down, height) = lines_of(frame, Axis::Down, area, shelf);
    BoxRect {
        left: px(across, width, tile.left),
        top: px(down, height, tile.top),
        right: px(across, width, tile.right),
        bottom: px(down, height, tile.bottom),
    }
}

/// The six zones of a tile standing at `tile`, its hole where `chrome`
/// stands it inside the tile ([`inset`]): the header and the centre, which
/// swap, and the strip along each edge of the hole — left, right, top,
/// bottom — each with what it does. A tile too small for its border and
/// header has a hole of no size inside it, and its zones stay on it.
fn six(tile: BoxRect, chrome: &Chrome) -> [(How, Vec<BoxRect>); 5] {
    let inset = inset(chrome);
    let (left, top) = (
        (tile.left + inset.left).min(tile.right),
        (tile.top + inset.top).min(tile.bottom),
    );
    let hole = BoxRect {
        left,
        top,
        right: (tile.right - inset.right).max(left),
        bottom: (tile.bottom - inset.bottom).max(top),
    };
    let deep = |extent: f64| (STRIP_SHARE * extent).min(STRIP);
    let (dx, dy) = (deep(hole.right - hole.left), deep(hole.bottom - hole.top));
    let rect = |left, top, right, bottom| BoxRect {
        left,
        top,
        right,
        bottom,
    };
    let (inner_left, inner_right) = (hole.left + dx, hole.right - dx);
    let (inner_top, inner_bottom) = (hole.top + dy, hole.bottom - dy);
    [
        (
            How::Swap,
            vec![
                rect(tile.left, tile.top, tile.right, hole.top),
                rect(inner_left, inner_top, inner_right, inner_bottom),
            ],
        ),
        (
            How::Left,
            vec![rect(tile.left, hole.top, inner_left, tile.bottom)],
        ),
        (
            How::Right,
            vec![rect(inner_right, hole.top, tile.right, tile.bottom)],
        ),
        (
            How::Above,
            vec![rect(inner_left, hole.top, inner_right, inner_top)],
        ),
        (
            How::Below,
            vec![rect(inner_left, inner_bottom, inner_right, tile.bottom)],
        ),
    ]
}
