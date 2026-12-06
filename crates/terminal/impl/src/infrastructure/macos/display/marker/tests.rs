use objc2::rc::{autoreleasepool, Retained, Weak};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_quartz_core::{CALayer, CATransaction};

use super::*;
use crate::domain::marker::MARKER;

/// A page and a canvas side by side under one root, as the webview's and the
/// host's layers are in a window; the page starts 28 points down.
struct Tree {
    _root: Retained<CALayer>,
    page: Retained<CALayer>,
    canvas: Retained<CALayer>,
}

fn tree() -> Tree {
    let root = layer(0.0, 0.0, 400.0, 300.0);
    let page = layer(0.0, 28.0, 400.0, 272.0);
    let canvas = layer(0.0, 0.0, 400.0, 300.0);
    root.addSublayer(&page);
    root.addSublayer(&canvas);
    Tree {
        _root: root,
        page,
        canvas,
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
fn the_deepest_marker_layer_carries_the_epoch() {
    let tree = tree();
    let content = layer(0.0, 0.0, 400.0, 272.0);
    tree.page.addSublayer(&content);
    chain(&content, 5);
    let seen = Marker::new(MARKER)
        .read(&tree.page, &tree.canvas, true)
        .seen;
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
    let seen = Marker::new(MARKER)
        .read(&tree.page, &tree.canvas, true)
        .seen;
    assert_eq!(seen.map(|seen| seen.k), Some(9));
}

#[test]
fn a_detached_marker_is_found_only_by_a_walk() {
    let tree = tree();
    let mut marker = Marker::new(MARKER);
    let old = chain(&tree.page, 5);
    assert_eq!(
        marker
            .read(&tree.page, &tree.canvas, true)
            .seen
            .map(|seen| seen.k),
        Some(5)
    );
    old.removeFromSuperlayer();
    chain(&tree.page, 7);
    assert_eq!(marker.read(&tree.page, &tree.canvas, false).seen, None);
    assert_eq!(
        marker
            .read(&tree.page, &tree.canvas, true)
            .seen
            .map(|seen| seen.k),
        Some(7)
    );
}

#[test]
fn the_marker_found_last_is_followed_without_a_walk() {
    let tree = tree();
    let mut marker = Marker::new(MARKER);
    let outer = chain(&tree.page, 5);
    marker.read(&tree.page, &tree.canvas, true);
    // SAFETY: the test owns the tree.
    let inner = unsafe { outer.sublayers() }
        .and_then(|layers| layers.firstObject())
        .expect("the inner layer");
    inner.setFrame(CGRect::new(CGPoint::new(18.0, 0.0), CGSize::new(3.0, 5.0)));
    assert_eq!(
        marker
            .read(&tree.page, &tree.canvas, false)
            .seen
            .map(|seen| seen.k),
        Some(6)
    );
}

#[test]
fn the_marker_of_the_page_life_before_is_not_read_in_a_new_one() {
    let tree = tree();
    let mut marker = Marker::new(MARKER);
    let old = chain(&tree.page, 40);
    marker.read(&tree.page, &tree.canvas, true);
    marker.retire();
    assert_eq!(
        marker.read(&tree.page, &tree.canvas, true).seen,
        None,
        "the old page's marker, still in the tree"
    );
    chain(&tree.page, 1);
    assert_eq!(
        marker
            .read(&tree.page, &tree.canvas, true)
            .seen
            .map(|seen| seen.k),
        Some(1),
        "the new page's, after the old one"
    );
    old.removeFromSuperlayer();
    assert_eq!(
        marker
            .read(&tree.page, &tree.canvas, false)
            .seen
            .map(|seen| seen.k),
        Some(1)
    );
}

#[test]
fn a_marker_left_behind_that_moves_again_is_read() {
    let tree = tree();
    let mut marker = Marker::new(MARKER);
    let outer = chain(&tree.page, 5);
    marker.read(&tree.page, &tree.canvas, true);
    marker.retire();
    assert_eq!(marker.read(&tree.page, &tree.canvas, true).seen, None);
    // SAFETY: the test owns the tree.
    let inner = unsafe { outer.sublayers() }
        .and_then(|layers| layers.firstObject())
        .expect("the inner layer");
    inner.setFrame(CGRect::new(CGPoint::new(3.0, 0.0), CGSize::new(3.0, 5.0)));
    assert_eq!(
        marker
            .read(&tree.page, &tree.canvas, true)
            .seen
            .map(|seen| seen.k),
        Some(1),
        "a page that kept its marker element runs its epochs on it"
    );
}

/// The deepest layer of the chain `outer` starts.
fn inner(outer: &CALayer) -> Retained<CALayer> {
    // SAFETY: the test owns the tree.
    unsafe { outer.sublayers() }
        .and_then(|layers| layers.firstObject())
        .expect("the inner layer")
}

#[test]
fn the_page_before_shows_while_its_marker_is_in_the_tree_and_is_let_go_after() {
    let tree = tree();
    let mut marker = Marker::new(MARKER);
    let (old, weak) = autoreleasepool(|_| {
        let old = chain(&tree.page, 40);
        marker.read(&tree.page, &tree.canvas, true);
        let weak = Weak::from_retained(&inner(&old));
        (old, weak)
    });
    marker.retire();
    let reading = autoreleasepool(|_| marker.read(&tree.page, &tree.canvas, true));
    assert_eq!(
        reading,
        Reading {
            seen: None,
            page_before: true
        }
    );

    old.removeFromSuperlayer();
    drop(old);
    // The transaction the removal is in lets the layer go when it commits.
    CATransaction::flush();
    let reading = autoreleasepool(|_| marker.read(&tree.page, &tree.canvas, true));
    assert!(!reading.page_before, "its tree is gone");
    assert!(
        weak.load().is_none(),
        "the old page's marker is not held after its tree went"
    );
}

#[test]
fn this_life_s_marker_found_lets_the_page_before_s_go() {
    let tree = tree();
    let mut marker = Marker::new(MARKER);
    chain(&tree.page, 40);
    marker.read(&tree.page, &tree.canvas, true);
    marker.retire();
    chain(&tree.page, 1);
    let reading = marker.read(&tree.page, &tree.canvas, true);
    assert_eq!(reading.seen.map(|seen| seen.k), Some(1));
    assert!(!reading.page_before, "this page's marker shows");
    assert!(marker.retired.is_none(), "the old marker is let go");
}
