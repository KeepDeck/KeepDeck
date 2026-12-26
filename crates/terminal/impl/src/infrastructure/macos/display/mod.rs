//! The terminal's display on macOS: each shown view is a CAMetalLayer in a
//! host view directly below the transparent webview, seen through the hole
//! the page leaves for it; the pane being dragged shows a second time, as the
//! ghost, in a host view directly above it. The main thread owns the layers
//! and places each layout in the Core Animation commit that shows its
//! epoch's marker, so a hole and its pane move in one frame; a newly shown
//! pane's layers and surface are made on the main thread, still hidden, and
//! the render thread draws it from its next tick on — its first frame too —
//! on the display's ticks, whenever its view's Frame changes.
//!
//! The glue builds a [`Display`] per window on the main thread from the
//! webview it gets from Tauri, and shows terminals there through its port
//! ([`Display::port`]), the one way in, which any thread may call. Everything
//! it reports is a code ([`Fact`]): the port's own ([`DisplayFact`]), and
//! what only this display has to tell.

mod display_link;
mod host;
mod marker;
mod observer;
mod port;
mod render;
mod supervisor;

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::ffi::c_void;
use std::rc::Rc;
use std::sync::mpsc::{self, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use keepdeck_fsm::Next;
use objc2::rc::Retained;
use objc2::{MainThreadMarker, Message};
use objc2_app_kit::{NSView, NSWindow};
use objc2_core_foundation::CFRunLoop;

use self::display_link::{DisplayLink, TickQueue};
use self::host::{make_transparent, Fit, Host, PaneLayers};
use self::marker::{Marker, Reading};
use self::observer::{Deadline, Observer};
use self::port::{Call, Mail, Mailbox, Port};
use self::render::Running;
use self::supervisor::Supervisor;
use crate::domain::display::{DisplayFact, TerminalDisplay};
use crate::domain::epochs::{self, Effect, Epochs, Event};
use crate::domain::frame::{shown_at, Frame};
use crate::domain::layout::{Layout, Shown, Slot, ViewId};
use crate::domain::marker::MARKER;
use crate::domain::metrics::TextSize;
use crate::domain::place::{fallback_origin, ghost_rect, rects, Placement, Point};
use crate::infrastructure::lock;
use crate::infrastructure::macos::fonts::sf_mono;
use crate::infrastructure::paint::{PaintError, Painter};
pub use crate::infrastructure::render_loop::GpuFact;
use crate::infrastructure::render_loop::{Adopted, Input, RenderLoop, Shared};

/// What the display reports, as codes.
#[derive(Debug)]
pub enum Fact {
    /// Whether the page lets the terminals show through: once, at attach,
    /// before anything else.
    Transparency(Transparency),
    /// What the port says of every display: what the window is at — the
    /// cell measured at its backing scale (none once no painter is left),
    /// whether it shows, the scroller style — from attach on, how layouts
    /// are placed, and a lost device.
    Display(DisplayFact),
    /// What the GPU did, in wgpu's detail; a lost device is told as
    /// [`DisplayFact::DeviceLost`].
    Gpu(GpuFact),
    /// The render thread panicked: final for this display, whose panes keep
    /// the last frame they showed.
    RenderStopped,
    /// The stage made `count` panes at once — each one's layers, pane and
    /// surface, hidden, for the render thread to draw — and that took the
    /// main thread `took`: what a first show costs it. Told only when it
    /// made one.
    PanesMade { count: usize, took: Duration },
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
    /// No painter could be built.
    Paint(PaintError),
    /// A thread of the display (the render thread, the display link's) could
    /// not be started.
    NoThread,
    /// The main run loop's observer or timer could not be made.
    NoRunLoopSource,
}

/// Where facts go: any thread may report one. It is called inside the
/// display's attach and its passes, and on the render thread; what it tells
/// the port in answer is carried out in a later pass.
type Facts = Arc<dyn Fn(Fact) + Send + Sync>;

/// One window's terminal display. It lives on the main thread, where it was
/// attached; dropping it stops it and takes its view away.
pub struct Display {
    /// Held for the display's life: the observer and the supervisor reach
    /// it only weakly, and the port through its mailbox.
    _stage: Rc<RefCell<Stage>>,
    port: Arc<Port>,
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
    /// What the port left for the next pass.
    mailbox: Arc<Mailbox>,
    /// Held for its life: the display link stops when it goes.
    _display_link: DisplayLink,
    /// The display link's refreshes: a new pane's surface is made for its
    /// Frame as it shows at the latest.
    ticks: Arc<TickQueue>,
    /// The window's backing scale changed, and the stage has not read it.
    rescaled: Rc<Cell<bool>>,
}

impl Display {
    /// Puts a layer-hosting view directly below `webview` in its superview
    /// and one directly above it, makes the page transparent, builds the
    /// painter (SF Mono) and starts the render thread, the display link, the
    /// supervisor and the observer of the main run loop's commits. The window
    /// is the webview's, and the hosts' parent is the webview's superview,
    /// found by position, never by class. `facts` gets every code —
    /// `Fact::Transparency` first, then what the window is at — on the main
    /// thread or the render thread, inside the display's own work: what it
    /// tells the port waits for a later pass. Everything that can fail is
    /// done before the page is made transparent: a display that cannot attach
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
        let mailbox = Arc::new(Mailbox::default());
        let port = Arc::new(Port::new(
            Arc::clone(&shared),
            input.clone(),
            Arc::clone(&mailbox),
        ));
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
            mailbox,
            _display_link: link,
            ticks: Arc::clone(&queue),
            rescaled: Rc::clone(&rescaled),
        }));
        let observer =
            Observer::start(Rc::downgrade(&stage)).ok_or(AttachError::NoRunLoopSource)?;

        facts(Fact::Transparency(make_transparent(webview)));
        stage.borrow().report_scale();
        let render = render.run(Running {
            render: RenderLoop::new(Arc::clone(&shared), face, input.clone()),
            inputs,
            queue,
            switch,
            facts: Arc::clone(&facts),
        });
        let supervisor = Supervisor::start(
            &window,
            Rc::downgrade(&stage),
            rescaled,
            input.clone(),
            facts,
        );
        Ok(Display {
            _stage: stage,
            port,
            observer: Some(observer),
            supervisor: Some(supervisor),
            input,
            render: Some(render),
        })
    }

    /// The display's one way in, for any thread: a new page life, the
    /// page's layouts and each view's Frames, in the order they are given.
    /// What the stage does with them is done on the main thread, in its pass
    /// before the next commit; a Frame is drawn by the render thread.
    pub fn port(&self) -> Arc<dyn TerminalDisplay> {
        Arc::clone(&self.port) as Arc<dyn TerminalDisplay>
    }
}

/// The main run loop turns once more, whatever thread asks, and the stage's
/// pass runs before it waits again.
fn wake_main() {
    if let Some(main) = CFRunLoop::main() {
        main.wake_up();
    }
}

impl Drop for Display {
    /// The observers are removed (the run loop's and the notifications'),
    /// the render thread stops (every surface let go in its transaction) and
    /// is joined; then the stage goes, and with it the deadline's timer, the
    /// display link and both host views with every layer on them.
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
    /// Before the commit: what the port left carried out, then the marker
    /// read from the tree WebKit is about to commit, and what the epochs make
    /// of it carried out in the same transaction. A stage with nothing
    /// waiting and nothing placed does nothing more.
    fn pass(&mut self, now: Instant) {
        self.follow_scale();
        self.take_mail();
        self.follow_painter();
        while let Some(ended) = self.deadline.due(now) {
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

    /// What the port left since the last pass, carried out: its calls in the
    /// order they were made, then what each noted view's latest Frame asks
    /// of the main thread.
    fn take_mail(&mut self) {
        let Mail { calls, noted } = self.mailbox.take();
        for call in calls {
            match call {
                Call::Connect => self.connect(),
                Call::Place(layout) => self.arrive(layout),
                Call::Release(view) => self.close(view),
            }
        }
        for view in noted {
            self.follow_frame(view);
        }
    }

    /// A new page life, on every page load: the epochs are forgotten, and
    /// the old page's marker is not read for the new page's. The old page's
    /// panes stay under its holes while WebKit still shows it, and go in the
    /// commit that takes it away.
    fn connect(&mut self) {
        self.marker.retire();
        self.handle(Event::Connect);
    }

    /// The page's layout: every listed view shown at its hole, the holes
    /// blurred as it says, and its ghost's view above the page, every other
    /// pane hidden — in the commit that shows its epoch, which it waits for
    /// with every newly shown pane's layers made hidden and handed to the
    /// render thread to draw; or now, on arrival, or when that commit already
    /// happened.
    fn arrive(&mut self, layout: Layout) {
        let placement = self.placement_now();
        self.handle(Event::Arrive { layout, placement });
    }

    /// `view`'s latest Frame came with something for the main thread: each
    /// of the view's panes shows its background, and a slot of the view a
    /// layout lists that has no pane yet gets one — shown now if the layout
    /// on the stage shows it, hidden for one that waits for its commit. The
    /// render thread draws the Frame into each pane on its next tick.
    fn follow_frame(&mut self, view: ViewId) {
        let Some(frame) = lock(&self.shared.latest).get(&view).cloned() else {
            return;
        };
        for slot in self.slots_of(view) {
            if let Some(pane) = self.panes.get_mut(&slot) {
                pane.paint_background(frame.background);
            }
        }
        let lacking: Vec<Slot> = self
            .epochs
            .listed()
            .into_iter()
            .filter(|slot| slot.view() == view && !self.panes.contains_key(slot))
            .collect();
        if lacking.is_empty() {
            return;
        }
        match self.epochs.placed().cloned() {
            Some((layout, placement))
                if lacking.iter().any(|slot| layout.slots().contains(slot)) =>
            {
                self.place(&layout, placement);
            }
            _ => {
                let scale = self.scale;
                self.ensure_panes(scale);
            }
        }
    }

    /// `view` is gone: its panes, in its hole and as the ghost, go now. Its
    /// Frame went when the port was told.
    fn close(&mut self, view: ViewId) {
        for slot in self.slots_of(view) {
            self.release(slot);
        }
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
    /// the layout on the stage at, reported with the cell it measures. The
    /// window says so of any change of its backing, its scale's or not.
    fn follow_scale(&mut self) {
        if !self.rescaled.take() {
            return;
        }
        let scale = self.window.backingScaleFactor();
        if scale != self.scale {
            self.scale = scale;
            self.report_scale();
        }
    }

    /// The window's scale, and a pane's cell measured at it while there is
    /// a painter.
    fn report_scale(&self) {
        (self.facts)(Fact::Display(DisplayFact::Scale(self.scale)));
        let cell = lock(&self.shared.painting)
            .painter
            .as_ref()
            .map(|painter| painter.cell_metrics(self.text, self.scale as f32));
        if let Some(cell) = cell {
            (self.facts)(Fact::Display(DisplayFact::CellMetrics(cell)));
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
            Effect::Report(sync) => (self.facts)(Fact::Display(DisplayFact::CommitSync(sync))),
        }
    }

    /// `layout`, the epochs' placed one, on the stage by `placement`: every
    /// slot it shows has its pane shown — a hole at its rects, the ghost at
    /// its rect, as opaque as it says — and the holes are blurred as it says;
    /// the panes of the other slots the epochs list stay, hidden; every
    /// other pane goes. Panes made at another scale take this one.
    fn place(&mut self, layout: &Layout, placement: Placement) {
        let kept = self.epochs.listed();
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
            match layout.shows(*slot) {
                Some(Shown::Hole(placed)) => pane.place(rects(placed, placement)),
                Some(Shown::Ghost(ghost)) => {
                    pane.place_ghost(ghost_rect(ghost, placement), ghost.opacity);
                }
                None => pane.hide(),
            }
        }
        self.below.blur(layout.blurred());
    }

    /// A pane, hidden and made at `scale`, for every slot that shows a view
    /// with a Frame — in the layout on the stage or in one that waits for its
    /// commit — so the render thread draws its first frame from its next tick,
    /// before the commit that shows it if the layout waits that long. Panes
    /// made are reported, how many and what making them took.
    fn ensure_panes(&mut self, scale: f64) {
        let started = Instant::now();
        let mut count = 0;
        for slot in self.epochs.listed() {
            if self.panes.contains_key(&slot) {
                continue;
            }
            let frame = lock(&self.shared.latest).get(&slot.view()).cloned();
            if let Some(frame) = frame {
                let pane = self.prepare(slot, frame, scale);
                self.panes.insert(slot, pane);
                count += 1;
            }
        }
        if count > 0 {
            (self.facts)(Fact::PanesMade {
                count,
                took: started.elapsed(),
            });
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
    /// host, and — while there is a painter — its pane and its surface, for
    /// the frame as it shows at the latest refresh (a gliding one, its cut
    /// then), handed to the render thread, which draws its first frame on its
    /// next tick: drawing sixteen first frames here cost the main thread more
    /// than the 4 ms an epoch may take it. Until that frame shows, the pane
    /// shows its background, as long as the tick takes to reach it — each
    /// pane shows as it is drawn. Measured offscreen (`benches/first_show.rs`)
    /// for sixteen panes at KeepDeck's sizes: on a warm atlas the tick takes
    /// 3.7-4.8 ms p95, within a frame; on a cold one — the first show after
    /// launch, its glyphs rasterised and the process's first drawables made —
    /// about 21 ms, two to three frames at 120 Hz.
    fn prepare(&self, slot: Slot, frame: Arc<Frame>, scale: f64) -> PaneLayers {
        let frame = shown_at(&frame, self.ticks.latest().at);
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
        match made {
            Ok((surface, pane)) => {
                let _ = self.input.send(Input::Adopt(Box::new(Adopted {
                    slot,
                    generation,
                    surface,
                    pane,
                })));
            }
            Err(error) => (self.facts)(Fact::Gpu(GpuFact::Surface(slot, error))),
        }
        layers
    }

    /// The slots `view` has a pane in.
    fn slots_of(&self, view: ViewId) -> Vec<Slot> {
        self.panes
            .keys()
            .filter(|slot| slot.view() == view)
            .copied()
            .collect()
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
