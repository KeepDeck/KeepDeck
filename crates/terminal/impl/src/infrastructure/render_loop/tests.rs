//! The render loop on a real painter and real CAMetalLayers, no window: each
//! input is handled as the render thread handles it — inside an autorelease
//! pool, its Core Animation changes committed after it.

use std::ffi::c_void;
use std::sync::mpsc;

use keepdeck_vt::LineNo;
use objc2::rc::{autoreleasepool, Retained, Weak};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_quartz_core::{CAMetalLayer, CATransaction};

use super::*;
use crate::domain::frame::{CellStyle, CellText, CellWidth, FrameCell, FrameRow};
use crate::domain::metrics::CellMetrics;
use crate::domain::theme::Rgba;
use crate::infrastructure::macos::fonts::sf_mono;
use crate::infrastructure::paint::tests::fill_atlas;
use crate::infrastructure::paint::{LostReason, PixelSize, TextSize};

const TEXT: TextSize = TextSize {
    size: 13.0,
    line_height: 16.0,
};
const VIEW: ViewId = ViewId(7);

/// A render loop over a painter of its own.
struct Rig {
    shared: Arc<Shared>,
    render: RenderLoop,
    /// What the painter's sink sends: kept open, never read.
    _inputs: mpsc::Receiver<Input>,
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
            _inputs: inputs,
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
        self.handle(Input::Submitted)
    }

    /// A new layer at 2×, a surface on it and a pane, made with the loop's
    /// painter and handed over for `view` as made by painter `generation`,
    /// showing `shown`.
    fn adopt(
        &mut self,
        view: ViewId,
        generation: u64,
        shown: Option<Frame>,
    ) -> (Retained<CAMetalLayer>, Vec<Output>) {
        let layer = layer();
        let (surface, pane) = {
            let painting = lock(&self.shared.painting);
            let painter = painting.painter.as_ref().expect("a painter");
            (surface(painter, &layer), painter.pane(2.0, TEXT))
        };
        let outputs = self.handle(Input::Adopt(Box::new(Adopted {
            view,
            generation,
            surface,
            pane,
            shown: shown.map(Arc::new),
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

/// A screen of `columns` × `rows` cells of `text`.
fn screen(columns: usize, rows: u64, text: CellText) -> Frame {
    let background = Rgba {
        r: 18,
        g: 18,
        b: 20,
        a: 255,
    };
    let cell = FrameCell {
        text,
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

fn blank(columns: usize, rows: u64) -> Frame {
    screen(columns, rows, CellText::Blank)
}

#[test]
fn an_equal_frame_is_not_drawn_again() {
    let mut rig = Rig::new(sf_mono());
    lock(&rig.shared.latest).insert(VIEW, Arc::new(blank(80, 24)));
    let (_layer, adopted) = rig.adopt(VIEW, 0, Some(blank(80, 24)));
    assert!(adopted.is_empty(), "{adopted:?}");

    let outputs = rig.submit(VIEW, blank(80, 24));
    assert!(outputs.is_empty(), "an equal Frame is clean: {outputs:?}");
}

#[test]
fn a_changed_frame_is_drawn_once_then_the_loop_sleeps() {
    let mut rig = Rig::new(sf_mono());
    lock(&rig.shared.latest).insert(VIEW, Arc::new(blank(80, 24)));
    let (layer, _) = rig.adopt(VIEW, 0, Some(blank(80, 24)));

    let outputs = rig.submit(VIEW, blank(100, 30));
    assert!(matches!(outputs[..], [Output::Ticks(true)]), "{outputs:?}");
    let outputs = rig.handle(Input::Tick);
    assert_eq!(layer.drawableSize(), rig.grid(100, 30, 2.0));
    assert!(outputs.is_empty(), "{outputs:?}");
    let outputs = rig.handle(Input::Tick);
    assert!(
        matches!(outputs[..], [Output::Ticks(false)]),
        "a tick with nothing to draw stops the ticks: {outputs:?}"
    );
}

#[test]
fn frames_that_come_once_per_refresh_keep_the_ticks_on() {
    let mut rig = Rig::new(sf_mono());
    lock(&rig.shared.latest).insert(VIEW, Arc::new(blank(80, 24)));
    let (layer, _) = rig.adopt(VIEW, 0, Some(blank(80, 24)));
    let outputs = rig.submit(VIEW, blank(81, 24));
    assert!(matches!(outputs[..], [Output::Ticks(true)]), "{outputs:?}");

    // Each Frame lands just after the tick that drew the one before it.
    for columns in 82..90 {
        let outputs = rig.handle(Input::Tick);
        assert!(outputs.is_empty(), "a tick that drew: {outputs:?}");
        let outputs = rig.submit(VIEW, blank(columns, 24));
        assert!(outputs.is_empty(), "still ticking: {outputs:?}");
    }
    rig.handle(Input::Tick);
    assert_eq!(layer.drawableSize(), rig.grid(89, 24, 2.0));
}

#[test]
fn glyphs_missing_are_drawn_again_on_the_next_tick() {
    let mut rig = Rig::new(sf_mono());
    lock(&rig.shared.latest).insert(VIEW, Arc::new(blank(10, 4)));
    let (_layer, _) = rig.adopt(VIEW, 0, Some(blank(10, 4)));
    fill_atlas(
        lock(&rig.shared.painting)
            .painter
            .as_mut()
            .expect("a painter"),
    );

    let outputs = rig.submit(VIEW, screen(10, 4, CellText::Char('M')));
    assert!(matches!(outputs[..], [Output::Ticks(true)]), "{outputs:?}");
    let outputs = rig.handle(Input::Tick);
    assert!(
        outputs.is_empty(),
        "drawn with glyphs missing, it is still dirty: {outputs:?}"
    );
    let outputs = rig.handle(Input::Tick);
    assert!(outputs.is_empty(), "drawn whole: {outputs:?}");
    let outputs = rig.handle(Input::Tick);
    assert!(matches!(outputs[..], [Output::Ticks(false)]), "{outputs:?}");
}

#[test]
fn an_adopted_pane_without_a_shown_frame_is_drawn_on_the_next_tick() {
    let mut rig = Rig::new(sf_mono());
    lock(&rig.shared.latest).insert(VIEW, Arc::new(blank(80, 24)));
    let (layer, outputs) = rig.adopt(VIEW, 0, None);
    assert!(matches!(outputs[..], [Output::Ticks(true)]), "{outputs:?}");

    rig.handle(Input::Tick);
    assert_eq!(layer.drawableSize(), rig.grid(80, 24, 2.0));
    let outputs = rig.handle(Input::Tick);
    assert!(matches!(outputs[..], [Output::Ticks(false)]), "{outputs:?}");
}

#[test]
fn an_occluded_window_draws_nothing_until_it_shows() {
    let hidden: [fn(bool) -> Input; 2] = [Input::Occluded, Input::Asleep];
    for hide in hidden {
        let mut rig = Rig::new(sf_mono());
        lock(&rig.shared.latest).insert(VIEW, Arc::new(blank(80, 24)));
        let (layer, _) = rig.adopt(VIEW, 0, Some(blank(80, 24)));
        let before = layer.drawableSize();

        assert!(rig.handle(hide(true)).is_empty());
        let outputs = rig.submit(VIEW, blank(100, 30));
        assert!(outputs.is_empty(), "no ticks while hidden: {outputs:?}");
        let outputs = rig.handle(Input::Tick);
        assert!(outputs.is_empty(), "{outputs:?}");
        assert_eq!(layer.drawableSize(), before, "nothing drawn while hidden");

        let outputs = rig.handle(hide(false));
        assert!(matches!(outputs[..], [Output::Ticks(true)]), "{outputs:?}");
        rig.handle(Input::Tick);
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
    let (layer, _) = rig.adopt(VIEW, 0, None);
    rig.handle(Input::Tick);
    let weak = Weak::from_retained(&layer);
    drop(layer);
    assert!(weak.load().is_some(), "the surface holds its layer");

    rig.handle(Input::Release(VIEW));
    assert!(weak.load().is_none(), "the layer outlived its release");
}

#[test]
fn a_rescale_resizes_to_the_new_cell() {
    let mut rig = Rig::new(sf_mono());
    lock(&rig.shared.latest).insert(VIEW, Arc::new(blank(80, 24)));
    let (layer, _) = rig.adopt(VIEW, 0, None);
    rig.handle(Input::Tick);
    assert_eq!(layer.drawableSize(), rig.grid(80, 24, 2.0));
    rig.handle(Input::Tick);

    let outputs = rig.handle(Input::Rescale(1.0));
    assert!(matches!(outputs[..], [Output::Ticks(true)]), "{outputs:?}");
    rig.handle(Input::Tick);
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
    let (layer, _) = rig.adopt(VIEW, 0, None);
    rig.handle(Input::Tick);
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

    let (stale, outputs) = rig.adopt(VIEW, 0, None);
    assert!(outputs.is_empty(), "{outputs:?}");
    let weak = Weak::from_retained(&stale);
    drop(stale);
    assert!(weak.load().is_none(), "a pane of an old painter is dropped");
    assert!(rig.handle(Input::Tick).is_empty());

    let (layer, outputs) = rig.adopt(VIEW, 1, None);
    assert!(matches!(outputs[..], [Output::Ticks(true)]), "{outputs:?}");
    rig.handle(Input::Tick);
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
        view: VIEW,
        generation: 1,
        surface,
        pane,
        shown: None,
    })));
    assert!(
        outputs.is_empty(),
        "no ticks without a painter: {outputs:?}"
    );
    assert!(rig.handle(Input::Tick).is_empty());
    assert_eq!(layer.drawableSize(), CGSize::new(1.0, 1.0), "nothing drawn");
}
