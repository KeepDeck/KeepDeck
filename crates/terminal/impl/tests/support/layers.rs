//! The display's canvas, read through the public view and layer tree.

use objc2::rc::Retained;
use objc2_app_kit::NSView;
use objc2_foundation::{ns_string, NSNumber, NSObject, NSObjectNSKeyValueCoding};
use objc2_quartz_core::CALayer;

/// The host view: the sibling directly below `webview`.
pub fn host(webview: &NSView) -> Option<Retained<NSView>> {
    sibling(webview, -1)
}

/// The ghost's host view: the sibling directly above `webview`.
pub fn above(webview: &NSView) -> Option<Retained<NSView>> {
    sibling(webview, 1)
}

/// The sibling `by` places from `webview` among its parent's subviews,
/// back to front.
fn sibling(webview: &NSView, by: isize) -> Option<Retained<NSView>> {
    // SAFETY: read on the main thread.
    let parent = unsafe { webview.superview() }?;
    let siblings = parent.subviews();
    let index = siblings.iter().position(|view| &*view == webview)?;
    siblings.iter().nth(index.checked_add_signed(by)?)
}

/// A host view's canvas: its root layer's first sublayer.
pub fn canvas(host: &NSView) -> Option<Retained<CALayer>> {
    // SAFETY: read on the main thread.
    unsafe { host.layer()?.sublayers() }?.firstObject()
}

/// The containers on a host view's canvas.
fn on_canvas(host: Option<Retained<NSView>>) -> Vec<Retained<CALayer>> {
    let Some(canvas) = host.and_then(|host| canvas(&host)) else {
        return Vec::new();
    };
    // SAFETY: read on the main thread.
    unsafe { canvas.sublayers() }.map_or_else(Vec::new, |layers| layers.to_vec())
}

/// The containers below the page, where the holes show.
pub fn containers(webview: &NSView) -> Vec<Retained<CALayer>> {
    on_canvas(host(webview))
}

/// The containers above the page, where the ghost shows.
pub fn ghosts(webview: &NSView) -> Vec<Retained<CALayer>> {
    on_canvas(above(webview))
}

/// The radius of each blur filter on a container, in order: none without a
/// filter.
pub fn blurs(container: &CALayer) -> Vec<f64> {
    let filters = container
        .filters()
        .map_or_else(Vec::new, |filters| filters.to_vec());
    filters
        .into_iter()
        .map(|filter| {
            let filter = filter.downcast::<NSObject>().expect("a filter object");
            filter
                .valueForKey(ns_string!("inputRadius"))
                .and_then(|radius| radius.downcast::<NSNumber>().ok())
                .map_or(f64::NAN, |radius| radius.as_f64())
        })
        .collect()
}

/// The visible containers.
pub fn visible(webview: &NSView) -> Vec<Retained<CALayer>> {
    containers(webview)
        .into_iter()
        .filter(|container| !container.isHidden())
        .collect()
}
