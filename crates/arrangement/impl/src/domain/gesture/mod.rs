//! A divider's gesture: how the boundary the person drags follows the
//! cursor, laid once at the press as a track the page reads at every frame
//! of the drag — where the boundary stands at each px of the cursor's
//! travel, from where a release minimizes a side, which tile edges and
//! dividers ride the boundary, and each moving tile's grid as it goes.
//!
//! The rules it holds:
//!
//! - THE TRACK IS THE PRESS'S. It is laid in the frame the stage shows at the
//!   press — the frame the same ask lays from the same state — at the
//!   stage's area, with the display's cell; the even grid and a row this
//!   build cannot read as the tree [`fix`] makes of the picture.
//! - A STOP AT [`STOP`]. Where the side the boundary goes toward first holds
//!   [`STOP`] — 40 columns across, 8 rows down — its tile that gets there
//!   first, the boundary stands for [`STOP_HOLD`] px of the cursor's travel,
//!   then catches the cursor up over [`STOP_CATCH`] px, faster by as much.
//!   A stop nearer than [`STOP_CLEAR`] to the press or to the least size is
//!   skipped.
//! - THE LEAST SIZE IS [`LEAST`]: 20 columns across, 4 rows down, in the
//!   window the divider is pressed in. The boundary goes no further than
//!   where a tile of the side first holds it; [`PAST`] px of the cursor's
//!   travel past the point it got there, a release minimizes every member
//!   of the side. A side at its least size or below at the press: the
//!   boundary does not go that way, and [`PAST`] px of travel minimize it.
//! - THE CURSOR'S PLACE IS THE STATE. Where the boundary stands, and what a
//!   release does, is a function of the cursor's travel from the press:
//!   going back retraces the way.
//! - ONE LINE MOVES TOGETHER. The dividers of the pressed one's axis whose
//!   lines stand within [`LINK`] of its own at the stage's area and that
//!   continue one of them across a gap move with it, on and on — unless it
//!   moves alone.
//! - THE CELLS ARE THE TERMINAL'S COUNT. Each size a tile holds is the
//!   terminal api's: its grid counted as [`cells_of`] counts it, the least
//!   hole that holds a grid as [`hole_for`] finds it.
//!
//! [`fix`]: super::fix::fix

#[cfg(test)]
mod tests;

use keepdeck_lifecycle_api::PaneId;
use keepdeck_terminal_api::{cells_of, hole_for, CellFacts, Grid, StageArea};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::fix::fix;
use super::frame::{lay, Between, Divider, Edge, Frame, FrameAsk, Line};
use super::machine::State;
use super::shape::{Axis, Part, Shape, Tree};

/// The least size a gesture leaves a tile: 20 columns across, 4 rows down.
const LEAST: Grid = Grid { cols: 20, rows: 4 };

/// The stop on the way there: 40 columns across, 8 rows down.
const STOP: Grid = Grid { cols: 40, rows: 8 };

/// How far the cursor travels on while the boundary stands at the stop, px.
const STOP_HOLD: f64 = 24.0;

/// How far the cursor travels while the boundary catches it up after the
/// stop, px: the boundary goes the hold's px and these together over them.
const STOP_CATCH: f64 = 24.0;

/// A stop nearer than this to the press or to the least size is skipped, px.
const STOP_CLEAR: f64 = 24.0;

/// How far the cursor travels past where the boundary got to the least
/// size before a release minimizes the side, px.
const PAST: f64 = 24.0;

/// Boundaries whose lines stand this near at the stage's area are one, px.
const LINK: f64 = 1.0;

/// A side's tiles whose least size the boundary meets within this of where
/// it meets the first one's are the ones the stop and the least size are
/// of, px.
const HOLDER: f64 = 0.5;

/// What the page asks of a divider it pressed: the team's `frame` as the
/// stage shows it, the stage's `area`, the divider — the members it stands
/// `between` — and whether it moves `alone` (⌥) or with the boundaries
/// linked to it.
#[derive(Clone, Debug, PartialEq, Deserialize, TS)]
#[ts(export, export_to = "arrangement/")]
pub struct TrackAsk {
    pub frame: FrameAsk,
    pub area: StageArea,
    pub between: Between,
    pub alone: bool,
}

/// A divider's track: everything the page needs to follow the cursor
/// without asking again — laid from the state of version `rev`. The
/// boundary's travel from the press, `by`, is negative toward the part
/// before it and positive toward the part after.
#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[ts(export, export_to = "arrangement/")]
pub struct Track {
    #[ts(type = "number")]
    pub rev: u64,
    /// The axis of the boundary's split: `across`, the boundary is a
    /// vertical line moving across the box.
    pub axis: Axis,
    /// The gesture's own line, as it stands at the press: the line of the
    /// divider pressed.
    pub line: Line,
    /// The tile edges that ride the gesture's line.
    pub riders: Vec<Rider>,
    /// The dividers that ride it: the one pressed, then those linked to it.
    pub moving: Vec<Between>,
    /// The boundary going toward the part before it.
    pub before: Way,
    /// The boundary going toward the part after it.
    pub after: Way,
    /// Each moving tile's grid as `by` goes, in the deck's order.
    pub grids: Vec<TileGrids>,
}

/// A tile's `edge` that stands on the gesture's line: the tile of `pane`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, TS)]
#[ts(export, export_to = "arrangement/")]
pub struct Rider {
    pub pane: PaneId,
    pub edge: TileEdge,
}

/// One of a tile's four edges.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "arrangement/")]
pub enum TileEdge {
    Left,
    Right,
    Top,
    Bottom,
}

/// The boundary's way toward one side, the side that shrinks as it goes —
/// every length a travel from the press, in px.
#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[ts(export, export_to = "arrangement/")]
pub struct Way {
    /// The boundary's travel against the cursor's, `d`: pieces of a line,
    /// each from the cursor's travel `from` on, the boundary at
    /// `at + rate · (d − from)` — and never past `least`.
    pub pieces: Vec<Piece>,
    /// The boundary's travel the stop holds it at; none — skipped.
    pub stop: Option<f64>,
    /// The boundary's travel at the side's least size: no further.
    pub least: f64,
    /// The cursor's travel from which a release minimizes the side.
    pub past: f64,
    /// The members a release past it minimizes: the side's, in the deck's
    /// order.
    pub side: Vec<PaneId>,
    /// The side's tiles the stop and the least size are of, in the deck's
    /// order.
    pub holders: Vec<PaneId>,
}

/// A piece of a way: from the cursor's travel `from` on, the boundary at
/// `at + rate · (d − from)`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, TS)]
#[ts(export, export_to = "arrangement/")]
pub struct Piece {
    pub from: f64,
    pub at: f64,
    pub rate: f64,
}

/// A moving tile's grids as the boundary goes: the tile of `pane`, its
/// `grids` by ascending `from`.
#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[ts(export, export_to = "arrangement/")]
pub struct TileGrids {
    pub pane: PaneId,
    pub grids: Vec<GridFrom>,
}

/// The `grid` a tile holds from the boundary's travel `from` on, `by`
/// signed — up to the next one's `from`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, TS)]
#[ts(export, export_to = "arrangement/")]
pub struct GridFrom {
    pub from: f64,
    pub grid: Grid,
}

/// Why no track is given.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "arrangement/")]
pub enum TrackRefusal {
    /// The page has not handed its chrome over yet: there is no frame.
    NoChrome,
    /// The display has not told the cell: no size can be counted.
    NoCell,
    /// The frame has no divider between the members asked.
    NoDivider,
}

/// The track of the divider `ask` names, as of the arrangement's `state`
/// of version `rev`: laid in the frame the stage shows the team in — its
/// shape as `state` reconciles it with the members asked, with its chrome —
/// at the stage's area, counted with `state`'s cell.
pub fn track(state: &State, rev: u64, ask: &TrackAsk) -> Result<Track, TrackRefusal> {
    let chrome = state.chrome.as_ref().ok_or(TrackRefusal::NoChrome)?;
    let cell = state.cell.as_ref().ok_or(TrackRefusal::NoCell)?;
    let asked = &ask.frame;
    let shape = state.shape_of(&asked.team, &asked.members);
    let laid = lay(chrome, &asked.members, &asked.view, &shape);
    let shown: Vec<PaneId> = laid.tiles.iter().map(|tile| tile.pane).collect();
    let tree = match &shape {
        Shape::Custom(tree) => Some(tree.clone()),
        Shape::Even | Shape::Unreadable(_) => fix(&asked.members, &shown),
    }
    .and_then(|tree| tree.keep(&|pane| shown.contains(&pane)))
    .ok_or(TrackRefusal::NoDivider)?;
    let pressed = laid
        .dividers
        .iter()
        .find(|divider| divider.between == ask.between)
        .ok_or(TrackRefusal::NoDivider)?;
    let shelf = if laid.tray { chrome.tray_row } else { 0.0 };
    let moving = if ask.alone {
        vec![*pressed]
    } else {
        linked(&laid, pressed, chrome.gap, &ask.area, shelf)
    };
    let motions = motions(&tree, &moving);
    if motions.is_empty() {
        return Err(TrackRefusal::NoDivider);
    }
    let axis = pressed.axis;
    let tiles = moving_tiles(&laid, &motions, &ask.area);
    let before = way(&tiles, axis, -1.0, cell);
    let after = way(&tiles, axis, 1.0, cell);
    let grids = tiles
        .iter()
        .map(|tile| TileGrids {
            pane: tile.pane,
            grids: tile.grids(axis, -before.least, after.least, cell),
        })
        .collect();
    let lines = match axis {
        Axis::Across => &laid.across,
        Axis::Down => &laid.down,
    };
    Ok(Track {
        rev,
        axis,
        line: lines[pressed.line as usize],
        riders: tiles
            .iter()
            .filter_map(|tile| {
                tile.edge.map(|edge| Rider {
                    pane: tile.pane,
                    edge,
                })
            })
            .collect(),
        moving: moving.iter().map(|divider| divider.between).collect(),
        before,
        after,
        grids,
    })
}

/// The dividers of `frame` that move with `pressed`: it, then each of its
/// axis whose line stands within [`LINK`] of its own at the stage's `area`
/// and that continues one of them across a `gap` — on and on. The box is
/// the stage less the tray's row, its `shelf`, down.
fn linked(
    frame: &Frame,
    pressed: &Divider,
    gap: f64,
    area: &StageArea,
    shelf: f64,
) -> Vec<Divider> {
    let (lines, size) = match pressed.axis {
        Axis::Across => (&frame.across, area.width),
        Axis::Down => (&frame.down, area.height - shelf),
    };
    let at = |divider: &Divider| {
        let line = lines[divider.line as usize];
        line.of * size + line.px
    };
    let mut moving = vec![*pressed];
    let mut next = 0;
    while let Some(&one) = moving.get(next) {
        for other in &frame.dividers {
            if other.axis == pressed.axis
                && !moving.contains(other)
                && (at(other) - at(pressed)).abs() <= LINK
                && continues(&one, other, gap)
            {
                moving.push(*other);
            }
        }
        next += 1;
    }
    moving
}

/// Whether `a` and `b` are one line across a `gap`: one ends where the gap
/// before the other starts.
fn continues(a: &Divider, b: &Divider, gap: f64) -> bool {
    let across = |end: Edge, start: Edge| end.line == start.line && end.px + gap == start.px;
    across(a.to, b.from) || across(b.to, a.from)
}

/// The parts of the split of `tree` the members `between` stand in side by
/// side, and the part of the one before: the split whose part `j` holds
/// `before` and whose part `j + 1` holds `after`. None when no split does.
fn pair_in(tree: &Tree, between: Between) -> Option<(&[Part], usize)> {
    let Tree::Split { parts, .. } = tree else {
        return None;
    };
    let part_of = |pane| {
        parts
            .iter()
            .position(|part| part.tree.places().contains(&pane))
    };
    let (before, after) = (part_of(between.before)?, part_of(between.after)?);
    if before == after {
        return pair_in(&parts[before].tree, between);
    }
    (after == before + 1).then_some((parts.as_slice(), before))
}

/// How the tiles of `tree` move as the boundaries of the dividers `moving`
/// go: each divider's part before it grows as its boundary goes toward the
/// part after it, which shrinks — its edges on the boundary riding it.
fn motions(tree: &Tree, moving: &[Divider]) -> Vec<Motion> {
    let mut motions = Vec::new();
    for divider in moving {
        let Some((parts, j)) = pair_in(tree, divider.between) else {
            continue;
        };
        let (end, start) = match divider.axis {
            Axis::Across => (TileEdge::Right, TileEdge::Left),
            Axis::Down => (TileEdge::Bottom, TileEdge::Top),
        };
        let axis = divider.axis;
        moves(&parts[j].tree, axis, 1.0, Some(end), &mut motions);
        moves(&parts[j + 1].tree, axis, -1.0, Some(start), &mut motions);
    }
    motions
}

/// The tiles of `laid` that move by their `motions`, in the deck's order,
/// each with its hole at the stage's `area`.
fn moving_tiles(laid: &Frame, motions: &[Motion], area: &StageArea) -> Vec<Moving> {
    laid.tiles
        .iter()
        .filter_map(|tile| {
            let motion = motions
                .iter()
                .find(|motion| motion.pane == tile.pane && motion.rate != 0.0)?;
            let hole = tile.hole;
            Some(Moving {
                pane: tile.pane,
                rate: motion.rate,
                edge: motion.edge,
                width: hole.width_of * area.width + hole.width_px,
                height: hole.height_of * area.height + hole.height_px,
            })
        })
        .collect()
}

/// How a tile moves with the boundary: the tile of `pane`, the px its
/// extent along the boundary's axis grows for each px the boundary goes
/// toward the part after it (`rate`, negative as it shrinks), and its edge
/// on the boundary's line, if one stands there.
struct Motion {
    pane: PaneId,
    rate: f64,
    edge: Option<TileEdge>,
}

/// Each tile of `tree`, laid on a span along `axis` that grows by `rate` px
/// for each px the boundary goes, its `edge` on the boundary's line while
/// the walk keeps to the part that edge stands in: a split along `axis`
/// shares the span's growth among its parts by their weights, the last of
/// them ending on the line, the first starting at it; a split the other way
/// gives each part the whole of it.
fn moves(tree: &Tree, axis: Axis, rate: f64, edge: Option<TileEdge>, out: &mut Vec<Motion>) {
    match tree {
        Tree::Leaf { pane } => match out.iter_mut().find(|motion| motion.pane == *pane) {
            Some(motion) => {
                motion.rate += rate;
                motion.edge = motion.edge.or(edge);
            }
            None => out.push(Motion {
                pane: *pane,
                rate,
                edge,
            }),
        },
        Tree::Split { axis: along, parts } if *along == axis => {
            let total: f64 = parts.iter().map(|part| part.weight).sum();
            let last = parts.len().saturating_sub(1);
            for (k, part) in parts.iter().enumerate() {
                let on = match edge {
                    Some(TileEdge::Right | TileEdge::Bottom) => k == last,
                    Some(TileEdge::Left | TileEdge::Top) => k == 0,
                    None => false,
                };
                let share = rate * part.weight / total;
                moves(&part.tree, axis, share, edge.filter(|_| on), out);
            }
        }
        Tree::Split { parts, .. } => {
            for part in parts {
                moves(&part.tree, axis, rate, edge, out);
            }
        }
    }
}

/// A tile that moves with the boundary, at the press: the tile of `pane`,
/// its `rate` and its `edge` on the line as its [`Motion`] has them, and its
/// hole's `width` and `height` at the stage's area, in px.
struct Moving {
    pane: PaneId,
    rate: f64,
    edge: Option<TileEdge>,
    width: f64,
    height: f64,
}

impl Moving {
    /// The hole's extent along `axis` at the press.
    fn extent(&self, axis: Axis) -> f64 {
        along(axis, (self.width, self.height))
    }

    /// The boundary's travel `by` at which the hole's extent along `axis`
    /// is `extent`.
    fn reaches(&self, axis: Axis, extent: f64) -> f64 {
        (extent - self.extent(axis)) / self.rate
    }

    /// The grid the hole holds with its extent along `axis` at `extent`.
    fn grid_at(&self, axis: Axis, extent: f64, cell: &CellFacts) -> Grid {
        match axis {
            Axis::Across => cells_of(extent, self.height, cell).grid,
            Axis::Down => cells_of(self.width, extent, cell).grid,
        }
    }

    /// The grids the tile holds as the boundary goes from `lo` to `hi`, by
    /// ascending travel: the one at `lo`, then each the tile comes to hold,
    /// from where it first holds it. A tile that shrinks holds a grid up to
    /// and at the very travel it leaves it at: the next one starts a float
    /// past it.
    fn grids(&self, axis: Axis, lo: f64, hi: f64, cell: &CellFacts) -> Vec<GridFrom> {
        let at = |by: f64| self.grid_at(axis, self.extent(axis) + self.rate * by, cell);
        let need = |n: u16| along(axis, hole_for(Grid { cols: n, rows: n }, cell));
        let (first, last) = (count(axis, at(lo)), count(axis, at(hi)));
        let mut grids = vec![GridFrom {
            from: lo,
            grid: at(lo),
        }];
        if self.rate > 0.0 {
            grids.extend((first.saturating_add(1)..=last).map(|n| GridFrom {
                from: self.reaches(axis, need(n)),
                grid: self.grid_at(axis, need(n), cell),
            }));
        } else {
            grids.extend((last..first).rev().map(|n| GridFrom {
                from: self.reaches(axis, need(n + 1)).next_up(),
                grid: self.grid_at(axis, need(n), cell),
            }));
        }
        grids.retain(|step| step.from <= hi);
        grids
    }
}

/// The boundary's way toward the side `toward` names — the part after it
/// for 1, before it for −1 — of the tiles that move along `axis`: the side
/// is the tiles that shrink as it goes, each of them counted with `cell`.
fn way(tiles: &[Moving], axis: Axis, toward: f64, cell: &CellFacts) -> Way {
    let side: Vec<&Moving> = tiles
        .iter()
        .filter(|tile| tile.rate * toward < 0.0)
        .collect();
    let need = |grid| along(axis, hole_for(grid, cell));
    let travel = |tile: &Moving, grid| tile.reaches(axis, need(grid)) * toward;
    let first = |grid| {
        side.iter()
            .map(|tile| travel(tile, grid))
            .fold(f64::INFINITY, f64::min)
    };
    let (stop, nearest) = (first(STOP), first(LEAST));
    let least = nearest.max(0.0);
    let stop = (stop >= STOP_CLEAR && least - stop >= STOP_CLEAR).then_some(stop);
    let path = path(stop);
    let reached = reach(&path, least);
    Way {
        pieces: path
            .into_iter()
            .enumerate()
            .filter(|(k, piece)| *k == 0 || piece.from < reached)
            .map(|(_, piece)| piece)
            .collect(),
        stop,
        least,
        past: reached + PAST,
        side: side.iter().map(|tile| tile.pane).collect(),
        holders: side
            .iter()
            .filter(|tile| travel(tile, LEAST) <= nearest + HOLDER)
            .map(|tile| tile.pane)
            .collect(),
    }
}

/// The boundary's travel against the cursor's: with the cursor from the
/// press on; held at `stop`, if one stands, for [`STOP_HOLD`] px, then
/// catching the cursor up over [`STOP_CATCH`] px; with the cursor again.
fn path(stop: Option<f64>) -> Vec<Piece> {
    let free = Piece {
        from: 0.0,
        at: 0.0,
        rate: 1.0,
    };
    let Some(stop) = stop else {
        return vec![free];
    };
    let held = stop + STOP_HOLD;
    let caught = held + STOP_CATCH;
    vec![
        free,
        Piece {
            from: stop,
            at: stop,
            rate: 0.0,
        },
        Piece {
            from: held,
            at: stop,
            rate: (STOP_HOLD + STOP_CATCH) / STOP_CATCH,
        },
        Piece {
            from: caught,
            at: caught,
            rate: 1.0,
        },
    ]
}

/// The cursor's travel at which the boundary walking `pieces` first stands
/// at `to`: on the first piece that moves it there before the next piece
/// starts. The last piece goes on with the cursor, so one does.
fn reach(pieces: &[Piece], to: f64) -> f64 {
    pieces
        .iter()
        .enumerate()
        .filter(|(_, piece)| piece.rate > 0.0)
        .find_map(|(k, piece)| {
            let end = pieces.get(k + 1).map_or(f64::INFINITY, |next| next.from);
            let d = piece.from + (to - piece.at) / piece.rate;
            (d <= end).then(|| d.max(piece.from))
        })
        .unwrap_or(to)
}

/// The width of `(width, height)` across, its height down.
fn along(axis: Axis, (width, height): (f64, f64)) -> f64 {
    match axis {
        Axis::Across => width,
        Axis::Down => height,
    }
}

/// The columns of `grid` across, its rows down.
fn count(axis: Axis, grid: Grid) -> u16 {
    match axis {
        Axis::Across => grid.cols,
        Axis::Down => grid.rows,
    }
}
