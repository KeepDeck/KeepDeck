//! The epoch marker: which layer in WebKit's tree it is, and the epoch it
//! shows. The page renders one small empty element at CSS (0,0) and moves it
//! right by its own width once per epoch, so where WebKit is about to put it
//! says which epoch the coming commit shows, and where the page's (0,0) is.
//! Rust owns its format; the page reads it from the attach door.

use objc2::rc::Retained;
use objc2::Message;
use objc2_core_foundation::CGRect;
use objc2_quartz_core::CALayer;

use super::place::{marker_origin, Point};

/// The marker the page renders: `width` × `height` CSS px, moved right by
/// `(epoch % period) × width`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub struct MarkerFormat {
    pub width: u32,
    pub height: u32,
    pub period: u32,
}

/// 3 × 5 px, which nothing else on the page is; 128 epochs span 384 px,
/// within the window's minimum width.
pub(super) const MARKER: MarkerFormat = MarkerFormat {
    width: 3,
    height: 5,
    period: 128,
};

/// What the marker shows the coming commit: the epoch, modulo the period,
/// and where CSS (0,0) is on the stage.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Seen {
    pub k: u32,
    pub origin: Point,
}

/// The marker, found once and then followed.
pub(super) struct Marker {
    format: MarkerFormat,
    /// The layer found last, and the epoch it showed.
    cached: Option<(Retained<CALayer>, u32)>,
    /// The page life before's marker, and the epoch it showed last. A new
    /// page's tree replaces the old one only at its first commit: until then
    /// the old marker is still in the tree and still reads, as the old page's
    /// last epoch, which the new life would take for one of its own.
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
    /// origin on `stage`. The layer found last, while it is still in the
    /// tree and still reads; otherwise, if `walk`, the first one in the
    /// whole tree that reads, the page life before's left behind passed over.
    pub fn read(&mut self, page: &CALayer, stage: &CALayer, walk: bool) -> Option<Seen> {
        let found = self
            .follow(page, stage)
            .or_else(|| walk.then(|| self.walk(page, stage)).flatten());
        let (layer, seen) = found?;
        self.cached = Some((layer, seen.k));
        Some(seen)
    }

    /// A new page life: the marker found so far is the old page's, and is
    /// not read again while it shows what it showed last.
    pub fn retire(&mut self) {
        if let Some(cached) = self.cached.take() {
            self.retired = Some(cached);
        }
    }

    /// The layer found last, while it is still in `page`'s tree and reads.
    fn follow(&mut self, page: &CALayer, stage: &CALayer) -> Option<(Retained<CALayer>, Seen)> {
        let (layer, _) = self.cached.take()?;
        if !attached(&layer, page) {
            return None;
        }
        let seen = self.seen(&layer, page, stage)?;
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
    fn seen(&self, layer: &CALayer, page: &CALayer, stage: &CALayer) -> Option<Seen> {
        let bounds = layer.bounds();
        if !self.fits(bounds) {
            return None;
        }
        let k = decode(
            layer.convertRect_toLayer(bounds, Some(page)).origin.x,
            self.format,
        )?;
        let on_stage = layer.convertRect_toLayer(bounds, Some(stage)).origin;
        Some(Seen {
            k,
            origin: marker_origin(
                Point {
                    x: on_stage.x,
                    y: on_stage.y,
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
    fn walk(&self, page: &CALayer, stage: &CALayer) -> Option<(Retained<CALayer>, Seen)> {
        let mut stack = vec![page.retain()];
        while let Some(layer) = stack.pop() {
            if self.fits(layer.bounds()) {
                let deepest = self.deepest(layer);
                let seen = self.seen(&deepest, page, stage);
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

/// The epoch, modulo the period, that an offset of `x` points shows: a whole
/// number of marker widths, within half a point.
pub(super) fn decode(x: f64, format: MarkerFormat) -> Option<u32> {
    let width = f64::from(format.width);
    let k = (x / width).round();
    let whole = (x - k * width).abs() <= 0.5;
    (whole && k >= 0.0 && k < f64::from(format.period)).then_some(k as u32)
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
