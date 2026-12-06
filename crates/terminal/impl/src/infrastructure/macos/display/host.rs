//! The host: a layer-hosting view directly below the webview, as big as the
//! webview's parent, and on it one container layer and one CAMetalLayer per
//! shown pane. The main thread owns every layer here and changes only their
//! properties — frames, visibility, a blur filter; what a metal layer shows
//! is drawn through its surface.

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{sel, MainThreadMarker};
use objc2_app_kit::{NSAutoresizingMaskOptions, NSView, NSWindowOrderingMode};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_graphics::CGColor;
use objc2_core_image::{kCIInputRadiusKey, CIFilter};
use objc2_foundation::{
    ns_string, NSArray, NSDictionary, NSNull, NSNumber, NSObjectNSKeyValueCoding, NSObjectProtocol,
    NSString,
};
use objc2_quartz_core::{
    kCAGravityBottomLeft, kCAOnOrderIn, kCAOnOrderOut, CAAction, CAAutoresizingMask, CALayer,
    CALayerContentsGravity, CAMetalLayer,
};

use super::{Opaque, Transparency};
use crate::domain::place::{PaneRects, Point, Rect};
use crate::domain::theme::Rgba;
use crate::infrastructure::paint::rgba;

/// Where a drawable sits in a metal layer larger or smaller than it: at the
/// visual top-left, cropped or left uncovered there, never scaled. CALayer.h:
/// "'bottom' always means Minimum Y and 'top' always means Maximum Y"; the
/// canvas is geometry-flipped, so its descendants' minimum Y is the visual top,
/// and bottom-left is the visual top-left. (Top-left would pin the drawable to
/// the visual bottom and shift every pane down by the part of a cell its hole
/// has beyond the grid.)
fn gravity() -> &'static CALayerContentsGravity {
    // SAFETY: a QuartzCore constant, set before any code runs.
    unsafe { kCAGravityBottomLeft }
}

/// The view below the webview and the canvas on it: a geometry-flipped layer
/// as big as the view, so y runs down from the top as CSS's does and every
/// pane stays put at the top while the window grows.
pub(super) struct Host {
    view: Retained<NSView>,
    canvas: Retained<CALayer>,
}

/// A pane's layers: the container clips and blurs; the metal layer is the
/// hole and shows the pane's drawables over its background.
pub(super) struct PaneLayers {
    container: Retained<CALayer>,
    pub metal: Retained<CAMetalLayer>,
    /// The colour the metal layer shows where no drawable covers it.
    background: Rgba,
    /// The metal layer's backing scale.
    scale: f64,
    /// The radius of the container's blur filter, if it has one.
    blur: Option<f64>,
}

impl Host {
    /// A layer-hosting view directly below `webview` in `parent`, as big as
    /// `parent` and following its size. It says it uses Core Image filters,
    /// which the panes' blur is.
    pub fn below(mtm: MainThreadMarker, webview: &NSView, parent: &NSView) -> Host {
        let view = NSView::initWithFrame(mtm.alloc(), parent.bounds());
        let root = CALayer::new();
        view.setLayer(Some(&root));
        view.setWantsLayer(true);
        view.setLayerUsesCoreImageFilters(true);
        view.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        let canvas = CALayer::new();
        still(&canvas);
        canvas.setGeometryFlipped(true);
        canvas.setFrame(view.bounds());
        canvas.setAutoresizingMask(
            CAAutoresizingMask::LayerWidthSizable | CAAutoresizingMask::LayerHeightSizable,
        );
        root.addSublayer(&canvas);
        parent.addSubview_positioned_relativeTo(&view, NSWindowOrderingMode::Below, Some(webview));
        Host { view, canvas }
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
    /// `scale`, showing `background` wherever no drawable covers it.
    pub fn new_pane(&self, background: Rgba, scale: f64) -> PaneLayers {
        let container = CALayer::new();
        still(&container);
        container.setHidden(true);
        container.setMasksToBounds(true);
        let metal = CAMetalLayer::new();
        still(&metal);
        metal.setContentsGravity(gravity());
        metal.setContentsScale(scale);
        metal.setBackgroundColor(Some(&color(background)));
        container.addSublayer(&metal);
        self.canvas.addSublayer(&container);
        PaneLayers {
            container,
            metal,
            background,
            scale,
            blur: None,
        }
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.view.removeFromSuperview();
    }
}

impl PaneLayers {
    /// Shown at `rects`, blurred by `blur` — the filter set only when the
    /// radius changes.
    pub fn place(&mut self, rects: PaneRects, blur: Option<f64>) {
        self.container.setFrame(cg(rects.container));
        self.metal.setFrame(cg(rects.metal));
        if blur != self.blur {
            self.blur = blur;
            let filters = blur.and_then(self::blur);
            // SAFETY: an array of Core Image filters, as `filters` takes.
            unsafe { self.container.setFilters(filters.as_deref()) };
        }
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

/// Make the page transparent where it draws nothing, as wry does: the
/// webview's `drawsBackground` turned off. Only a webview that has the key is
/// asked — setting a key a class does not have raises, and an Objective-C
/// exception through Rust aborts.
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
/// on: the pane then stays sharp.
fn blur(radius: f64) -> Option<Retained<NSArray>> {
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
    let keys: [&NSString; 12] = [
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
        order_in,
        order_out,
    ];
    let actions = NSDictionary::from_slices(&keys, &[none; 12]);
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
