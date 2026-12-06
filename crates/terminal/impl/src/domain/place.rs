//! Where a pane's layers go on the display's canvas, from the page's CSS
//! rects: the canvas's coordinates are points with y running down from its
//! top-left, as CSS's do, and every edge lands on a device pixel as WebKit
//! puts the page's.

use super::layout::{CssRect, Ghost, Placed};
use super::marker::MarkerFormat;

/// A point on the canvas.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

/// A rect on the canvas, or within a container.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Where CSS (0,0) is on the canvas, and the backing scale. The origin is
/// snapped to the device-pixel grid, so a sub-pixel jitter in a conversion
/// never counts as a move.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub origin: Point,
    pub scale: f64,
}

impl Placement {
    pub fn new(origin: Point, scale: f64) -> Placement {
        Placement {
            origin: Point {
                x: snap(origin.x, scale),
                y: snap(origin.y, scale),
            },
            scale,
        }
    }
}

/// A pane's two layers: the container on the canvas, which clips, and the
/// metal layer within it, which is the hole.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PaneRects {
    pub container: Rect,
    pub metal: Rect,
}

/// Where `placed`'s layers go. Each absolute edge is snapped to the nearest
/// device pixel on its own, as WebKit snaps a box's edges: two holes that
/// share an edge share it on screen too, with no seam and no overlap. The
/// container is the visible part (the clip) or, with nothing cropping it, the
/// hole; the metal layer is the hole, relative to the container.
pub fn rects(placed: &Placed, placement: Placement) -> PaneRects {
    let hole = on_canvas(placed.rect, placement);
    let container = placed.clip.map_or(hole, |clip| on_canvas(clip, placement));
    PaneRects {
        container,
        metal: Rect {
            x: hole.x - container.x,
            y: hole.y - container.y,
            ..hole
        },
    }
}

/// Where the ghost's layers go: its rect on the canvas, each edge snapped as
/// a hole's.
pub fn ghost_rect(ghost: &Ghost, placement: Placement) -> Rect {
    on_canvas(ghost.rect, placement)
}

/// CSS (0,0) on the canvas from the marker, which the page puts there and
/// moves right by `k` of its widths to show epoch `k`: its top-left on the
/// canvas, less that move. It is where WebKit is about to put the page, title
/// bar, fullscreen and all.
pub fn marker_origin(marker_top_left_on_canvas: Point, k: u32, format: MarkerFormat) -> Point {
    Point {
        x: marker_top_left_on_canvas.x - f64::from(k) * f64::from(format.width),
        y: marker_top_left_on_canvas.y,
    }
}

/// CSS (0,0) on the canvas without the marker: the webview's top-left, moved
/// down by the part of the webview above the window's content layout rect —
/// WebKit starts the page below a title bar the webview spans. Window
/// coordinates run up, so that part is the difference of the two tops.
pub fn fallback_origin(
    webview_top_left_on_canvas: Point,
    webview_max_y_in_window: f64,
    content_layout_max_y_in_window: f64,
) -> Point {
    Point {
        x: webview_top_left_on_canvas.x,
        y: webview_top_left_on_canvas.y
            + (webview_max_y_in_window - content_layout_max_y_in_window).max(0.0),
    }
}

/// `rect`'s edges on the canvas, each snapped.
fn on_canvas(rect: CssRect, placement: Placement) -> Rect {
    let Placement { origin, scale } = placement;
    let left = snap(origin.x + rect.x, scale);
    let top = snap(origin.y + rect.y, scale);
    let right = snap(origin.x + rect.x + rect.width, scale);
    let bottom = snap(origin.y + rect.y + rect.height, scale);
    Rect {
        x: left,
        y: top,
        width: right - left,
        height: bottom - top,
    }
}

/// `edge` on the nearest device pixel at `scale`.
fn snap(edge: f64, scale: f64) -> f64 {
    (edge * scale).round() / scale
}

#[cfg(test)]
mod tests;
