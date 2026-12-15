//! A corner's gesture: the two boundaries that meet where the person
//! presses, each on the track its own divider follows the cursor by — laid
//! by the same rules, from one picture of the team — and released, or
//! double-clicked, into one tree.

#[cfg(test)]
mod tests;

use keepdeck_lifecycle_api::PaneId;
use keepdeck_terminal_api::{CellFacts, StageArea};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::{
    evened_on, picture, press, reshaped, shares_on, track_of, Picture, Press, Track, TrackRefusal,
};
use crate::domain::chrome::Chrome;
use crate::domain::frame::{Between, FrameAsk};
use crate::domain::machine::State;
use crate::domain::shape::{Shape, Tree};

/// What the page asks of a corner it pressed: the team's `frame` as the
/// stage shows it, the stage's `area`, the corner — a divider of each axis
/// that meets there, `across` and `down`, as the frame's corner names them —
/// and whether its boundaries move `alone` (⌥): only the dividers that meet
/// there, none linked beyond.
#[derive(Clone, Debug, PartialEq, Deserialize, TS)]
#[ts(export, export_to = "arrangement/")]
pub struct CornerAsk {
    pub frame: FrameAsk,
    pub area: StageArea,
    pub across: Between,
    pub down: Between,
    pub alone: bool,
}

/// A corner's tracks, laid from the state of version `rev`: the vertical
/// boundary's (`across`, its travel along x) and the horizontal one's
/// (`down`, along y) — each the track its own divider would have, but for
/// what moves with ⌥ — and what a release past the least size minimizes,
/// for each way each boundary may be past (`past`).
#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[ts(export, export_to = "arrangement/")]
pub struct CornerTrack {
    #[ts(type = "number")]
    pub rev: u64,
    pub across: Track,
    pub down: Track,
    pub past: Vec<CornerPast>,
}

/// A release with the boundary `across` past its least size on that way —
/// none, not past — and `down` the same (at least one of them past): the
/// members of those ways' sides, in the deck's order, each once.
#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[ts(export, export_to = "arrangement/")]
pub struct CornerPast {
    pub across: Option<Toward>,
    pub down: Option<Toward>,
    pub side: Vec<PaneId>,
}

/// A way of a boundary: toward the part before it, or after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "arrangement/")]
pub enum Toward {
    Before,
    After,
}

/// A corner's release: each boundary's travel from the press, px — the
/// vertical one's along x (`across`), the horizontal one's along y
/// (`down`), as each one's track takes it.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, TS)]
#[ts(export, export_to = "arrangement/")]
pub struct CornerBy {
    pub across: f64,
    pub down: f64,
}

/// Each way a release may leave the two boundaries past their least size:
/// one boundary past, the other not — then both.
const PASTS: [(Option<Toward>, Option<Toward>); 8] = [
    (Some(Toward::Before), None),
    (Some(Toward::After), None),
    (None, Some(Toward::Before)),
    (None, Some(Toward::After)),
    (Some(Toward::Before), Some(Toward::Before)),
    (Some(Toward::Before), Some(Toward::After)),
    (Some(Toward::After), Some(Toward::Before)),
    (Some(Toward::After), Some(Toward::After)),
];

/// The tracks of the corner `ask` names, as of the arrangement's `state` of
/// version `rev`: laid in the frame the stage shows the team in, at the
/// stage's area, counted with `state`'s cell — the corner of that frame
/// where the dividers asked meet, each of its axes pressed on the dividers
/// that meet there, the first of them its own.
pub fn corner_track(state: &State, rev: u64, ask: &CornerAsk) -> Result<CornerTrack, TrackRefusal> {
    let chrome = state.chrome.as_ref().ok_or(TrackRefusal::NoChrome)?;
    let cell = state.cell.as_ref().ok_or(TrackRefusal::NoCell)?;
    let shape = state.shape_of(&ask.frame.team, &ask.frame.members);
    let picture = picture(chrome, &shape, &ask.frame).ok_or(TrackRefusal::NoCorner)?;
    let (across, down) = presses(&picture, ask, chrome.gap).ok_or(TrackRefusal::NoCorner)?;
    let laid = |press: &Press| track_of(press, rev, &ask.area, cell).ok_or(TrackRefusal::NoCorner);
    let (across, down) = (laid(&across)?, laid(&down)?);
    let past = PASTS
        .iter()
        .map(|&(on_across, on_down)| CornerPast {
            across: on_across,
            down: on_down,
            side: side(
                &ask.frame.members,
                &[(&across, on_across), (&down, on_down)],
            ),
        })
        .collect();
    Ok(CornerTrack {
        rev,
        across,
        down,
        past,
    })
}

/// The presses, in `picture`, of the corner `ask` names: in the frame's
/// corner where the dividers asked meet, the dividers of each axis that
/// meet there, the first of them its own — `across`, then `down` — moving
/// `alone` or with the boundaries linked to them across the chrome's
/// `gap`. None when the frame has no such corner.
fn presses<'a>(picture: &'a Picture, ask: &CornerAsk, gap: f64) -> Option<(Press<'a>, Press<'a>)> {
    let corner =
        picture.frame.corners.iter().find(|corner| {
            corner.across.contains(&ask.across) && corner.down.contains(&ask.down)
        })?;
    let along = |seeds: &[Between]| press(picture, seeds, ask.alone, gap, &ask.area);
    Some((along(&corner.across)?, along(&corner.down)?))
}

/// The tree of a team in `shape` once the corner `ask` names is released
/// with each boundary `by` px from the press, laid with `chrome` as the
/// press's picture was: each boundary released as its own divider's is,
/// by its own travel — standing its pairs equal by its own pair, as far as
/// its track counted with `cell` reaches — the two on one tree. A
/// boundary that did not go, its travel 0, is not released: its pairs
/// stand as they weigh, to the bit, however near equal they are, as its
/// track showed them at the press. A boundary's pairs stand in splits of
/// its own axis, so neither touches the other's. None when that changes
/// nothing: no such corner, no weight moved, or a part left with none.
pub fn corner_released(
    shape: &Shape,
    chrome: &Chrome,
    cell: &CellFacts,
    ask: &CornerAsk,
    by: CornerBy,
) -> Option<Tree> {
    let picture = picture(chrome, shape, &ask.frame)?;
    let (across, down) = presses(&picture, ask, chrome.gap)?;
    reshaped(&picture, |tree| {
        for (press, by) in [(&across, by.across), (&down, by.down)] {
            if by != 0.0 {
                shares_on(press, tree, &ask.area, cell, by)?;
            }
        }
        Some(())
    })
}

/// The tree of a team in `shape` once the corner `ask` names is
/// double-clicked, laid with `chrome` as the stage shows it: the split of
/// each moving pair of both boundaries with its parts — the hidden ones
/// too — weighing their mean, on one tree. None when that changes nothing:
/// no such corner, or every such split even already.
pub fn corner_equalized(shape: &Shape, chrome: &Chrome, ask: &CornerAsk) -> Option<Tree> {
    let picture = picture(chrome, shape, &ask.frame)?;
    let (across, down) = presses(&picture, ask, chrome.gap)?;
    reshaped(&picture, |tree| {
        evened_on(&across, tree)?;
        evened_on(&down, tree)
    })
}

/// The members a release minimizes with each of `tracks` past its least
/// size on its way, if it is: of the sides of those ways, every one of
/// `members` — the deck's order — that stands in one, once.
fn side(members: &[PaneId], tracks: &[(&Track, Option<Toward>)]) -> Vec<PaneId> {
    let sides: Vec<&[PaneId]> = tracks
        .iter()
        .filter_map(|&(track, toward)| {
            toward.map(|toward| match toward {
                Toward::Before => track.before.side.as_slice(),
                Toward::After => track.after.side.as_slice(),
            })
        })
        .collect();
    members
        .iter()
        .copied()
        .filter(|member| sides.iter().any(|side| side.contains(member)))
        .collect()
}
