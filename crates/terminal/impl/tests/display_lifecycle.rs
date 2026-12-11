//! The display in a real window, without Tauri and without WebKit: a plain
//! view stands where the webview would, so the page is never transparent and
//! no epoch marker is ever found — layouts are placed on arrival, after the
//! first one waited for its marker in vain. Run as its own binary on the main thread
//! (`harness = false`): the display lives there, and the run loop is pumped
//! until what each check waits for holds. The window shows only after the
//! display is attached, as in the app; it is never activated.
//!
//! Every check goes through the display's port, as the glue does: what the
//! port leaves the stage is carried out in the stage's next pass, so a check
//! turns the run loop once before it looks at the stage.

#[cfg(target_os = "macos")]
#[path = "support/footprint.rs"]
mod footprint;

#[cfg(target_os = "macos")]
#[path = "support/frames.rs"]
mod frames;

#[cfg(target_os = "macos")]
#[path = "support/layers.rs"]
mod layers;

#[cfg(target_os = "macos")]
#[path = "support/window.rs"]
mod window;

#[cfg(target_os = "macos")]
#[path = "support/shot.rs"]
mod shot;

#[cfg(target_os = "macos")]
#[path = "display_lifecycle/waits.rs"]
mod waits;

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
fn main() {
    checks::run();
}

#[cfg(target_os = "macos")]
mod checks {
    use std::cell::Cell;
    use std::rc::Rc;
    use std::sync::mpsc::{self, Receiver};
    use std::sync::Arc;
    use std::thread;
    use std::time::{Duration, Instant};

    use block2::RcBlock;
    use keepdeck_terminal::domain::display::{DisplayFact, ScrollerStyle, TerminalDisplay};
    use keepdeck_terminal::domain::epochs::CommitSync;
    use keepdeck_terminal::domain::layout::{CssRect, Epoch, Ghost, Layout, Placed, ViewId};
    use keepdeck_terminal::domain::metrics::CellMetrics;
    use keepdeck_terminal::domain::theme::Rgba;
    use keepdeck_terminal::infrastructure::macos::display::{Display, Fact, Opaque, Transparency};
    use keepdeck_terminal::infrastructure::macos::fonts::sf_mono;
    use keepdeck_terminal::infrastructure::paint::Painter;
    use objc2::rc::{Retained, Weak};
    use objc2::{MainThreadMarker, Message};
    use objc2_app_kit::{
        NSPreferredScrollerStyleDidChangeNotification, NSScroller, NSScrollerStyle, NSView,
        NSWindow, NSWindowDidChangeBackingPropertiesNotification,
    };
    use objc2_core_foundation::{
        kCFRunLoopCommonModes, CFRetained, CFRunLoop, CFRunLoopActivity, CFRunLoopObserver,
        CGPoint, CGRect, CGSize,
    };
    use objc2_foundation::NSNotificationCenter;
    use objc2_quartz_core::{CALayer, CAMetalLayer};

    use super::frames::{screen, BACKGROUND, TEXT};
    use super::layers::{above, blurs, containers, ghosts, host, visible};
    use super::shot::{pump_until_shown, Shot};
    use super::waits::{pump_until_drawn, settled_footprint};
    use super::window::{app, pump, pump_until, window};

    const V: ViewId = ViewId(1);
    const W: ViewId = ViewId(2);
    const CYCLES: u32 = 150;
    const WARM_UP: u32 = 10;
    /// What the footprint may grow by from the warm baseline, as the
    /// surface's own life-cycle test allows. Settled readings still differ by
    /// up to one drawable the system holds for seconds after its pane went
    /// (3.8 MB at 81 × 24), which this leaves room for.
    const TOLERANCE: u64 = 8 << 20;
    /// A cell's colour no background is: where a shot reads it, a pane's
    /// frame is drawn.
    const RED: Rgba = Rgba {
        r: 230,
        g: 30,
        b: 30,
        a: 255,
    };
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
        // What the display says of its window, apart from how it places and
        // draws.
        let (window_sink, window_facts) = mpsc::channel();
        // What making panes cost the main thread.
        let (made_sink, made) = mpsc::channel();
        let display = Display::attach(mtm, &webview, TEXT, move |fact| match fact {
            Fact::Display(DisplayFact::Scale(_))
            | Fact::Display(DisplayFact::CellMetrics(_))
            | Fact::Display(DisplayFact::Occlusion(_))
            | Fact::Display(DisplayFact::ScrollerStyle(_)) => {
                let _ = window_sink.send(fact);
            }
            Fact::PanesMade { .. } => {
                let _ = made_sink.send(fact);
            }
            fact => {
                let _ = sink.send((Instant::now(), fact));
            }
        })
        .expect("a display");
        let port = display.port();
        window.orderFrontRegardless();

        the_page_without_the_key_stays_opaque_and_nothing_aborts(&facts);
        the_display_reports_what_its_window_is_at_and_that_it_shows_once_it_does(
            &window_facts,
            &window,
            mtm,
        );
        a_new_backing_at_the_same_scale_reports_nothing(&window_facts, &window);
        the_scroller_style_is_read_again_when_the_system_says_it_changed(&window_facts, mtm);
        the_host_is_directly_below_the_webview(&webview);
        a_layout_without_a_marker_is_placed_on_arrival_after_a_wait(&*port, &webview, &facts);
        a_pane_appears_when_it_has_both_a_place_and_a_frame(&*port, &webview);
        the_panes_a_pass_makes_are_reported_once_with_what_they_took_and_none_made_says_nothing(
            &*port, &webview, &made,
        );
        a_new_page_life_waits_for_its_marker_and_wakes_the_idle_loop_to_give_up(
            &*port, &webview, &facts,
        );
        a_frame_that_comes_while_its_layout_waits_makes_its_pane_hidden_and_the_render_thread_draws_it(
            &*port, &webview, &window, &facts,
        );
        the_screen_shows_a_pane_from_its_hole_s_top_its_background_below_and_moved_at_once(
            &*port, &webview, &window,
        );
        a_blurred_pane_is_soft_on_screen_in_points_and_sharp_again_when_its_blur_goes(
            &*port, &webview, &window,
        );
        the_ghost_host_is_directly_above_the_webview_hidden_without_a_ghost_and_no_point_stops_at_it(
            &*port, &webview,
        );
        a_ghost_shows_its_view_live_above_the_page_and_goes_with_its_layout(
            &*port, &webview, &window,
        );
        a_frame_from_another_thread_makes_its_pane_at_once_and_the_next_is_drawn(
            &port, &webview, &window,
        );
        let last = a_hundred_and_fifty_shows_free_every_layer(&*port, &webview, &window);
        assert!(
            facts.try_iter().all(|(_, fact)| !matches!(
                fact,
                Fact::Gpu(_) | Fact::Display(DisplayFact::DeviceLost)
            )),
            "no GPU fault on the way"
        );
        dropping_the_display_takes_everything_away(display, &webview, last);
        window.close();
    }

    fn the_page_without_the_key_stays_opaque_and_nothing_aborts(facts: &Receiver<(Instant, Fact)>) {
        let (_, first) = facts.try_recv().expect("a fact at attach");
        assert!(
            matches!(first, Fact::Transparency(Transparency::Off(Opaque::NoKey))),
            "{first:?}"
        );
        println!("the page without the key stays opaque and nothing aborts: ok");
    }

    /// At attach, the window's scale, the cell a pane measures at it, the
    /// system's scroller style, and the window hidden — it shows only after
    /// the attach; then, once it shows, that it does.
    fn the_display_reports_what_its_window_is_at_and_that_it_shows_once_it_does(
        window_facts: &Receiver<Fact>,
        window: &NSWindow,
        mtm: MainThreadMarker,
    ) {
        let scale = window.backingScaleFactor();
        let cell = Painter::new(sf_mono(), |_| {})
            .expect("a painter of SF Mono")
            .cell_metrics(TEXT, scale as f32);
        let style = scroller_style(mtm);
        let mut reported: Vec<Fact> = window_facts.try_iter().collect();
        assert!(
            matches!(
                reported.get(..4),
                Some([
                    Fact::Display(DisplayFact::Scale(at)),
                    Fact::Display(DisplayFact::CellMetrics(measured)),
                    Fact::Display(DisplayFact::ScrollerStyle(preferred)),
                    Fact::Display(DisplayFact::Occlusion(true)),
                ]) if *at == scale && *measured == cell && *preferred == style
            ),
            "{reported:?}"
        );
        pump_until("the window shows", Duration::from_secs(2), || {
            reported.extend(window_facts.try_iter());
            matches!(
                reported.last(),
                Some(Fact::Display(DisplayFact::Occlusion(false)))
            )
        });
        assert!(
            reported[4..]
                .iter()
                .all(|fact| matches!(fact, Fact::Display(DisplayFact::Occlusion(_)))),
            "{reported:?}"
        );
        println!("the display reports what its window is at, and that it shows once it does: ok");
    }

    /// The system's scroller style, as the display says it.
    fn scroller_style(mtm: MainThreadMarker) -> ScrollerStyle {
        match NSScroller::preferredScrollerStyle(mtm) {
            NSScrollerStyle::Overlay => ScrollerStyle::Overlay,
            _ => ScrollerStyle::Legacy,
        }
    }

    /// The user's setting is not changed here: the system's word that it
    /// changed is posted in this process only, and the display reads the
    /// style again.
    fn the_scroller_style_is_read_again_when_the_system_says_it_changed(
        window_facts: &Receiver<Fact>,
        mtm: MainThreadMarker,
    ) {
        let style = scroller_style(mtm);
        // SAFETY: AppKit's constant, set before any code runs; posted with no
        // object, as NSScroller posts it.
        unsafe {
            NSNotificationCenter::defaultCenter()
                .postNotificationName_object(NSPreferredScrollerStyleDidChangeNotification, None);
        }
        let mut reported = Vec::new();
        pump_until("the style read again", Duration::from_secs(1), || {
            reported.extend(window_facts.try_iter());
            !reported.is_empty()
        });
        assert!(
            matches!(reported[..], [Fact::Display(DisplayFact::ScrollerStyle(read))] if read == style),
            "{reported:?}"
        );
        println!("the scroller style is read again when the system says it changed: ok");
    }

    /// The window says its backing changed for a new colour space too: the
    /// same scale is not reported again.
    fn a_new_backing_at_the_same_scale_reports_nothing(
        window_facts: &Receiver<Fact>,
        window: &NSWindow,
    ) {
        // SAFETY: AppKit's constant, set before any code runs; posted in this
        // process only, with the window it names as its object, as AppKit
        // posts it.
        unsafe {
            NSNotificationCenter::defaultCenter().postNotificationName_object(
                NSWindowDidChangeBackingPropertiesNotification,
                Some(window),
            );
        }
        turn();
        let again: Vec<Fact> = window_facts
            .try_iter()
            .filter(|fact| {
                matches!(
                    fact,
                    Fact::Display(DisplayFact::Scale(_))
                        | Fact::Display(DisplayFact::CellMetrics(_))
                )
            })
            .collect();
        assert!(again.is_empty(), "the same scale again: {again:?}");
        println!("a new backing at the same scale reports nothing: ok");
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

    fn a_layout_without_a_marker_is_placed_on_arrival_after_a_wait(
        port: &dyn TerminalDisplay,
        webview: &NSView,
        facts: &Receiver<(Instant, Fact)>,
    ) {
        port.show(V, Arc::new(screen(80, 24, 'a')));
        port.place(layout(1, &[V]));
        turn();
        assert_eq!(containers(webview).len(), 1, "drawn into a hidden pane");
        assert!(visible(webview).is_empty(), "waiting for its marker");
        let mut reported = Vec::new();
        pump_until("Sync(OnArrival)", Duration::from_secs(1), || {
            reported.extend(facts.try_iter());
            !reported.is_empty()
        });
        assert!(
            matches!(
                reported[..],
                [(
                    _,
                    Fact::Display(DisplayFact::CommitSync(CommitSync::OnArrival))
                )]
            ),
            "{reported:?}"
        );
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
        println!("a layout without a marker is placed on arrival after a wait: ok");
    }

    fn a_pane_appears_when_it_has_both_a_place_and_a_frame(
        port: &dyn TerminalDisplay,
        webview: &NSView,
    ) {
        port.place(layout(2, &[V, W]));
        turn();
        assert_eq!(containers(webview).len(), 1, "no Frame for W: no pane");
        port.show(W, Arc::new(screen(80, 24, 'b')));
        turn();
        assert_eq!(visible(webview).len(), 2, "W shows with its first Frame");
        port.release(W);
        turn();
        assert_eq!(containers(webview).len(), 1, "a released view goes");
        println!("a pane appears when it has both a place and a frame: ok");
    }

    /// The main thread's cost of a first show, which a person reads in the
    /// real window's log: a layout that shows two views with Frames and no
    /// panes yet makes both in its pass, said once, with the time it took;
    /// a pass that makes none — the same views placed again, a next Frame —
    /// says nothing.
    fn the_panes_a_pass_makes_are_reported_once_with_what_they_took_and_none_made_says_nothing(
        port: &dyn TerminalDisplay,
        webview: &NSView,
        made: &Receiver<Fact>,
    ) {
        const P: ViewId = ViewId(3);
        const Q: ViewId = ViewId(4);
        let _before: Vec<Fact> = made.try_iter().collect();
        port.show(P, Arc::new(screen(80, 24, 'p')));
        port.show(Q, Arc::new(screen(80, 24, 'q')));
        port.place(layout(3, &[P, Q]));
        turn();
        assert_eq!(visible(webview).len(), 2, "P and Q show");
        let reported: Vec<Fact> = made.try_iter().collect();
        assert!(
            matches!(
                reported[..],
                [Fact::PanesMade { count: 2, took }] if took > Duration::ZERO
            ),
            "{reported:?}"
        );

        port.place(layout(4, &[P, Q]));
        port.show(P, Arc::new(screen(80, 24, 'P')));
        turn();
        let reported: Vec<Fact> = made.try_iter().collect();
        assert!(reported.is_empty(), "no pane made: {reported:?}");
        port.release(P);
        port.release(Q);
        turn();
        assert!(containers(webview).is_empty(), "P and Q go");
        println!(
            "the panes a pass makes are reported once with what they took, and none made says nothing: ok"
        );
    }

    /// Once the window is quiet, nothing but the deadline's timer wakes the
    /// main run loop after the port's own wake for the layout: the layout of
    /// a new page life is placed when its wait ends, not whenever the next
    /// turn happens to run. It lists a view with no Frame, so nothing is
    /// drawn that could wake the loop.
    fn a_new_page_life_waits_for_its_marker_and_wakes_the_idle_loop_to_give_up(
        port: &dyn TerminalDisplay,
        webview: &NSView,
        facts: &Receiver<(Instant, Fact)>,
    ) {
        port.connect();
        // No page before shows its marker here: its panes go at the first
        // commit.
        pump_until(
            "a new page life hides the panes of the page before",
            Duration::from_millis(100),
            || visible(webview).is_empty(),
        );
        quiet();
        let laid = Instant::now();
        port.place(layout(1, &[ViewId(9)]));
        let mut reported = Vec::new();
        while reported.is_empty() && laid.elapsed() < Duration::from_secs(1) {
            pump(Duration::from_secs(1).saturating_sub(laid.elapsed()));
            reported.extend(facts.try_iter());
        }
        let [(at, Fact::Display(DisplayFact::CommitSync(CommitSync::OnArrival)))] = reported[..]
        else {
            panic!("{reported:?}");
        };
        // The wait is 100 ms; a loop nothing woke would sleep the pump's
        // whole second. The bound leaves a loaded machine room between them.
        let waited = at - laid;
        assert!(
            waited < Duration::from_millis(700),
            "placed {waited:?} after its arrival"
        );
        println!("a new page life waits for its marker and wakes the idle loop to give up: ok");
    }

    /// A view listed by a layout that waits for its commit, whose first
    /// Frame comes before that commit, has its pane made then, hidden — not
    /// in the commit that shows it — and handed to the render thread, which
    /// draws its first frame: no other Frame comes to draw it. Until that
    /// frame shows, the pane shows its background; only a drawn frame shows
    /// the first row's red.
    fn a_frame_that_comes_while_its_layout_waits_makes_its_pane_hidden_and_the_render_thread_draws_it(
        port: &dyn TerminalDisplay,
        webview: &NSView,
        window: &NSWindow,
        facts: &Receiver<(Instant, Fact)>,
    ) {
        const X: ViewId = ViewId(5);
        let mut frame = screen(80, 24, ' ');
        for cell in &mut frame.rows[0].cells {
            cell.bg = RED;
        }
        port.connect();
        pump_until(
            "the page before's panes go",
            Duration::from_millis(100),
            || visible(webview).is_empty(),
        );
        port.place(layout(1, &[X]));
        turn();
        assert!(containers(webview).is_empty(), "no Frame for X: no pane");
        port.show(X, Arc::new(frame));
        turn();
        assert_eq!(
            containers(webview).len(),
            1,
            "X's pane is made as its Frame comes"
        );
        assert!(visible(webview).is_empty(), "hidden until its commit");
        pump_until("the wait ends", Duration::from_secs(1), || {
            facts.try_iter().any(|(_, fact)| {
                matches!(
                    fact,
                    Fact::Display(DisplayFact::CommitSync(CommitSync::OnArrival))
                )
            })
        });
        assert_eq!(visible(webview).len(), 1, "X shows");
        // The hole at (10, 10) of the webview is (30, 30) on the canvas.
        pump_until_shown(window, "the render thread draws X's first frame", |shot| {
            shot.rgb(CGPoint::new(33.0, 31.0)).map(red)
        });
        port.release(X);
        println!(
            "a frame that comes while its layout waits makes its pane hidden, and the render thread draws it: ok"
        );
    }

    /// What the window shows, captured: a pane whose grid is smaller than
    /// its hole shows its first row at the hole's top and the Frame's
    /// background below its grid; a new background shows there as the Frame
    /// that has it comes; and a moved hole shows its pane there within a few
    /// frames, not on its way through an animation.
    fn the_screen_shows_a_pane_from_its_hole_s_top_its_background_below_and_moved_at_once(
        port: &dyn TerminalDisplay,
        webview: &NSView,
        window: &NSWindow,
    ) {
        const G: ViewId = ViewId(7);
        const GREEN: Rgba = Rgba {
            r: 30,
            g: 200,
            b: 30,
            a: 255,
        };
        let green = |rgb: [u8; 3]| rgb[1] > 140 && rgb[0] < 100 && rgb[2] < 100;
        // Ten columns, two rows: the first row red, under a 200 × 100 hole.
        let first_row_red = |background: Rgba| {
            let mut frame = screen(10, 2, ' ');
            frame.background = background;
            for cell in &mut frame.rows[0].cells {
                cell.bg = RED;
            }
            for cell in &mut frame.rows[1].cells {
                cell.bg = background;
            }
            frame
        };
        let is = |x: f64, y: f64, shot: &Shot, colour: &dyn Fn([u8; 3]) -> bool| {
            shot.rgb(CGPoint::new(x, y)).map(colour)
        };
        let dark = |rgb: [u8; 3]| rgb.iter().all(|&channel| channel < 60);
        port.show(G, Arc::new(first_row_red(BACKGROUND)));
        port.place(layout(2, &[G]));
        pump_until("G shows", Duration::from_secs(1), || {
            visible(webview).len() == 1
        });
        // The hole at (10, 10) of the webview is (30, 30) on the canvas.
        pump_until_shown(window, "the first row at the hole's top", |shot| {
            is(33.0, 31.0, shot, &red)
        });
        pump_until_shown(window, "the background below the grid", |shot| {
            is(33.0, 120.0, shot, &dark)
        });

        port.show(G, Arc::new(first_row_red(GREEN)));
        pump_until_shown(window, "the new background below the grid", |shot| {
            is(33.0, 120.0, shot, &green)
        });

        let mut moved = layout(3, &[G]);
        moved.shown[0].rect.y = 50.0;
        port.place(moved);
        pump_until("the hole moves", Duration::from_secs(1), || {
            visible(webview).first().map(|pane| pane.frame().origin.y) == Some(70.0)
        });
        // The top edge exactly at its new place: the first row starts there,
        // with nothing red left above it.
        pump_until_shown(window, "the pane at its new place at once", |shot| {
            Some(is(33.0, 71.0, shot, &red)? && !is(33.0, 68.0, shot, &red)?)
        });
        port.release(G);
        println!(
            "the screen shows a pane from its hole's top, its background below, and moved at once: ok"
        );
    }

    /// The holes' blur is one Core Image filter, of the layout's radius, on
    /// the canvas below the page: on screen it softens the pane in points, as
    /// CSS's `blur()` of that radius does the page, from the frame its layout
    /// is placed in; and it goes with the first layout that does not blur.
    fn a_blurred_pane_is_soft_on_screen_in_points_and_sharp_again_when_its_blur_goes(
        port: &dyn TerminalDisplay,
        webview: &NSView,
        window: &NSWindow,
    ) {
        const B: ViewId = ViewId(8);
        let mut frame = screen(10, 2, ' ');
        for row in &mut frame.rows {
            for cell in &mut row.cells[..5] {
                cell.bg = RED;
            }
        }
        let blurred = |epoch, blur| Layout {
            blur,
            ..layout(epoch, &[B])
        };
        // Five 8-point columns red from the hole's left at 30: the red edge
        // at 70. Six points past it, a blur of 4 points (σ) still shows a
        // fifteenth of the red, which Core Image's linear light lifts to
        // about +50; one of 4 pixels at 2× shows next to nothing.
        let past_the_edge = CGPoint::new(76.0, 40.0);
        let red_at = |shot: &Shot| shot.rgb(past_the_edge).map(|rgb| i32::from(rgb[0]));
        let background = i32::from(BACKGROUND.r);

        port.show(B, Arc::new(frame));
        port.place(blurred(4, 4.0));
        turn();
        let shown = visible(webview);
        let [pane] = &shown[..] else {
            panic!("B shows: {} panes", shown.len());
        };
        let canvas = pane.superlayer().expect("the holes' canvas");
        assert_eq!(blurs(&canvas), [4.0], "one blur, of the layout's radius");
        assert!(blurs(pane).is_empty(), "none on the pane's own layers");
        pump_until_shown(window, "the pane soft past the red edge", |shot| {
            Some(red_at(shot)? > background + 25)
        });

        port.place(blurred(5, 0.0));
        turn();
        assert!(blurs(&canvas).is_empty(), "no filter left");
        pump_until_shown(window, "the pane sharp again", |shot| {
            Some((red_at(shot)? - background).abs() <= 6)
        });
        port.release(B);
        println!(
            "a blurred pane is soft on screen in points and sharp again when its blur goes: ok"
        );
    }

    /// The ghost's host is the webview's sibling directly above it, the
    /// holes' directly below; it is hidden while there is no ghost pane, and
    /// while one shows no point of the webview hit-tests to it or to anything
    /// in it. A ghost needs no hole of its view, and its pane is made — shown
    /// at once — when its view's first Frame comes.
    fn the_ghost_host_is_directly_above_the_webview_hidden_without_a_ghost_and_no_point_stops_at_it(
        port: &dyn TerminalDisplay,
        webview: &NSView,
    ) {
        const D: ViewId = ViewId(11);
        // SAFETY: read on the main thread.
        let parent = unsafe { webview.superview() }.expect("a parent");
        let siblings = parent.subviews();
        let index = |view: &NSView| siblings.iter().position(|sibling| &*sibling == view);
        let (below, over) = (
            host(webview).expect("a host view"),
            above(webview).expect("a ghost host view"),
        );
        let first = index(&below).expect("the host among the siblings");
        assert_eq!(
            [index(webview), index(&over)],
            [Some(first + 1), Some(first + 2)],
            "below, the webview, above: adjacent"
        );
        assert!(over.isHidden(), "no ghost: hidden");

        // No hole: D is dragged from somewhere the page does not list.
        let mut dragging = layout(6, &[]);
        // The webview's left half.
        dragging.ghost = Some(Ghost {
            view: D,
            rect: CssRect {
                x: 0.0,
                y: 0.0,
                width: WEBVIEW.size.width / 2.0,
                height: WEBVIEW.size.height,
            },
            opacity: 1.0,
        });
        port.place(dragging);
        turn();
        assert!(over.isHidden(), "no Frame for D: no ghost pane");
        port.show(D, Arc::new(screen(10, 2, ' ')));
        turn();
        assert!(!over.isHidden(), "a ghost pane: shown");
        assert_eq!(
            ghosts(webview).iter().filter(|g| !g.isHidden()).count(),
            1,
            "the ghost shows as its Frame comes"
        );
        // SAFETY: read on the main thread.
        let frame_view = unsafe { parent.superview() };
        let mut stopped = Vec::new();
        for column in 0..20 {
            for row in 0..15 {
                let point = CGPoint::new(
                    WEBVIEW.origin.x + (f64::from(column) + 0.5) * WEBVIEW.size.width / 20.0,
                    WEBVIEW.origin.y + (f64::from(row) + 0.5) * WEBVIEW.size.height / 15.0,
                );
                let hit = parent.hitTest(parent.convertPoint_toView(point, frame_view.as_deref()));
                if hit.as_deref() != Some(webview) {
                    stopped.push(point);
                }
            }
        }
        assert!(
            stopped.is_empty(),
            "points that missed the webview: {stopped:?}"
        );

        port.place(layout(7, &[]));
        turn();
        assert!(over.isHidden(), "the ghost gone: hidden again");
        assert!(ghosts(webview).is_empty());
        port.release(D);
        println!(
            "the ghost host is directly above the webview, hidden without a ghost, and no point stops at it: ok"
        );
    }

    /// The ghost is a pane of its own above the page, drawn from its view's
    /// Frame: at its layout's rect, its content scaled to fit, its aspect
    /// kept, as opaque as the layout says from the frame its layout is placed
    /// in; it follows each new Frame of its view, background and all; and it
    /// goes, layers and drawables, with the first layout without it, or with
    /// its view.
    fn a_ghost_shows_its_view_live_above_the_page_and_goes_with_its_layout(
        port: &dyn TerminalDisplay,
        webview: &NSView,
        window: &NSWindow,
    ) {
        const D: ViewId = ViewId(12);
        let rgba = |r, g, b| Rgba { r, g, b, a: 255 };
        // Every cell `cells` but the last column's, blue.
        let coloured = |cells: Rgba, background: Rgba| {
            let mut frame = screen(10, 2, ' ');
            frame.background = background;
            for row in &mut frame.rows {
                for (column, cell) in row.cells.iter_mut().enumerate() {
                    cell.bg = if column == 9 {
                        rgba(30, 30, 220)
                    } else {
                        cells
                    };
                }
            }
            frame
        };
        let (red, green, teal) = (rgba(230, 30, 30), rgba(30, 200, 30), rgba(20, 90, 200));
        // The grid's width and 10 points more than its aspect's height: the
        // content, scaled, fills the ghost's width, and its background shows
        // above and below it.
        let cell = Painter::new(sf_mono(), |_| {})
            .expect("a painter of SF Mono")
            .cell_metrics(TEXT, window.backingScaleFactor() as f32);
        let grid = grid(cell, 10, 2);
        let (width, height) = (66.0, (66.0 * grid.height / grid.width).round() + 10.0);
        // Over D's hole below its grid, where the hole shows the background.
        let dragging = |epoch, opacity| {
            let mut layout = layout(epoch, &[D]);
            layout.ghost = Some(Ghost {
                view: D,
                rect: CssRect {
                    x: 110.0,
                    y: 60.0,
                    width,
                    height,
                },
                opacity,
            });
            layout
        };
        // The webview's top-left is (20, 20) on the canvas.
        let at = CGRect::new(CGPoint::new(130.0, 80.0), CGSize::new(width, height));
        let middle = CGPoint::new(at.origin.x + width / 2.0, at.origin.y + height / 2.0);
        let last_column = CGPoint::new(at.origin.x + width - 3.0, middle.y);
        let above_the_grid = CGPoint::new(middle.x, at.origin.y + 2.0);
        let below_the_ghost = CGPoint::new(middle.x, at.origin.y + height + 3.0);
        let pane_red = CGPoint::new(33.0, 31.0);

        port.show(D, Arc::new(coloured(red, BACKGROUND)));
        port.place(dragging(8, 1.0));
        turn();
        let shown: Vec<_> = ghosts(webview)
            .into_iter()
            .filter(|g| !g.isHidden())
            .collect();
        let [ghost] = &shown[..] else {
            panic!("one ghost shows: {}", shown.len());
        };
        assert_eq!(ghost.frame(), at, "at the layout's rect");
        assert_eq!(ghost.opacity(), 1.0);
        pump_until_shown(window, "the ghost opaque, scaled to fit", |shot| {
            let (ghost, pane) = (shot.rgb(middle)?, shot.rgb(pane_red)?);
            let (last, background) = (shot.rgb(last_column)?, shot.rgb(above_the_grid)?);
            Some(
                pane[0] > 150
                    && i32::from(ghost[0]) >= i32::from(pane[0]) * 9 / 10
                    && last[2] > 150
                    && last[0] < 100
                    && background.iter().all(|&channel| channel < 60),
            )
        });

        port.place(dragging(9, 0.5));
        turn();
        assert_eq!(ghost.opacity(), 0.5, "as opaque as the layout says");
        pump_until_shown(window, "the ghost half opaque, at once", |shot| {
            // Half the pane's red over the hole's background, just below the
            // ghost: within a few levels, not on its way from opaque.
            let ghost = i32::from(shot.rgb(middle)?[0]);
            let pane = i32::from(shot.rgb(pane_red)?[0]);
            let beneath = i32::from(shot.rgb(below_the_ghost)?[0]);
            Some((ghost * 2 - (pane + beneath)).abs() <= 20)
        });

        port.show(D, Arc::new(coloured(green, teal)));
        pump_until_drawn(
            window,
            "the ghost follows its Frame",
            Duration::from_secs(1),
            || {
                // Half the ghost over D's hole, which shows teal there now
                // too: green over teal, and teal — not the old background
                // over teal, about half as blue.
                Shot::of(window).is_some_and(|shot| {
                    let cells = shot.rgb(middle).is_some_and(|rgb| rgb[1] > rgb[0] + 40);
                    let background = shot
                        .rgb(above_the_grid)
                        .is_some_and(|rgb| rgb[2] > 150 && rgb[0] < 80);
                    cells && background
                })
            },
        );

        let weak = Weak::from_retained(&metal(ghost));
        drop(shown);
        port.place(layout(10, &[D]));
        turn();
        assert!(ghosts(webview).is_empty(), "the ghost's layers go");
        assert!(above(webview).expect("a ghost host view").isHidden());
        pump_until(
            "the ghost's metal layer is freed",
            Duration::from_secs(2),
            || weak.load().is_none(),
        );

        port.place(dragging(11, 1.0));
        turn();
        assert_eq!(ghosts(webview).len(), 1, "dragged again");
        port.release(D);
        turn();
        assert!(ghosts(webview).is_empty(), "the ghost goes with its view");
        assert!(above(webview).expect("a ghost host view").isHidden());
        println!("a ghost shows its view live above the page and goes with its layout: ok");
    }

    /// A Frame shown from another thread, as a terminal's feeder shows one:
    /// a listed view's first Frame wakes the quiet main run loop, whose pass
    /// makes the view's pane and shows it at once — not whenever the next
    /// turn happens to run — and the view's next Frame is drawn by the
    /// render thread.
    fn a_frame_from_another_thread_makes_its_pane_at_once_and_the_next_is_drawn(
        port: &Arc<dyn TerminalDisplay>,
        webview: &NSView,
        window: &NSWindow,
    ) {
        const Y: ViewId = ViewId(13);
        port.place(layout(12, &[Y]));
        turn();
        assert!(containers(webview).is_empty(), "no Frame for Y: no pane");
        quiet();
        let watched = webview.retain();
        let (shown, watch) = when(move || visible(&watched).len() == 1);
        let feeder = Arc::clone(port);
        let sending = thread::spawn(move || {
            thread::sleep(Duration::from_millis(50));
            let sent = Instant::now();
            feeder.show(Y, Arc::new(screen(80, 24, 'y')));
            sent
        });
        let started = Instant::now();
        while shown.get().is_none() && started.elapsed() < Duration::from_secs(1) {
            pump(Duration::from_secs(1).saturating_sub(started.elapsed()));
        }
        watch.invalidate();
        let sent = sending.join().expect("the feeder's Frame");
        let made = shown.get().expect("Y's pane shows");
        // A loop nothing woke would sleep the pump's whole second.
        let waited = made - sent;
        assert!(
            waited < Duration::from_millis(500),
            "Y's pane shown {waited:?} after its first Frame"
        );

        let layer = metal(&visible(webview)[0]);
        let cell = Painter::new(sf_mono(), |_| {})
            .expect("a painter of SF Mono")
            .cell_metrics(TEXT, window.backingScaleFactor() as f32);
        let grid = grid(cell, 81, 24);
        let feeder = Arc::clone(port);
        thread::spawn(move || feeder.show(Y, Arc::new(screen(81, 24, 'y'))))
            .join()
            .expect("the feeder's next Frame");
        pump_until_drawn(
            window,
            "the render thread draws Y's next Frame",
            Duration::from_secs(5),
            || layer.drawableSize() == grid,
        );
        port.release(Y);
        turn();
        assert!(containers(webview).is_empty(), "Y goes");
        println!("a frame from another thread makes its pane at once and the next is drawn: ok");
    }

    /// Each cycle shows V (its first frame drawn by the render thread), has
    /// the render thread draw it at a new grid, and hides it: its metal layer is
    /// freed, and the footprint stays at its warm baseline. Returns the last
    /// shown layer, still shown.
    fn a_hundred_and_fifty_shows_free_every_layer(
        port: &dyn TerminalDisplay,
        webview: &NSView,
        window: &NSWindow,
    ) -> Weak<CAMetalLayer> {
        let cell = Painter::new(sf_mono(), |_| {})
            .expect("a painter of SF Mono")
            .cell_metrics(TEXT, window.backingScaleFactor() as f32);
        let mut warm = 0;
        // V's Frame in this page life: a new life forgets the Frames of the
        // one before.
        port.show(V, Arc::new(screen(80, 24, 'c')));
        for cycle in 1..=CYCLES {
            port.place(layout(20 + 2 * u64::from(cycle), &[V]));
            turn();
            let shown = visible(webview);
            assert_eq!(shown.len(), 1, "cycle {cycle}: V shows");
            let columns = 80 + (cycle % 2) as usize;
            port.show(V, Arc::new(screen(columns, 24, 'c')));
            let layer = metal(&shown[0]);
            let grid = grid(cell, columns, 24);
            pump_until_drawn(
                window,
                &format!("cycle {cycle}: the render thread draws the new grid"),
                Duration::from_secs(5),
                || layer.drawableSize() == grid,
            );
            let weak = Weak::from_retained(&layer);
            drop((shown, layer));
            port.place(layout(21 + 2 * u64::from(cycle), &[]));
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
                warm = settled_footprint();
            }
        }
        let grown = settled_footprint().saturating_sub(warm);
        assert!(
            grown <= TOLERANCE,
            "the footprint grew {:.1} MB from cycle {WARM_UP} to {CYCLES}",
            grown as f64 / f64::from(1 << 20)
        );
        println!("a hundred and fifty shows free every layer: ok");

        port.place(layout(1000, &[V]));
        turn();
        let shown = visible(webview);
        Weak::from_retained(&metal(&shown[0]))
    }

    fn dropping_the_display_takes_everything_away(
        display: Display,
        webview: &NSView,
        last: Weak<CAMetalLayer>,
    ) {
        let hosts = [
            host(webview).expect("a host view"),
            above(webview).expect("a ghost host view"),
        ];
        drop(display);
        for host in hosts {
            // SAFETY: read on the main thread.
            assert!(
                unsafe { host.superview() }.is_none(),
                "the host views are gone"
            );
        }
        pump_until("the last layer is freed", Duration::from_secs(2), || {
            last.load().is_none()
        });
        pump(Duration::from_millis(10));
        println!("dropping the display takes everything away: ok");
    }

    /// One turn of the main run loop that waits for nothing: the stage's
    /// pass carries out what the port left it.
    fn turn() {
        pump(Duration::ZERO);
    }

    /// The main run loop turned until a turn sleeps 300 ms through: nothing
    /// wakes it now but what a check does.
    fn quiet() {
        pump_until("a quiet window", Duration::from_secs(3), || {
            let slept = Instant::now();
            pump(Duration::from_millis(300));
            slept.elapsed() >= Duration::from_millis(300)
        });
    }

    /// When `holds` first holds as a turn of the main run loop leaves it:
    /// an observer after the display's pass, before Core Animation's commit,
    /// notes the instant until it is invalidated.
    fn when(
        holds: impl Fn() -> bool + 'static,
    ) -> (Rc<Cell<Option<Instant>>>, CFRetained<CFRunLoopObserver>) {
        /// After the display's pass (1 999 000), before Core Animation's
        /// commit.
        const ORDER: isize = 1_999_500;
        let seen = Rc::new(Cell::new(None));
        let noted = Rc::clone(&seen);
        let look = RcBlock::new(move |_: *mut CFRunLoopObserver, _: CFRunLoopActivity| {
            if noted.get().is_none() && holds() {
                noted.set(Some(Instant::now()));
            }
        });
        let activities = CFRunLoopActivity::BeforeWaiting | CFRunLoopActivity::Exit;
        // SAFETY: the default allocator; the block owns what it reads.
        let observer = unsafe {
            CFRunLoopObserver::with_handler(None, activities.0, true, ORDER, Some(&look))
        }
        .expect("an observer");
        // SAFETY: a Core Foundation constant.
        let common = unsafe { kCFRunLoopCommonModes };
        CFRunLoop::main()
            .expect("the main run loop")
            .add_observer(Some(&observer), common);
        (seen, observer)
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
            ghost: None,
            blur: 0.0,
            gone: Vec::new(),
        }
    }

    /// The metal layer in a container.
    fn metal(container: &CALayer) -> Retained<CAMetalLayer> {
        // SAFETY: read on the main thread.
        let layers = unsafe { container.sublayers() }.expect("a container holds its metal layer");
        layers
            .firstObject()
            .and_then(|layer| layer.downcast::<CAMetalLayer>().ok())
            .expect("a CAMetalLayer")
    }

    /// Whether a pixel shows [`RED`].
    fn red(rgb: [u8; 3]) -> bool {
        rgb[0] > 150 && rgb[1] < 100 && rgb[2] < 100
    }

    fn grid(cell: CellMetrics, columns: usize, rows: u32) -> CGSize {
        CGSize::new(
            f64::from(columns as u32 * cell.width),
            f64::from(rows * cell.height),
        )
    }
}
