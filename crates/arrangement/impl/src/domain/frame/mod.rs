//! The frame of a team on the stage: which of its members stand on tiles,
//! and where. Every edge is a form of the grid's box, `of·size + px`, so the
//! page's CSS resolves it against the box it has: no window's numbers are in
//! a frame, and a box that changes size needs no new one. Each tile's hole,
//! where its terminal shows, is a form of the stage's area the same way, so
//! the terminal counts its cells at whatever area the stage has.

use keepdeck_lifecycle_api::{PaneId, TeamId};
use keepdeck_terminal_api::HoleForm;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::chrome::Chrome;
use super::even;

#[cfg(test)]
mod parity;
#[cfg(test)]
mod tests;

/// What a frame is asked for: a `team`, its `members` in the deck's order,
/// and the `view` the stage shows them in.
#[derive(Clone, Debug, PartialEq, Deserialize, TS)]
#[ts(export, export_to = "arrangement/")]
pub struct FrameAsk {
    pub team: TeamId,
    pub members: Vec<PaneId>,
    pub view: StageView,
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
}

/// A team's frame: the lines `across` the box's width and `down` its height
/// — the box's own start and end first, then the boundaries between tiles —
/// the `tiles` of the members it shows, in the deck's order, and whether the
/// `tray` stands under the box: while a member is off the tiles — hidden, or
/// behind the one shown alone. The page draws the tray's shelf by it, and
/// the box gives the shelf's row up from the stage's height, in every hole.
#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[ts(export, export_to = "arrangement/")]
pub struct Frame {
    pub across: Vec<Line>,
    pub down: Vec<Line>,
    pub tiles: Vec<Tile>,
    pub tray: bool,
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

/// The frame of the team `ask` names, laid with `chrome`'s gap and padding:
/// the members it shows in the even grid, row by row in the deck's order,
/// each tile's hole inside `chrome`'s border and header.
pub fn frame(chrome: &Chrome, ask: &FrameAsk) -> Frame {
    let shown = shown(ask);
    let tray = shown.len() < ask.members.len();
    let shelf = if tray { chrome.tray_row } else { 0.0 };
    let rows = even::rows(shown.len());
    let padding = chrome.padding;
    let mut across = Axis::new(padding.left, padding.right, chrome.gap);
    let mut down = Axis::new(padding.top, padding.bottom, chrome.gap);
    let mut tiles = Vec::with_capacity(shown.len());
    let mut rest = shown.as_slice();
    for (&k, (top, bottom)) in rows.iter().zip(down.split(rows.len())) {
        let (row, after) = rest.split_at(k);
        rest = after;
        let height = span(&down.lines, top, bottom);
        for (&pane, (left, right)) in row.iter().zip(across.split(k)) {
            let width = span(&across.lines, left, right);
            tiles.push(Tile {
                pane,
                left,
                right,
                top,
                bottom,
                hole: hole(chrome, shelf, width, height),
            });
        }
    }
    Frame {
        across: across.lines,
        down: down.lines,
        tiles,
        tray,
    }
}

/// The frames of `asks`, in their order, as of the arrangement's state
/// `rev` — none while there is no `chrome` to lay them with.
pub fn framed(
    chrome: Option<&Chrome>,
    rev: u64,
    asks: &[FrameAsk],
) -> Result<Framed, FrameRefusal> {
    let chrome = chrome.ok_or(FrameRefusal::NoChrome)?;
    Ok(Framed {
        rev,
        frames: asks.iter().map(|ask| frame(chrome, ask)).collect(),
    })
}

/// The members on tiles, in the deck's order. A maximized member stands
/// alone, hidden or not: being shown alone is the stronger ask. Otherwise
/// every member that is not hidden, the hidden ones leaving no place behind.
pub(super) fn shown(ask: &FrameAsk) -> Vec<PaneId> {
    let view = &ask.view;
    match view.maximized {
        Some(pane) if ask.members.contains(&pane) => vec![pane],
        _ => ask
            .members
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

/// The hole of a tile `width` by `height` of the box, as a form of the
/// stage's area: the tile less `chrome`'s border on each side, and its
/// header above. The box is the stage's width, and the stage's height less
/// the tray's row, its `shelf` — none while no tray stands: a share of the
/// box's height is that share of the stage's less as much of the shelf.
/// Every hole is made here, in this order, so a hole asked twice is the same
/// to the bit.
fn hole(chrome: &Chrome, shelf: f64, width: Line, height: Line) -> HoleForm {
    HoleForm {
        width_of: width.of,
        width_px: width.px - 2.0 * chrome.border,
        height_of: height.of,
        height_px: height.px - height.of * shelf - 2.0 * chrome.border - chrome.header,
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
                    Edge {
                        line: 0,
                        px: self.start,
                    }
                } else {
                    boundary(i, self.gap)
                };
                let to = if i + 1 == k {
                    Edge {
                        line: 1,
                        px: -self.end,
                    }
                } else {
                    boundary(i + 1, 0.0)
                };
                (from, to)
            })
            .collect()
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
