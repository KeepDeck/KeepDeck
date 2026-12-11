//! The display under a real WKWebView, without Tauri: a page that plays the
//! terminal surface — it asks the attach door for the marker, renders it, and
//! moves one hole a point per animation frame, sending each layout through a
//! script message handler as the glue routes the doors, to the display's
//! port. Run as its own binary on the main thread (`harness = false`).
//!
//! The oracle is an observer of its own, after the display's and before Core
//! Animation's commit: it reads the marker from WebKit's tree with its own
//! walk and decoding and checks that the pane is where that commit shows the
//! hole, blurred as that epoch's layout says (the page blurs it every other
//! ten epochs), and that the ghost shows above the page as that layout says
//! (the page drags the pane for fifteen epochs out of thirty, moving the
//! ghost and changing its opacity at every one).
//!
//! A new page asks the attach door before its first commit, while WebKit
//! still shows the page before: its panes stay under its holes until the
//! commit that takes that page away. A marker gone from a living page
//! (WebKit's tree rebuilt, the WebContent process crashed) is played by
//! removing the marker element.
//!
//! First, in a window of its own, closed before the checks above begin, a
//! webview made as the app's is — Tauri's background colour as its
//! under-page colour, an opaque page loaded before the display attaches — is
//! checked by what the window server composites: once the page drops its
//! background, its hole shows the pane, never that colour.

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

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
fn main() {
    checks::run();
}

#[cfg(target_os = "macos")]
mod checks {
    use std::cell::{Cell, RefCell};
    use std::collections::{BTreeMap, BTreeSet};
    use std::rc::Rc;
    use std::sync::mpsc::{self, Receiver};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use block2::RcBlock;
    use keepdeck_terminal::domain::display::{DisplayFact, TerminalDisplay};
    use keepdeck_terminal::domain::epochs::CommitSync;
    use keepdeck_terminal::domain::layout::{CssRect, Epoch, Ghost, Layout, Placed, ViewId};
    use keepdeck_terminal::domain::marker::{MarkerFormat, MARKER};
    use keepdeck_terminal::domain::theme::Rgba;
    use keepdeck_terminal::infrastructure::macos::display::{Display, Fact, Transparency};
    use objc2::rc::Retained;
    use objc2::runtime::ProtocolObject;
    use objc2::{define_class, msg_send, DefinedClass, MainThreadMarker, MainThreadOnly, Message};
    use objc2_app_kit::{NSColor, NSEventTrackingRunLoopMode};
    use objc2_core_foundation::{
        kCFRunLoopCommonModes, kCFRunLoopDefaultMode, CFRetained, CFRunLoop, CFRunLoopActivity,
        CFRunLoopObserver, CGPoint, CGRect, CGSize,
    };
    use objc2_foundation::{ns_string, NSDate, NSObject, NSObjectProtocol, NSRunLoop, NSString};
    use objc2_quartz_core::CALayer;
    use objc2_web_kit::{
        WKScriptMessage, WKScriptMessageHandler, WKUserContentController, WKWebView,
        WKWebViewConfiguration,
    };
    use serde::Deserialize;

    use super::frames::{screen, TEXT};
    use super::layers::{above, blurs, canvas, containers, ghosts, visible};
    use super::shot::{pump_until_shown, Shot};
    use super::window::{app, pump_until, window};

    const V: ViewId = ViewId(1);
    /// Epochs each page runs, below the marker's period: an epoch is what
    /// the marker shows.
    const EPOCHS: u64 = 120;
    /// A page that stops within half a period above where the next one
    /// starts: until the next page's first commit its marker is still in
    /// WebKit's tree, and reads as one of the next page's first epochs.
    const SHORT: u64 = 40;
    /// After the display's pass (1 999 000), before Core Animation's commit.
    const ORACLE: isize = 1_999_999;

    /// The page: the hole starts at (10, 10) and moves right a point per
    /// frame; the marker exists once the attach door said what it is.
    const PAGE: &str = r#"<!doctype html>
<html><head><style>
html, body { margin: 0; background: transparent; overflow: hidden; }
#hole { position: absolute; left: 10px; top: 10px; width: 200px; height: 100px; }
</style></head>
<body><div id="hole"></div><script>
const post = (said) => window.webkit.messageHandlers.term.postMessage(JSON.stringify(said));
let marker = null;
function begin(format) {
  marker = document.createElement('div');
  marker.style.cssText = `position: fixed; left: 0; top: 0; width: ${format.width}px; height: ${format.height}px; pointer-events: none; will-change: transform; transform: translateX(0px)`;
  document.body.appendChild(marker);
  const hole = document.getElementById('hole');
  let epoch = 0;
  const frame = () => {
    epoch += 1;
    const x = 10 + epoch;
    hole.style.left = `${x}px`;
    marker.style.transform = `translateX(${(epoch % format.period) * format.width}px)`;
    const blur = Math.floor(epoch / 10) % 2 * 2;
    const step = epoch % 60;
    const ghost = Math.floor(epoch / 15) % 2 === 0
      ? { view: 1, rect: { x: 20 + 3 * step, y: 120 + 2 * step, width: 80, height: 50 }, opacity: 0.4 + 0.1 * (epoch % 6) }
      : null;
    post({ kind: 'layout', layout: { epoch, shown: [{ view: 1, rect: { x, y: 10, width: 200, height: 100 }, clip: null }], ghost, blur } });
    if (epoch < EPOCHS) requestAnimationFrame(frame); else post({ kind: 'done' });
  };
  requestAnimationFrame(frame);
}
post({ kind: 'connect' });
</script></body></html>"#;

    /// The app's page before the display is heard from: opaque, its root
    /// painting the canvas (blue here); `data-terminals="below"` drops that
    /// background, as terminal.css does.
    const OPAQUE_PAGE: &str = r#"<!doctype html>
<html><head><style>
html { background: rgb(30, 30, 230); }
html[data-terminals="below"] { background: none; }
body { margin: 0; }
</style></head><body></body></html>"#;

    /// What the page says.
    #[derive(Deserialize)]
    #[serde(tag = "kind", rename_all = "lowercase")]
    enum Said {
        Connect,
        Layout { layout: Layout },
        Done,
    }

    /// The doors, as the glue routes them to the display's port.
    struct Doors {
        port: RefCell<Option<Arc<dyn TerminalDisplay>>>,
        webview: RefCell<Option<Retained<WKWebView>>>,
        /// The marker, as the attach door said.
        format: Cell<Option<MarkerFormat>>,
        /// Each epoch's layout, as the page sent it.
        sent: RefCell<BTreeMap<u64, Layout>>,
        /// Pages that ran all their epochs.
        done: Cell<u32>,
    }

    impl Doors {
        fn hear(&self, said: &str) {
            let port = self.port.borrow();
            let port = port.as_ref().expect("a display's port");
            match serde_json::from_str(said).expect("what the page says") {
                Said::Connect => {
                    port.connect();
                    // A new page life forgets every Frame: V is drawn anew,
                    // as its terminal draws a view the new page lays out.
                    port.show(V, Arc::new(screen(80, 24, 'w')));
                    let format = MARKER;
                    self.format.set(Some(format));
                    let format = serde_json::to_string(&format).expect("the format as JSON");
                    let webview = self.webview.borrow();
                    script(
                        webview.as_ref().expect("the webview"),
                        &format!("begin({format})"),
                    );
                }
                Said::Layout { layout } => {
                    self.sent
                        .borrow_mut()
                        .insert(layout.epoch.0, layout.clone());
                    port.place(layout);
                }
                Said::Done => self.done.set(self.done.get() + 1),
            }
        }
    }

    define_class!(
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[name = "KeepDeckTerminalTestDoors"]
        #[ivars = Rc<Doors>]
        struct Handler;

        unsafe impl NSObjectProtocol for Handler {}

        unsafe impl WKScriptMessageHandler for Handler {
            #[unsafe(method(userContentController:didReceiveScriptMessage:))]
            fn did_receive(&self, _: &WKUserContentController, message: &WKScriptMessage) {
                // SAFETY: the page posts strings.
                let body = unsafe { message.body() };
                let said = body.downcast::<NSString>().expect("a string");
                self.ivars().hear(&said.to_string());
            }
        }
    );

    impl Handler {
        fn new(mtm: MainThreadMarker, doors: Rc<Doors>) -> Retained<Handler> {
            let this = Handler::alloc(mtm).set_ivars(doors);
            // SAFETY: NSObject's init.
            unsafe { msg_send![super(this), init] }
        }
    }

    /// What the oracle saw.
    #[derive(Default)]
    struct Seen {
        /// Epochs whose pane was checked against the marker.
        checked: BTreeSet<u64>,
        /// Of those, the ones whose layout blurs the pane.
        blurred: BTreeSet<u64>,
        /// Of those, the ones whose layout has a ghost.
        ghosted: BTreeSet<u64>,
        mismatches: Vec<String>,
        /// Watching for the commit in which the marker goes.
        watching: bool,
        /// The panes visible in that commit.
        visible_when_gone: Option<usize>,
        /// The marker of the page before a load, while it is in the tree.
        page_before: Option<Retained<CALayer>>,
        /// Commits that still showed the page before.
        under_page_before: u32,
        /// Of those, the ones in which no pane showed under its holes.
        bare_under_page_before: u32,
    }

    pub fn run() {
        let mtm = MainThreadMarker::new().expect("run on the main thread");
        let Some(_app) = app(mtm) else {
            return;
        };
        let doors = Rc::new(Doors {
            port: RefCell::new(None),
            webview: RefCell::new(None),
            format: Cell::new(None),
            sent: RefCell::new(BTreeMap::new()),
            done: Cell::new(0),
        });
        let handler = Handler::new(mtm, Rc::clone(&doors));
        // SAFETY: a fresh configuration; the handler stays registered until
        // it is removed below.
        let configuration = unsafe { WKWebViewConfiguration::new(mtm) };
        let controller = unsafe { configuration.userContentController() };
        unsafe {
            controller.addScriptMessageHandler_name(
                ProtocolObject::from_ref(&*handler),
                ns_string!("term"),
            )
        };
        a_hole_shows_its_pane_never_the_webview_s_under_page_colour(mtm);
        let window = window(mtm, 480.0, 300.0);
        let content = window.contentView().expect("a content view");
        // SAFETY: a web view with the configuration above.
        let webview = unsafe {
            WKWebView::initWithFrame_configuration(mtm.alloc(), content.bounds(), &configuration)
        };
        content.addSubview(&webview);
        *doors.webview.borrow_mut() = Some(webview.clone());

        let (sink, facts) = mpsc::channel();
        let display = Display::attach(mtm, &webview, TEXT, move |fact| {
            let _ = sink.send(fact);
        })
        .expect("a display");
        let port = display.port();
        port.show(V, Arc::new(screen(80, 24, 'w')));
        *doors.port.borrow_mut() = Some(port);
        let seen = Rc::new(RefCell::new(Seen::default()));
        let oracle = oracle(&webview, window.backingScaleFactor(), &doors, &seen);
        window.orderFrontRegardless();
        let mut reported = Vec::new();

        the_page_is_transparent(&facts, &mut reported);
        load(&webview, EPOCHS);
        every_layout_is_placed_in_the_commit_that_shows_its_marker(
            &doors,
            &facts,
            &mut reported,
            &seen,
        );
        a_marker_gone_hides_every_pane_in_that_commit_until_it_is_back(
            &webview,
            &facts,
            &mut reported,
            &seen,
        );
        a_new_page_starts_a_new_page_life(&webview, &doors, &facts, &mut reported, &seen);
        every_layout_is_placed_in_its_commit_in_any_mode_of_the_run_loop(&webview, &doors, &seen);
        a_pane_a_waiting_layout_lists_outlives_an_older_layout_s_placing(&webview, &doors);

        oracle.invalidate();
        doors.port.borrow_mut().take();
        drop(display);
        // SAFETY: the handler registered above.
        unsafe { controller.removeScriptMessageHandlerForName(ns_string!("term")) };
        doors.webview.borrow_mut().take();
        window.close();
    }

    /// The webview made and loaded as the app's is, in the app's order: wry
    /// without its `transparent` feature puts no `drawsBackground` key in its
    /// configuration and gives it Tauri's background colour as its
    /// under-page colour; the page loads opaque; then the display attaches
    /// and turns `drawsBackground` off; then the page drops its background
    /// over a hole. A webview so made paints its under-page colour where the
    /// page draws nothing, over the pane beneath, unless the display cleared
    /// it. Each colour is one nothing else is: the under-page colour magenta,
    /// the page blue, the pane's background green. In a window of its own,
    /// closed at the end, so the other checks' window shows only after their
    /// display is attached, as before.
    fn a_hole_shows_its_pane_never_the_webview_s_under_page_colour(mtm: MainThreadMarker) {
        const GREEN: Rgba = Rgba {
            r: 30,
            g: 200,
            b: 30,
            a: 255,
        };
        let hole = CssRect {
            x: 40.0,
            y: 40.0,
            width: 200.0,
            height: 100.0,
        };
        // Below the pane's two rows, where only its background shows.
        let below_the_grid = CGPoint::new(hole.x + 100.0, hole.y + 80.0);
        let blue = |rgb: [u8; 3]| rgb[2] > 140 && rgb[0] < 100 && rgb[1] < 100;
        let green = |rgb: [u8; 3]| rgb[1] > 140 && rgb[0] < 100 && rgb[2] < 100;
        let magenta = |rgb: [u8; 3]| rgb[0] > 140 && rgb[2] > 140 && rgb[1] < 100;
        let window = window(mtm, 480.0, 300.0);
        let shown = || Shot::of(&window).and_then(|shot| shot.rgb(below_the_grid));

        let content = window.contentView().expect("a content view");
        // SAFETY: a fresh configuration, none of its keys set.
        let configuration = unsafe { WKWebViewConfiguration::new(mtm) };
        // SAFETY: a web view with that configuration.
        let webview = unsafe {
            WKWebView::initWithFrame_configuration(mtm.alloc(), content.bounds(), &configuration)
        };
        let under_page = NSColor::colorWithSRGBRed_green_blue_alpha(0.9, 0.1, 0.9, 1.0);
        // SAFETY: a colour, which the webview copies, set as wry sets Tauri's.
        unsafe { webview.setUnderPageBackgroundColor(Some(&under_page)) };
        content.addSubview(&webview);
        window.orderFrontRegardless();
        // SAFETY: a page of its own, with no base URL.
        unsafe { webview.loadHTMLString_baseURL(&NSString::from_str(OPAQUE_PAGE), None) };
        pump_until("the opaque page shows", Duration::from_secs(5), || {
            shown().is_some_and(blue)
        });

        let display = Display::attach(mtm, &webview, TEXT, |_| {}).expect("a display");
        let port = display.port();
        let mut frame = screen(10, 2, ' ');
        frame.background = GREEN;
        port.show(V, Arc::new(frame));
        port.place(Layout {
            epoch: Epoch(1),
            shown: vec![Placed {
                view: V,
                rect: hole,
                clip: None,
            }],
            ghost: None,
            blur: 0.0,
            gone: Vec::new(),
        });
        pump_until("the pane is placed", Duration::from_secs(1), || {
            visible(&webview).len() == 1
        });
        assert!(shown().is_some_and(blue), "the opaque page over the pane");

        script(
            &webview,
            "document.documentElement.dataset.terminals = 'below'",
        );
        pump_until(
            "the page drops its background",
            Duration::from_secs(2),
            || shown().is_some_and(|rgb| !blue(rgb)),
        );
        pump_until_shown(&window, "the hole shows its pane", |shot| {
            let rgb = shot.rgb(below_the_grid)?;
            assert!(
                !magenta(rgb),
                "the hole shows the webview's under-page colour {rgb:?}, not its pane"
            );
            Some(green(rgb))
        });
        drop(display);
        webview.removeFromSuperview();
        window.close();
        println!("a hole shows its pane, never the webview's under-page colour: ok");
    }

    fn the_page_is_transparent(facts: &Receiver<Fact>, reported: &mut Vec<Fact>) {
        reported.extend(facts.try_iter());
        let transparency: Vec<&Fact> = reported
            .iter()
            .filter(|fact| matches!(fact, Fact::Transparency(_)))
            .collect();
        assert!(
            matches!(reported.first(), Some(Fact::Transparency(Transparency::On)))
                && transparency.len() == 1,
            "said first, and once: {reported:?}"
        );
        println!("the page is transparent: ok");
    }

    fn every_layout_is_placed_in_the_commit_that_shows_its_marker(
        doors: &Doors,
        facts: &Receiver<Fact>,
        reported: &mut Vec<Fact>,
        seen: &RefCell<Seen>,
    ) {
        pump_until("the marker is found", Duration::from_secs(1), || {
            reported.extend(facts.try_iter());
            syncs(reported).contains(&CommitSync::Exact)
        });
        pump_until("the page runs its epochs", Duration::from_secs(10), || {
            doors.done.get() == 1
        });
        reported.extend(facts.try_iter());
        assert_eq!(syncs(reported), [CommitSync::Exact], "never on arrival");
        let seen = seen.borrow();
        assert!(seen.mismatches.is_empty(), "{:#?}", seen.mismatches);
        assert!(
            seen.checked.len() >= 60,
            "only {} of {EPOCHS} epochs checked",
            seen.checked.len()
        );
        let (checked, blurred, ghosted) =
            (seen.checked.len(), seen.blurred.len(), seen.ghosted.len());
        assert!(
            blurred >= 10 && checked - blurred >= 10,
            "{blurred} of {checked} checked epochs blurred"
        );
        assert!(
            ghosted >= 10 && checked - ghosted >= 10,
            "{ghosted} of {checked} checked epochs with a ghost"
        );
        println!(
            "every layout is placed in the commit that shows its marker: ok ({checked} epochs checked, {blurred} blurred, {ghosted} with a ghost)"
        );
    }

    fn a_marker_gone_hides_every_pane_in_that_commit_until_it_is_back(
        webview: &WKWebView,
        facts: &Receiver<Fact>,
        reported: &mut Vec<Fact>,
        seen: &RefCell<Seen>,
    ) {
        seen.borrow_mut().watching = true;
        script(webview, "marker.remove()");
        pump_until("the marker is lost", Duration::from_secs(1), || {
            reported.extend(facts.try_iter());
            syncs(reported).len() == 2
        });
        assert_eq!(syncs(reported), [CommitSync::Exact, CommitSync::Lost]);
        assert_eq!(
            seen.borrow().visible_when_gone,
            Some(0),
            "hidden in that commit"
        );
        script(webview, "document.body.appendChild(marker)");
        pump_until("the marker is found again", Duration::from_secs(1), || {
            reported.extend(facts.try_iter());
            syncs(reported).len() == 3
        });
        assert_eq!(syncs(reported)[2], CommitSync::Exact);
        assert_eq!(visible(webview).len(), 1, "the last layout is placed again");
        println!("a marker gone hides every pane in that commit until it is back: ok");
    }

    fn a_new_page_starts_a_new_page_life(
        webview: &WKWebView,
        doors: &Doors,
        facts: &Receiver<Fact>,
        reported: &mut Vec<Fact>,
        seen: &RefCell<Seen>,
    ) {
        let checked = seen.borrow().checked.len();
        load(webview, SHORT);
        pump_until(
            "the short page runs its epochs",
            Duration::from_secs(10),
            || doors.done.get() == 2,
        );
        {
            let mut seen = seen.borrow_mut();
            seen.checked.clear();
            seen.blurred.clear();
            seen.ghosted.clear();
            let page = webview.layer().expect("the page's layer");
            let format = doors.format.get().expect("the attach door's marker");
            seen.page_before =
                find_marker(&page, f64::from(format.width), f64::from(format.height));
            assert!(seen.page_before.is_some(), "the short page's marker");
        }
        load(webview, EPOCHS);
        pump_until(
            "the new page runs its epochs",
            Duration::from_secs(10),
            || doors.done.get() == 3,
        );
        reported.extend(facts.try_iter());
        assert_eq!(
            syncs(reported)[3..],
            [CommitSync::Exact, CommitSync::Exact],
            "each page's epochs start anew"
        );
        let seen = seen.borrow();
        assert!(seen.mismatches.is_empty(), "{:#?}", seen.mismatches);
        assert!(
            seen.checked.len() >= 60,
            "{} of {checked}",
            seen.checked.len()
        );
        assert!(seen.under_page_before > 0, "commits showed the page before");
        assert_eq!(
            seen.bare_under_page_before, 0,
            "the page before's holes showed no pane in {} of {} commits",
            seen.bare_under_page_before, seen.under_page_before
        );
        assert!(
            !reported
                .iter()
                .any(|fact| matches!(fact, Fact::Gpu(_) | Fact::Display(DisplayFact::DeviceLost))),
            "{reported:?}"
        );
        println!("a new page starts a new page life: ok");
    }

    /// How the main run loop is turned while a page runs its epochs.
    #[derive(Clone, Copy, Debug)]
    enum Turn {
        /// In the mode AppKit runs during a live resize or a drag.
        Tracking,
        /// Polled, never waiting: Core Animation commits at the loop's exit,
        /// and no turn is about to wait.
        Polled,
    }

    /// The pass runs in every mode the main run loop runs in, and at the
    /// loop's exit as well as before it waits: a page whose epochs run while
    /// the loop tracks, then while it is only polled, has each layout placed
    /// in the commit that shows its marker.
    fn every_layout_is_placed_in_its_commit_in_any_mode_of_the_run_loop(
        webview: &WKWebView,
        doors: &Doors,
        seen: &RefCell<Seen>,
    ) {
        for turn in [Turn::Tracking, Turn::Polled] {
            let pages = doors.done.get();
            {
                let mut seen = seen.borrow_mut();
                seen.checked.clear();
                seen.blurred.clear();
                seen.ghosted.clear();
                let page = webview.layer().expect("the page's layer");
                let format = doors.format.get().expect("the attach door's marker");
                seen.page_before =
                    find_marker(&page, f64::from(format.width), f64::from(format.height));
            }
            load(webview, EPOCHS);
            let deadline = Instant::now() + Duration::from_secs(10);
            while doors.done.get() == pages {
                assert!(Instant::now() < deadline, "timed out: {turn:?}");
                match turn {
                    Turn::Tracking => {
                        let until = NSDate::dateWithTimeIntervalSinceNow(0.005);
                        // SAFETY: an AppKit constant, set before any code runs.
                        let mode = unsafe { NSEventTrackingRunLoopMode };
                        NSRunLoop::currentRunLoop().runMode_beforeDate(mode, &until);
                    }
                    Turn::Polled => {
                        // SAFETY: a Core Foundation constant.
                        let mode = unsafe { kCFRunLoopDefaultMode };
                        CFRunLoop::run_in_mode(mode, 0.0, false);
                    }
                }
            }
            let seen = seen.borrow();
            assert!(
                seen.mismatches.is_empty(),
                "{turn:?}: {:#?}",
                seen.mismatches
            );
            assert!(
                seen.checked.len() >= 60,
                "{turn:?}: only {} of {EPOCHS} epochs checked",
                seen.checked.len()
            );
        }
        println!("every layout is placed in its commit in any mode of the run loop: ok");
    }

    /// A layout that waits for its commit shows a slot the one before it
    /// does not — a view's hole, or its ghost: when the one before is
    /// placed, that slot's pane stays, hidden — the same layers, its first
    /// frame already drawn, or shown before — and shows in its own layout's
    /// commit. The page has run its epochs and holds its marker; the test
    /// sends the layouts and moves the marker itself.
    fn a_pane_a_waiting_layout_lists_outlives_an_older_layout_s_placing(
        webview: &WKWebView,
        doors: &Doors,
    ) {
        const W: ViewId = ViewId(2);
        let format = doors.format.get().expect("the attach door's marker");
        let show = |epoch: u64| {
            let k = epoch % u64::from(format.period);
            script(
                webview,
                &format!(
                    "marker.style.transform = 'translateX({}px)'",
                    k * u64::from(format.width)
                ),
            );
        };
        // The page's holes are 10 points down; these, `y`.
        let layout = |epoch: u64, views: &[ViewId], y: f64| Layout {
            epoch: Epoch(epoch),
            shown: views
                .iter()
                .map(|&view| Placed {
                    view,
                    rect: CssRect {
                        x: 40.0 + 220.0 * (view.0 - 1) as f64,
                        y,
                        width: 200.0,
                        height: 100.0,
                    },
                    clip: None,
                })
                .collect(),
            ghost: None,
            blur: 0.0,
            gone: Vec::new(),
        };
        let port = doors.port.borrow();
        let port = port.as_ref().expect("a display's port");
        port.show(W, Arc::new(screen(80, 24, 'v')));
        let before = containers(webview);
        let top = |pane: &CALayer| pane.frame().origin.y;
        let page_top = visible(webview).first().map(|pane| top(pane));
        let at = |y: f64| page_top.map(|page_top| page_top + y - 10.0);
        assert!(page_top.is_some(), "the page's pane shows");
        let older = EPOCHS + 1;
        port.place(layout(older, &[V], 150.0));
        port.place(layout(older + 1, &[V, W], 150.0));
        pump_until(
            "the stage takes both layouts",
            Duration::from_secs(1),
            || containers(webview).len() > before.len(),
        );
        let made: Vec<_> = containers(webview)
            .into_iter()
            .filter(|layer| before.iter().all(|old| !std::ptr::eq(&**old, &**layer)))
            .collect();
        let [w] = &made[..] else {
            panic!("W's pane is made as its layout arrives: {} new", made.len());
        };
        assert!(w.isHidden(), "hidden until its commit");
        let same = |what: &str| {
            assert!(
                containers(webview)
                    .iter()
                    .any(|layer| std::ptr::eq(&**layer, &**w)),
                "{what}: W's pane is the one made as its layout arrived"
            );
        };

        show(older);
        pump_until("the older layout is placed", Duration::from_secs(1), || {
            visible(webview).first().map(|pane| top(pane)) == at(150.0)
        });
        same("the older layout placed");
        assert!(w.isHidden(), "not listed by the older layout: hidden");
        assert_eq!(visible(webview).len(), 1, "only V shows");

        show(older + 1);
        pump_until(
            "W shows in its layout's commit",
            Duration::from_secs(1),
            || !w.isHidden(),
        );
        same("its own layout placed");
        assert_eq!(visible(webview).len(), 2);

        // Shown, then not listed by the next layout but by the one after.
        port.place(layout(older + 2, &[V], 160.0));
        port.place(layout(older + 3, &[V, W], 160.0));
        show(older + 2);
        pump_until("the next layout is placed", Duration::from_secs(1), || {
            visible(webview)
                .iter()
                .any(|pane| Some(top(pane)) == at(160.0))
        });
        same("the next layout placed");
        assert!(w.isHidden(), "not listed by the next layout: hidden");
        show(older + 3);
        pump_until("W shows again", Duration::from_secs(1), || !w.isHidden());
        same("the layout after placed");

        // W's ghost shown, then not in the next layout but in the one after:
        // the ghost's pane stays, hidden, as a hole's does.
        let dragged = |epoch: u64, ghost: bool| Layout {
            ghost: ghost.then_some(Ghost {
                view: W,
                rect: CssRect {
                    x: 300.0,
                    y: 200.0,
                    width: 80.0,
                    height: 50.0,
                },
                opacity: 0.5,
            }),
            ..layout(epoch, &[V, W], 160.0)
        };
        port.place(dragged(older + 4, true));
        show(older + 4);
        pump_until("the ghost shows", Duration::from_secs(1), || {
            ghosts(webview).iter().any(|ghost| !ghost.isHidden())
        });
        let [ghost] = &ghosts(webview)[..] else {
            panic!("one ghost pane");
        };
        let same_ghost = |what: &str| {
            let now = ghosts(webview);
            assert!(
                matches!(&now[..], [one] if std::ptr::eq(&**one, &**ghost)),
                "{what}: the ghost's pane is the one shown before"
            );
        };
        port.place(dragged(older + 5, false));
        port.place(dragged(older + 6, true));
        show(older + 5);
        pump_until(
            "the layout without the ghost is placed",
            Duration::from_secs(1),
            || ghost.isHidden(),
        );
        same_ghost("the layout without the ghost placed");
        show(older + 6);
        pump_until("the ghost shows again", Duration::from_secs(1), || {
            !ghost.isHidden()
        });
        same_ghost("the layout with the ghost placed again");
        println!("a pane a waiting layout lists outlives an older layout's placing: ok");
    }

    /// Run `script` in the page.
    fn script(webview: &WKWebView, script: &str) {
        // SAFETY: a script for the page, with no completion.
        unsafe { webview.evaluateJavaScript_completionHandler(&NSString::from_str(script), None) };
    }

    /// Load a page that runs `epochs` epochs.
    fn load(webview: &WKWebView, epochs: u64) {
        let page = PAGE.replace("EPOCHS", &epochs.to_string());
        // SAFETY: a page of its own, with no base URL.
        unsafe { webview.loadHTMLString_baseURL(&NSString::from_str(&page), None) };
    }

    fn syncs(reported: &[Fact]) -> Vec<CommitSync> {
        reported
            .iter()
            .filter_map(|fact| match fact {
                Fact::Display(DisplayFact::CommitSync(sync)) => Some(*sync),
                _ => None,
            })
            .collect()
    }

    /// The oracle, observing every turn of the main run loop until it is
    /// invalidated.
    fn oracle(
        webview: &WKWebView,
        scale: f64,
        doors: &Rc<Doors>,
        seen: &Rc<RefCell<Seen>>,
    ) -> CFRetained<CFRunLoopObserver> {
        let (webview, doors, seen) = (webview.retain(), Rc::clone(doors), Rc::clone(seen));
        let look = RcBlock::new(move |_: *mut CFRunLoopObserver, _: CFRunLoopActivity| {
            look(&webview, scale, &doors, &mut seen.borrow_mut());
        });
        let activities = CFRunLoopActivity::BeforeWaiting | CFRunLoopActivity::Exit;
        // SAFETY: the default allocator; the block owns what it reads.
        let observer = unsafe {
            CFRunLoopObserver::with_handler(None, activities.0, true, ORACLE, Some(&look))
        }
        .expect("an observer");
        // SAFETY: a Core Foundation constant.
        let common = unsafe { kCFRunLoopCommonModes };
        CFRunLoop::main()
            .expect("the main run loop")
            .add_observer(Some(&observer), common);
        observer
    }

    /// Where the coming commit shows the marker, and so the hole; whether the
    /// one visible pane is there.
    fn look(webview: &WKWebView, scale: f64, doors: &Doors, seen: &mut Seen) {
        let (Some(page), Some(format)) = (webview.layer(), doors.format.get()) else {
            return;
        };
        let (width, height) = (f64::from(format.width), f64::from(format.height));
        let shown = visible(webview);
        let above = above(webview).and_then(|host| canvas(&host));
        let ghosts: Vec<_> = ghosts(webview)
            .into_iter()
            .filter(|ghost| !ghost.isHidden())
            .collect();
        let Some(marker) = find_marker(&page, width, height) else {
            if seen.watching && seen.visible_when_gone.is_none() {
                seen.visible_when_gone = Some(shown.len() + ghosts.len());
            }
            return;
        };
        if seen.page_before.as_deref() == Some(&*marker) {
            seen.under_page_before += 1;
            if shown.is_empty() {
                seen.bare_under_page_before += 1;
            }
            return;
        }
        let bounds = marker.bounds();
        let x = marker.convertRect_toLayer(bounds, Some(&page)).origin.x;
        let k = (x / width).round();
        if (x - k * width).abs() > 0.5 {
            return;
        }
        let epoch = k as u64;
        let Some(layout) = doors.sent.borrow().get(&epoch).cloned() else {
            return;
        };
        let placed = &layout.shown[0];
        let hole_x = placed.rect.x;
        let [pane] = &shown[..] else {
            return;
        };
        let canvas = pane.superlayer().expect("the canvas");
        let corner = marker.convertRect_toLayer(bounds, Some(&canvas)).origin;
        let (left, top) = (corner.x - k * width, corner.y);
        let snap = |edge: f64| (edge * scale).round() / scale;
        let (x0, y0) = (snap(left + hole_x), snap(top + 10.0));
        let expected = CGRect::new(
            CGPoint::new(x0, y0),
            CGSize::new(snap(left + hole_x + 200.0) - x0, snap(top + 110.0) - y0),
        );
        seen.checked.insert(epoch);
        if pane.frame() != expected {
            seen.mismatches.push(format!(
                "epoch {epoch}: the pane at {:?}, the hole at {expected:?}",
                pane.frame()
            ));
        }
        let blur: Vec<f64> = layout.blurred().into_iter().collect();
        if !blur.is_empty() {
            seen.blurred.insert(epoch);
        }
        if blurs(&canvas) != blur {
            seen.mismatches.push(format!(
                "epoch {epoch}: the holes blurred by {:?}, the layout by {blur:?}",
                blurs(&canvas)
            ));
        }
        let shows = |ghost: &CALayer| (ghost.frame(), ghost.opacity());
        let showing: Vec<_> = ghosts.iter().map(|ghost| shows(ghost)).collect();
        let expected: Vec<_> = layout
            .ghost
            .zip(above)
            .map(|(ghost, above)| {
                let corner = marker.convertRect_toLayer(bounds, Some(&above)).origin;
                let (left, top) = (corner.x - k * width + ghost.rect.x, corner.y + ghost.rect.y);
                let (x0, y0) = (snap(left), snap(top));
                let frame = CGRect::new(
                    CGPoint::new(x0, y0),
                    CGSize::new(
                        snap(left + ghost.rect.width) - x0,
                        snap(top + ghost.rect.height) - y0,
                    ),
                );
                (frame, ghost.opacity as f32)
            })
            .into_iter()
            .collect();
        if !expected.is_empty() {
            seen.ghosted.insert(epoch);
        }
        if showing != expected {
            seen.mismatches.push(format!(
                "epoch {epoch}: the ghost shows {showing:?}, the layout says {expected:?}"
            ));
        }
    }

    /// The marker: the deepest layer of its size in the first chain of them.
    fn find_marker(layer: &CALayer, width: f64, height: f64) -> Option<Retained<CALayer>> {
        let is_marker = |layer: &CALayer| {
            let size = layer.bounds().size;
            size.width == width && size.height == height
        };
        // SAFETY: read on the main thread.
        let sublayers = unsafe { layer.sublayers() }.map_or_else(Vec::new, |all| all.to_vec());
        for sublayer in sublayers {
            if is_marker(&sublayer) {
                let mut deepest = sublayer;
                // SAFETY: read on the main thread.
                while let Some(next) = unsafe { deepest.sublayers() }
                    .and_then(|all| all.iter().find(|layer| is_marker(layer)))
                {
                    deepest = next;
                }
                return Some(deepest);
            }
            if let Some(found) = find_marker(&sublayer, width, height) {
                return Some(found);
            }
        }
        None
    }
}
