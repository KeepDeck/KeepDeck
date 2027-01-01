//! The render loop on a real painter and real CAMetalLayers, no window: each
//! input is handled as the render thread handles it — inside an autorelease
//! pool, its Core Animation changes committed after it.

use std::ffi::c_void;
use std::sync::mpsc;
use std::time::Duration;

use keepdeck_lifecycle_api::SessionId;
use keepdeck_vt::ScrollExtent;
use objc2::rc::{autoreleasepool, Retained, Weak};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_quartz_core::{CAMetalLayer, CATransaction};

use super::*;
use crate::domain::frame::{glide_at, CellText, FrameGlide};
use crate::domain::metrics::CellMetrics;
use crate::domain::scroll::{stops_after, Segment};
use crate::infrastructure::macos::fonts::sf_mono;
use crate::infrastructure::paint::tests::{fill_atlas, screen, TEXT};
use crate::infrastructure::paint::{LostReason, PixelSize};

const VIEW: ViewId = ViewId(7);
/// `VIEW` in its hole.
const HOLE: Slot = Slot::Hole(VIEW);

/// A refresh of the display.
fn tick() -> Input {
    tick_at(Duration::from_secs(1))
}

/// A refresh of the display that shows at `at`.
fn tick_at(at: Duration) -> Input {
    Input::Tick(FrameTick { at })
}

/// A render loop over a painter of its own.
struct Rig {
    shared: Arc<Shared>,
    render: RenderLoop,
    inputs: mpsc::Receiver<Input>,
}

impl Rig {
    /// A loop whose painter is SF Mono's and which rebuilds one of `face`.
    fn new(face: Face) -> Rig {
        let (input, inputs) = mpsc::channel();
        let sink = input.clone();
        let painter = Painter::new(sf_mono(), move |fault| {
            let _ = sink.send(Input::Fault(fault));
        })
        .expect("a painter of SF Mono");
        let shared = Arc::new(Shared::new(painter));
        Rig {
            render: RenderLoop::new(Arc::clone(&shared), face, input),
            shared,
            inputs,
        }
    }

    fn handle(&mut self, input: Input) -> Vec<Output> {
        let outputs = autoreleasepool(|_| self.render.handle(input));
        CATransaction::flush();
        outputs
    }

    /// `frame` becomes `view`'s latest.
    fn submit(&mut self, view: ViewId, frame: Frame) -> Vec<Output> {
        lock(&self.shared.latest).insert(view, Arc::new(frame));
        self.handle(Input::Submitted(view))
    }

    /// `frame`, made from `source`, becomes [`VIEW`]'s latest, as the
    /// display's port hands it over.
    fn show(&mut self, frame: &Arc<Frame>, source: FrameSource) -> Vec<Output> {
        self.shared.submit(VIEW, Arc::clone(frame), source);
        self.shared.notify(VIEW, &self.render.input);
        self.handle(self.inputs.try_recv().expect("a wake for the view"))
    }

    /// Whether [`VIEW`]'s hole tells this very `frame`, made from `source`.
    fn tells(&self, frame: &Arc<Frame>, source: FrameSource) -> bool {
        self.shared
            .drawn(VIEW)
            .is_some_and(|drawn| Arc::ptr_eq(&drawn.frame, frame) && drawn.source == source)
    }

    /// A new layer at 2×, a surface on it and a pane, made with the loop's
    /// painter and handed over for `slot` as made by painter `generation`,
    /// with `shown` drawn into it first, as the display draws a pane's first
    /// frame where it makes the pane.
    fn adopt(
        &mut self,
        slot: Slot,
        generation: u64,
        shown: Option<Frame>,
    ) -> (Retained<CAMetalLayer>, Vec<Output>) {
        let layer = layer();
        let (mut surface, mut pane) = {
            let painting = lock(&self.shared.painting);
            let painter = painting.painter.as_ref().expect("a painter");
            (surface(painter, &layer), painter.pane(2.0, TEXT))
        };
        if let Some(frame) = shown {
            autoreleasepool(|_| {
                let Ok(Acquired::Ready(drawable)) = surface.acquire() else {
                    panic!("a layer of no window is neither hidden nor late");
                };
                let mut painting = lock(&self.shared.painting);
                let painter = painting.painter.as_mut().expect("a painter");
                painter.draw(&mut pane, drawable.view(), &Arc::new(frame));
                drawable.present();
            });
            CATransaction::flush();
        }
        let outputs = self.handle(Input::Adopt(Box::new(Adopted {
            slot,
            generation,
            surface,
            pane,
        })));
        (layer, outputs)
    }

    /// The drawable size of `columns` × `rows` cells at `scale`.
    fn grid(&self, columns: u32, rows: u32, scale: f32) -> CGSize {
        let painting = lock(&self.shared.painting);
        let CellMetrics { width, height } = painting
            .painter
            .as_ref()
            .expect("a painter")
            .cell_metrics(TEXT, scale);
        CGSize::new(f64::from(columns * width), f64::from(rows * height))
    }
}

fn layer() -> Retained<CAMetalLayer> {
    let layer = CAMetalLayer::new();
    layer.setContentsScale(2.0);
    layer.setBounds(CGRect::new(
        CGPoint::new(0.0, 0.0),
        CGSize::new(320.0, 200.0),
    ));
    layer
}

/// A surface of one pixel on `layer`.
fn surface(painter: &Painter, layer: &CAMetalLayer) -> PaneSurface {
    let target =
        wgpu::SurfaceTargetUnsafe::CoreAnimationLayer(layer as *const CAMetalLayer as *mut c_void);
    let one = PixelSize {
        width: 1,
        height: 1,
    };
    // SAFETY: `layer` is a live CAMetalLayer.
    unsafe { painter.surface(target, one) }.expect("a surface on the layer")
}

fn blank(columns: usize, rows: u64) -> Frame {
    screen(columns, rows, CellText::Blank)
}

#[test]
fn an_equal_frame_is_not_drawn_again() {
    let mut rig = Rig::new(sf_mono());
    lock(&rig.shared.latest).insert(VIEW, Arc::new(blank(80, 24)));
    let (_layer, adopted) = rig.adopt(HOLE, 0, Some(blank(80, 24)));
    assert!(adopted.is_empty(), "{adopted:?}");

    let outputs = rig.submit(VIEW, blank(80, 24));
    assert!(outputs.is_empty(), "an equal Frame is clean: {outputs:?}");
}

#[test]
fn a_changed_frame_is_drawn_once_then_the_loop_sleeps() {
    let mut rig = Rig::new(sf_mono());
    lock(&rig.shared.latest).insert(VIEW, Arc::new(blank(80, 24)));
    let (layer, _) = rig.adopt(HOLE, 0, Some(blank(80, 24)));

    let outputs = rig.submit(VIEW, blank(100, 30));
    assert!(matches!(outputs[..], [Output::Ticks(true)]), "{outputs:?}");
    let outputs = rig.handle(tick());
    assert_eq!(layer.drawableSize(), rig.grid(100, 30, 2.0));
    assert!(outputs.is_empty(), "{outputs:?}");
    let outputs = rig.handle(tick());
    assert!(
        matches!(outputs[..], [Output::Ticks(false)]),
        "a tick with nothing to draw stops the ticks: {outputs:?}"
    );
}

#[test]
fn frames_that_come_once_per_refresh_keep_the_ticks_on() {
    let mut rig = Rig::new(sf_mono());
    lock(&rig.shared.latest).insert(VIEW, Arc::new(blank(80, 24)));
    let (layer, _) = rig.adopt(HOLE, 0, Some(blank(80, 24)));
    let outputs = rig.submit(VIEW, blank(81, 24));
    assert!(matches!(outputs[..], [Output::Ticks(true)]), "{outputs:?}");

    // Each Frame lands just after the tick that drew the one before it.
    for columns in 82..90 {
        let outputs = rig.handle(tick());
        assert!(outputs.is_empty(), "a tick that drew: {outputs:?}");
        let outputs = rig.submit(VIEW, blank(columns, 24));
        assert!(outputs.is_empty(), "still ticking: {outputs:?}");
    }
    rig.handle(tick());
    assert_eq!(layer.drawableSize(), rig.grid(89, 24, 2.0));
}

#[test]
fn glyphs_missing_are_drawn_again_on_the_next_tick() {
    let mut rig = Rig::new(sf_mono());
    lock(&rig.shared.latest).insert(VIEW, Arc::new(blank(10, 4)));
    let (_layer, _) = rig.adopt(HOLE, 0, Some(blank(10, 4)));
    fill_atlas(
        lock(&rig.shared.painting)
            .painter
            .as_mut()
            .expect("a painter"),
    );

    let outputs = rig.submit(VIEW, screen(10, 4, CellText::Char('M')));
    assert!(matches!(outputs[..], [Output::Ticks(true)]), "{outputs:?}");
    let outputs = rig.handle(tick());
    assert!(
        outputs.is_empty(),
        "drawn with glyphs missing, it is still dirty: {outputs:?}"
    );
    let outputs = rig.handle(tick());
    assert!(outputs.is_empty(), "drawn whole: {outputs:?}");
    let outputs = rig.handle(tick());
    assert!(matches!(outputs[..], [Output::Ticks(false)]), "{outputs:?}");
}

#[test]
fn an_adopted_pane_without_a_shown_frame_is_drawn_on_the_next_tick() {
    let mut rig = Rig::new(sf_mono());
    lock(&rig.shared.latest).insert(VIEW, Arc::new(blank(80, 24)));
    let (layer, outputs) = rig.adopt(HOLE, 0, None);
    assert!(matches!(outputs[..], [Output::Ticks(true)]), "{outputs:?}");

    rig.handle(tick());
    assert_eq!(layer.drawableSize(), rig.grid(80, 24, 2.0));
    let outputs = rig.handle(tick());
    assert!(matches!(outputs[..], [Output::Ticks(false)]), "{outputs:?}");
}

#[test]
fn an_occluded_window_draws_nothing_until_it_shows() {
    let hidden: [fn(bool) -> Input; 2] = [Input::Occluded, Input::Asleep];
    for hide in hidden {
        let mut rig = Rig::new(sf_mono());
        lock(&rig.shared.latest).insert(VIEW, Arc::new(blank(80, 24)));
        let (layer, _) = rig.adopt(HOLE, 0, Some(blank(80, 24)));
        let before = layer.drawableSize();

        assert!(rig.handle(hide(true)).is_empty());
        let outputs = rig.submit(VIEW, blank(100, 30));
        assert!(outputs.is_empty(), "no ticks while hidden: {outputs:?}");
        let outputs = rig.handle(tick());
        assert!(outputs.is_empty(), "{outputs:?}");
        assert_eq!(layer.drawableSize(), before, "nothing drawn while hidden");

        let outputs = rig.handle(hide(false));
        assert!(matches!(outputs[..], [Output::Ticks(true)]), "{outputs:?}");
        rig.handle(tick());
        assert_eq!(layer.drawableSize(), rig.grid(100, 30, 2.0));
        let outputs = rig.handle(hide(true));
        assert!(
            matches!(outputs[..], [Output::Ticks(false)]),
            "hidden again, the ticks stop at once: {outputs:?}"
        );
    }
}

#[test]
fn a_release_frees_the_layer_and_its_drawables() {
    let mut rig = Rig::new(sf_mono());
    lock(&rig.shared.latest).insert(VIEW, Arc::new(blank(80, 24)));
    let (layer, _) = rig.adopt(HOLE, 0, None);
    rig.handle(tick());
    let weak = Weak::from_retained(&layer);
    drop(layer);
    assert!(weak.load().is_some(), "the surface holds its layer");

    rig.handle(Input::Release(HOLE));
    assert!(weak.load().is_none(), "the layer outlived its release");
}

#[test]
fn a_rescale_resizes_to_the_new_cell() {
    let mut rig = Rig::new(sf_mono());
    lock(&rig.shared.latest).insert(VIEW, Arc::new(blank(80, 24)));
    let (layer, _) = rig.adopt(HOLE, 0, None);
    rig.handle(tick());
    assert_eq!(layer.drawableSize(), rig.grid(80, 24, 2.0));
    rig.handle(tick());

    let outputs = rig.handle(Input::Rescale(1.0));
    assert!(matches!(outputs[..], [Output::Ticks(true)]), "{outputs:?}");
    rig.handle(tick());
    assert_eq!(layer.drawableSize(), rig.grid(80, 24, 1.0));
    assert_ne!(rig.grid(80, 24, 1.0), rig.grid(80, 24, 2.0));
}

/// A lost device as the painter's sink reports it.
fn lost() -> Input {
    Input::Fault(GpuFault::Lost(LostReason::Unknown))
}

#[test]
fn a_lost_device_rebuilds_the_painter_and_drops_every_pane() {
    let mut rig = Rig::new(sf_mono());
    lock(&rig.shared.latest).insert(VIEW, Arc::new(blank(80, 24)));
    let (layer, _) = rig.adopt(HOLE, 0, None);
    rig.handle(tick());
    let weak = Weak::from_retained(&layer);
    drop(layer);

    let outputs = rig.handle(lost());
    assert!(
        matches!(
            outputs[..],
            [
                Output::Fact(GpuFact::Fault(GpuFault::Lost(LostReason::Unknown))),
                Output::NewPainter,
                Output::Fact(GpuFact::Rebuilt)
            ]
        ),
        "{outputs:?}"
    );
    assert!(weak.load().is_none(), "the pane was dropped");
    assert_eq!(rig.shared.generation.load(Ordering::Acquire), 1);
    let painting = lock(&rig.shared.painting);
    assert_eq!(painting.generation, 1);
    assert!(painting.painter.is_some(), "a new painter");
}

#[test]
fn whoever_prepares_panes_sees_each_rebuild_once() {
    let rig = &mut Rig::new(sf_mono());
    let mut seen = 0;
    assert!(!rig.shared.rebuilt_since(&mut seen), "no rebuild yet");
    rig.handle(lost());
    assert!(rig.shared.rebuilt_since(&mut seen), "the rebuild is seen");
    assert!(!rig.shared.rebuilt_since(&mut seen), "once");
}

#[test]
fn an_adoption_from_an_old_painter_is_dropped() {
    let mut rig = Rig::new(sf_mono());
    lock(&rig.shared.latest).insert(VIEW, Arc::new(blank(80, 24)));
    rig.handle(lost());

    let (stale, outputs) = rig.adopt(HOLE, 0, None);
    assert!(outputs.is_empty(), "{outputs:?}");
    let weak = Weak::from_retained(&stale);
    drop(stale);
    assert!(weak.load().is_none(), "a pane of an old painter is dropped");
    assert!(rig.handle(tick()).is_empty());

    let (layer, outputs) = rig.adopt(HOLE, 1, None);
    assert!(matches!(outputs[..], [Output::Ticks(true)]), "{outputs:?}");
    rig.handle(tick());
    assert_eq!(layer.drawableSize(), rig.grid(80, 24, 2.0));
}

#[test]
fn a_failed_rebuild_leaves_no_painter_and_draws_nothing() {
    let mut rig = Rig::new(Face {
        family: "No Such Mono".to_string(),
        files: Vec::new(),
    });
    let outputs = rig.handle(lost());
    assert!(
        matches!(
            outputs[..],
            [
                Output::Fact(GpuFact::Fault(GpuFault::Lost(LostReason::Unknown))),
                Output::NewPainter,
                Output::Fact(GpuFact::RebuildFailed(PaintError::FontMissing))
            ]
        ),
        "{outputs:?}"
    );
    assert!(
        lock(&rig.shared.painting).painter.is_none(),
        "the lost painter is not kept"
    );

    // A pane made with another painter, as if one were still in flight.
    lock(&rig.shared.latest).insert(VIEW, Arc::new(blank(80, 24)));
    let layer = layer();
    let other = Painter::new(sf_mono(), |_| {}).expect("a painter of SF Mono");
    let (surface, pane) = (surface(&other, &layer), other.pane(2.0, TEXT));
    let outputs = rig.handle(Input::Adopt(Box::new(Adopted {
        slot: HOLE,
        generation: 1,
        surface,
        pane,
    })));
    assert!(
        outputs.is_empty(),
        "no ticks without a painter: {outputs:?}"
    );
    assert!(rig.handle(tick()).is_empty());
    assert_eq!(layer.drawableSize(), CGSize::new(1.0, 1.0), "nothing drawn");
}

/// The Frame `slot`'s pane shows.
fn shows(rig: &Rig, slot: Slot) -> Option<Arc<Frame>> {
    rig.render.panes.get(&slot)?.pane.shows().cloned()
}

#[test]
fn a_view_s_hole_and_ghost_are_drawn_from_its_one_frame() {
    let ghost = Slot::Ghost(VIEW);
    let mut rig = Rig::new(sf_mono());
    lock(&rig.shared.latest).insert(VIEW, Arc::new(blank(80, 24)));
    let (_hole, _) = rig.adopt(HOLE, 0, Some(blank(80, 24)));
    let (_ghost, _) = rig.adopt(ghost, 0, Some(blank(80, 24)));

    rig.submit(VIEW, screen(80, 24, CellText::Char('a')));
    rig.handle(tick());
    let latest = lock(&rig.shared.latest).get(&VIEW).cloned();
    let latest = latest.expect("the view's Frame");
    for slot in [HOLE, ghost] {
        let shown = shows(&rig, slot).expect("drawn whole");
        assert!(
            Arc::ptr_eq(&shown, &latest),
            "{slot:?} shows the view's Frame"
        );
    }

    rig.handle(Input::Release(ghost));
    assert!(shows(&rig, ghost).is_none(), "the ghost is gone");
    rig.submit(VIEW, screen(80, 24, CellText::Char('b')));
    rig.handle(tick());
    let latest = lock(&rig.shared.latest).get(&VIEW).cloned();
    let shown = shows(&rig, HOLE).expect("the hole is still drawn");
    assert!(Arc::ptr_eq(&shown, &latest.expect("the view's Frame")));
}

/// What a Frame of 10 × 4 cells of `session` was made from at `revision`.
fn source(session: u64, revision: u64) -> FrameSource {
    FrameSource {
        session: SessionId(session),
        revision,
        buffer: 0,
        cut_from: None,
        cols: 10,
        rows: 4,
        metrics: None,
    }
}

#[test]
fn a_hole_tells_the_frame_it_shows_not_the_one_sent_and_an_equal_one_with_no_draw() {
    let mut rig = Rig::new(sf_mono());
    let (_layer, _) = rig.adopt(HOLE, 0, None);
    let first = Arc::new(screen(10, 4, CellText::Char('a')));
    rig.show(&first, source(1, 1));
    assert!(rig.shared.drawn(VIEW).is_none(), "sent, not drawn yet");
    rig.handle(tick());
    assert!(rig.tells(&first, source(1, 1)));

    let second = Arc::new(screen(10, 4, CellText::Char('b')));
    rig.show(&second, source(1, 2));
    assert!(rig.tells(&first, source(1, 1)), "the second only sent");
    rig.handle(tick());
    assert!(rig.tells(&second, source(1, 2)));
    let outputs = rig.handle(tick());
    assert!(matches!(outputs[..], [Output::Ticks(false)]), "{outputs:?}");

    // The same cells, their row elsewhere in its line: of the same terminal,
    // then of another one.
    for (session, start) in [(1, 10), (2, 20)] {
        let mut equal = screen(10, 4, CellText::Char('b'));
        equal.rows[0].start = start;
        equal.rows[0].end = Some(start + 10);
        assert_eq!(equal, *second, "it draws the same");
        let equal = Arc::new(equal);
        let outputs = rig.show(&equal, source(session, 3));
        assert!(outputs.is_empty(), "no draw is asked for: {outputs:?}");
        assert!(rig.tells(&equal, source(session, 3)));
        let told = rig.shared.drawn(VIEW).expect("told");
        let row = &told.frame.rows[0];
        assert_eq!((row.start, row.end), (start, Some(start + 10)));
        let shown = shows(&rig, HOLE).expect("drawn whole");
        assert!(Arc::ptr_eq(&shown, &second), "not drawn again");
    }

    // Let go with a wake still queued. That wake must pick up the new
    // source if the view is shown again before the loop takes it.
    rig.shared.submit(VIEW, first, source(2, 4));
    rig.shared.notify(VIEW, &rig.render.input);
    rig.shared.forget(VIEW);
    assert!(rig.shared.drawn(VIEW).is_none());
    rig.show(&second, source(2, 5));
    assert!(rig.tells(&second, source(2, 5)));
    assert!(rig.inputs.try_recv().is_err(), "only one wake for the view");
}

/// When the test's glides start.
const START: Duration = Duration::from_secs(5);

/// `rows` rows of `ch` gliding from their top at `v0` px a second from
/// [`START`], in a view of 4 rows of 10 px.
fn gliding(rows: u64, v0: f64) -> Frame {
    Frame {
        glide: Some(FrameGlide {
            segment: Segment {
                o0: 0.0,
                v0,
                t0: START,
            },
            stop: START + stops_after(v0),
            rows: 4,
            row_px: 10.0,
            extent: ScrollExtent {
                above: 0,
                held: rows as usize,
            },
        }),
        ..screen(10, rows, CellText::Char('g'))
    }
}

#[test]
fn a_gliding_frame_is_drawn_cut_at_each_tick_s_time() {
    let mut rig = Rig::new(sf_mono());
    lock(&rig.shared.latest).insert(VIEW, Arc::new(blank(10, 4)));
    let (layer, _) = rig.adopt(HOLE, 0, Some(blank(10, 4)));
    let glide = gliding(60, 2000.0);
    let outputs = rig.submit(VIEW, glide.clone());
    assert!(matches!(outputs[..], [Output::Ticks(true)]), "{outputs:?}");

    for ms in [0, 8, 16, 33, 100, 400, 1000] {
        let at = START + Duration::from_millis(ms);
        let outputs = rig.handle(tick_at(at));
        assert!(outputs.is_empty(), "still ticking at {ms} ms: {outputs:?}");
        let shown = shows(&rig, HOLE).expect("drawn whole");
        assert_eq!(*shown, glide_at(&glide, at), "the cut at {ms} ms");
    }
    assert_eq!(
        layer.drawableSize(),
        rig.grid(10, 4, 2.0),
        "sized to the view, not to the glide's rows"
    );
}

#[test]
fn a_hole_tells_the_cut_of_a_glide_it_was_last_drawn_with_until_it_is_hidden() {
    let mut rig = Rig::new(sf_mono());
    let (_layer, _) = rig.adopt(HOLE, 0, None);
    let glide = Arc::new(gliding(60, 2000.0));
    rig.show(&glide, source(1, 1));
    let at = START + Duration::from_millis(33);
    rig.handle(tick_at(at));
    let cut = rig.shared.drawn(VIEW).expect("drawn").frame;
    assert_eq!(*cut, glide_at(&glide, at));
    assert!(cut.offset_px > 0.0, "a part of a row down");
    let shown = shows(&rig, HOLE).expect("drawn whole");
    assert_eq!(*cut, *shown, "the cut on screen");

    // The glide stopped elsewhere, and that is not drawn yet.
    let still = Arc::new(screen(10, 4, CellText::Char('s')));
    rig.show(&still, source(1, 2));
    assert!(rig.tells(&cut, source(1, 1)), "the cut, with its own source");

    rig.handle(Input::Release(HOLE));
    assert!(rig.shared.drawn(VIEW).is_none(), "hidden, it shows nothing");
}

#[test]
fn the_ticks_go_on_while_a_glide_moves_and_stop_after() {
    let mut rig = Rig::new(sf_mono());
    lock(&rig.shared.latest).insert(VIEW, Arc::new(blank(10, 4)));
    let (_layer, _) = rig.adopt(HOLE, 0, Some(blank(10, 4)));
    // As tall as its view: every cut is the same, and yet it glides.
    rig.submit(VIEW, gliding(4, 2000.0));
    rig.handle(tick_at(START));
    let moving = START + Duration::from_millis(500);
    let outputs = rig.handle(tick_at(moving));
    assert!(
        outputs.is_empty(),
        "nothing new to draw, the glide still moves: {outputs:?}"
    );

    let stop = START + stops_after(2000.0);
    let outputs = rig.handle(tick_at(stop));
    assert!(
        matches!(outputs[..], [Output::Ticks(false)]),
        "stopped, nothing to draw: {outputs:?}"
    );
}
