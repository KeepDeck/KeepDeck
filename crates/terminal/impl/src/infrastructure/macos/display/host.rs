//! The hosts: two layer-hosting views as big as the webview's parent, one
//! directly below the webview, where the holes show, and one directly above
//! it, where the dragged pane's ghost shows; on each, one container layer and
//! one CAMetalLayer per pane. The main thread owns every layer here and
//! changes only their properties — frames, visibility, the holes' blur
//! filter, an opacity; what a metal layer shows is drawn through its surface.

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{define_class, msg_send, sel, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSAutoresizingMaskOptions, NSColor, NSView, NSWindowOrderingMode};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_graphics::CGColor;
use objc2_core_image::{kCIInputRadiusKey, CIFilter};
use objc2_foundation::{
    ns_string, NSArray, NSDictionary, NSNull, NSNumber, NSObjectNSKeyValueCoding, NSObjectProtocol,
    NSPoint, NSString,
};
use objc2_quartz_core::{
    kCAGravityBottomLeft, kCAGravityResizeAspect, kCAOnOrderIn, kCAOnOrderOut, CAAction,
    CAAutoresizingMask, CALayer, CALayerContentsGravity, CAMetalLayer,
};

use super::{Opaque, Transparency};
use crate::domain::place::{PaneRects, Point, Rect};
use crate::domain::theme::Rgba;
use crate::infrastructure::paint::rgba;

/// How a pane's drawable sits in its metal layer, larger or smaller than it.
#[derive(Clone, Copy)]
pub(super) enum Fit {
    /// At the visual top-left, cropped or left uncovered there, never
    /// scaled: a hole. CALayer.h: "'bottom' always means Minimum Y and 'top'
    /// always means Maximum Y"; the canvas is geometry-flipped, so its
    /// descendants' minimum Y is the visual top, and bottom-left is the
    /// visual top-left. (Top-left would pin the drawable to the visual bottom
    /// and shift every pane down by the part of a cell its hole has beyond
    /// the grid.)
    Grid,
    /// Scaled to fit the layer, its aspect kept: the ghost.
    Scaled,
}

impl Fit {
    fn gravity(self) -> &'static CALayerContentsGravity {
        // SAFETY: QuartzCore constants, set before any code runs.
        unsafe {
            match self {
                Fit::Grid => kCAGravityBottomLeft,
                Fit::Scaled => kCAGravityResizeAspect,
            }
        }
    }
}

/// A view by the webview and the canvas on it: a geometry-flipped layer as
/// big as the view, so y runs down from the top as CSS's does and every pane
/// stays put at the top while the window grows. Both hosts' canvases share
/// one geometry, so one placement serves both.
pub(super) struct Host {
    view: Retained<NSView>,
    canvas: Retained<CALayer>,
    /// The radius of the canvas's blur filter, if it has one.
    blur: Option<f64>,
}

define_class!(
    /// The above host's view: hit-testing finds nothing in it, so no click,
    /// wheel or drag stops at it.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "KeepDeckTerminalPassView"]
    struct PassView;

    impl PassView {
        #[unsafe(method(hitTest:))]
        fn hit_test(&self, _point: NSPoint) -> *mut NSView {
            std::ptr::null_mut()
        }
    }
);

/// A pane's layers: the container clips and fades the ghost; the metal
/// layer is the hole, or the ghost, and shows the pane's drawables over its
/// background.
pub(super) struct PaneLayers {
    container: Retained<CALayer>,
    pub metal: Retained<CAMetalLayer>,
    /// The colour the metal layer shows where no drawable covers it.
    background: Rgba,
    /// The metal layer's backing scale.
    scale: f64,
}

impl Host {
    /// The view directly below `webview` in `parent`, where the holes show.
    /// It says it uses Core Image filters, as AppKit asks of a view whose
    /// layer tree has them (the holes' blur): without the flag AppKit may
    /// render the tree out of process, where it draws no filter. On macOS 15
    /// the blur showed, and cost the same, without it; the flag stays for
    /// the contract, not for an effect seen.
    pub fn below(mtm: MainThreadMarker, webview: &NSView, parent: &NSView) -> Host {
        let view = NSView::initWithFrame(mtm.alloc(), parent.bounds());
        let host = host(view, webview, parent, NSWindowOrderingMode::Below);
        host.view.setLayerUsesCoreImageFilters(true);
        host
    }

    /// The view directly above `webview` in `parent`, where the ghost shows,
    /// hidden until a ghost pane is made. No event stops at it: its hit-test
    /// finds nothing, it takes no dragged types, and it is hidden whenever no
    /// ghost exists, so clicks, the wheel, cursor updates and Finder drops
    /// reach the page.
    pub fn above(mtm: MainThreadMarker, webview: &NSView, parent: &NSView) -> Host {
        // SAFETY: NSView's designated initialiser, which PassView keeps.
        let view: Retained<PassView> =
            unsafe { msg_send![mtm.alloc::<PassView>(), initWithFrame: parent.bounds()] };
        let host = host(
            Retained::into_super(view),
            webview,
            parent,
            NSWindowOrderingMode::Above,
        );
        host.view.setHidden(true);
        host
    }

    pub fn view(&self) -> &NSView {
        &self.view
    }

    /// The geometry-flipped layer the panes are on.
    pub fn canvas(&self) -> &CALayer {
        &self.canvas
    }

    /// The webview's top-left on the canvas, and the webview's top in the
    /// window's coordinates.
    pub fn webview_top(&self, webview: &NSView) -> (Point, f64) {
        let in_window = webview.convertRect_toView(webview.bounds(), None);
        let in_host = self.view.convertRect_fromView(in_window, None);
        let height = self.view.bounds().size.height;
        let top_left = Point {
            x: in_host.origin.x,
            y: height - (in_host.origin.y + in_host.size.height),
        };
        (top_left, in_window.origin.y + in_window.size.height)
    }

    /// A pane's layers on the canvas, hidden until placed: the metal layer at
    /// `scale`, its drawable sitting in it as `fit` says, showing
    /// `background` wherever no drawable covers it. `benches/first_show.rs`
    /// copies this setup and `still` (its `layers`): change both together.
    pub fn new_pane(&self, background: Rgba, scale: f64, fit: Fit) -> PaneLayers {
        let container = CALayer::new();
        still(&container);
        container.setHidden(true);
        container.setMasksToBounds(true);
        let metal = CAMetalLayer::new();
        still(&metal);
        metal.setContentsGravity(fit.gravity());
        metal.setContentsScale(scale);
        metal.setBackgroundColor(Some(&color(background)));
        container.addSublayer(&metal);
        self.canvas.addSublayer(&container);
        PaneLayers {
            container,
            metal,
            background,
            scale,
        }
    }

    /// Every pane on the canvas blurred by `radius`, or none: one Core Image
    /// filter on the canvas, set only when the radius changes. One filter
    /// over all the panes, not one per pane: under a modal over sixteen
    /// panes drawn every refresh, a filter on each pane's container cost the
    /// window server half a core more, as much with the panes still, since
    /// it blurs each anew at every composite; the one on the canvas costs it
    /// nothing measurable, and the GPU about 13 points of utilisation while
    /// the panes change, none while they are still.
    pub fn blur(&mut self, radius: Option<f64>) {
        if radius != self.blur {
            self.blur = radius;
            let filters = radius.and_then(gaussian);
            // SAFETY: an array of Core Image filters, as `filters` takes.
            unsafe { self.canvas.setFilters(filters.as_deref()) };
        }
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.view.removeFromSuperview();
    }
}

/// `view` made a layer-hosting view as big as `parent` and following its
/// size, with a geometry-flipped canvas, put next to `webview` in `parent` on
/// the side `order` says. Its root layer is still too: AppKit hides and
/// shows the view through it, which would fade it in and out.
fn host(
    view: Retained<NSView>,
    webview: &NSView,
    parent: &NSView,
    order: NSWindowOrderingMode,
) -> Host {
    let root = CALayer::new();
    still(&root);
    view.setLayer(Some(&root));
    view.setWantsLayer(true);
    view.setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable,
    );
    let canvas = CALayer::new();
    still(&canvas);
    canvas.setGeometryFlipped(true);
    canvas.setFrame(view.bounds());
    canvas.setAutoresizingMask(
        CAAutoresizingMask::LayerWidthSizable | CAAutoresizingMask::LayerHeightSizable,
    );
    root.addSublayer(&canvas);
    parent.addSubview_positioned_relativeTo(&view, order, Some(webview));
    Host {
        view,
        canvas,
        blur: None,
    }
}

impl PaneLayers {
    /// Shown at `rects`.
    pub fn place(&self, rects: PaneRects) {
        self.container.setFrame(cg(rects.container));
        self.metal.setFrame(cg(rects.metal));
        self.container.setHidden(false);
    }

    /// The ghost: shown at `rect`, the metal layer filling it, `opacity`
    /// opaque.
    pub fn place_ghost(&self, rect: Rect, opacity: f64) {
        self.container.setFrame(cg(rect));
        self.metal.setFrame(cg(Rect {
            x: 0.0,
            y: 0.0,
            ..rect
        }));
        self.container.setOpacity(opacity as f32);
        self.container.setHidden(false);
    }

    /// Not shown in this commit: kept for a layout that waits for its own.
    pub fn hide(&self) {
        self.container.setHidden(true);
    }

    /// The metal layer at `scale`; whether that is a new one.
    pub fn rescale(&mut self, scale: f64) -> bool {
        if scale == self.scale {
            return false;
        }
        self.scale = scale;
        self.metal.setContentsScale(scale);
        true
    }

    /// Where no drawable covers the pane, `background` from now on.
    pub fn paint_background(&mut self, background: Rgba) {
        if background != self.background {
            self.background = background;
            self.metal.setBackgroundColor(Some(&color(background)));
        }
    }
}

impl Drop for PaneLayers {
    /// Off the canvas, in this turn's transaction.
    fn drop(&mut self) {
        self.container.removeFromSuperlayer();
    }
}

/// Make the page transparent where it draws nothing: the webview's
/// `drawsBackground` turned off, as wry does, and its under-page colour made
/// clear. A webview made with a background colour — Tauri's window
/// `backgroundColor`, which wry gives it as its under-page colour — paints
/// that colour behind a page that draws nothing once `drawsBackground` is
/// turned off after its first load: over the terminals below, as if the page
/// were opaque. Only a webview that has the key is asked, and only one that
/// answers `setUnderPageBackgroundColor:` (macOS 12 on) is asked to clear its
/// colour — a key or a message a class does not have raises, and an
/// Objective-C exception through Rust aborts.
pub(super) fn make_transparent(webview: &NSView) -> Transparency {
    let has_key = webview.respondsToSelector(sel!(_setDrawsBackground:))
        || webview.respondsToSelector(sel!(setDrawsBackground:));
    if !has_key {
        return Transparency::Off(Opaque::NoKey);
    }
    // SAFETY: the webview has the key, and it takes a boolean NSNumber.
    unsafe {
        webview.setValue_forKey(
            Some(&NSNumber::new_bool(false)),
            ns_string!("drawsBackground"),
        );
    }
    if webview.respondsToSelector(sel!(setUnderPageBackgroundColor:)) {
        // SAFETY: the webview has the setter, which takes an NSColor and
        // returns nothing.
        let () =
            unsafe { msg_send![webview, setUnderPageBackgroundColor: &*NSColor::clearColor()] };
    }
    if webview.isOpaque() {
        Transparency::Off(Opaque::StillOpaque)
    } else {
        Transparency::On
    }
}

/// `CIGaussianBlur` of `radius` as `CALayer.filters` takes it. A layer reads
/// the radius in points, the unit of CSS's `blur()`; Core Image blurs in
/// linear light, a look the page's blur does not quite have. None only if
/// Core Image has no such filter, which it has on every macOS the app runs
/// on: the panes then stay sharp.
fn gaussian(radius: f64) -> Option<Retained<NSArray>> {
    // SAFETY: a filter by its name; nil if there is none.
    let filter = unsafe { CIFilter::filterWithName(ns_string!("CIGaussianBlur")) }?;
    // SAFETY: its inputs to their defaults, then its radius, a number, by
    // Core Image's own key.
    unsafe {
        filter.setDefaults();
        filter.setValue_forKey(Some(&NSNumber::new_f64(radius)), kCIInputRadiusKey);
    }
    let filter: &AnyObject = &filter;
    Some(NSArray::from_slice(&[filter]))
}

/// No implicit animation on `layer` for any property the display changes:
/// a layer moves, shows and resizes in the frame its change is committed in.
/// Per layer, never for a whole transaction, which the page's and AppKit's
/// changes share.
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

/// `color` as Core Graphics takes it: sRGB, like the page's colours.
fn color(color: Rgba) -> objc2_core_foundation::CFRetained<CGColor> {
    let [r, g, b, a] = rgba(color).map(f64::from);
    CGColor::new_srgb(r, g, b, a)
}

fn cg(rect: Rect) -> CGRect {
    CGRect::new(
        CGPoint::new(rect.x, rect.y),
        CGSize::new(rect.width, rect.height),
    )
}
