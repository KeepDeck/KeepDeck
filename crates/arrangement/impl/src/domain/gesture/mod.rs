//! A divider's gesture: how the boundary the person drags follows the
//! cursor, laid once at the press as a track the page reads at every frame
//! of the drag — where the boundary stands at each px of the cursor's
//! travel, from where a release minimizes a side, which tile edges and
//! dividers ride the boundary, which edges go a share of its way, and each
//! moving tile's grid as it goes.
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
//! - A SPLIT INSIDE A PART THAT MOVES GOES WITH IT. Each line between the
//!   parts of a split along the boundary's axis, in a part that moves, goes
//!   its share of the way from where the part starts to where it ends — the
//!   share of the split's weight before it — as the release lays it.
//! - THE CELLS ARE THE TERMINAL'S COUNT. Each size a tile holds is the
//!   terminal api's: its grid counted as [`cells_of`] counts it, from the
//!   very travel the count first gives it at; the boundary stops where a
//!   tile's hole is the one that holds a grid as [`hole_for`] finds it. A
//!   release there lays a frame whose count is the track's.
//! - A RELEASE MOVES A SHARE BETWEEN NEIGHBOURS. Released, the boundary moves
//!   weight from the part after it to the part before it in each moving
//!   pair — as much of the pair's weight as the px it went are of the
//!   pair's px in the press's picture — the pair's sum the same to the bit,
//!   every other weight untouched, the hidden parts' too.
//! - A LINE HOLDS WHERE SHARES ARE EQUAL. A moving divider stands its parts
//!   in equal shares at two places: its line where it stands when every
//!   part of its split as the picture shows it weighs the same — a half, a
//!   third, two thirds of the split — and where its two neighbours weigh
//!   the same. At such a place of the pressed divider's own, one every
//!   moving divider has a place of the same kind within [`SNAP`] px of, the
//!   boundary stands for [`EQUAL_HOLD`] px of the cursor's travel, half
//!   before it and half past it — pulled to it over the [`EQUAL_PULL`] px
//!   before the hold and let go over those after it, faster by as much. A
//!   place nearer the press than its pull and hold, but not at it, or
//!   nearer the least size, is not held; nor is one whose pull touches
//!   another's — the split's comes first — and a stop whose hold touches
//!   one is skipped. A release within [`SNAP`] px of a place of one kind of every
//!   moving divider lands each there instead, the split's place first: its
//!   line at its place in its split — every part the picture shows of it
//!   weighing their mean when each other line of it stands within [`SNAP`]
//!   px of its own place — or its pair half their sum each. A snap moves no
//!   line further than [`SNAP`] px from where the release put it. The
//!   least size is stronger: no boundary holds or is released where its
//!   way does not go.
//! - A DOUBLE-CLICK EVENS A SPLIT OUT. The split of each moving pair — its
//!   hidden parts too — has its parts weigh their mean.
//! - A GESTURE THAT MOVES NO WEIGHT CHANGES NOTHING, and one that would
//!   leave a part no weight changes nothing either.
//! - A CORNER IS TWO TRACKS. Where dividers of the two axes meet — a corner
//!   of the frame — the press is of both boundaries at once, from one
//!   picture: each axis pressed on the dividers of that axis that meet
//!   there, the first of them its own, and each laid by the rules above as
//!   its own divider's track is — but that with ⌥ every divider of its axis
//!   that meets there moves. A release past a least size minimizes the
//!   sides of the ways past it, both boundaries' together when both are,
//!   the members of each once, in the deck's order. Released short of it,
//!   each boundary moves the shares of its pairs by its own travel and
//!   stands them equal by its own pair, the two in one tree — but one that
//!   did not go, which stands as it stood; double-clicked, both even their
//!   splits out ([`corner`]).
//!
//! [`fix`]: super::fix::fix

pub mod corner;
#[cfg(test)]
pub(crate) mod tests;

use keepdeck_lifecycle_api::PaneId;
use keepdeck_terminal_api::{cells_of, hole_for, CellFacts, Grid, StageArea};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::chrome::Chrome;
use super::fix::fix;
use super::frame::{lay, shelf_of, Between, Divider, Edge, Frame, FrameAsk, Line};
use super::machine::State;
use super::shape::{Axis, Part, Shape, Tree};
use corner::{corner_track, CornerAsk, CornerTrack};

/// The least size a gesture leaves a tile: 20 columns across, 4 rows down.
pub(super) const LEAST: Grid = Grid { cols: 20, rows: 4 };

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

/// A release this near a place where its boundary stands its parts in
/// equal shares lands there, px.
const SNAP: f64 = 6.0;

/// How far the cursor travels while the boundary stands at a place of
/// equal shares, half before it and half past it, px.
const EQUAL_HOLD: f64 = 12.0;

/// How far the cursor travels while the boundary is pulled to a place of
/// equal shares before the hold, and lets it go after, px: the boundary
/// goes its half of the hold's px and these together over them.
const EQUAL_PULL: f64 = 6.0;

/// A place of equal shares this near the press is at it, px: a float's
/// noise.
const AT_PRESS: f64 = 1e-6;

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
#[serde(rename_all = "camelCase")]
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
    /// The tile edges on a line inside a part that moves, each going its
    /// share of the boundary's travel.
    pub inner: Vec<InnerEdge>,
    /// The dividers on a line inside a part that moves, each going its
    /// share of the boundary's travel, as the edges on its line do.
    pub inner_dividers: Vec<InnerDivider>,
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

/// A tile's `edge` on a line between the parts of a split inside a part
/// that moves: the tile of `pane`, its edge going `share` px for each px the
/// boundary goes — more than none, less than the whole.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, TS)]
#[ts(export, export_to = "arrangement/")]
pub struct InnerEdge {
    pub pane: PaneId,
    pub edge: TileEdge,
    pub share: f64,
}

/// A divider on a line between the parts of a split inside a part that
/// moves: the one `between` two members, its line going `share` px for each
/// px the boundary goes — more than none, less than the whole.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, TS)]
#[ts(export, export_to = "arrangement/")]
pub struct InnerDivider {
    pub between: Between,
    pub share: f64,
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
    /// The boundary's travels at which it stands where its split or its
    /// pair is in equal shares, held there a while — a release there lands
    /// them so — the nearest first.
    pub equal: Vec<f64>,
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
    /// The frame has no corner where the dividers asked meet.
    NoCorner,
}

/// What the page asks of a press: a divider's track, or a corner's two.
#[derive(Clone, Debug, PartialEq, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "arrangement/")]
pub enum PressAsk {
    Divider(TrackAsk),
    Corner(CornerAsk),
}

/// What a press rides: its divider's track, or its corner's two.
#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "arrangement/")]
pub enum Pressed {
    // Boxed: a track is large, and a corner's two are twice the one.
    Divider(Box<Track>),
    Corner(Box<CornerTrack>),
}

/// What the press `ask` names rides, as of the arrangement's `state` of
/// version `rev`: the divider's track ([`track`]), or the corner's two
/// ([`corner_track`]) — the kind of the answer the kind of the ask.
pub fn pressed(state: &State, rev: u64, ask: &PressAsk) -> Result<Pressed, TrackRefusal> {
    match ask {
        PressAsk::Divider(ask) => track(state, rev, ask).map(|own| Pressed::Divider(Box::new(own))),
        PressAsk::Corner(ask) => {
            corner_track(state, rev, ask).map(|tracks| Pressed::Corner(Box::new(tracks)))
        }
    }
}

/// The track of the divider `ask` names, as of the arrangement's `state`
/// of version `rev`: laid in the frame the stage shows the team in — its
/// shape as `state` reconciles it with the members asked, with its chrome —
/// at the stage's area, counted with `state`'s cell.
pub fn track(state: &State, rev: u64, ask: &TrackAsk) -> Result<Track, TrackRefusal> {
    let chrome = state.chrome.as_ref().ok_or(TrackRefusal::NoChrome)?;
    let cell = state.cell.as_ref().ok_or(TrackRefusal::NoCell)?;
    let shape = state.shape_of(&ask.frame.team, &ask.frame.members);
    let picture = picture(chrome, &shape, &ask.frame).ok_or(TrackRefusal::NoDivider)?;
    let press = press(&picture, &[ask.between], ask.alone, chrome.gap, &ask.area)
        .ok_or(TrackRefusal::NoDivider)?;
    track_of(&press, rev, &ask.area, cell).ok_or(TrackRefusal::NoDivider)
}

/// The track of `press`, laid from the state of version `rev` at the
/// stage's `area`, counted with `cell`. None when no tile moves as its
/// boundary goes.
fn track_of(press: &Press, rev: u64, area: &StageArea, cell: &CellFacts) -> Option<Track> {
    let Ways {
        tiles,
        dividers,
        before,
        after,
    } = press.ways(area, cell)?;
    let axis = press.divider.axis;
    let grids = tiles
        .iter()
        .map(|tile| TileGrids {
            pane: tile.pane,
            grids: tile.grids(axis, -before.least, after.least, cell),
        })
        .collect();
    let (lines, _) = lines_of(&press.picture.frame, axis, area, press.picture.shelf);
    Some(Track {
        rev,
        axis,
        line: lines[press.divider.line as usize],
        riders: tiles
            .iter()
            .filter_map(|tile| {
                tile.edge.map(|edge| Rider {
                    pane: tile.pane,
                    edge,
                })
            })
            .collect(),
        inner: tiles.iter().flat_map(|tile| tile.inner(axis)).collect(),
        inner_dividers: dividers,
        moving: press.moving.iter().map(|divider| divider.between).collect(),
        before,
        after,
        grids,
    })
}

/// The tree of a team in `shape` once the divider `ask` names is released
/// with its boundary `by` px from the press, laid with `chrome` as the
/// press's picture was: each moving pair with weight moved from its part
/// after the boundary to its part before it, `by` px of the pair's in that
/// picture — or, within [`SNAP`] px of a place of one kind where every
/// moving divider stands its parts in equal shares ([`Equal`]), each
/// landed there, when the track counted with `cell` reaches each. At zero
/// travel the weights stand as they were. None when that changes nothing:
/// no such divider, no weight moved, or a part left with none.
pub fn released(
    shape: &Shape,
    chrome: &Chrome,
    cell: &CellFacts,
    ask: &TrackAsk,
    by: f64,
) -> Option<Tree> {
    let picture = picture(chrome, shape, &ask.frame)?;
    let press = press(&picture, &[ask.between], ask.alone, chrome.gap, &ask.area)?;
    reshaped(&picture, |tree| {
        shares_on(&press, tree, &ask.area, cell, by)
    })
}

/// The tree of `picture` once a gesture is laid on a copy of it by `lay`.
/// None when that changes nothing: the gesture laid nothing, moved no
/// weight, or left a part with none.
fn reshaped(picture: &Picture, lay: impl FnOnce(&mut Tree) -> Option<()>) -> Option<Tree> {
    let mut tree = picture.tree.clone();
    lay(&mut tree)?;
    (tree != picture.tree && tree.valid()).then_some(tree)
}

/// Lay on `tree` — the press's picture's, or one a press of the other axis
/// laid on already — the release of `press` with its boundary `by` px from
/// the press, at the stage's `area`: each moving pair with weight moved
/// from its part after the boundary to its part before it, `by` px of the
/// pair's in the picture — or, within [`SNAP`] px of a place of one kind
/// where every moving divider stands its parts in equal shares, each landed
/// there ([`Shares::land`]), when the track counted with `cell` reaches
/// each. At zero travel the weights stand as they were. None when a pair
/// stands in no split of `tree`, or no tile moves on a nonzero release.
fn shares_on(
    press: &Press,
    tree: &mut Tree,
    area: &StageArea,
    cell: &CellFacts,
    by: f64,
) -> Option<()> {
    if by == 0.0 {
        return Some(());
    }
    let Ways { before, after, .. } = press.ways(area, cell)?;
    let reach = -before.least..=after.least;
    let shares = press
        .moving
        .iter()
        .map(|divider| press.shares(divider, area))
        .collect::<Option<Vec<_>>>()?;
    let lands = |equal: Equal| {
        shares.iter().all(|own| {
            let at = own.at(equal);
            (by - at).abs() <= SNAP && reach.contains(&at)
        })
    };
    let landed = Equal::ALL.into_iter().find(|&equal| lands(equal));
    let shown = press.picture.shown.places();
    for (divider, own) in press.moving.iter().zip(&shares) {
        let (parts, i, k) = split_between(tree, divider.between)?;
        match landed {
            Some(equal) => own.land(equal, parts, i, k, &shown),
            None => {
                let (first, second) = (parts[i].weight, parts[k].weight);
                let (before, after) = own.spans;
                let moved = by * (first + second) / (before + after);
                (parts[i].weight, parts[k].weight) = shifted(first, second, moved);
            }
        }
    }
    Some(())
}

/// The tree of a team in `shape` once the divider `ask` names is
/// double-clicked, laid with `chrome` as the stage shows it: the split of
/// each moving pair with its parts — the hidden ones too — weighing their
/// mean. None when that changes nothing: no such divider, or every such
/// split even already.
pub fn equalized(shape: &Shape, chrome: &Chrome, ask: &TrackAsk) -> Option<Tree> {
    let picture = picture(chrome, shape, &ask.frame)?;
    let press = press(&picture, &[ask.between], ask.alone, chrome.gap, &ask.area)?;
    reshaped(&picture, |tree| evened_on(&press, tree))
}

/// Lay on `tree` the double-click of `press`: the split of each moving pair
/// with its parts — the hidden ones too — weighing their mean. None when a
/// pair stands in no split of `tree`.
fn evened_on(press: &Press, tree: &mut Tree) -> Option<()> {
    for divider in &press.moving {
        let (parts, ..) = split_between(tree, divider.between)?;
        let mean = parts.iter().map(|part| part.weight).sum::<f64>() / parts.len() as f64;
        for part in parts {
            part.weight = mean;
        }
    }
    Some(())
}

/// A team's picture at a press: the `frame` the stage shows it in, the
/// `tree` a gesture works on — every member's place in it — and the tree as
/// the frame shows it (`shown`); and the tray's row the box gives up down,
/// its `shelf`.
pub(super) struct Picture {
    pub(super) frame: Frame,
    pub(super) tree: Tree,
    pub(super) shown: Tree,
    pub(super) shelf: f64,
}

/// The picture of a team in `shape`, in the frame `asked` lays with
/// `chrome`: the person's tree, or — for the even grid and a row this build
/// cannot read — the tree [`fix`] makes of the picture. None when no member
/// stands in it.
pub(super) fn picture(chrome: &Chrome, shape: &Shape, asked: &FrameAsk) -> Option<Picture> {
    let frame = lay(chrome, &asked.members, &asked.view, shape);
    let on: Vec<PaneId> = frame.tiles.iter().map(|tile| tile.pane).collect();
    let tree = match shape {
        Shape::Custom(tree) => Some(tree.clone()),
        Shape::Even | Shape::Unreadable(_) => fix(&asked.members, &on),
    }?;
    let shown = tree.keep(&|pane| on.contains(&pane))?;
    let shelf = shelf_of(chrome, frame.tray);
    Some(Picture {
        frame,
        tree,
        shown,
        shelf,
    })
}

/// Dividers of one axis pressed in a `picture`: the first of them, the
/// gesture's own `divider` — its line the gesture's, its pair the one a
/// release snaps by — and those `moving` with them, the ones pressed first.
struct Press<'a> {
    picture: &'a Picture,
    divider: Divider,
    moving: Vec<Divider>,
}

/// The press, in `picture`, of the dividers of one axis between the
/// members each of `seeds` names, the first the gesture's own: they move
/// `alone`, or with the boundaries linked to them at the stage's `area`
/// across the chrome's `gap`. None when the frame has no divider between
/// the members one of them names.
fn press<'a>(
    picture: &'a Picture,
    seeds: &[Between],
    alone: bool,
    gap: f64,
    area: &StageArea,
) -> Option<Press<'a>> {
    let pressed = seeds
        .iter()
        .map(|seed| {
            picture
                .frame
                .dividers
                .iter()
                .find(|divider| divider.between == *seed)
                .copied()
        })
        .collect::<Option<Vec<_>>>()?;
    let divider = *pressed.first()?;
    let moving = if alone {
        pressed
    } else {
        linked(&picture.frame, &pressed, gap, area, picture.shelf)
    };
    Some(Press {
        picture,
        divider,
        moving,
    })
}

/// The ways of a divider pressed: the `tiles` that move as its boundary
/// goes, the `dividers` inside the parts it moves, and its way toward the
/// part `before` it and the part `after` it.
struct Ways {
    tiles: Vec<Moving>,
    dividers: Vec<InnerDivider>,
    before: Way,
    after: Way,
}

impl Press<'_> {
    /// The ways of the divider pressed at the stage's `area`, counted with
    /// `cell`. None when no tile moves as its boundary goes.
    fn ways(&self, area: &StageArea, cell: &CellFacts) -> Option<Ways> {
        let Motions { tiles, dividers } = motions(&self.picture.shown, &self.moving);
        if tiles.is_empty() {
            return None;
        }
        let axis = self.divider.axis;
        let tiles = moving_tiles(&self.picture.frame, &tiles, area);
        let equal = self.equal(area);
        // The places toward `toward`, as travels that way: one within a
        // float's noise of the press is at it, both ways.
        let held = |toward: f64| {
            equal
                .iter()
                .map(|at| {
                    if at.abs() < AT_PRESS {
                        0.0
                    } else {
                        at * toward
                    }
                })
                .filter(|at| *at >= 0.0)
                .collect::<Vec<_>>()
        };
        let before = way(&tiles, axis, -1.0, cell, &held(-1.0));
        let after = way(&tiles, axis, 1.0, cell, &held(1.0));
        Some(Ways {
            tiles,
            dividers,
            before,
            after,
        })
    }

    /// The split of `divider` as the picture shows it, at the stage's
    /// `area` ([`Shares`]). None when its two parts stand side by side in no
    /// split of it.
    fn shares(&self, divider: &Divider, area: &StageArea) -> Option<Shares> {
        let (parts, j) = pair_in(&self.picture.shown, divider.between)?;
        Some(Shares {
            weights: parts.iter().map(|part| part.weight).collect(),
            j,
            spans: self.spans(divider, area)?,
        })
    }

    /// The boundary's travels from the press, signed, to the places of the
    /// pressed divider's own where it stands its parts in equal shares, at
    /// the stage's `area`: of each kind, the one every moving divider has a
    /// place of that kind within [`SNAP`] px of — the split's first. None
    /// when a moving divider's split does not show.
    fn equal(&self, area: &StageArea) -> Vec<f64> {
        let shares = self
            .moving
            .iter()
            .map(|divider| self.shares(divider, area))
            .collect::<Option<Vec<_>>>();
        let (Some(shares), Some(own)) = (shares, self.shares(&self.divider, area)) else {
            return Vec::new();
        };
        Equal::ALL
            .into_iter()
            .map(|equal| (equal, own.at(equal)))
            .filter(|&(equal, at)| {
                shares
                    .iter()
                    .all(|other| (other.at(equal) - at).abs() <= SNAP)
            })
            .map(|(_, at)| at)
            .collect()
    }

    /// The px the two parts `divider` stands between span along its axis at
    /// the stage's `area`: the part before it, and the part after it.
    fn spans(&self, divider: &Divider, area: &StageArea) -> Option<(f64, f64)> {
        let Picture {
            frame,
            shown,
            shelf,
            ..
        } = self.picture;
        let (parts, j) = pair_in(shown, divider.between)?;
        let (lines, size) = lines_of(frame, divider.axis, area, *shelf);
        let span = |part: &Part| {
            let places = part.tree.places();
            let (start, end) = frame
                .tiles
                .iter()
                .filter(|tile| places.contains(&tile.pane))
                .map(|tile| match divider.axis {
                    Axis::Across => (tile.left, tile.right),
                    Axis::Down => (tile.top, tile.bottom),
                })
                .fold(
                    (f64::INFINITY, f64::NEG_INFINITY),
                    |(start, end), (from, to)| {
                        (
                            start.min(px(lines, size, from)),
                            end.max(px(lines, size, to)),
                        )
                    },
                );
            end - start
        };
        Some((span(&parts[j]), span(&parts[j + 1])))
    }
}

/// A place where a moving divider stands its parts in equal shares: its
/// line where it stands when every part of its split weighs the same
/// (`Split`) — a half, a third, two thirds of it — or where its two
/// neighbours weigh the same (`Pair`).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Equal {
    Split,
    Pair,
}

impl Equal {
    /// Every kind, the one that comes first where two would.
    const ALL: [Equal; 2] = [Equal::Split, Equal::Pair];
}

/// A moving divider's split as the press's picture shows it: the `weights`
/// of its parts, the divider standing after part `j`, and the px the two
/// parts it stands between span along its axis at the stage's area —
/// before it, after it ([`Press::spans`]).
struct Shares {
    weights: Vec<f64>,
    j: usize,
    spans: (f64, f64),
}

impl Shares {
    /// The px a weight of the split spans along its axis.
    fn px(&self) -> f64 {
        let (before, after) = self.spans;
        (before + after) / (self.weights[self.j] + self.weights[self.j + 1])
    }

    /// The weight line `m` of the split stands off its place when every
    /// part weighs the same — positive past it: the weight before the line
    /// less its share of the whole.
    fn off(&self, m: usize) -> f64 {
        let whole: f64 = self.weights.iter().sum();
        let before: f64 = self.weights[..=m].iter().sum();
        before - whole * (m + 1) as f64 / self.weights.len() as f64
    }

    /// The boundary's travel from the press to the divider's place of kind
    /// `equal`, px.
    fn at(&self, equal: Equal) -> f64 {
        match equal {
            Equal::Split => -self.off(self.j) * self.px(),
            Equal::Pair => {
                let (before, after) = self.spans;
                (after - before) / 2.0
            }
        }
    }

    /// Whether each line of the split but the divider's own stands within
    /// [`SNAP`] px of its place when every part weighs the same.
    fn others_even(&self) -> bool {
        let px = self.px();
        (0..self.weights.len() - 1)
            .filter(|&m| m != self.j)
            .all(|m| (self.off(m) * px).abs() <= SNAP)
    }

    /// The divider landed at its place of kind `equal`, on the `parts` of
    /// its split in a tree — `i` the part before it, `k` the one after, any
    /// between them one the picture does not show — whose members the
    /// picture shows are `shown`. At the split's place, the weight its line
    /// is off moved between the two — or, when each other line of it stands
    /// within [`SNAP`] px of its own place too, every part that shows
    /// weighing their mean; at the pair's, the two half their sum each.
    fn land(&self, equal: Equal, parts: &mut [Part], i: usize, k: usize, shown: &[PaneId]) {
        match equal {
            Equal::Split if self.others_even() => {
                let showing: Vec<usize> = (0..parts.len())
                    .filter(|&n| {
                        parts[n]
                            .tree
                            .places()
                            .iter()
                            .any(|pane| shown.contains(pane))
                    })
                    .collect();
                let mean =
                    showing.iter().map(|&n| parts[n].weight).sum::<f64>() / showing.len() as f64;
                for n in showing {
                    parts[n].weight = mean;
                }
            }
            Equal::Split => {
                let (first, second) = (parts[i].weight, parts[k].weight);
                (parts[i].weight, parts[k].weight) = shifted(first, second, -self.off(self.j));
            }
            Equal::Pair => {
                let half = (parts[i].weight + parts[k].weight) / 2.0;
                parts[i].weight = half;
                parts[k].weight = half;
            }
        }
    }
}

/// The split of `tree` the members `between` stand apart in: its `parts`,
/// the `path` down to it — the part of each split on the way that holds
/// both — and the part `i` the first stands in and the part `k` the second
/// does, after it.
struct Apart<'a> {
    path: Vec<usize>,
    parts: &'a [Part],
    i: usize,
    k: usize,
}

/// Where the members `between` stand apart in `tree`: the split that holds
/// them in two of its parts, the first before the second. None when no
/// split holds them so.
fn apart(tree: &Tree, between: Between) -> Option<Apart<'_>> {
    let Tree::Split { parts, .. } = tree else {
        return None;
    };
    let part_of = |pane| {
        parts
            .iter()
            .position(|part| part.tree.places().contains(&pane))
    };
    let (i, k) = (part_of(between.before)?, part_of(between.after)?);
    if i == k {
        let mut inner = apart(&parts[i].tree, between)?;
        inner.path.insert(0, i);
        return Some(inner);
    }
    (i < k).then_some(Apart {
        path: Vec::new(),
        parts,
        i,
        k,
    })
}

/// The parts of the split of `tree` the members `between` stand apart in
/// ([`apart`]), to change, with the part `i` the first stands in and the
/// part `k` the second does — any part between them one the press did not
/// show. None when no split holds them so.
fn split_between(tree: &mut Tree, between: Between) -> Option<(&mut [Part], usize, usize)> {
    let Apart { path, i, k, .. } = apart(tree, between)?;
    let mut at = tree;
    for step in path {
        let Tree::Split { parts, .. } = at else {
            return None;
        };
        at = &mut parts[step].tree;
    }
    let Tree::Split { parts, .. } = at else {
        return None;
    };
    Some((parts.as_mut_slice(), i, k))
}

/// Two neighbours weighing `first` and `second` with `moved` of weight
/// gone from the second to the first: their sum the same to the bit — the
/// larger of the two as the move makes it, the smaller what it leaves of
/// the sum, a difference a float holds exactly. With none moved, the two as
/// they weigh, to the bit: a boundary released where it was pressed leaves
/// its pairs as they stand.
fn shifted(first: f64, second: f64, moved: f64) -> (f64, f64) {
    if moved == 0.0 {
        return (first, second);
    }
    let sum = first + second;
    let (grown, shrunk) = (first + moved, second - moved);
    if grown >= shrunk {
        (grown, sum - grown)
    } else {
        (sum - shrunk, shrunk)
    }
}

/// The lines of `frame` along `axis`, and the size of the box they are
/// forms of at the stage's `area`: its width across, its height less the
/// tray's row, its `shelf`, down.
pub(super) fn lines_of<'a>(
    frame: &'a Frame,
    axis: Axis,
    area: &StageArea,
    shelf: f64,
) -> (&'a [Line], f64) {
    match axis {
        Axis::Across => (&frame.across, area.width),
        Axis::Down => (&frame.down, area.height - shelf),
    }
}

/// Where `edge` stands on a box `size` px long whose `lines` it is laid on,
/// px from the box's start.
pub(super) fn px(lines: &[Line], size: f64, edge: Edge) -> f64 {
    let line = lines[edge.line as usize];
    line.of * size + line.px + edge.px
}

/// The dividers of `frame` that move with those `pressed`, all of one axis:
/// each of them in turn, unless one before brought it already, then each of
/// their axis whose line stands within [`LINK`] of the first one's at the
/// stage's `area` and that continues one of them across a `gap` — on and
/// on. The box is the stage less the tray's row, its `shelf`, down.
fn linked(
    frame: &Frame,
    pressed: &[Divider],
    gap: f64,
    area: &StageArea,
    shelf: f64,
) -> Vec<Divider> {
    let Some(first) = pressed.first() else {
        return Vec::new();
    };
    let (lines, size) = lines_of(frame, first.axis, area, shelf);
    let at = |divider: &Divider| {
        px(
            lines,
            size,
            Edge {
                line: divider.line,
                px: 0.0,
            },
        )
    };
    let mut moving: Vec<Divider> = Vec::new();
    let mut next = 0;
    for seed in pressed {
        if !moving.contains(seed) {
            moving.push(*seed);
        }
        while let Some(&one) = moving.get(next) {
            for other in &frame.dividers {
                if other.axis == first.axis
                    && !moving.contains(other)
                    && (at(other) - at(first)).abs() <= LINK
                    && continues(&one, other, gap)
                {
                    moving.push(*other);
                }
            }
            next += 1;
        }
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
/// side, and the part of the one before: the split they stand apart in
/// ([`apart`]) when its part `j` holds `before` and its part `j + 1` holds
/// `after`. None otherwise.
fn pair_in(tree: &Tree, between: Between) -> Option<(&[Part], usize)> {
    let Apart { parts, i, k, .. } = apart(tree, between)?;
    (k == i + 1).then_some((parts, i))
}

/// How the tiles of `tree`, and the dividers inside the parts that move,
/// move as the boundaries of the dividers `moving` go.
struct Motions {
    tiles: Vec<Motion>,
    dividers: Vec<InnerDivider>,
}

/// How the tiles of `tree` move as the boundaries of the dividers `moving`
/// go: each divider's part before it grows as its boundary goes toward the
/// part after it, which shrinks — its edges on the boundary riding it, the
/// lines inside it going their share.
fn motions(tree: &Tree, moving: &[Divider]) -> Motions {
    let mut motions = Motions {
        tiles: Vec::new(),
        dividers: Vec::new(),
    };
    for divider in moving {
        let Some((parts, j)) = pair_in(tree, divider.between) else {
            continue;
        };
        let (end, start) = match divider.axis {
            Axis::Across => (TileEdge::Right, TileEdge::Left),
            Axis::Down => (TileEdge::Bottom, TileEdge::Top),
        };
        let axis = divider.axis;
        moves(
            &parts[j].tree,
            axis,
            1.0,
            (0.0, 1.0),
            Some(end),
            &mut motions,
        );
        moves(
            &parts[j + 1].tree,
            axis,
            -1.0,
            (1.0, 0.0),
            Some(start),
            &mut motions,
        );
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
            let (width, height) = tile.hole.at(area);
            Some(Moving {
                pane: tile.pane,
                rate: motion.rate,
                span: motion.span,
                edge: motion.edge,
                width,
                height,
            })
        })
        .collect()
}

/// How a tile moves with the boundary: the tile of `pane`, the px its
/// extent along the boundary's axis grows for each px the boundary goes
/// toward the part after it (`rate`, negative as it shrinks), the px its
/// start and its end along that axis go for each px the boundary goes
/// (`span`), and its edge on the boundary's line, if one stands there.
struct Motion {
    pane: PaneId,
    rate: f64,
    span: (f64, f64),
    edge: Option<TileEdge>,
}

/// Each tile of `tree`, laid on a span along `axis` that grows by `rate` px
/// for each px the boundary goes — its start and its end going the px of
/// `span` — its `edge` on the boundary's line while the walk keeps to the
/// part that edge stands in: a split along `axis` shares the span's growth
/// among its parts by their weights, each line between two of them — and
/// the divider on it — going the share of the weight before it of the way
/// from the span's start to its end, the last of them ending on the line,
/// the first starting at it; a split the other way gives each part the
/// whole of it.
fn moves(
    tree: &Tree,
    axis: Axis,
    rate: f64,
    span: (f64, f64),
    edge: Option<TileEdge>,
    out: &mut Motions,
) {
    match tree {
        Tree::Leaf { pane, .. } => match out.tiles.iter_mut().find(|motion| motion.pane == *pane) {
            Some(motion) => {
                let ((was_start, was_end), (start, end)) = (motion.span, span);
                motion.rate += rate;
                motion.span = (was_start + start, was_end + end);
                motion.edge = motion.edge.or(edge);
            }
            None => out.tiles.push(Motion {
                pane: *pane,
                rate,
                span,
                edge,
            }),
        },
        Tree::Split { axis: along, parts } if *along == axis => {
            let total: f64 = parts.iter().map(|part| part.weight).sum();
            let last = parts.len().saturating_sub(1);
            let (start, end) = span;
            let (mut before, mut from) = (0.0, start);
            for (k, part) in parts.iter().enumerate() {
                let on = match edge {
                    Some(TileEdge::Right | TileEdge::Bottom) => k == last,
                    Some(TileEdge::Left | TileEdge::Top) => k == 0,
                    None => false,
                };
                before += part.weight;
                let to = if k == last {
                    end
                } else {
                    start + (end - start) * before / total
                };
                // The divider between this part and the next, named as the
                // frame names it: this one's last place, the next one's first.
                let here = part.tree.places();
                let next = parts.get(k + 1).map(|next| next.tree.places());
                if let (Some(&ends), Some(&starts)) =
                    (here.last(), next.as_ref().and_then(|next| next.first()))
                {
                    out.dividers.push(InnerDivider {
                        between: Between {
                            before: ends,
                            after: starts,
                        },
                        share: to,
                    });
                }
                let share = rate * part.weight / total;
                moves(
                    &part.tree,
                    axis,
                    share,
                    (from, to),
                    edge.filter(|_| on),
                    out,
                );
                from = to;
            }
        }
        Tree::Split { parts, .. } => {
            for part in parts {
                moves(&part.tree, axis, rate, span, edge, out);
            }
        }
    }
}

/// A tile that moves with the boundary, at the press: the tile of `pane`,
/// its `rate`, its `span` and its `edge` on the line as its [`Motion`] has
/// them, and its hole's `width` and `height` at the stage's area, in px.
struct Moving {
    pane: PaneId,
    rate: f64,
    span: (f64, f64),
    edge: Option<TileEdge>,
    width: f64,
    height: f64,
}

impl Moving {
    /// The tile's edges along `axis` that go with the boundary on a line
    /// inside a part that moves: neither standing nor on the boundary's
    /// line — its start, then its end.
    fn inner(&self, axis: Axis) -> impl Iterator<Item = InnerEdge> + '_ {
        let (start, end) = match axis {
            Axis::Across => (TileEdge::Left, TileEdge::Right),
            Axis::Down => (TileEdge::Top, TileEdge::Bottom),
        };
        let (from, to) = self.span;
        [(start, from), (end, to)]
            .into_iter()
            .filter(|&(edge, share)| share != 0.0 && self.edge != Some(edge))
            .map(|(edge, share)| InnerEdge {
                pane: self.pane,
                edge,
                share,
            })
    }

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
    /// from the very travel the count first gives it at — found between
    /// where the hole holds the count before it and where it holds this one.
    fn grids(&self, axis: Axis, lo: f64, hi: f64, cell: &CellFacts) -> Vec<GridFrom> {
        let at = |by: f64| self.grid_at(axis, self.extent(axis) + self.rate * by, cell);
        let holds = |n: u16| {
            let hole = along(axis, hole_for(Grid { cols: n, rows: n }, cell));
            self.reaches(axis, hole)
        };
        let (first, last) = (count(axis, at(lo)), count(axis, at(hi)));
        let mut grids = vec![GridFrom {
            from: lo,
            grid: at(lo),
        }];
        let grid_from = |from: f64| GridFrom {
            from,
            grid: at(from),
        };
        if self.rate > 0.0 {
            grids.extend((first.saturating_add(1)..=last).map(|n| {
                grid_from(first_at(holds(n - 1), holds(n), |by| {
                    count(axis, at(by)) >= n
                }))
            }));
        } else {
            grids.extend((last..first).rev().map(|n| {
                grid_from(first_at(holds(n + 1), holds(n), |by| {
                    count(axis, at(by)) <= n
                }))
            }));
        }
        grids.retain(|step| step.from <= hi);
        grids
    }
}

/// The boundary's way toward the side `toward` names — the part after it
/// for 1, before it for −1 — of the tiles that move along `axis`: the side
/// is the tiles that shrink as it goes, each of them counted with `cell`;
/// it holds at the travels `equal` names, each in the way's reach and
/// clear of one held already, and at the stop when it is clear of them.
fn way(tiles: &[Moving], axis: Axis, toward: f64, cell: &CellFacts, equal: &[f64]) -> Way {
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
    let (held, stop) = holds(equal, stop, least);
    let path = path(stop, &held);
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
        equal: held,
    }
}

/// What a way whose side gets to the stop at the travel `stop` and to the
/// least size at `least` holds at: the places of equal shares at the
/// travels `equal` names, taken in its order — each at the press, 0, or
/// clear of it by its pull and hold, clear of the least size, and clear of
/// one taken already — the nearest first; and the stop, if it stands clear
/// of the press, the least size and each of them.
fn holds(equal: &[f64], stop: f64, least: f64) -> (Vec<f64>, Option<f64>) {
    // How far each side of a place of equal shares its pull and hold reach.
    let around = EQUAL_HOLD / 2.0 + EQUAL_PULL;
    let mut held: Vec<f64> = Vec::new();
    for &at in equal {
        let clear = (at == 0.0 || at >= around)
            && at + around <= least
            && held.iter().all(|kept| (kept - at).abs() >= 2.0 * around);
        if clear {
            held.push(at);
        }
    }
    held.sort_by(f64::total_cmp);
    let touches = |at: f64| at + around >= stop && at - around <= stop + STOP_HOLD + STOP_CATCH;
    let stands =
        stop >= STOP_CLEAR && least - stop >= STOP_CLEAR && !held.iter().any(|&at| touches(at));
    (held, stands.then_some(stop))
}

/// The boundary's travel against the cursor's: with the cursor from the
/// press on; at each travel `held` names, pulled to it over [`EQUAL_PULL`]
/// px, standing there for [`EQUAL_HOLD`] px of the cursor's travel — half
/// before it, half past it — and let go over [`EQUAL_PULL`] px, faster by
/// as much; at `stop`, if one stands, held for [`STOP_HOLD`] px, then
/// catching the cursor up over [`STOP_CATCH`] px; with the cursor again.
/// None of them touch, and one at the press starts with its hold.
fn path(stop: Option<f64>, held: &[f64]) -> Vec<Piece> {
    let free = |from: f64| Piece {
        from,
        at: from,
        rate: 1.0,
    };
    let half = EQUAL_HOLD / 2.0;
    let pace = (half + EQUAL_PULL) / EQUAL_PULL;
    let mut holds: Vec<Vec<Piece>> = held
        .iter()
        .map(|&at| {
            let pulled = Piece {
                from: at - half - EQUAL_PULL,
                at: at - half - EQUAL_PULL,
                rate: pace,
            };
            let standing = Piece {
                from: (at - half).max(0.0),
                at,
                rate: 0.0,
            };
            let let_go = Piece {
                from: at + half,
                at,
                rate: pace,
            };
            let after = free(at + half + EQUAL_PULL);
            if at == 0.0 {
                vec![standing, let_go, after]
            } else {
                vec![pulled, standing, let_go, after]
            }
        })
        .collect();
    if let Some(stop) = stop {
        let held = stop + STOP_HOLD;
        let caught = held + STOP_CATCH;
        holds.push(vec![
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
            free(caught),
        ]);
    }
    holds.sort_by(|a, b| a[0].from.total_cmp(&b[0].from));
    let mut pieces = vec![free(0.0)];
    for hold in holds {
        // A hold from the press on stands in for the free piece there.
        if pieces.last().is_some_and(|last| last.from == hold[0].from) {
            pieces.pop();
        }
        pieces.extend(hold);
    }
    pieces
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

/// The least travel `holds` is true at, between a travel it is not true at,
/// `not`, and one it is, `yet` — `holds` true at every travel past one it is
/// true at: the two halved toward each other down to the float.
fn first_at(mut not: f64, mut yet: f64, holds: impl Fn(f64) -> bool) -> f64 {
    loop {
        let mid = not + (yet - not) / 2.0;
        if !(not < mid && mid < yet) {
            return yet;
        }
        if holds(mid) {
            yet = mid;
        } else {
            not = mid;
        }
    }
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
