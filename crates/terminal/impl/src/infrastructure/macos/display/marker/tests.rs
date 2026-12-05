use objc2::rc::Retained;
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_quartz_core::CALayer;

use super::*;

/// A page and a stage side by side under one root, as the webview's and the
/// host's layers are in a window; the page starts 28 points down.
struct Tree {
    _root: Retained<CALayer>,
    page: Retained<CALayer>,
    stage: Retained<CALayer>,
}

fn tree() -> Tree {
    let root = layer(0.0, 0.0, 400.0, 300.0);
    let page = layer(0.0, 28.0, 400.0, 272.0);
    let stage = layer(0.0, 0.0, 400.0, 300.0);
    root.addSublayer(&page);
    root.addSublayer(&stage);
    Tree {
        _root: root,
        page,
        stage,
    }
}

fn layer(x: f64, y: f64, width: f64, height: f64) -> Retained<CALayer> {
    let layer = CALayer::new();
    layer.setFrame(CGRect::new(CGPoint::new(x, y), CGSize::new(width, height)));
    layer
}

/// WebKit's two layers of a composited marker showing `k`, the inner one
/// carrying the translation: added to `parent`; the outer one returned.
fn chain(parent: &CALayer, k: u32) -> Retained<CALayer> {
    let outer = layer(0.0, 0.0, 3.0, 5.0);
    let inner = layer(f64::from(k * MARKER.width), 0.0, 3.0, 5.0);
    outer.addSublayer(&inner);
    parent.addSublayer(&outer);
    outer
}

#[test]
fn decode_reads_the_epoch_from_the_offset() {
    assert_eq!(decode(15.0, MARKER), Some(5));
    assert_eq!(decode(15.4, MARKER), Some(5));
    assert_eq!(decode(16.6, MARKER), None);
    assert_eq!(decode(381.0, MARKER), Some(127));
    assert_eq!(decode(384.0, MARKER), None, "k == period");
    assert_eq!(decode(-3.0, MARKER), None);
}

#[test]
fn the_deepest_marker_layer_carries_the_epoch() {
    let tree = tree();
    let content = layer(0.0, 0.0, 400.0, 272.0);
    tree.page.addSublayer(&content);
    chain(&content, 5);
    let seen = Marker::new(MARKER).read(&tree.page, &tree.stage, true);
    assert_eq!(
        seen,
        Some(Seen {
            k: 5,
            origin: Point { x: 0.0, y: 28.0 }
        })
    );
}

#[test]
fn a_layer_of_the_marker_s_size_that_does_not_decode_is_passed_over() {
    let tree = tree();
    let stray = layer(1.4, 100.0, 3.0, 5.0);
    tree.page.addSublayer(&stray);
    chain(&tree.page, 9);
    let seen = Marker::new(MARKER).read(&tree.page, &tree.stage, true);
    assert_eq!(seen.map(|seen| seen.k), Some(9));
}

#[test]
fn a_detached_marker_is_found_only_by_a_walk() {
    let tree = tree();
    let mut marker = Marker::new(MARKER);
    let old = chain(&tree.page, 5);
    assert_eq!(
        marker
            .read(&tree.page, &tree.stage, true)
            .map(|seen| seen.k),
        Some(5)
    );
    old.removeFromSuperlayer();
    chain(&tree.page, 7);
    assert_eq!(marker.read(&tree.page, &tree.stage, false), None);
    assert_eq!(
        marker
            .read(&tree.page, &tree.stage, true)
            .map(|seen| seen.k),
        Some(7)
    );
}

#[test]
fn the_marker_found_last_is_followed_without_a_walk() {
    let tree = tree();
    let mut marker = Marker::new(MARKER);
    let outer = chain(&tree.page, 5);
    marker.read(&tree.page, &tree.stage, true);
    // SAFETY: the test owns the tree.
    let inner = unsafe { outer.sublayers() }
        .and_then(|layers| layers.firstObject())
        .expect("the inner layer");
    inner.setFrame(CGRect::new(CGPoint::new(18.0, 0.0), CGSize::new(3.0, 5.0)));
    assert_eq!(
        marker
            .read(&tree.page, &tree.stage, false)
            .map(|seen| seen.k),
        Some(6)
    );
}
