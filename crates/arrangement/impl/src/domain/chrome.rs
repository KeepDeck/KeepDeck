//! What a frame is laid in: the numbers of the page's chrome, which only its
//! cascade knows and the page measures once, and the reference window.

use serde::Deserialize;
use ts_rs::TS;

/// The page's chrome, in CSS px, as its cascade holds it: `gap` between two
/// tiles, across and down; `padding` between the grid's box and the tiles at
/// its edges; a pane's `header` and its `border`; the tray's row
/// (`trayRow`), which the grid gives up while the tray shows; the docked
/// panel's column (`dock`); and what the window gives up around the stage —
/// the strip's column on its left (`strip`) and the deck's bar above it
/// (`bar`).
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "arrangement/")]
pub struct Chrome {
    pub gap: f64,
    pub padding: Padding,
    pub header: f64,
    pub border: f64,
    pub tray_row: f64,
    pub dock: f64,
    pub strip: f64,
    pub bar: f64,
}

/// The grid's padding on each side of its box, in CSS px.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, TS)]
#[ts(export, export_to = "arrangement/")]
pub struct Padding {
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
    pub left: f64,
}

/// The reference window, in points: the least window the app is made, which
/// a team's arrangement is judged in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reference {
    pub width: f64,
    pub height: f64,
}
