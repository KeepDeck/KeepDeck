//! What the first show of sixteen panes costs: the display's steps for a
//! new pane, one thread, in its order — the pane's layers, the painter's
//! pane, its surface, the first drawable, the first frame drawn into it, and
//! its present — each timed. The layers are a container and a metal layer
//! on a detached root, configured by a copy of `Host::new_pane` and `still`
//! in `src/infrastructure/macos/display/host.rs`: change it with them.
//! The render thread draws a new pane's first frame, so the first three
//! steps are the main thread's part of a show, and the last three — the
//! first drawable, the draw, the present — are the render thread's tick
//! after it: run here on one thread, pane after pane, as that tick runs
//! them. Then every pane's Frame is drawn once more into its next drawable,
//! each row kept from the first draw: the draw less the rows populate makes,
//! which is the most a populate run in parallel could take off that tick. A
//! round makes sixteen panes, then lets them all go, as the releases of a
//! team switched away do.
//!
//! The Frames are real: sixteen terminals opened through the terminals'
//! public API at the size, each fed its own agent-like output from the
//! generator the feeder's bench is fed by, their last Frames kept by a
//! display that keeps them.
//!
//! At scale 2 with the Overlay scroller, a cell of 16 × 32 px: the panes of
//! a 4 × 4 grid at KeepDeck's window sizes, and at 120 × 40, the stand's,
//! for comparison. One painter for the run: its first round, on a cold
//! atlas, is reported alone; then 25 warm rounds a size. Reported, as the
//! sixteen panes' sums (p50, p95, max): all six steps; the layers, the panes
//! and the surfaces — the main thread's; the render thread's tick — the
//! first drawable, the draw and the present; that tick with every row kept —
//! the first drawable, the draw again and the present. And each step's p50
//! and p95 for one pane.
//!
//! Run once by hand, in release:
//! `cargo bench -p keepdeck-terminal --bench first_show`; no threshold is
//! checked.

#[cfg(target_os = "macos")]
#[path = "support/agent.rs"]
mod agent;

#[cfg(target_os = "macos")]
fn main() {
    measure::run();
}

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
mod measure {
    use std::collections::BTreeMap;
    use std::ffi::c_void;
    use std::sync::mpsc::{self, Receiver, Sender};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use keepdeck_lifecycle_api::SessionId;
    use keepdeck_terminal::domain::display::{Drawn, FrameSource, TerminalDisplay};
    use keepdeck_terminal::domain::frame::Frame;
    use keepdeck_terminal::domain::layout::{CssRect, Epoch, Layout, Placed, ViewId, ViewTerminal};
    use keepdeck_terminal::domain::metrics::{CellMetrics, TextSize};
    use keepdeck_terminal::domain::terminal::{Grid, WAITS};
    use keepdeck_terminal::domain::theme::Rgba;
    use keepdeck_terminal::domain::views::BLINK;
    use keepdeck_terminal::infrastructure::macos::fonts::sf_mono;
    use keepdeck_terminal::infrastructure::paint::{Acquired, Painter};
    use keepdeck_terminal::infrastructure::terminals::Terminals;
    use objc2::rc::{autoreleasepool, Retained};
    use objc2::runtime::ProtocolObject;
    use objc2_core_graphics::CGColor;
    use objc2_foundation::{ns_string, NSDictionary, NSNull, NSString};
    use objc2_quartz_core::{
        kCAGravityBottomLeft, kCAOnOrderIn, kCAOnOrderOut, CAAction, CALayer, CAMetalLayer,
        CATransaction,
    };

    use crate::agent::{theme, Discard, Output};

    const PANES: usize = 16;
    /// The 4 × 4 grid's columns.
    const ACROSS: usize = 4;
    const SCALE: f64 = 2.0;
    /// The text the page draws terminals in.
    const TEXT: TextSize = TextSize {
        size: 13.0,
        line_height: 16.0,
    };
    /// The page's gap between panes, CSS px.
    const GAP: f64 = 6.0;
    const HISTORY: usize = 10_000;
    /// Each terminal's output, in pieces as a PTY hands them over.
    const OUTPUT: usize = 32 << 10;
    const PIECE: usize = 4 << 10;
    /// No Frame for this long: every terminal has shown its last.
    const QUIET: Duration = Duration::from_millis(500);
    const WARM: usize = 25;

    /// A size the panes are measured at.
    struct Size {
        what: &'static str,
        grid: Grid,
    }

    /// Each pane of a 4 × 4 grid at scale 2, cell 8 × 16 CSS px, Overlay
    /// scroller: the window less the strip (58), the bar (30), the grid's
    /// padding and gaps, each pane's border and header. The default window
    /// first: its first round is the cold one.
    const SIZES: [Size; 5] = [
        Size {
            what: "1280×800, the default window",
            grid: Grid { cols: 37, rows: 9 },
        },
        Size {
            what: "1512×950, a 14-inch laptop",
            grid: Grid { cols: 44, rows: 12 },
        },
        Size {
            what: "1728×1080, a 16-inch laptop",
            grid: Grid { cols: 51, rows: 14 },
        },
        Size {
            what: "2560×1400, an external display",
            grid: Grid { cols: 77, rows: 19 },
        },
        Size {
            what: "the stand's, for comparison",
            grid: Grid {
                cols: 120,
                rows: 40,
            },
        },
    ];

    /// The display the terminals are shown on: it keeps each view's latest
    /// Frame, with a word for every one.
    struct Keep {
        latest: Mutex<BTreeMap<ViewId, Arc<Frame>>>,
        tell: Mutex<Sender<()>>,
    }

    impl TerminalDisplay for Keep {
        fn connect(&self) {}

        fn place(&self, _: Layout) {}

        fn show(&self, view: ViewId, frame: Arc<Frame>, _: FrameSource) {
            if let Ok(mut latest) = self.latest.lock() {
                latest.insert(view, frame);
            }
            let _ = self.tell.lock().map(|tell| tell.send(()));
        }

        fn release(&self, _: ViewId) {}

        fn forget(&self, _: ViewId) {}

        fn drawn(&self, _: ViewId) -> Option<Drawn> {
            None
        }
    }

    /// Waits until no Frame has come for [`QUIET`].
    fn settle(shown: &Receiver<()>) {
        while shown.recv_timeout(QUIET).is_ok() {}
    }

    /// The last Frames of sixteen terminals of `grid`, shown in a 4 × 4
    /// grid of views on a display measuring `cell` at scale 2, each fed its
    /// own output.
    fn frames(grid: Grid, cell: CellMetrics) -> Vec<Arc<Frame>> {
        let (tell, shown) = mpsc::channel();
        let keep = Arc::new(Keep {
            latest: Mutex::default(),
            tell: Mutex::new(tell),
        });
        let terminals =
            Terminals::new(theme(), HISTORY, WAITS, BLINK, Arc::new(Discard), |_| Vec::new(), |_, _| ())
                .expect("the packer's thread");
        terminals.attach(keep.clone());
        terminals.metrics(cell, SCALE);
        let sessions: Vec<SessionId> = (1..=PANES as u64).map(SessionId).collect();
        let (width, height) = (
            f64::from(grid.cols) * f64::from(cell.width) / SCALE,
            f64::from(grid.rows) * f64::from(cell.height) / SCALE,
        );
        let mut shown_at = Vec::new();
        let mut listed = Vec::new();
        for (index, &session) in sessions.iter().enumerate() {
            terminals
                .open(session, grid, Box::new(Discard))
                .expect("a feeder");
            let view = ViewId(session.0);
            shown_at.push(Placed {
                view,
                rect: CssRect {
                    x: (index % ACROSS) as f64 * (width + GAP),
                    y: (index / ACROSS) as f64 * (height + GAP),
                    width,
                    height,
                },
                clip: None,
            });
            listed.push(ViewTerminal {
                view,
                session,
                form: None,
                input: true,
            });
        }
        let layout = Layout {
            epoch: Epoch(1),
            shown: shown_at,
            ghost: None,
            blur: 0.0,
            gone: Vec::new(),
            held: false,
            stage: None,
        };
        terminals.layout(layout, &listed);
        for &session in &sessions {
            for piece in Output::new(session.0, grid, false).take(OUTPUT).0.chunks(PIECE) {
                terminals.output(session, piece.to_vec());
            }
        }
        settle(&shown);
        let frames: Vec<Arc<Frame>> = {
            let latest = keep.latest.lock().expect("the kept Frames");
            sessions
                .iter()
                .map(|session| Arc::clone(&latest[&ViewId(session.0)]))
                .collect()
        };
        for &session in &sessions {
            terminals.release(session);
        }
        frames
    }

    /// One pane's first show, step by step, and its Frame drawn again.
    #[derive(Clone, Copy)]
    struct Steps {
        layers: Duration,
        pane: Duration,
        surface: Duration,
        acquire: Duration,
        draw: Duration,
        present: Duration,
        /// The same Frame drawn into the pane's next drawable, every row
        /// kept from the first draw.
        redraw: Duration,
    }

    impl Steps {
        const NAMES: [&'static str; 7] = [
            "layers", "pane", "surface", "acquire", "draw", "present", "redraw",
        ];

        fn each(&self) -> [Duration; 7] {
            [
                self.layers,
                self.pane,
                self.surface,
                self.acquire,
                self.draw,
                self.present,
                self.redraw,
            ]
        }

        /// The first show's six steps.
        fn all(&self) -> Duration {
            self.made() + self.tick()
        }

        /// The main thread's part of a show: the layers, the pane and the
        /// surface.
        fn made(&self) -> Duration {
            self.layers + self.pane + self.surface
        }

        /// The render thread's part, its tick after the show: the first
        /// drawable, the draw and the present.
        fn tick(&self) -> Duration {
            self.acquire + self.draw + self.present
        }

        /// That tick with every row kept: what is left of it if populate's
        /// rows cost it nothing.
        fn kept(&self) -> Duration {
            self.acquire + self.redraw + self.present
        }
    }

    /// No implicit animation on `layer` for any property the display
    /// changes, as the host stills each layer it makes: a copy of host.rs's
    /// `still`.
    fn still(layer: &CALayer) {
        let null = NSNull::null();
        let none: &ProtocolObject<dyn CAAction> = ProtocolObject::from_ref(&*null);
        // SAFETY: QuartzCore constants, set before any code runs.
        let (order_in, order_out) = unsafe { (kCAOnOrderIn, kCAOnOrderOut) };
        let keys: [&NSString; 13] = [
            ns_string!("bounds"),
            ns_string!("position"),
            ns_string!("frame"),
            ns_string!("hidden"),
            ns_string!("contentsScale"),
            ns_string!("backgroundColor"),
            ns_string!("contents"),
            ns_string!("sublayers"),
            ns_string!("anchorPoint"),
            ns_string!("filters"),
            ns_string!("opacity"),
            order_in,
            order_out,
        ];
        let actions = NSDictionary::from_slices(&keys, &[none; 13]);
        layer.setActions(Some(&actions));
    }

    /// A pane's layers on `root`, hidden, as the host makes a hole's: the
    /// container clipping, the metal layer at scale 2 with the drawable at
    /// its visual top-left, `background` where no drawable covers it — a
    /// copy of host.rs's `Host::new_pane` for `Fit::Grid`.
    fn layers(root: &CALayer, background: Rgba) -> (Retained<CALayer>, Retained<CAMetalLayer>) {
        let container = CALayer::new();
        still(&container);
        container.setHidden(true);
        container.setMasksToBounds(true);
        let metal = CAMetalLayer::new();
        still(&metal);
        // SAFETY: a QuartzCore constant, set before any code runs.
        metal.setContentsGravity(unsafe { kCAGravityBottomLeft });
        metal.setContentsScale(SCALE);
        let [r, g, b, a] =
            [background.r, background.g, background.b, background.a].map(|c| f64::from(c) / 255.0);
        metal.setBackgroundColor(Some(&CGColor::new_srgb(r, g, b, a)));
        container.addSublayer(&metal);
        root.addSublayer(&container);
        (container, metal)
    }

    /// One round: a pane made and shown for each Frame, timed; then each
    /// pane's Frame drawn again, its draw timed; then every pane let go, the
    /// transaction committed and the tick ended, as the render loop ends it.
    fn round(painter: &mut Painter, root: &CALayer, frames: &[Arc<Frame>]) -> Vec<Steps> {
        let steps = autoreleasepool(|_| {
            let mut made = Vec::with_capacity(frames.len());
            let mut steps = Vec::with_capacity(frames.len());
            for frame in frames {
                let start = Instant::now();
                let (container, metal) = layers(root, frame.background);
                let layered = Instant::now();
                let mut pane = painter.pane(SCALE as f32, TEXT);
                let paned = Instant::now();
                let target = wgpu::SurfaceTargetUnsafe::CoreAnimationLayer(
                    Retained::as_ptr(&metal) as *mut c_void,
                );
                // SAFETY: `target` is the pane's live CAMetalLayer.
                let mut surface = unsafe { painter.surface(target, pane.size_for(frame)) }
                    .expect("a surface on the layer");
                let surfaced = Instant::now();
                let Ok(Acquired::Ready(drawable)) = surface.acquire() else {
                    panic!("no drawable for a new layer");
                };
                let acquired = Instant::now();
                painter.draw(&mut pane, drawable.view(), frame);
                let drawn = Instant::now();
                drawable.present();
                let presented = Instant::now();
                steps.push(Steps {
                    layers: layered - start,
                    pane: paned - layered,
                    surface: surfaced - paned,
                    acquire: acquired - surfaced,
                    draw: drawn - acquired,
                    present: presented - drawn,
                    redraw: Duration::ZERO,
                });
                made.push((container, surface, pane));
            }
            for ((_, surface, pane), (frame, step)) in
                made.iter_mut().zip(frames.iter().zip(steps.iter_mut()))
            {
                let Ok(Acquired::Ready(drawable)) = surface.acquire() else {
                    panic!("no second drawable for a pane");
                };
                let start = Instant::now();
                painter.draw(pane, drawable.view(), frame);
                step.redraw = start.elapsed();
                drawable.present();
            }
            for (container, surface, pane) in made {
                drop(surface);
                drop(pane);
                container.removeFromSuperlayer();
            }
            steps
        });
        CATransaction::flush();
        painter.end_tick();
        steps
    }

    fn ms(duration: Duration) -> f64 {
        duration.as_secs_f64() * 1e3
    }

    /// The `q` quantile of `values`, nearest rank.
    fn quantile(values: &[Duration], q: f64) -> Duration {
        let mut sorted = values.to_vec();
        sorted.sort();
        let rank = ((q * sorted.len() as f64).ceil() as usize).clamp(1, sorted.len());
        sorted[rank - 1]
    }

    /// p50 / p95 / max, ms.
    fn spread(values: &[Duration]) -> String {
        format!(
            "p50 {:.3} / p95 {:.3} / max {:.3}",
            ms(quantile(values, 0.5)),
            ms(quantile(values, 0.95)),
            ms(*values.iter().max().expect("a value")),
        )
    }

    /// The cold round: its sums, and each step's sum over the sixteen.
    fn cold(size: &Size, steps: &[Steps]) {
        let sum = |pick: fn(&Steps) -> Duration| ms(steps.iter().map(pick).sum());
        let each: Vec<String> = Steps::NAMES
            .iter()
            .enumerate()
            .map(|(at, name)| {
                let total: Duration = steps.iter().map(|step| step.each()[at]).sum();
                format!("{name} {:.3}", ms(total))
            })
            .collect();
        println!(
            "cold atlas, {} ({}×{}): 16 panes {:.3} ms; layers + pane + surface {:.3} ms; render tick (acquire + draw + present) {:.3} ms; with every row kept {:.3} ms; steps over the 16: {}",
            size.what,
            size.grid.cols,
            size.grid.rows,
            sum(Steps::all),
            sum(Steps::made),
            sum(Steps::tick),
            sum(Steps::kept),
            each.join(", "),
        );
    }

    /// The warm rounds of one size.
    fn warm(size: &Size, rounds: &[Vec<Steps>]) {
        let sums = |pick: fn(&Steps) -> Duration| -> Vec<Duration> {
            rounds
                .iter()
                .map(|round| round.iter().map(pick).sum())
                .collect()
        };
        let panes: Vec<Steps> = rounds.iter().flatten().copied().collect();
        let each: Vec<String> = Steps::NAMES
            .iter()
            .enumerate()
            .map(|(at, name)| {
                let values: Vec<Duration> = panes.iter().map(|step| step.each()[at]).collect();
                format!(
                    "{name} {:.3}/{:.3}",
                    ms(quantile(&values, 0.5)),
                    ms(quantile(&values, 0.95)),
                )
            })
            .collect();
        println!(
            "{} ({}×{}), {} warm rounds: 16 panes {} ms; layers + pane + surface {} ms; render tick (acquire + draw + present) {} ms; with every row kept {} ms; per pane p50/p95 ms: {}",
            size.what,
            size.grid.cols,
            size.grid.rows,
            rounds.len(),
            spread(&sums(Steps::all)),
            spread(&sums(Steps::made)),
            spread(&sums(Steps::tick)),
            spread(&sums(Steps::kept)),
            each.join(", "),
        );
    }

    pub fn run() {
        let mut painter = Painter::new(sf_mono(), |_| {}).expect("a painter of SF Mono");
        let cell = painter.cell_metrics(TEXT, SCALE as f32);
        println!(
            "first show of 16 panes, scale {SCALE}, cell {}×{} px, Overlay scroller",
            cell.width, cell.height
        );
        let root = CALayer::new();
        for (index, size) in SIZES.iter().enumerate() {
            let frames = frames(size.grid, cell);
            if index == 0 {
                cold(size, &round(&mut painter, &root, &frames));
            }
            let rounds: Vec<Vec<Steps>> = (0..WARM)
                .map(|_| round(&mut painter, &root, &frames))
                .collect();
            warm(size, &rounds);
        }
    }
}
