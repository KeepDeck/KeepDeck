//! The surface's routing, heard by a display that records what it is told.

use std::sync::{Arc, Mutex};

use keepdeck_lifecycle_api::SessionId;

use super::{Surface, ViewTerminal};
use crate::domain::display::TerminalDisplay;
use crate::domain::frame::Frame;
use crate::domain::layout::{CssRect, Epoch, Layout, Placed, ViewId};
use crate::domain::marker::MARKER;
use crate::domain::theme::Rgba;
use crate::infrastructure::render_loop::lock;

const A: SessionId = SessionId(1);
const B: SessionId = SessionId(2);
const V: ViewId = ViewId(1);
const W: ViewId = ViewId(2);
const X: ViewId = ViewId(3);

/// What the display was told, in order.
#[derive(Debug, PartialEq)]
enum Heard {
    Connect,
    Place(Epoch),
    Show(ViewId, Arc<Frame>),
    Release(ViewId),
}

#[derive(Default)]
struct Recording(Mutex<Vec<Heard>>);

impl Recording {
    /// What was heard since the last take.
    fn take(&self) -> Vec<Heard> {
        std::mem::take(&mut *lock(&self.0))
    }
}

impl TerminalDisplay for Recording {
    fn connect(&self) {
        lock(&self.0).push(Heard::Connect);
    }

    fn place(&self, layout: Layout) {
        lock(&self.0).push(Heard::Place(layout.epoch));
    }

    fn show(&self, view: ViewId, frame: Arc<Frame>) {
        lock(&self.0).push(Heard::Show(view, frame));
    }

    fn release(&self, view: ViewId) {
        lock(&self.0).push(Heard::Release(view));
    }
}

fn surface() -> (Surface, Arc<Recording>) {
    let display = Arc::new(Recording::default());
    (
        Surface::new(Arc::clone(&display) as Arc<dyn TerminalDisplay>),
        display,
    )
}

/// A Frame told apart from the others by `n`.
fn frame(n: u8) -> Arc<Frame> {
    Arc::new(Frame {
        rows: Vec::new(),
        offset_px: 0.0,
        cursor: None,
        highlights: Vec::new(),
        background: Rgba {
            r: n,
            g: 0,
            b: 0,
            a: 255,
        },
    })
}

/// The layout of `epoch`, showing each of `views` with its terminal.
fn layout(surface: &Surface, epoch: u64, views: &[(ViewId, SessionId)]) {
    let layout = Layout {
        epoch: Epoch(epoch),
        shown: views
            .iter()
            .map(|&(view, _)| Placed {
                view,
                rect: CssRect {
                    x: 0.0,
                    y: 0.0,
                    width: 200.0,
                    height: 100.0,
                },
                clip: None,
            })
            .collect(),
        ghost: None,
        blur: 0.0,
    };
    let terminals: Vec<ViewTerminal> = views
        .iter()
        .map(|&(view, session)| ViewTerminal {
            view,
            session,
            cols: 80,
            rows: 24,
        })
        .collect();
    surface.layout(layout, &terminals);
}

#[test]
fn a_terminal_s_frame_goes_to_each_view_the_last_layout_shows_it_in() {
    let (surface, display) = surface();
    layout(&surface, 1, &[(V, A), (W, A), (X, B)]);
    display.take();
    surface.frame(A, frame(1));
    assert_eq!(
        display.take(),
        [Heard::Show(V, frame(1)), Heard::Show(W, frame(1))]
    );

    layout(&surface, 2, &[(W, A)]);
    display.take();
    surface.frame(A, frame(2));
    assert_eq!(display.take(), [Heard::Show(W, frame(2))], "V is hidden");
}

#[test]
fn a_view_newly_shown_gets_its_terminal_s_latest_frame() {
    let (surface, display) = surface();
    surface.frame(A, frame(1));
    surface.frame(A, frame(2));
    surface.frame(B, frame(9));
    layout(&surface, 1, &[(V, A)]);
    assert_eq!(
        display.take(),
        [Heard::Place(Epoch(1)), Heard::Show(V, frame(2))]
    );

    layout(&surface, 2, &[(V, A)]);
    assert_eq!(
        display.take(),
        [Heard::Place(Epoch(2))],
        "still shown: nothing new to show"
    );

    layout(&surface, 3, &[]);
    layout(&surface, 4, &[(V, A)]);
    assert_eq!(
        display.take(),
        [
            Heard::Place(Epoch(3)),
            Heard::Place(Epoch(4)),
            Heard::Show(V, frame(2))
        ],
        "shown again"
    );

    layout(&surface, 5, &[(V, B)]);
    assert_eq!(
        display.take(),
        [Heard::Place(Epoch(5)), Heard::Show(V, frame(9))],
        "shown with another terminal"
    );

    const C: SessionId = SessionId(3);
    layout(&surface, 6, &[(W, C)]);
    assert_eq!(
        display.take(),
        [Heard::Place(Epoch(6))],
        "a terminal with no Frame yet: nothing to show"
    );
}

#[test]
fn a_terminal_no_view_shows_shows_nowhere() {
    let (surface, display) = surface();
    layout(&surface, 1, &[(V, A)]);
    display.take();
    surface.frame(B, frame(1));
    assert_eq!(display.take(), []);
}

#[test]
fn release_releases_every_view_that_showed_its_terminal_last_shown_or_hidden() {
    let (surface, display) = surface();
    surface.frame(A, frame(1));
    surface.frame(B, frame(2));
    layout(&surface, 1, &[(V, A), (W, A), (X, A)]);
    layout(&surface, 2, &[(V, A), (X, B)]);
    display.take();

    surface.release(A);
    assert_eq!(
        display.take(),
        [Heard::Release(V), Heard::Release(W)],
        "V shown, W hidden; X shows another terminal now"
    );

    layout(&surface, 3, &[(V, A), (X, B)]);
    assert_eq!(
        display.take(),
        [Heard::Place(Epoch(3))],
        "the terminal's Frame is forgotten"
    );
    surface.frame(A, frame(3));
    assert_eq!(display.take(), [Heard::Show(V, frame(3))]);
}

#[test]
fn the_surface_places_the_layout_and_connects_a_page_life() {
    let (surface, display) = surface();
    assert_eq!(surface.connect(), MARKER);
    layout(&surface, 7, &[]);
    assert_eq!(display.take(), [Heard::Connect, Heard::Place(Epoch(7))]);
}

#[test]
fn a_view_s_terminal_reads_as_the_page_writes_it() {
    let read: ViewTerminal =
        serde_json::from_str(r#"{"view":4,"session":17,"cols":120,"rows":40}"#)
            .expect("the page's row");
    assert_eq!(
        read,
        ViewTerminal {
            view: ViewId(4),
            session: SessionId(17),
            cols: 120,
            rows: 40,
        }
    );
}
