//! The render loop: on each tick of the display, it draws every shown pane
//! whose view's latest Frame differs from the one it shows — for a gliding
//! Frame, its cut at the tick's time — and it sleeps when none does and no
//! glide moves. A view shown in two slots — its hole and the ghost — has
//! two panes, each drawn from the view's one Frame. It is the only taker of
//! the drawables of the panes it was handed.
//! It knows wgpu and Frames, no platform: whatever runs it gives it its
//! inputs on one thread and carries out its outputs — starting and stopping
//! the ticks, waking the thread that prepares panes, reporting facts.
//!
//! Its rules are mechanism, decided between a tick and its present on the
//! thread that runs it: what is dirty (a Frame unequal to the one shown, or
//! none shown yet), when to sleep (after a tick that found nothing to draw,
//! once no glide moves),
//! that nothing is drawn while the window is hidden or the machine asleep,
//! and that a lost device means a new painter and every pane dropped.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

use crate::domain::display::{Drawn, FrameSource, FrameTick};
use crate::domain::frame::{self, Frame};
use crate::domain::layout::{Slot, ViewId};
use crate::infrastructure::lock;
use crate::infrastructure::paint::{
    Acquired, Face, GpuFault, PaintError, Painter, Pane, PaneSurface,
};

/// What the render loop and whoever prepares panes share.
pub(crate) struct Shared {
    pub painting: Mutex<Painting>,
    /// What each view should show: the one table of Frames.
    pub latest: Mutex<BTreeMap<ViewId, Arc<Frame>>>,
    /// What is told beside each view's Frame. An entry comes with the
    /// view's first Frame, changes with each next one and goes when its
    /// Frame is forgotten, all under the lock of `latest`: a draw of a
    /// forgotten Frame, still under way, writes where nobody reads any more.
    beside: Mutex<BTreeMap<ViewId, Beside>>,
    /// One wake per view in the input queue. It stays there even if the
    /// view is forgotten and submitted again before the loop takes it.
    queued: Mutex<BTreeSet<ViewId>>,
    /// `painting.generation`, read without the lock by whoever prepares
    /// panes, every turn.
    pub generation: AtomicU64,
}

/// What goes beside a view's latest Frame, and takes no part in comparing
/// Frames.
#[derive(Clone)]
struct Beside {
    /// What the Frame was made from.
    source: FrameSource,
    /// What the view's hole was last drawn with.
    drawn: Arc<Mutex<Option<Drawn>>>,
}

/// The painter, and which one it is. Held only around the painter's own
/// calls — never while a drawable is awaited or shown, never while a painter
/// is built.
pub(crate) struct Painting {
    /// How many painters were built after the first: a pane made with an
    /// older one is not drawn.
    pub generation: u64,
    /// None after a rebuild that failed: nothing is prepared or drawn any
    /// more.
    pub painter: Option<Painter>,
}

impl Shared {
    pub(crate) fn new(painter: Painter) -> Shared {
        Shared {
            painting: Mutex::new(Painting {
                generation: 0,
                painter: Some(painter),
            }),
            latest: Mutex::default(),
            beside: Mutex::default(),
            queued: Mutex::default(),
            generation: AtomicU64::new(0),
        }
    }

    /// `frame`, made from `source`, is `view`'s latest; the one before it, if
    /// it had one.
    pub(crate) fn submit(
        &self,
        view: ViewId,
        frame: Arc<Frame>,
        source: FrameSource,
    ) -> Option<Arc<Frame>> {
        let mut latest = lock(&self.latest);
        lock(&self.beside)
            .entry(view)
            .and_modify(|beside| beside.source = source)
            .or_insert_with(|| Beside {
                source,
                drawn: Arc::default(),
            });
        latest.insert(view, frame)
    }

    /// A queued wake will read the latest Frame, including this submission.
    pub(crate) fn notify(&self, view: ViewId, input: &Sender<Input>) {
        let mut queued = lock(&self.queued);
        if queued.insert(view) && input.send(Input::Submitted(view)).is_err() {
            queued.remove(&view);
        }
    }

    /// `view`'s Frame is forgotten, with what was drawn of it.
    pub(crate) fn forget(&self, view: ViewId) {
        let mut latest = lock(&self.latest);
        latest.remove(&view);
        lock(&self.beside).remove(&view);
    }

    /// Every view's Frame is forgotten, with what was drawn of them.
    pub(crate) fn forget_all(&self) {
        let mut latest = lock(&self.latest);
        latest.clear();
        lock(&self.beside).clear();
    }

    /// What `view`'s hole was last drawn with, while it shows it.
    pub(crate) fn drawn(&self, view: ViewId) -> Option<Drawn> {
        let told = Arc::clone(&lock(&self.beside).get(&view)?.drawn);
        let drawn = lock(&told).clone();
        drawn
    }

    /// `slot` has no pane that shows a draw any more.
    fn undrawn(&self, slot: Slot) {
        if let Slot::Hole(view) = slot {
            if let Some(beside) = lock(&self.beside).get(&view) {
                *lock(&beside.drawn) = None;
            }
        }
    }

    /// Whether the painter was rebuilt since generation `seen`, which
    /// becomes the current one: true once for each rebuild.
    pub(crate) fn rebuilt_since(&self, seen: &mut u64) -> bool {
        let now = self.generation.load(Ordering::Acquire);
        std::mem::replace(seen, now) != now
    }
}

/// What the render loop is told, in order.
pub(crate) enum Input {
    /// The display refreshes: what is drawn now shows at the tick's time.
    Tick(FrameTick),
    /// A view's entry in [`Shared::latest`] changed.
    Submitted(ViewId),
    /// A shown pane, from now on drawn here.
    Adopt(Box<Adopted>),
    /// The pane is no longer shown: its surface and its drawables go.
    Release(Slot),
    Occluded(bool),
    Asleep(bool),
    /// The window's backing scale changed: every pane's cell is measured
    /// again and every pane drawn again.
    Rescale(f32),
    /// What the GPU reported, from the painter's sink.
    Fault(GpuFault),
    /// The display is closing.
    Stop,
}

/// A pane handed over to be drawn, made where it is shown and not drawn
/// yet: it shows no Frame, so the next tick draws its first.
pub(crate) struct Adopted {
    pub slot: Slot,
    /// The painter generation the surface and pane were made with.
    pub generation: u64,
    pub surface: PaneSurface,
    pub pane: Pane,
}

/// What the render loop asks of whoever runs it.
#[derive(Debug)]
pub(crate) enum Output {
    /// Tick, or stop ticking.
    Ticks(bool),
    /// A new painter (or none, if it failed): whoever prepares panes is to
    /// make every placed one anew, and learns it from the generation.
    NewPainter,
    /// A fact to report.
    Fact(GpuFact),
}

/// What the GPU did to the display, as codes.
#[derive(Debug)]
pub enum GpuFact {
    /// As wgpu reported it.
    Fault(GpuFault),
    /// A new painter after a lost device: every placed pane is made anew
    /// with it.
    Rebuilt,
    /// No painter could be built after a lost device: final for this
    /// display, whose panes show their background only.
    RebuildFailed(PaintError),
    /// A pane's surface failed (lost, outdated, invalid): it is not drawn
    /// until it is shown again.
    Surface(Slot, PaintError),
}

/// A pane the loop draws.
struct Driven {
    surface: PaneSurface,
    pane: Pane,
}

/// What a pane is to show at a refresh.
struct Wanted {
    frame: Arc<Frame>,
    beside: Option<Beside>,
}

impl Wanted {
    /// `slot`'s pane shows it: a hole tells it, the very Frame with the
    /// source it was made from.
    fn shown_in(&self, slot: Slot) {
        if let (Slot::Hole(_), Some(beside)) = (slot, &self.beside) {
            *lock(&beside.drawn) = Some(Drawn {
                frame: Arc::clone(&self.frame),
                source: beside.source,
            });
        }
    }
}

pub(crate) struct RenderLoop {
    shared: Arc<Shared>,
    /// What a new painter is built of after a lost device.
    face: Face,
    /// Where a new painter's faults go.
    input: Sender<Input>,
    panes: BTreeMap<Slot, Driven>,
    occluded: bool,
    asleep: bool,
    /// A rebuild failed: there is no painter, and nothing is drawn any more.
    painterless: bool,
    /// What was last asked of the ticks.
    ticking: bool,
    /// The latest tick's refresh: what is drawn now shows at its time.
    refresh: FrameTick,
}

impl RenderLoop {
    /// `face` and `input` are what a rebuild needs: a new painter of `face`
    /// whose faults are sent into `input`.
    pub(crate) fn new(shared: Arc<Shared>, face: Face, input: Sender<Input>) -> RenderLoop {
        RenderLoop {
            shared,
            face,
            input,
            panes: BTreeMap::new(),
            occluded: false,
            asleep: false,
            painterless: false,
            ticking: false,
            refresh: FrameTick::default(),
        }
    }

    /// Carry out `input`; what to do about it.
    ///
    /// The ticks start when something is to be drawn and stop after a tick
    /// that found nothing to draw — not after the tick that drew the last
    /// change: Frames that come once per refresh, in whatever phase against
    /// the ticks, are then drawn on every refresh instead of every other one
    /// (a paused display link resumes only at its next refresh). While a
    /// shown view's Frame glides and its glide still moves at the latest
    /// tick's time, they go on whatever a tick found. They stop at once when
    /// nothing may be drawn.
    pub(crate) fn handle(&mut self, input: Input) -> Vec<Output> {
        let mut outputs = Vec::new();
        let mut idle_tick = false;
        let mut submitted = None;
        match input {
            Input::Tick(refresh) => {
                self.refresh = refresh;
                idle_tick = !self.tick(&mut outputs);
            }
            Input::Submitted(view) => {
                // Allow the next wake before reading latest. A concurrent
                // submission is then either seen here or queued again.
                lock(&self.shared.queued).remove(&view);
                submitted = Some(view);
            }
            Input::Stop => {}
            Input::Adopt(adopted) => self.adopt(adopted),
            Input::Release(slot) => self.drop_pane(slot),
            Input::Occluded(occluded) => self.occluded = occluded,
            Input::Asleep(asleep) => self.asleep = asleep,
            Input::Rescale(scale) => self.rescale(scale),
            Input::Fault(fault) => self.fault(fault, &mut outputs),
        }
        // Even while ticking, due tells a hole the source of an equal
        // Frame. Other views have their own wakes.
        let pending = match submitted {
            Some(view) => self.needs_tick(
                [Slot::Hole(view), Slot::Ghost(view)]
                    .into_iter()
                    .filter(|slot| self.panes.contains_key(slot)),
            ),
            None => self.needs_tick(self.panes.keys().copied()),
        };
        let wanted = self.drawing() && (pending || (self.ticking && !idle_tick));
        if wanted != self.ticking {
            self.ticking = wanted;
            outputs.push(Output::Ticks(wanted));
        }
        outputs
    }

    fn needs_tick(&self, mut slots: impl Iterator<Item = Slot> + Clone) -> bool {
        slots.clone().any(|slot| self.due(slot).is_some()) || slots.any(|slot| self.gliding(slot))
    }

    /// Whether anything may be drawn: the window shows, the machine is awake
    /// and there is a painter.
    fn drawing(&self) -> bool {
        !self.occluded && !self.asleep && !self.painterless
    }

    /// The latest Frame of `view`, as it shows at the latest tick's time.
    fn wanted(&self, view: ViewId) -> Option<Wanted> {
        let (latest, beside) = {
            let latest = lock(&self.shared.latest);
            let frame = Arc::clone(latest.get(&view)?);
            let beside = lock(&self.shared.beside).get(&view).cloned();
            (frame, beside)
        };
        Some(Wanted {
            frame: frame::shown_at(&latest, self.refresh.at),
            beside,
        })
    }

    /// The latest Frame of `slot`'s view, as it shows at the latest tick's
    /// time, when it is not what its pane shows (none, after a draw that left
    /// glyphs out, a new scale, or before its first draw). Frames are
    /// compared by value: a Frame equal to the one shown is not drawn
    /// again, however it was made. The Frame the last draw showed is the
    /// same one until another is submitted, and is known equal without
    /// reading a cell. An equal one is shown already, and what is told of
    /// the pane follows its source.
    fn due(&self, slot: Slot) -> Option<Wanted> {
        let wanted = self.wanted(slot.view())?;
        if self.differs(slot, &wanted.frame) {
            return Some(wanted);
        }
        wanted.shown_in(slot);
        None
    }

    /// Whether `slot` has a pane that does not show `wanted`.
    fn differs(&self, slot: Slot, wanted: &Arc<Frame>) -> bool {
        let Some(driven) = self.panes.get(&slot) else {
            return false;
        };
        match driven.pane.shows() {
            Some(shown) => !Arc::ptr_eq(wanted, shown) && **wanted != **shown,
            None => true,
        }
    }

    /// Whether `slot`'s view's latest Frame glides, and its glide still
    /// moves at the latest tick's time.
    fn gliding(&self, slot: Slot) -> bool {
        lock(&self.shared.latest)
            .get(&slot.view())
            .and_then(|latest| latest.glide)
            .is_some_and(|glide| glide.moving(self.refresh.at))
    }

    fn adopt(&mut self, adopted: Box<Adopted>) {
        if adopted.generation != lock(&self.shared.painting).generation {
            // Made with a painter that is gone: dropped, and prepared again
            // with the new one.
            return;
        }
        let Adopted {
            slot,
            surface,
            pane,
            ..
        } = *adopted;
        // The pane it replaces, if any, goes with what it showed.
        self.shared.undrawn(slot);
        self.panes.insert(slot, Driven { surface, pane });
    }

    /// `slot`'s pane goes, and what it showed with it.
    fn drop_pane(&mut self, slot: Slot) {
        self.panes.remove(&slot);
        self.shared.undrawn(slot);
    }

    /// Draw every dirty pane; whether there was one.
    fn tick(&mut self, outputs: &mut Vec<Output>) -> bool {
        if !self.drawing() {
            return false;
        }
        let dirty: Vec<(Slot, Wanted)> = self
            .panes
            .keys()
            .filter_map(|&slot| Some((slot, self.due(slot)?)))
            .collect();
        let found = !dirty.is_empty();
        for (slot, wanted) in dirty {
            if let Err(error) = self.draw(slot, &wanted) {
                self.drop_pane(slot);
                outputs.push(Output::Fact(GpuFact::Surface(slot, error)));
            }
        }
        if let Some(painter) = lock(&self.shared.painting).painter.as_mut() {
            painter.end_tick();
        }
        found
    }

    /// Draw `wanted` into `slot`'s pane, resized to its grid first, and tell
    /// what a hole was drawn with. A hidden window or a late drawable
    /// leaves it to the next tick, and what was told before stands.
    fn draw(&mut self, slot: Slot, wanted: &Wanted) -> Result<(), PaintError> {
        let frame = &wanted.frame;
        let Some(driven) = self.panes.get_mut(&slot) else {
            return Ok(());
        };
        driven.surface.resize(driven.pane.size_for(frame));
        let Acquired::Ready(drawable) = driven.surface.acquire()? else {
            return Ok(());
        };
        match lock(&self.shared.painting).painter.as_mut() {
            Some(painter) => painter.draw(&mut driven.pane, drawable.view(), frame),
            None => return Ok(()),
        }
        drawable.present();
        wanted.shown_in(slot);
        Ok(())
    }

    fn rescale(&mut self, scale: f32) {
        let painting = lock(&self.shared.painting);
        let Some(painter) = painting.painter.as_ref() else {
            return;
        };
        for driven in self.panes.values_mut() {
            painter.rescale(&mut driven.pane, scale);
        }
    }

    /// A lost device: every pane goes, and a new painter is built — or none,
    /// finally, if that fails. Other faults are only reported.
    fn fault(&mut self, fault: GpuFault, outputs: &mut Vec<Output>) {
        let lost = matches!(fault, GpuFault::Lost(_));
        outputs.push(Output::Fact(GpuFact::Fault(fault)));
        if !lost {
            return;
        }
        for slot in std::mem::take(&mut self.panes).into_keys() {
            self.shared.undrawn(slot);
        }
        let input = self.input.clone();
        let built = Painter::new(self.face.clone(), move |fault| {
            let _ = input.send(Input::Fault(fault));
        });
        let (painter, failed) = match built {
            Ok(painter) => (Some(painter), None),
            Err(error) => (None, Some(error)),
        };
        let mut painting = lock(&self.shared.painting);
        let old = std::mem::replace(&mut painting.painter, painter);
        painting.generation += 1;
        self.shared
            .generation
            .store(painting.generation, Ordering::Release);
        drop(painting);
        drop(old);
        outputs.push(Output::NewPainter);
        outputs.push(Output::Fact(match failed {
            None => GpuFact::Rebuilt,
            Some(error) => {
                self.painterless = true;
                GpuFact::RebuildFailed(error)
            }
        }));
    }
}

#[cfg(test)]
mod tests;
