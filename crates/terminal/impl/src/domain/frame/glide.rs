//! What a gliding Frame shows at a moment of its glide: its cut then.

use std::sync::Arc;
use std::time::Duration;

use super::build::thumb_top;
use super::{Frame, FrameBar, FrameCursor, FrameSpan, Thumb};
use crate::domain::scroll::offset_at;

/// What `latest` shows at `at`: itself, or — when it glides — its cut then.
/// A pane is only ever drawn what this gives.
pub fn shown_at(latest: &Arc<Frame>, at: Duration) -> Arc<Frame> {
    if latest.glide.is_some() {
        Arc::new(glide_at(latest, at))
    } else {
        Arc::clone(latest)
    }
}

/// What `frame` shows at `at`: a gliding Frame's cut — its view's rows from
/// where the glide stands then (where it stopped, past its stop), clamped to the rows the Frame holds, one
/// more when it stands a part of a row down, with the cursor and the
/// highlights moved along and those cut off dropped, and the thumb where
/// the view stands then — gliding no more; a Frame that does not glide is
/// itself.
pub fn glide_at(frame: &Frame, at: Duration) -> Frame {
    let Some(glide) = frame.glide else {
        return frame.clone();
    };
    let len = frame.rows.len();
    let rows = glide.rows.clamp(1, len.max(1)).min(len);
    let row_px = glide.row_px;
    // From its stop on, it stands where it stopped.
    let y = offset_at(&glide.segment, at.min(glide.stop));
    let y = if y.is_finite() { y.max(0.0) } else { 0.0 };
    // Past the last place the view can stand at, it stands there.
    let first = ((y / row_px).floor() as usize).min(len - rows);
    let offset = y - first as f64 * row_px;
    let end = if offset > 0.0 && first + rows < len {
        first + rows + 1
    } else {
        first + rows
    };
    let row = |row: u16| {
        let row = usize::from(row);
        (first..end)
            .contains(&row)
            .then(|| u16::try_from(row - first).unwrap_or(u16::MAX))
    };
    Frame {
        rows: frame.rows[first..end].to_vec(),
        offset_px: if end > first + rows {
            offset as f32
        } else {
            0.0
        },
        cursor: frame
            .cursor
            .and_then(|cursor| row(cursor.row).map(|row| FrameCursor { row, ..cursor })),
        highlights: frame
            .highlights
            .iter()
            .filter_map(|span| row(span.row).map(|row| FrameSpan { row, ..*span }))
            .collect(),
        background: frame.background,
        glide: None,
        bar: FrameBar {
            thumb: frame.bar.thumb.map(|thumb| Thumb {
                top: thumb_top(
                    (glide.extent.above + first) as f64,
                    glide.extent.held.saturating_sub(glide.rows),
                    thumb.height,
                ),
                ..thumb
            }),
            ..frame.bar
        },
        link: frame.link.clone(),
    }
}
