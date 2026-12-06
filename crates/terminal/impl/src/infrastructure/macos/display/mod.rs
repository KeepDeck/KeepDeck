//! The terminal's display on macOS: each shown view is a CAMetalLayer in a
//! host view directly below the transparent webview, seen through the hole
//! the page leaves for it; the pane being dragged shows a second time, as the
//! ghost, in a host view directly above it. The main thread owns the layers
//! and places each layout in the Core Animation commit that shows its
//! epoch's marker, so a hole and its pane move in one frame; a newly shown
//! pane's first frame is drawn on the main thread, into its new, still
//! hidden layer; from then on the render thread draws it, on the display's
//! ticks, whenever its view's Frame changes.
//!
//! The glue builds a [`Display`] per window on the main thread from the
//! webview it gets from Tauri, and routes the page's doors to it. Everything
//! it reports is a code ([`Fact`]).

mod display_link;
mod host;
mod marker;
mod observer;
mod render;
mod supervisor;

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::ffi::c_void;
use std::rc::Rc;
use std::sync::mpsc::{self, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Instant;

use keepdeck_fsm::Next;
use objc2::rc::Retained;
use objc2::{MainThreadMarker, Message};
use objc2_app_kit::{NSView, NSWindow};

use self::display_link::{DisplayLink, TickQueue};
use self::host::{make_transparent, Fit, Host, PaneLayers};
use self::marker::{Marker, Reading};
use self::observer::{Deadline, Observer};
use self::render::Running;
use self::supervisor::{occluded, Supervisor};
use crate::domain::epochs::{self, CommitSync, Effect, Epochs, Event};
use crate::domain::frame::Frame;
use crate::domain::layout::{Layout, Slot, ViewId};
use crate::domain::marker::{MarkerFormat, MARKER};
use crate::domain::place::{fallback_origin, ghost_rect, rects, Placement, Point};
use crate::infrastructure::macos::fonts::sf_mono;
use crate::infrastructure::paint::{Acquired, PaintError, Painter, TextSize};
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
    /// The render thread panicked: final for this display, whose panes keep
    /// the last frame they showed.
    RenderStopped,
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
    /// A thread of the display (the render thread, the view link's) could
    /// not be started.
    NoThread,
    /// The main run loop's observer or timer could not be made.
    NoRunLoopSource,
}

/// Where facts go: any thread may report one. It is called inside the
/// display's own calls and passes, so it must not call the [`Display`] back;
/// a glue that answers a fact with a call hops to the main queue first.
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
    /// Where the holes show.
    below: Host,
    /// Where the ghost shows: hidden while there is no ghost pane.
    above: Host,
    /// The shown panes' layers, and panes made for a layout still waiting
    /// for its commit, by the slot each shows its view in.
    panes: BTreeMap<Slot, PaneLayers>,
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
    /// Held for its life: the display link stops when it goes.
    _display_link: DisplayLink,
    /// The window's backing scale changed, and the stage has not read it.
    rescaled: Rc<Cell<bool>>,
}

impl Display {
    /// Puts a layer-hosting view directly below `webview` in its superview
    /// and one directly above it, makes the page transparent, builds the painter (SF Mono) and starts
    /// the render thread, the display link, the supervisor and the observer
    /// of the main run loop's commits. The window is the webview's, and the
    /// host's parent is the webview's superview, found by position, never by
    /// class. `facts` gets every code, `Fact::Transparency` first, on the
    /// main thread or the render thread, inside the display's own calls: it
    /// must not call the display back. Everything that can fail is done
    /// before the page is made transparent: a display that cannot attach
    /// leaves the window as it was.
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
        let face = sf_mono();
        let painter = Painter::new(face.clone(), move |fault| {
            let _ = faults.send(Input::Fault(fault));
        })
        .map_err(AttachError::Paint)?;
        let render = render::start().map_err(|_| AttachError::NoThread)?;

        let below = Host::below(mtm, webview, &parent);
        let above = Host::above(mtm, webview, &parent);
        let queue = Arc::new(TickQueue::new(input.clone()));
        let link = DisplayLink::new(below.view(), Arc::clone(&queue))?;
        let deadline = Deadline::new().ok_or(AttachError::NoRunLoopSource)?;
        let facts: Facts = Arc::new(facts);
        let shared = Arc::new(Shared::new(painter));
        let rescaled = Rc::new(Cell::new(false));
        let switch = link.switch();
        let stage = Rc::new(RefCell::new(Stage {
            webview: webview.retain(),
            scale: window.backingScaleFactor(),
            window: window.clone(),
            below,
            above,
            panes: BTreeMap::new(),
            epochs: Epochs::new(MARKER),
            marker: Marker::new(MARKER),
            deadline,
            text,
            shared: Arc::clone(&shared),
            generation: 0,
            input: input.clone(),
            facts: Arc::clone(&facts),
            _display_link: link,
            rescaled: Rc::clone(&rescaled),
        }));
        let observer =
            Observer::start(Rc::downgrade(&stage)).ok_or(AttachError::NoRunLoopSource)?;

        facts(Fact::Transparency(make_transparent(webview)));
        let _ = input.send(Input::Occluded(occluded(&window)));
        let render = render.run(Running {
            render: RenderLoop::new(Arc::clone(&shared), face, input.clone()),
            inputs,
            queue,
            switch: Arc::clone(&switch),
            facts,
        });
        let supervisor = Supervisor::start(
            &window,
            Rc::downgrade(&stage),
            rescaled,
            input.clone(),
            switch,
        );
        Ok(Display {
            stage,
            observer: Some(observer),
            supervisor: Some(supervisor),
            input,
            render: Some(render),
        })
    }

    /// A new page life, on every page load: the epochs are forgotten, and
    /// the old page's marker is not read for the new page's. The old page's
    /// panes stay under its holes while WebKit still shows it, and go in the
    /// commit that takes it away. Returns the marker the page renders.
    pub fn connect(&self) -> MarkerFormat {
        let mut stage = self.stage.borrow_mut();
        stage.marker.retire();
        stage.handle(Event::Connect);
        MARKER
    }

    /// The page's layout: every listed view shown at its hole, blurred as it
    /// says, and its ghost's view above the page, every other pane hidden —
    /// in the commit that shows its epoch, which it waits for with every
    /// newly shown pane's first frame drawn into its hidden layers; or now,
    /// on arrival, or when that commit already happened.
    pub fn layout(&self, layout: Layout) {
        let mut stage = self.stage.borrow_mut();
        stage.follow_scale();
        let placement = stage.placement_now();
        stage.handle(Event::Arrive { layout, placement });
    }

    /// Show `frame` in `view`: it becomes the view's latest, and the render
    /// thread draws it into each of the view's panes on its next tick. A slot
    /// of the view a layout shows and that has no pane yet gets one now —
    /// shown now if the layout on the stage shows it, drawn hidden for one
    /// that waits for its commit.
    pub fn submit(&self, view: ViewId, frame: Frame) {
        let mut stage = self.stage.borrow_mut();
        stage.follow_scale();
        let frame = Arc::new(frame);
        for slot in [Slot::Hole(view), Slot::Ghost(view)] {
            if let Some(pane) = stage.panes.get_mut(&slot) {
                pane.paint_background(frame.background);
            }
        }
        lock(&stage.shared.latest).insert(view, frame);
        let lacking: Vec<Slot> = stage
            .epochs
            .listed()
            .into_iter()
            .filter(|slot| slot.view() == view && !stage.panes.contains_key(slot))
            .collect();
        if !lacking.is_empty() {
            match stage.epochs.placed().cloned() {
                Some((layout, placement))
                    if lacking.iter().any(|slot| layout.slots().contains(slot)) =>
                {
                    stage.place(&layout, placement);
                }
                _ => {
                    let scale = stage.scale;
                    stage.ensure_panes(scale);
                }
            }
        }
        let _ = stage.input.send(Input::Submitted);
    }

    /// `view` is gone: its Frame is forgotten and its panes, in its hole and
    /// as the ghost, go now.
    pub fn close(&self, view: ViewId) {
        let mut stage = self.stage.borrow_mut();
        lock(&stage.shared.latest).remove(&view);
        stage.release(Slot::Hole(view));
        stage.release(Slot::Ghost(view));
    }
}

impl Drop for Display {
    /// The observers are removed (the run loop's and the notifications'),
    /// the render thread stops (every surface let go in its transaction) and
    /// is joined; then the stage goes, and with it the deadline's timer, the
    /// display link and the host view with every layer on it.
    ///
    /// The join waits for the input the render thread is handling, which is
    /// unbounded if that input waits for a drawable that never comes: wgpu
    /// takes a drawable with no timeout, and a window AppKit still reports
    /// visible while nothing displays it can hold all three. An accepted
    /// risk, not a refresh at most.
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
        self.follow_scale();
        self.follow_painter();
        if let Some(ended) = self.deadline.due(now) {
            self.handle(ended);
        }
        if self.epochs.idle() {
            return;
        }
        let walk = self.epochs.wants_walk();
        let Reading { seen, page_before } = match self.webview.layer() {
            Some(page) => self.marker.read(&page, self.below.canvas(), walk),
            None => Reading {
                seen: None,
                page_before: false,
            },
        };
        let origin = seen.map_or_else(|| self.fallback_origin(), |seen| seen.origin);
        let placement = Placement::new(origin, self.scale);
        self.handle(Event::Commit {
            marker: seen.map(|seen| seen.k),
            placement,
            page_before,
        });
    }

    /// `event` told to the epochs: what it asks of the stage done, in order,
    /// and the wait the epochs owe now armed.
    fn handle(&mut self, event: Event) {
        let Next { state, effects } = epochs::update(&self.epochs, event);
        if let Some(state) = state {
            self.epochs = state;
        }
        for effect in effects {
            self.carry_out(effect);
        }
        let scale = self.scale;
        self.ensure_panes(scale);
        self.deadline.owe(epochs::work(&self.epochs));
    }

    /// A new backing scale the window reported, which the next pass places
    /// the layout on the stage at.
    fn follow_scale(&mut self) {
        if self.rescaled.take() {
            self.scale = self.window.backingScaleFactor();
        }
    }

    /// After the render thread rebuilt the painter for a lost device, the
    /// epochs say what becomes of the panes, all made with the lost one.
    fn follow_painter(&mut self) {
        if self.shared.rebuilt_since(&mut self.generation) {
            self.handle(Event::Rebuilt);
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
        let (top_left, webview_top) = self.below.webview_top(&self.webview);
        let layout_rect = self.window.contentLayoutRect();
        fallback_origin(
            top_left,
            webview_top,
            layout_rect.origin.y + layout_rect.size.height,
        )
    }

    /// What the epochs ask of the stage, done.
    fn carry_out(&mut self, effect: Effect) {
        match effect {
            Effect::HideAll => self.release_all(),
            Effect::Place(layout, placement) => self.place(&layout, placement),
            Effect::Report(sync) => (self.facts)(Fact::Sync(sync)),
        }
    }

    /// The panes become `layout`'s, placed by `placement`: every slot it
    /// shows has its pane shown — a hole at its rects, blurred as it says,
    /// the ghost at its rect, as opaque as it says; a pane only a waiting
    /// layout shows stays, hidden, drawn as its Frame changes, for that
    /// layout's commit; every other pane goes. Panes made at another scale
    /// take this one.
    fn place(&mut self, layout: &Layout, placement: Placement) {
        let places = layout.places();
        let mut kept = self.epochs.listed();
        kept.extend(layout.slots());
        let gone: Vec<Slot> = self
            .panes
            .keys()
            .filter(|slot| !kept.contains(slot))
            .copied()
            .collect();
        for slot in gone {
            self.release(slot);
        }
        let mut rescaled = false;
        for pane in self.panes.values_mut() {
            rescaled |= pane.rescale(placement.scale);
        }
        if rescaled {
            let _ = self.input.send(Input::Rescale(placement.scale as f32));
        }
        self.ensure_panes(placement.scale);
        for (slot, pane) in &mut self.panes {
            match *slot {
                Slot::Hole(view) => match places.get(&view) {
                    Some(placed) => pane.place(rects(placed, placement), placed.blurred()),
                    None => pane.hide(),
                },
                Slot::Ghost(view) => match layout.ghost.filter(|ghost| ghost.view == view) {
                    Some(ghost) => pane.place_ghost(ghost_rect(&ghost, placement), ghost.opacity),
                    None => pane.hide(),
                },
            }
        }
    }

    /// A pane, hidden and made at `scale`, for every slot that shows a view
    /// with a Frame — in the layout on the stage or in one that waits for its
    /// commit — so its first frame is drawn before the commit that shows it.
    fn ensure_panes(&mut self, scale: f64) {
        for slot in self.epochs.listed() {
            if self.panes.contains_key(&slot) {
                continue;
            }
            let frame = lock(&self.shared.latest).get(&slot.view()).cloned();
            if let Some(frame) = frame {
                let pane = self.prepare(slot, frame, scale);
                self.panes.insert(slot, pane);
            }
        }
        self.follow_ghosts();
    }

    /// The above host shows while there is a ghost pane, and only then: made
    /// at its layout's arrival, so the view shows before the commit that
    /// shows the ghost, whose own timing is its container's.
    fn follow_ghosts(&self) {
        let ghosts = self.panes.keys().any(|slot| matches!(slot, Slot::Ghost(_)));
        self.above.view().setHidden(!ghosts);
    }

    /// A pane for `slot` showing `frame`: its layers, hidden, on the slot's
    /// host, and — while there is a painter — its surface and its first
    /// frame, drawn and presented here, before the commit that shows it; then
    /// the render thread takes it over.
    fn prepare(&self, slot: Slot, frame: Arc<Frame>, scale: f64) -> PaneLayers {
        let (host, fit) = match slot {
            Slot::Hole(_) => (&self.below, Fit::Grid),
            Slot::Ghost(_) => (&self.above, Fit::Scaled),
        };
        let layers = host.new_pane(frame.background, scale, fit);
        let target = wgpu::SurfaceTargetUnsafe::CoreAnimationLayer(
            Retained::as_ptr(&layers.metal) as *mut c_void
        );
        let (generation, made) = {
            let painting = lock(&self.shared.painting);
            let Some(painter) = painting.painter.as_ref() else {
                return layers;
            };
            let pane = painter.pane(scale as f32, self.text);
            // SAFETY: `target` is the pane's live CAMetalLayer.
            let surface = unsafe { painter.surface(target, pane.size_for(&frame)) };
            (painting.generation, surface.map(|surface| (surface, pane)))
        };
        let (mut surface, mut pane) = match made {
            Ok(made) => made,
            Err(error) => {
                (self.facts)(Fact::Gpu(GpuFact::Surface(slot, error)));
                return layers;
            }
        };
        match surface.acquire() {
            Ok(Acquired::Ready(drawable)) => {
                let drew = {
                    let mut painting = lock(&self.shared.painting);
                    let Painting {
                        generation: now,
                        painter,
                    } = &mut *painting;
                    match painter.as_mut() {
                        Some(painter) if *now == generation => {
                            painter.draw(&mut pane, drawable.view(), &frame);
                            true
                        }
                        // A painter rebuilt since the pane was made: the
                        // render loop drops this pane, and it is prepared
                        // again.
                        _ => false,
                    }
                };
                if drew {
                    drawable.present();
                }
            }
            Ok(Acquired::Occluded | Acquired::TimedOut) => {}
            Err(error) => {
                (self.facts)(Fact::Gpu(GpuFact::Surface(slot, error)));
                return layers;
            }
        }
        let _ = self.input.send(Input::Adopt(Box::new(Adopted {
            slot,
            generation,
            surface,
            pane,
        })));
        layers
    }

    /// Every pane goes.
    fn release_all(&mut self) {
        let slots: Vec<Slot> = self.panes.keys().copied().collect();
        for slot in slots {
            self.release(slot);
        }
    }

    /// `slot`'s pane goes from the stage in this turn's transaction, and the
    /// render thread lets its surface go.
    fn release(&mut self, slot: Slot) {
        if self.panes.remove(&slot).is_some() {
            let _ = self.input.send(Input::Release(slot));
            self.follow_ghosts();
        }
    }
}
