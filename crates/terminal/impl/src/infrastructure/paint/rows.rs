//! The row cache: the instances of the rows a pane drew last, so that a row
//! that did not change is drawn again from them instead of being made anew.
//! A row's instances are made from its own top and moved to its place when
//! the pane's are assembled, so a row draws the same at any index — a row
//! that scrolled up is kept too.
//!
//! A row is drawn again from the cache when the Frame drawn last has its id
//! with equal cells, that row left no glyph out, and every glyph it draws is
//! still in the atlas — each then used on this tick, so the atlas keeps the
//! glyphs a kept row draws as it keeps those drawn anew. The id only says
//! which old row to compare: equal cells are what make a row the same, so an
//! id that names other content draws no wrong pixels. What else a row's
//! instances depend on is the stamp they were made at — the cell, the Frame's
//! background (a cell of it draws no rect) and the atlas's generation (a
//! layer's pixels cleared moves it) — and a different stamp clears the cache.

use std::sync::Arc;

use cosmic_text::CacheKey;
use keepdeck_vt::RowId;

use super::atlas::GlyphAtlas;
use super::instances::{GlyphInstance, RectInstance};
use super::pane::CellLayout;
use crate::domain::frame::{Frame, FrameRow};
use crate::domain::theme::Rgba;

/// The instances of the rows a pane drew last, to draw again the rows that
/// did not change.
#[derive(Default)]
pub(super) struct RowCache {
    /// What every kept row was made at.
    made: Option<Made>,
    /// The Frame the pane drew last, and whether that draw left no glyph out.
    frame: Option<Arc<Frame>>,
    whole: bool,
    /// `frame`'s rows' instances, by index in `frame.rows`.
    rows: Vec<RowInstances>,
}

/// The rows of the Frame a pane drew last, taken from its cache while it
/// draws a new Frame: each new row is looked for among them.
pub(super) struct Last {
    frame: Option<Arc<Frame>>,
    rows: Vec<RowInstances>,
}

/// What a row's instances depend on besides its cells.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Made {
    pub cell: CellLayout,
    pub background: Rgba,
    /// The atlas's generation.
    pub atlas: u64,
}

/// One row's instances, positioned from the row's own top (y = 0).
#[derive(Default)]
pub(super) struct RowInstances {
    /// The cells' backgrounds and lines.
    pub rects: Vec<RectInstance>,
    /// The characters drawn as rectangles rather than glyphs (block
    /// elements): drawn as glyphs are, over what is laid under them.
    pub glyph_rects: Vec<RectInstance>,
    pub glyphs: Vec<GlyphInstance>,
    /// The glyphs the row draws: used again on every reuse, so the atlas
    /// keeps them.
    pub keys: Vec<CacheKey>,
    /// `keys` holds each glyph once. A row is made with a key per glyph it
    /// draws and they are made unique at its first reuse, so a row made anew
    /// on every tick never sorts them.
    unique: bool,
    /// No glyph was left out: only a complete row is drawn again.
    pub complete: bool,
}

impl RowInstances {
    /// Empty and complete, its lists' room kept: ready to be made anew.
    fn clear(&mut self) {
        self.rects.clear();
        self.glyph_rects.clear();
        self.glyphs.clear();
        self.keys.clear();
        self.unique = false;
        self.complete = true;
    }

    /// The glyphs the row draws, each once.
    fn unique_keys(&mut self) -> &[CacheKey] {
        if !self.unique {
            self.keys.sort_unstable();
            self.keys.dedup();
            self.unique = true;
        }
        &self.keys
    }
}

impl RowCache {
    /// The Frame drawn last, if that draw was whole and made at `cell`.
    pub(super) fn shows(&self, cell: &CellLayout) -> Option<&Arc<Frame>> {
        self.frame
            .as_ref()
            .filter(|_| self.whole && self.made.is_some_and(|made| made.cell == *cell))
    }

    /// The rows drawn last, taken to draw a new Frame made at `made`: none
    /// when the last ones were made at another stamp.
    pub(super) fn take(&mut self, made: Made) -> Last {
        if self.made != Some(made) {
            self.made = Some(made);
            self.frame = None;
            self.rows.clear();
        }
        Last {
            frame: self.frame.take(),
            rows: std::mem::take(&mut self.rows),
        }
    }

    /// `rows`, `frame`'s in order, kept as the rows of the Frame drawn last.
    pub(super) fn keep(&mut self, frame: &Arc<Frame>, rows: Vec<RowInstances>) -> &[RowInstances] {
        self.whole = rows.iter().all(|row| row.complete);
        self.frame = Some(Arc::clone(frame));
        self.rows = rows;
        &self.rows
    }
}

impl Last {
    /// `row`'s instances drawn last — its glyphs used on this tick in
    /// `atlas` — when the Frame drawn last has its row with equal cells, that
    /// row left no glyph out and each of its glyphs is still in `atlas`.
    /// Otherwise empty lists to make it anew into: the old row's of its id,
    /// when there is one, for their room.
    pub(super) fn reuse(
        &mut self,
        row: &FrameRow,
        atlas: &mut GlyphAtlas,
    ) -> Result<RowInstances, RowInstances> {
        let at = self.frame.as_deref().and_then(|old| index_of(old, row.id));
        let mut instances = at
            .and_then(|at| self.rows.get_mut(at))
            .map(std::mem::take)
            .unwrap_or_default();
        let unchanged = at
            .zip(self.frame.as_deref())
            .is_some_and(|(at, old)| old.rows[at].cells == row.cells);
        if unchanged && instances.complete && atlas.touch(instances.unique_keys()) {
            Ok(instances)
        } else {
            instances.clear();
            Err(instances)
        }
    }
}

/// Where row `id` is among `old`'s rows, which rise by id.
fn index_of(old: &Frame, id: RowId) -> Option<usize> {
    old.rows
        .binary_search_by_key(&id, |old_row| old_row.id)
        .ok()
}

#[cfg(all(test, target_os = "macos"))]
mod tests;
