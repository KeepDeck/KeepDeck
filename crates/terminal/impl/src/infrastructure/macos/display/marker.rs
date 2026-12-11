//! The epoch marker in WebKit's layer tree: which layer it is, and the epoch
//! it shows (the format and its decoding are the domain's,
//! [`crate::domain::marker`]).

use objc2::rc::Retained;
use objc2::Message;
use objc2_core_foundation::CGRect;
use objc2_quartz_core::CALayer;

use crate::domain::marker::{decode, MarkerFormat};
use crate::domain::place::{marker_origin, Point};

/// What the marker shows the coming commit: the epoch, modulo the period,
/// and where CSS (0,0) is on the canvas.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Seen {
    pub k: u32,
    pub origin: Point,
}

/// What a look at WebKit's tree found: this page life's marker, and whether
/// the page life before's is still there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Reading {
    pub seen: Option<Seen>,
    /// The page before still shows: its marker is still in the tree.
    pub page_before: bool,
}

/// The marker, found once and then followed.
pub(super) struct Marker {
    format: MarkerFormat,
    /// The layer found last, and the epoch it showed.
    cached: Option<(Retained<CALayer>, u32)>,
    /// The page life before's marker, and the epoch it showed last. A new
    /// page's tree replaces the old one only at its first commit: until then
    /// the old marker is still in the tree and still reads, as the old page's
    /// last epoch, which the new life would take for one of its own. Held
    /// only until it leaves the tree or this life's marker is found.
    retired: Option<(Retained<CALayer>, u32)>,
}

impl Marker {
    pub fn new(format: MarkerFormat) -> Marker {
        Marker {
            format,
            cached: None,
            retired: None,
        }
    }

    /// The marker in `page`'s tree as the coming commit shows it, with the
    /// origin on `canvas`. The layer found last, while it is still in the
    /// tree and still reads; otherwise, if `walk`, the first one in the
    /// whole tree that reads, the page life before's left behind passed over.
    /// And whether the page life before's marker is still in the tree.
    pub fn read(&mut self, page: &CALayer, canvas: &CALayer, walk: bool) -> Reading {
        let found = self
            .follow(page, canvas)
            .or_else(|| walk.then(|| self.walk(page, canvas)).flatten());
        let seen = found.map(|(layer, seen)| {
            self.cached = Some((layer, seen.k));
            seen
        });
        let page_before = seen.is_none()
            && self
                .retired
                .as_ref()
                .is_some_and(|(old, _)| attached(old, page));
        if !page_before {
            self.retired = None;
        }
        Reading { seen, page_before }
    }

    /// A new page life: the marker found so far is the old page's, and is
    /// not read again while it shows what it showed last.
    pub fn retire(&mut self) {
        if let Some(cached) = self.cached.take() {
            self.retired = Some(cached);
        }
    }

    /// The layer found last, while it is still in `page`'s tree and reads.
    fn follow(&mut self, page: &CALayer, canvas: &CALayer) -> Option<(Retained<CALayer>, Seen)> {
        let (layer, _) = self.cached.take()?;
        if !attached(&layer, page) {
            return None;
        }
        let seen = self.seen(&layer, page, canvas)?;
        Some((layer, seen))
    }

    /// Whether `layer`, showing `k`, is the page life before's marker as it
    /// was left.
    fn left_behind(&self, layer: &CALayer, k: u32) -> bool {
        self.retired
            .as_ref()
            .is_some_and(|(old, shown)| std::ptr::eq(&**old, layer) && *shown == k)
    }

    /// What `layer` shows, if it is the marker's size and its offset in the
    /// page reads as an epoch.
    fn seen(&self, layer: &CALayer, page: &CALayer, canvas: &CALayer) -> Option<Seen> {
        let bounds = layer.bounds();
        if !self.fits(bounds) {
            return None;
        }
        let k = decode(
            layer.convertRect_toLayer(bounds, Some(page)).origin.x,
            self.format,
        )?;
        let on_canvas = layer.convertRect_toLayer(bounds, Some(canvas)).origin;
        Some(Seen {
            k,
            origin: marker_origin(
                Point {
                    x: on_canvas.x,
                    y: on_canvas.y,
                },
                k,
                self.format,
            ),
        })
    }

    /// Pre-order over `page`'s tree: the first layer of the marker's size
    /// starts a chain of them, and the marker is the chain's deepest layer —
    /// WebKit gives a composited element two layers of its size, and the
    /// deepest one's place includes every offset above it. A chain that does
    /// not read, or is the page life before's left behind, is passed over.
    fn walk(&self, page: &CALayer, canvas: &CALayer) -> Option<(Retained<CALayer>, Seen)> {
        let mut stack = vec![page.retain()];
        while let Some(layer) = stack.pop() {
            if self.fits(layer.bounds()) {
                let deepest = self.deepest(layer);
                let seen = self.seen(&deepest, page, canvas);
                if let Some(seen) = seen.filter(|seen| !self.left_behind(&deepest, seen.k)) {
                    return Some((deepest, seen));
                }
                continue;
            }
            // SAFETY: read on the main thread, where the tree changes.
            if let Some(sublayers) = unsafe { layer.sublayers() } {
                let start = stack.len();
                stack.extend(sublayers.iter());
                // The first sublayer on top: it is walked first.
                stack[start..].reverse();
            }
        }
        None
    }

    /// The deepest layer of the marker's size in the chain `top` starts.
    fn deepest(&self, top: Retained<CALayer>) -> Retained<CALayer> {
        let mut layer = top;
        loop {
            // SAFETY: read on the main thread, where the tree changes.
            let next = unsafe { layer.sublayers() }
                .and_then(|sublayers| sublayers.iter().find(|sub| self.fits(sub.bounds())));
            match next {
                Some(next) => layer = next,
                None => return layer,
            }
        }
    }

    fn fits(&self, bounds: CGRect) -> bool {
        bounds.size.width == f64::from(self.format.width)
            && bounds.size.height == f64::from(self.format.height)
    }
}

/// Whether `layer` is still in `page`'s tree.
fn attached(layer: &CALayer, page: &CALayer) -> bool {
    let mut above = layer.superlayer();
    while let Some(layer) = above {
        if std::ptr::eq(&*layer, page) {
            return true;
        }
        above = layer.superlayer();
    }
    false
}

#[cfg(test)]
mod tests;
