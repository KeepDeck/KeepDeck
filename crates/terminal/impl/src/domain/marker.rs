//! The epoch marker, as the page renders it: one small empty element at CSS
//! (0,0), moved right by its own width once per epoch, so where WebKit is
//! about to put it says which epoch the coming commit shows, and where the
//! page's (0,0) is. Rust owns its format; the page reads it from the attach
//! door.

use ts_rs::TS;

/// The marker the page renders: `width` × `height` CSS px, moved right by
/// `(epoch % period) × width`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, TS)]
#[ts(export, export_to = "terminal/")]
pub struct MarkerFormat {
    pub width: u32,
    pub height: u32,
    pub period: u32,
}

/// 3 × 5 px, which nothing else on the page is; 128 epochs span 384 px,
/// within the window's minimum width.
pub const MARKER: MarkerFormat = MarkerFormat {
    width: 3,
    height: 5,
    period: 128,
};

/// The epoch, modulo the period, that an offset of `x` points shows: a whole
/// number of marker widths, within half a point.
pub fn decode(x: f64, format: MarkerFormat) -> Option<u32> {
    let width = f64::from(format.width);
    let k = (x / width).round();
    let whole = (x - k * width).abs() <= 0.5;
    (whole && k >= 0.0 && k < f64::from(format.period)).then_some(k as u32)
}

#[cfg(test)]
mod tests;
