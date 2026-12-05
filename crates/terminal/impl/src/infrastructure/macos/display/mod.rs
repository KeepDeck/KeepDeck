//! The terminal's display on macOS: each shown view is a CAMetalLayer in a
//! host view directly below the transparent webview, seen through the hole
//! the page leaves for it. The main thread owns the layers and places each
//! layout in the Core Animation commit that shows its epoch's marker, so a
//! hole and its pane move in one frame; a newly shown pane's first frame is
//! drawn on the main thread, into its new, still hidden layer; from then on
//! the render thread draws it, on the display's ticks, whenever its Frame
//! changes.
//!
//! The glue builds a [`Display`] per window on the main thread from the
//! webview it gets from Tauri, and routes the page's doors to it. Everything
//! it reports is a code ([`Fact`]).

mod epoch;
mod host;
mod marker;
mod observer;
mod place;
mod render;
mod supervisor;
mod ticker;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ffi::c_void;
use std::rc::Rc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Instant;

use objc2::rc::Retained;
use objc2::{MainThreadMarker, Message};
use objc2_app_kit::{NSView, NSWindow};

use self::epoch::{Arrival, Epochs, Step};
use self::host::{make_transparent, Host, PaneLayers};
pub use self::marker::MarkerFormat;
use self::marker::{Marker, MARKER};
use self::observer::{Deadline, Observer};
use self::place::{fallback_origin, rects, Placement, Point};
use self::supervisor::{occluded, Flags, Supervisor};
use self::ticker::{Beat, Ticker};
use crate::domain::frame::Frame;
use crate::domain::layout::{Layout, Placed, ViewId};
use crate::infrastructure::macos::fonts::sf_mono;
use crate::infrastructure::paint::{Acquired, PaintError, Painted, Painter, TextSize};
pub use crate::infrastructure::render_loop::GpuFact;
use crate::infrastructure::render_loop::{lock, Adopted, Input, Painting, RenderLoop, Shared};

/// What the display reports, as codes.
#[derive(Debug)]
pub enum Fact {
    /// Whether the page lets the terminals show through: once, at attach,
    /// before anything else.
    Transparency(Transparency),
    /// How layouts are placed, on each change.
    Sync(CommitSync),
    Gpu(GpuFact),
}

/// How the page's layouts are placed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommitSync {
    /// In the commit that shows their epoch's marker: a hole and its pane
    /// move in one frame.
    Exact,
    /// When they arrive: no marker was found in time. A pane may be a frame
    /// off its hole while it moves.
    OnArrival,
    /// The marker went from WebKit's tree (the page's process crashed, or
    /// WebKit rebuilt the tree): every pane hid in that commit. The layout
    /// placed last shows again if the marker comes back before the page
    /// connects anew.
    Lost,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transparency {
    On,
    Off(Opaque),
}

/// Why the page stays opaque.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opaque {
    /// The webview has no `drawsBackground` to turn off.
    NoKey,
    /// It was turned off, and the webview is opaque all the same.
    StillOpaque,
}

/// Why a display could not be attached.
#[derive(Debug)]
pub enum AttachError {
    /// The webview is in no window.
    NoWindow,
    /// The webview is in no view.
    NoSuperview,
    /// The system gave no display link.
    NoDisplayLink,
    /// No painter could be built.
    Paint(PaintError),
}

/// Where facts go: any thread may report one.
type Facts = Arc<dyn Fn(Fact) + Send + Sync>;

/// One window's terminal display. It lives on the main thread, where it was
/// attached; dropping it stops it and takes its view away.
pub struct Display {
    stage: Rc<RefCell<Stage>>,
    observer: Option<Observer>,
    supervisor: Option<Supervisor>,
    input: Sender<Input>,
    render: Option<JoinHandle<()>>,
}

/// What the main thread owns: the window's views and layers, and what is
/// placed where.
struct Stage {
    webview: Retained<NSView>,
    window: Retained<NSWindow>,
    host: Host,
    /// The shown panes' layers, and panes made for a layout still waiting
    /// for its commit.
    panes: BTreeMap<ViewId, PaneLayers>,
    /// Which layout goes on the stage when.
    epochs: Epochs,
    marker: Marker,
    deadline: Deadline,
    /// The window's backing scale: read at attach, and again only when the
    /// window says it changed.
    scale: f64,
    text: TextSize,
    shared: Arc<Shared>,
    /// The painter generation the panes were made with.
    generation: u64,
    input: Sender<Input>,
    facts: Facts,
    ticker: Ticker,
    /// What the supervisor could not hand over while the stage was busy.
    flags: Rc<Flags>,
}

impl Display {
    /// Puts a layer-hosting view directly below `webview` in its superview,
    /// makes the page transparent, builds the painter (SF Mono) and starts
    /// the render thread, the display link, the supervisor and the observer
    /// of the main run loop's commits. The window is the webview's, and the
    /// host's parent is the webview's superview, found by position, never by
    /// class. `facts` gets every code,
    /// `Fact::Transparency` first. A display that cannot attach leaves the
    /// window as it was.
    pub fn attach(
        mtm: MainThreadMarker,
        webview: &NSView,
        text: TextSize,
        facts: impl Fn(Fact) + Send + Sync + 'static,
    ) -> Result<Display, AttachError> {
        let window = webview.window().ok_or(AttachError::NoWindow)?;
        // SAFETY: read on the main thread, where the view tree changes.
        let parent = unsafe { webview.superview() }.ok_or(AttachError::NoSuperview)?;
        let (input, inputs) = mpsc::channel();
        let faults = input.clone();
        let painter = Painter::new(sf_mono(), move |fault| {
            let _ = faults.send(Input::Fault(fault));
        })
        .map_err(AttachError::Paint)?;

        let host = Host::new(mtm, webview, &parent);
        let beat = Arc::new(Beat::new(input.clone()));
        let ticker =
            Ticker::new(host.view(), Arc::clone(&beat)).ok_or(AttachError::NoDisplayLink)?;
        let facts: Facts = Arc::new(facts);
        facts(Fact::Transparency(make_transparent(webview)));
        let shared = Arc::new(Shared::new(painter));
        let _ = input.send(Input::Occluded(occluded(&window)));
        let render = render::spawn(
            RenderLoop::new(Arc::clone(&shared), sf_mono(), input.clone()),
            inputs,
            beat,
            ticker.ticks(),
            Arc::clone(&facts),
        );
        let flags = Rc::new(Flags::default());
        let stage = Rc::new(RefCell::new(Stage {
            webview: webview.retain(),
            scale: window.backingScaleFactor(),
            window: window.clone(),
            host,
            panes: BTreeMap::new(),
            epochs: Epochs::new(MARKER),
            marker: Marker::new(MARKER),
            deadline: Deadline::new(),
            text,
            shared,
            generation: 0,
            input: input.clone(),
            facts,
            ticker,
            flags: Rc::clone(&flags),
        }));
        let supervisor = Supervisor::start(&window, Rc::downgrade(&stage), flags, input.clone());
        let observer = Observer::start(Rc::downgrade(&stage));
        Ok(Display {
            stage,
            observer: Some(observer),
            supervisor: Some(supervisor),
            input,
            render: Some(render),
        })
    }

    /// A new page life, on every page load: every pane hides, the epochs
    /// are forgotten, and the old page's marker is not read for the new
    /// page's. Returns the marker the page renders.
    pub fn connect(&self) -> MarkerFormat {
        let mut stage = self.stage.borrow_mut();
        stage.marker.retire();
        let step = stage.epochs.connect();
        stage.carry_out(step);
        stage.deadline.arm(None);
        MARKER
    }

    /// The page's layout: every listed view shown at its hole, every other
    /// one hidden — in the commit that shows its epoch, which it waits for
    /// with every newly listed view's first frame drawn into its hidden
    /// layers; or now, on arrival, or when that commit already happened.
    pub fn layout(&self, layout: Layout) {
        let mut stage = self.stage.borrow_mut();
        stage.take_flags();
        let placement = stage.placement_now();
        let views: Vec<ViewId> = layout.shown.iter().map(|placed| placed.view).collect();
        match stage.epochs.arrive(layout, placement, Instant::now()) {
            Arrival::Dropped => {}
            Arrival::Queued => {
                for view in views {
                    stage.prepare_hidden(view);
                }
            }
            Arrival::Now(step) => stage.carry_out(step),
        }
        let deadline = stage.epochs.deadline();
        stage.deadline.arm(deadline);
    }

    /// Show `frame` in `view`: it becomes the view's latest, the render
    /// thread draws it on its next tick, and a view the placed layout lists
    /// shows now if it had no Frame yet.
    pub fn submit(&self, view: ViewId, frame: Frame) {
        let mut stage = self.stage.borrow_mut();
        stage.take_flags();
        let frame = Arc::new(frame);
        if let Some(pane) = stage.panes.get_mut(&view) {
            pane.paint_background(frame.background);
        }
        lock(&stage.shared.latest).insert(view, frame);
        if !stage.panes.contains_key(&view) {
            if let Some((layout, placement)) = stage.epochs.placed().cloned() {
                if layout.shown.iter().any(|placed| placed.view == view) {
                    stage.place(&layout, placement);
                }
            }
        }
        let _ = stage.input.send(Input::Submitted);
    }

    /// `view` is gone: its Frame is forgotten and, if shown, its pane goes
    /// now.
    pub fn close(&self, view: ViewId) {
        let mut stage = self.stage.borrow_mut();
        lock(&stage.shared.latest).remove(&view);
        stage.release(view);
    }
}

impl Drop for Display {
    /// The observers are removed (the run loop's and the notifications'),
    /// the render thread stops (every surface let go in its transaction) and
    /// is joined; then the stage goes, and with it the deadline's timer, the
    /// display link and the host view with every layer on it.
    fn drop(&mut self) {
        self.observer.take();
        self.supervisor.take();
        let _ = self.input.send(Input::Stop);
        if let Some(render) = self.render.take() {
            let _ = render.join();
        }
    }
}

impl Stage {
    /// Before the commit: the marker read from the tree WebKit is about to
    /// commit, and what the epochs make of it carried out in the same
    /// transaction. A stage with nothing waiting and nothing placed does
    /// nothing.
    fn pass(&mut self, now: Instant) {
        self.take_flags();
        self.follow_painter();
        if self.epochs.idle() {
            return;
        }
        let walk = self.epochs.wants_walk();
        let seen = self
            .webview
            .layer()
            .and_then(|page| self.marker.read(&page, self.host.stage(), walk));
        let origin = seen.map_or_else(|| self.fallback_origin(), |seen| seen.origin);
        let placement = Placement::new(origin, self.scale);
        let step = self.epochs.commit(seen.map(|seen| seen.k), placement, now);
        self.carry_out(step);
        let deadline = self.epochs.deadline();
        self.deadline.arm(deadline);
    }

    /// What the supervisor raised while the stage was busy: a new screen
    /// for the display link; a new backing scale, which the next pass places
    /// the placed layout at.
    fn take_flags(&mut self) {
        if self.flags.screen.take() {
            self.ticker.follow(self.window.screen());
        }
        if self.flags.scale.take() {
            self.scale = self.window.backingScaleFactor();
        }
    }

    /// After the render thread rebuilt the painter for a lost device: every
    /// pane, made with the lost one, goes, and the placed layout is placed
    /// again — each view through the first-show path, with the new painter.
    /// Reported when there is one; a failed rebuild the render thread has
    /// reported, and the panes show their background.
    fn follow_painter(&mut self) {
        let generation = self.shared.generation.load(Ordering::Acquire);
        if generation == self.generation {
            return;
        }
        self.generation = generation;
        let views: Vec<ViewId> = self.panes.keys().copied().collect();
        for view in views {
            self.release(view);
        }
        if let Some((layout, placement)) = self.epochs.placed().cloned() {
            self.place(&layout, placement);
        }
        if lock(&self.shared.painting).painter.is_some() {
            (self.facts)(Fact::Gpu(GpuFact::Rebuilt));
        }
    }

    /// Where a layout arriving now would be placed: CSS (0,0) where the
    /// webview's place in the window says. While the marker is found, the
    /// pass of the same turn places it again where the marker says, before
    /// the commit.
    fn placement_now(&self) -> Placement {
        Placement::new(self.fallback_origin(), self.scale)
    }

    fn fallback_origin(&self) -> Point {
        let (top_left, webview_top) = self.host.webview_top(&self.webview);
        let layout_rect = self.window.contentLayoutRect();
        fallback_origin(
            top_left,
            webview_top,
            layout_rect.origin.y + layout_rect.size.height,
        )
    }

    /// What a commit or an arrival does to the stage, done: every pane hidden
    /// first, then the layout placed, then the change reported.
    fn carry_out(&mut self, step: Step) {
        let Step {
            hide_all,
            place,
            report,
        } = step;
        if hide_all {
            let views: Vec<ViewId> = self.panes.keys().copied().collect();
            for view in views {
                self.release(view);
            }
        }
        if let Some((layout, placement)) = place {
            self.place(&layout, placement);
        }
        if let Some(sync) = report {
            (self.facts)(Fact::Sync(sync));
        }
    }

    /// The panes become exactly `layout`'s, placed by `placement`: an
    /// unlisted pane goes, a listed view with a Frame and no pane gets one,
    /// and every listed pane takes its rects and shows. Panes made at
    /// another scale take this one.
    fn place(&mut self, layout: &Layout, placement: Placement) {
        let mut listed: BTreeMap<ViewId, &Placed> = BTreeMap::new();
        for placed in &layout.shown {
            listed.entry(placed.view).or_insert(placed);
        }
        let gone: Vec<ViewId> = self
            .panes
            .keys()
            .filter(|view| !listed.contains_key(view))
            .copied()
            .collect();
        for view in gone {
            self.release(view);
        }
        let mut rescaled = false;
        for pane in self.panes.values_mut() {
            rescaled |= pane.rescale(placement.scale);
        }
        if rescaled {
            let _ = self.input.send(Input::Rescale(placement.scale as f32));
        }
        for (&view, placed) in &listed {
            self.prepare_hidden(view);
            if let Some(pane) = self.panes.get(&view) {
                pane.place(rects(placed, placement));
            }
        }
    }

    /// A pane for `view`, hidden, if it has none and has a Frame.
    fn prepare_hidden(&mut self, view: ViewId) {
        if self.panes.contains_key(&view) {
            return;
        }
        let frame = lock(&self.shared.latest).get(&view).cloned();
        if let Some(frame) = frame {
            let pane = self.prepare(view, frame);
            self.panes.insert(view, pane);
        }
    }

    /// A pane for `view` showing `frame`: its layers, hidden, and — while
    /// there is a painter — its surface and its first frame, drawn and
    /// presented here, before the commit that shows it; then the render
    /// thread takes it over.
    fn prepare(&self, view: ViewId, frame: Arc<Frame>) -> PaneLayers {
        let layers = self.host.new_pane(frame.background, self.scale);
        let target = wgpu::SurfaceTargetUnsafe::CoreAnimationLayer(
            Retained::as_ptr(&layers.metal) as *mut c_void
        );
        let (generation, made) = {
            let painting = lock(&self.shared.painting);
            let Some(painter) = painting.painter.as_ref() else {
                return layers;
            };
            let pane = painter.pane(self.scale as f32, self.text);
            // SAFETY: `target` is the pane's live CAMetalLayer.
            let surface = unsafe { painter.surface(target, pane.size_for(&frame)) };
            (painting.generation, surface.map(|surface| (surface, pane)))
        };
        let (mut surface, mut pane) = match made {
            Ok(made) => made,
            Err(error) => {
                (self.facts)(Fact::Gpu(GpuFact::Surface(view, error)));
                return layers;
            }
        };
        let shown = match surface.acquire() {
            Ok(Acquired::Ready(drawable)) => {
                let painted = {
                    let mut painting = lock(&self.shared.painting);
                    let Painting {
                        generation: now,
                        painter,
                    } = &mut *painting;
                    match painter.as_mut() {
                        Some(painter) if *now == generation => {
                            Some(painter.draw(&mut pane, drawable.view(), &frame))
                        }
                        _ => None,
                    }
                };
                match painted {
                    Some(painted) => {
                        drawable.present();
                        (painted == Painted::Whole).then_some(frame)
                    }
                    // A painter rebuilt since the pane was made: the render
                    // loop drops this pane, and it is prepared again.
                    None => None,
                }
            }
            Ok(Acquired::Occluded | Acquired::TimedOut) => None,
            Err(error) => {
                (self.facts)(Fact::Gpu(GpuFact::Surface(view, error)));
                return layers;
            }
        };
        let _ = self.input.send(Input::Adopt(Box::new(Adopted {
            view,
            generation,
            surface,
            pane,
            shown,
        })));
        layers
    }

    /// `view`'s pane goes from the stage in this turn's transaction, and the
    /// render thread lets its surface go.
    fn release(&mut self, view: ViewId) {
        if self.panes.remove(&view).is_some() {
            let _ = self.input.send(Input::Release(view));
        }
    }
}
