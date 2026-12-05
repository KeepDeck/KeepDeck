//! The display in a real window, without Tauri and without WebKit: a plain
//! view stands where the webview would, so the page is never transparent and
//! no epoch marker is ever found. Run as its own binary on the main thread
//! (`harness = false`): the display lives there, and the run loop is pumped
//! until what each check waits for holds. The window shows only after the
//! display is attached, as in the app; it is never activated.

#[cfg(target_os = "macos")]
mod support;

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
fn main() {
    checks::run();
}

#[cfg(target_os = "macos")]
mod checks {
    use std::sync::mpsc::{self, Receiver};
    use std::time::Duration;

    use keepdeck_terminal::domain::frame::{
        CellStyle, CellText, CellWidth, Frame, FrameCell, FrameRow,
    };
    use keepdeck_terminal::domain::layout::{CssRect, Epoch, Layout, Placed, ViewId};
    use keepdeck_terminal::domain::metrics::CellMetrics;
    use keepdeck_terminal::domain::theme::Rgba;
    use keepdeck_terminal::infrastructure::macos::display::{Display, Fact, Opaque, Transparency};
    use keepdeck_terminal::infrastructure::macos::fonts::sf_mono;
    use keepdeck_terminal::infrastructure::paint::{Painter, TextSize};
    use keepdeck_vt::LineNo;
    use objc2::rc::Weak;
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSView, NSWindow};
    use objc2_core_foundation::{CGPoint, CGRect, CGSize};
    use objc2_quartz_core::CAMetalLayer;

    use super::support::{
        app, containers, host, metal, phys_footprint, pump, pump_until, visible, window,
    };

    const TEXT: TextSize = TextSize {
        size: 13.0,
        line_height: 16.0,
    };
    const V: ViewId = ViewId(1);
    const W: ViewId = ViewId(2);
    const CYCLES: u32 = 150;
    const WARM_UP: u32 = 10;
    /// What the footprint may grow by from the warm baseline, as the
    /// surface's own life-cycle test allows.
    const TOLERANCE: u64 = 8 << 20;
    /// The stand-in webview's frame in the content view (y up): its top-left
    /// on the stage (y down) is (20, 180 − 160) = (20, 20).
    const WEBVIEW: CGRect = CGRect {
        origin: CGPoint { x: 20.0, y: 10.0 },
        size: CGSize {
            width: 200.0,
            height: 150.0,
        },
    };

    pub fn run() {
        let mtm = MainThreadMarker::new().expect("run on the main thread");
        let Some(_app) = app(mtm) else {
            return;
        };
        let window = window(mtm, 240.0, 180.0);
        let webview = NSView::initWithFrame(mtm.alloc(), WEBVIEW);
        window
            .contentView()
            .expect("a content view")
            .addSubview(&webview);
        let (sink, facts) = mpsc::channel();
        let display = Display::attach(mtm, &webview, TEXT, move |fact| {
            let _ = sink.send(fact);
        })
        .expect("a display");
        window.orderFrontRegardless();

        the_page_without_the_key_stays_opaque_and_nothing_aborts(&facts);
        the_host_is_directly_below_the_webview(&webview);
        a_layout_places_its_panes_at_their_holes(&display, &webview);
        a_pane_appears_when_it_has_both_a_place_and_a_frame(&display, &webview);
        let last = a_hundred_and_fifty_shows_free_every_layer(&display, &webview, &window);
        assert!(
            facts.try_iter().all(|fact| !matches!(fact, Fact::Gpu(_))),
            "no GPU fault on the way"
        );
        dropping_the_display_takes_everything_away(display, &webview, last);
        window.close();
    }

    fn the_page_without_the_key_stays_opaque_and_nothing_aborts(facts: &Receiver<Fact>) {
        let first = facts.try_recv().expect("a fact at attach");
        assert!(
            matches!(first, Fact::Transparency(Transparency::Off(Opaque::NoKey))),
            "{first:?}"
        );
        println!("the page without the key stays opaque and nothing aborts: ok");
    }

    fn the_host_is_directly_below_the_webview(webview: &NSView) {
        // SAFETY: read on the main thread.
        let parent = unsafe { webview.superview() }.expect("a parent");
        let siblings = parent.subviews();
        let index = |view: &NSView| siblings.iter().position(|sibling| &*sibling == view);
        let host = host(webview).expect("a host view");
        assert_eq!(index(&host).map(|at| at + 1), index(webview));
        println!("the host is directly below the webview: ok");
    }

    fn a_layout_places_its_panes_at_their_holes(display: &Display, webview: &NSView) {
        display.submit(V, screen(80, 24, 'a'));
        display.layout(layout(1, &[V]));
        let shown = visible(webview);
        assert_eq!(shown.len(), 1, "one pane shows");
        // The hole at (10, 10) on a webview whose top-left is (20, 20).
        assert_eq!(
            shown[0].frame(),
            CGRect::new(CGPoint::new(30.0, 30.0), CGSize::new(200.0, 100.0))
        );
        assert_eq!(
            metal(&shown[0]).frame(),
            CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(200.0, 100.0))
        );
        println!("a layout places its panes at their holes: ok");
    }

    fn a_pane_appears_when_it_has_both_a_place_and_a_frame(display: &Display, webview: &NSView) {
        display.layout(layout(2, &[V, W]));
        assert_eq!(containers(webview).len(), 1, "no Frame for W: no pane");
        display.submit(W, screen(80, 24, 'b'));
        assert_eq!(visible(webview).len(), 2, "W shows with its first Frame");
        display.close(W);
        assert_eq!(containers(webview).len(), 1, "a closed view goes");
        println!("a pane appears when it has both a place and a frame: ok");
    }

    /// Each cycle shows V (its first frame drawn on the main thread), has the
    /// render thread draw it at a new grid, and hides it: its metal layer is
    /// freed, and the footprint stays at its warm baseline. Returns the last
    /// shown layer, still shown.
    fn a_hundred_and_fifty_shows_free_every_layer(
        display: &Display,
        webview: &NSView,
        window: &NSWindow,
    ) -> Weak<CAMetalLayer> {
        let cell = Painter::new(sf_mono(), |_| {})
            .expect("a painter of SF Mono")
            .cell_metrics(TEXT, window.backingScaleFactor() as f32);
        let mut warm = 0;
        for cycle in 1..=CYCLES {
            display.layout(layout(10 + 2 * u64::from(cycle), &[V]));
            let columns = 80 + (cycle % 2) as usize;
            display.submit(V, screen(columns, 24, 'c'));
            let shown = visible(webview);
            assert_eq!(shown.len(), 1, "cycle {cycle}: V shows");
            let layer = metal(&shown[0]);
            let grid = grid(cell, columns, 24);
            pump_until(
                &format!("cycle {cycle}: the render thread draws the new grid"),
                Duration::from_secs(5),
                || layer.drawableSize() == grid,
            );
            let weak = Weak::from_retained(&layer);
            drop((shown, layer));
            display.layout(layout(11 + 2 * u64::from(cycle), &[]));
            pump_until(
                &format!("cycle {cycle}: the hidden pane's layer is freed"),
                Duration::from_secs(2),
                || weak.load().is_none(),
            );
            assert!(
                containers(webview).is_empty(),
                "cycle {cycle}: the stage is empty"
            );
            if cycle == WARM_UP {
                warm = phys_footprint();
            }
        }
        let grown = phys_footprint().saturating_sub(warm);
        assert!(
            grown <= TOLERANCE,
            "the footprint grew {:.1} MB from cycle {WARM_UP} to {CYCLES}",
            grown as f64 / f64::from(1 << 20)
        );
        println!("a hundred and fifty shows free every layer: ok");

        display.layout(layout(1000, &[V]));
        let shown = visible(webview);
        Weak::from_retained(&metal(&shown[0]))
    }

    fn dropping_the_display_takes_everything_away(
        display: Display,
        webview: &NSView,
        last: Weak<CAMetalLayer>,
    ) {
        let host = host(webview).expect("a host view");
        drop(display);
        // SAFETY: read on the main thread.
        assert!(
            unsafe { host.superview() }.is_none(),
            "the host view is gone"
        );
        pump_until("the last layer is freed", Duration::from_secs(2), || {
            last.load().is_none()
        });
        pump(Duration::from_millis(10));
        println!("dropping the display takes everything away: ok");
    }

    fn layout(epoch: u64, views: &[ViewId]) -> Layout {
        Layout {
            epoch: Epoch(epoch),
            shown: views
                .iter()
                .enumerate()
                .map(|(at, &view)| Placed {
                    view,
                    rect: CssRect {
                        x: 10.0 + 100.0 * at as f64,
                        y: 10.0,
                        width: 200.0,
                        height: 100.0,
                    },
                    clip: None,
                })
                .collect(),
        }
    }

    fn grid(cell: CellMetrics, columns: usize, rows: u32) -> CGSize {
        CGSize::new(
            f64::from(columns as u32 * cell.width),
            f64::from(rows * cell.height),
        )
    }

    /// `columns` × `rows` cells of `ch`.
    fn screen(columns: usize, rows: u64, ch: char) -> Frame {
        let background = Rgba {
            r: 18,
            g: 18,
            b: 20,
            a: 255,
        };
        let cell = FrameCell {
            text: CellText::Char(ch),
            width: CellWidth::Single,
            fg: Rgba {
                r: 212,
                g: 212,
                b: 216,
                a: 255,
            },
            bg: background,
            style: CellStyle::default(),
        };
        Frame {
            rows: (0..rows)
                .map(|line| FrameRow {
                    line: LineNo(line),
                    cells: vec![cell.clone(); columns],
                })
                .collect(),
            offset_px: 0.0,
            cursor: None,
            highlights: Vec::new(),
            background,
        }
    }
}
