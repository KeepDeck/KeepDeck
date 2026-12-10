//! Rewritten from ClaudeWrapper term_gpu panel_render.rs `populate_panel` at
//! b44ab96d (Apache-2.0): it reads a [`Frame`] — every colour resolved, the
//! block cursor's cells already coloured, the highlights already split per row
//! — where term_gpu read term_core's grid through a palette and colour
//! constants; it lays cells out in the pane's physical pixels; both glyph
//! paths set glyphs on the cell's baseline; highlights — but a tint the
//! Frame lays under the glyphs — and bar cursors are drawn over the text.
//!
//! The instances one pane draws for one Frame, in drawing order: the rects
//! under the text (cell backgrounds and decorations, the highlights laid
//! under the glyphs, then the block elements, drawn as rects but laid as
//! glyphs are), the glyphs, the rects over the text (the other highlights, a
//! bar cursor). Each row's rects under the text and glyphs are made from the
//! row's own top — or kept from the last draw (`rows`) — and moved down to
//! the row's place.

use std::f32::consts::TAU;
use std::sync::Arc;

use cosmic_text::{CacheKey, CacheKeyFlags, FontSystem, Style, SwashCache, Weight};

use super::atlas::{AtlasFull, GlyphAtlas};
use super::block::{block_rects, mono_symbol_substitute};
use super::instances::{GlyphInstance, RectInstance};
use super::pane::CellLayout;
use super::rows::{Made, RowCache, RowInstances};
use super::text::{rasterize_glyph, TextShapeCache};
use crate::domain::frame::{
    CellText, CursorShape, Frame, FrameCell, FrameRow, FrameSpan, SpanLook, UnderlineStyle,
};
use crate::domain::theme::Rgba;

/// Where a single underline lies on the cell, as a fraction of its height:
/// the dotted and dashed ones lie on its line too, the curly one hangs from
/// it.
const UNDERLINE: f32 = 0.78;
/// Where the two lines of a double underline lie.
const DOUBLE_UNDERLINE: [f32; 2] = [0.72, 0.84];
/// Where a strike-through lies.
const STRIKE: f32 = 0.42;
/// A dashed underline's dash and the gap after it, as fractions of the
/// cell's width (xterm's); what is left of the cell is the next dash's start.
const DASH: f32 = 0.6;
const DASH_GAP: f32 = 0.3;

/// What one pane draws for one Frame. Kept with the pane, so its lists are
/// not allocated anew for every frame.
#[derive(Default)]
pub(super) struct Drawn {
    /// The rects under the text, then those over it.
    pub rects: Vec<RectInstance>,
    /// How many of `rects` are drawn under the text.
    pub under: usize,
    pub glyphs: Vec<GlyphInstance>,
}

/// What sets a cell's text as glyphs: the face's shaping, and what rasterises
/// a shaped glyph into the atlas.
pub(super) struct Typesetter<'a> {
    pub shapes: &'a mut TextShapeCache,
    pub raster: Raster<'a>,
}

/// What turns a shaped glyph into its place in the atlas.
pub(super) struct Raster<'a> {
    pub fonts: &'a mut FontSystem,
    pub swash: &'a mut SwashCache,
    pub atlas: &'a mut GlyphAtlas,
}

/// Fill `drawn` with what `frame` shows, in cells laid out as `cell`: the
/// rows `rows` kept from the last draw that did not change, every other row
/// made anew; `rows` keeps this Frame's for the next draw.
pub(super) fn populate(
    frame: &Arc<Frame>,
    cell: &CellLayout,
    typesetter: &mut Typesetter<'_>,
    rows: &mut RowCache,
    drawn: &mut Drawn,
) {
    let made = Made {
        cell: *cell,
        background: frame.background,
        atlas: typesetter.raster.atlas.generation(),
    };
    let mut last = rows.take(made);
    let mut made_rows = Vec::with_capacity(frame.rows.len());
    for row in &frame.rows {
        let instances = match last.reuse(row, typesetter.raster.atlas) {
            Ok(kept) => kept,
            Err(mut anew) => {
                make_row(row, frame.background, cell, typesetter, &mut anew);
                anew
            }
        };
        made_rows.push(instances);
    }
    let rows = rows.keep(frame, made_rows);
    let (_, h) = cell.size_px();
    drawn.rects.clear();
    drawn.glyphs.clear();
    for (index, row) in rows.iter().enumerate() {
        let down = index as f32 * h;
        drawn.rects.extend(moved_down(&row.rects, down));
        drawn
            .glyphs
            .extend(row.glyphs.iter().map(|glyph| GlyphInstance {
                pos: [glyph.pos[0], glyph.pos[1] + down],
                ..*glyph
            }));
    }
    let under_glyphs = frame.highlights.iter().filter(|span| under(span.look));
    drawn
        .rects
        .extend(under_glyphs.map(|span| span_rect(span, cell)));
    for (index, row) in rows.iter().enumerate() {
        drawn
            .rects
            .extend(moved_down(&row.glyph_rects, index as f32 * h));
    }
    drawn.under = drawn.rects.len();
    over(frame, cell, &mut drawn.rects);
}

/// `rects`, made from a row's top, moved `down` to the row's place.
fn moved_down(rects: &[RectInstance], down: f32) -> impl Iterator<Item = RectInstance> + '_ {
    rects.iter().map(move |rect| RectInstance {
        pos: [rect.pos[0], rect.pos[1] + down],
        ..*rect
    })
}

/// The instances of `row`, from its top, into `out`: its cells' backgrounds
/// and lines, the characters it draws as rects, and its glyphs. A cell of
/// `background` draws no background.
fn make_row(
    row: &FrameRow,
    background: Rgba,
    cell: &CellLayout,
    typesetter: &mut Typesetter<'_>,
    out: &mut RowInstances,
) {
    let (w, h) = cell.size_px();
    // A row's lists are made empty: room for a glyph per inked cell at once,
    // not grown a glyph at a time.
    let inked = row
        .cells
        .iter()
        .filter(|cell| !matches!(cell.text, CellText::Blank))
        .count();
    out.glyphs.reserve(inked);
    out.keys.reserve(inked);
    for (col, frame_cell) in row.cells.iter().enumerate() {
        let x = col as f32 * w;
        let fg = rgba(frame_cell.fg);
        if frame_cell.bg != background {
            out.rects.push(RectInstance {
                pos: [x, 0.0],
                size: [w, h],
                color: rgba(frame_cell.bg),
            });
        }
        match &frame_cell.text {
            CellText::Blank => {}
            CellText::Char(ch) if block_rects(*ch, x, 0.0, w, h, fg, &mut out.glyph_rects) => {}
            text => {
                let pen = Pen {
                    x,
                    baseline: cell.baseline,
                    font_size: cell.text.size,
                    scale: cell.scale,
                    weight: if frame_cell.style.bold {
                        Weight::BOLD
                    } else {
                        Weight::NORMAL
                    },
                    style: if frame_cell.style.italic {
                        Style::Italic
                    } else {
                        Style::Normal
                    },
                    color: fg,
                };
                typesetter.set(text, &pen, out);
            }
        }
        decorations(frame_cell, [x, 0.0], cell, &mut out.rects);
    }
}

/// A colour as the shaders and Core Graphics take it: straight alpha, each
/// channel in 0..=1.
pub(crate) fn rgba(color: Rgba) -> [f32; 4] {
    [color.r, color.g, color.b, color.a].map(|channel| f32::from(channel) / 255.0)
}

/// Where and how one cell's text is set: the pen on the cell's baseline,
/// physical px, the font size (CSS px) and scale, the face and the colour.
struct Pen {
    x: f32,
    baseline: f32,
    font_size: f32,
    scale: f32,
    weight: Weight,
    style: Style,
    color: [f32; 4],
}

impl Typesetter<'_> {
    /// The glyphs of a cell's text. A character goes through the face's own
    /// glyph when it has one, else it is shaped, which falls back to another
    /// face; a cluster is shaped.
    fn set(&mut self, text: &CellText, pen: &Pen, out: &mut RowInstances) {
        match text {
            CellText::Blank => {}
            CellText::Char(ch) => {
                // Substitute symbols the mono font lacks (else they fall to
                // the colour-emoji font and render as a boxed bitmap); only
                // the glyph lookup is remapped.
                let ch = mono_symbol_substitute(*ch);
                if !self.char(ch, pen, out) {
                    self.cluster(ch.encode_utf8(&mut [0; 4]), pen, out);
                }
            }
            CellText::Cluster(text) => self.cluster(text, pen, out),
        }
    }

    /// `ch` through the face's cmap, without shaping; `false` when the face
    /// has no glyph for it.
    fn char(&mut self, ch: char, pen: &Pen, out: &mut RowInstances) -> bool {
        let Some(glyph) = self
            .shapes
            .shape_char(self.raster.fonts, ch, pen.weight, pen.style)
        else {
            return false;
        };
        let (key, x, y) = CacheKey::new(
            glyph.font_id,
            glyph.glyph_id,
            pen.font_size * pen.scale,
            (pen.x, pen.baseline),
            CacheKeyFlags::empty(),
        );
        self.raster.place(key, x, y, pen.color, out);
        true
    }

    /// `text` shaped, its glyphs set from the pen on the baseline.
    fn cluster(&mut self, text: &str, pen: &Pen, out: &mut RowInstances) {
        let shaped = self.shapes.shape(
            self.raster.fonts,
            text,
            pen.font_size,
            pen.scale,
            pen.weight,
            pen.style,
        );
        for glyph in &shaped.glyphs {
            let physical = glyph.physical((pen.x, pen.baseline), 1.0);
            self.raster
                .place(physical.cache_key, physical.x, physical.y, pen.color, out);
        }
    }
}

impl Raster<'_> {
    /// The glyph `key` with its pen at `x, y`, from the atlas — rasterised
    /// into it on a miss — and its key. A glyph with no pixels draws nothing;
    /// one with no room left in the atlas is missing, and `out` is not
    /// complete.
    fn place(&mut self, key: CacheKey, x: i32, y: i32, color: [f32; 4], out: &mut RowInstances) {
        let Raster {
            fonts,
            swash,
            atlas,
        } = self;
        match atlas.get_or_insert(key, || rasterize_glyph(fonts, swash, key)) {
            Ok(Some(placed)) => {
                out.glyphs.push(GlyphInstance {
                    pos: [x as f32 + placed.offset_x, y as f32 - placed.offset_y],
                    size: [placed.width, placed.height],
                    uv_min: placed.uv_min,
                    uv_max: placed.uv_max,
                    color,
                    layer: placed.layer,
                });
                out.keys.push(key);
            }
            Ok(None) => {}
            Err(AtlasFull) => out.complete = false,
        }
    }
}

/// A cell's underline, overline and strike-through, across its own width,
/// each a stroke thick on whole pixel rows, as today's xterm draws them: the
/// dotted and dashed underlines on the single one's line; the curly one wave a
/// cell, down then up, around a stroke below that line — so it rises no higher
/// than the line — meeting the next cell there, and kept in the cell; the dotted
/// a stroke on, a stroke off along the row's pixels, so it runs on over cells;
/// the dashed a dash, a gap and the next dash's start, from each cell's left
/// edge — in the underline's colour; the overline along the cell's top and
/// the strike-through in the text's.
fn decorations(
    cell: &FrameCell,
    [x, y]: [f32; 2],
    layout: &CellLayout,
    rects: &mut Vec<RectInstance>,
) {
    let (w, h) = layout.size_px();
    let stroke = layout.stroke;
    let mut line = |from: f32, top: f32, width: f32, color: Rgba| {
        rects.push(RectInstance {
            pos: [x + from, y + top],
            size: [width, stroke],
            color: rgba(color),
        });
    };
    let row = |fraction: f32| (fraction * h).round();
    if let Some(underline) = cell.style.underline {
        let (under, color) = (row(UNDERLINE), underline.color);
        match underline.style {
            UnderlineStyle::Single => line(0.0, under, w, color),
            UnderlineStyle::Double => {
                for fraction in DOUBLE_UNDERLINE {
                    line(0.0, row(fraction), w, color);
                }
            }
            UnderlineStyle::Curly => runs(
                w as u32,
                |i| Some((under + stroke + wave(i, w, stroke)).min(h - stroke)),
                |from, width, top| line(from, top, width, color),
            ),
            UnderlineStyle::Dotted => {
                let (left, dot) = (x as u32, stroke as u32);
                runs(
                    w as u32,
                    |i| ((left + i) / dot % 2 == 0).then_some(under),
                    |from, width, top| line(from, top, width, color),
                );
            }
            UnderlineStyle::Dashed => {
                let (dash, gap) = ((DASH * w).floor(), (DASH_GAP * w).floor());
                line(0.0, under, dash, color);
                line(dash + gap, under, w - dash - gap, color);
            }
        }
    }
    if cell.style.overline {
        line(0.0, 0.0, w, cell.fg);
    }
    if cell.style.strike {
        line(0.0, row(STRIKE), w, cell.fg);
    }
}

/// How far a curly underline stands below its middle (above, when negative)
/// in pixel column `i` of a cell `width` px wide, whole pixels: one sine
/// period a cell, `stroke` deep, sampled at the column's middle — down in the
/// cell's first half, up in its second, and on its middle again where one
/// cell meets the next.
fn wave(i: u32, width: f32, stroke: f32) -> f32 {
    (stroke * (TAU * (i as f32 + 0.5) / width).sin()).round()
}

/// Pixel columns `0..width` of a cell as strokes: each run of columns whose
/// stroke tops at the same row, `top(i)`, is one — `stroke(from, width, top)`;
/// a column with none is a gap.
fn runs(width: u32, top: impl Fn(u32) -> Option<f32>, mut stroke: impl FnMut(f32, f32, f32)) {
    let mut run: Option<(u32, f32)> = None;
    for i in 0..=width {
        let here = if i < width { top(i) } else { None };
        if let Some((from, at)) = run {
            if here == Some(at) {
                continue;
            }
            stroke(from as f32, (i - from) as f32, at);
        }
        run = here.map(|at| (i, at));
    }
}

/// What is drawn over the text: each highlighted run not laid under the
/// glyphs, across its row ([`span_rect`]), then a beam, underline or hollow
/// cursor — a hollow one an outline of its cells, a stroke thick — then the
/// thumb, if it shows. A block cursor draws nothing here: its cells already
/// carry its colours.
fn over(frame: &Frame, cell: &CellLayout, rects: &mut Vec<RectInstance>) {
    let over_glyphs = frame.highlights.iter().filter(|span| !under(span.look));
    rects.extend(over_glyphs.map(|span| span_rect(span, cell)));
    cursor(frame, cell, rects);
    thumb(frame, cell, rects);
}

/// Whether a highlight of `look` is drawn under the glyphs — over every
/// cell's background and lines — rather than over them.
fn under(look: SpanLook) -> bool {
    match look {
        SpanLook::TintUnderGlyph => true,
        SpanLook::Tint | SpanLook::Underline => false,
    }
}

/// A highlighted run across its row: a tint over its cells, or a stroke
/// along their bottom.
fn span_rect(span: &FrameSpan, cell: &CellLayout) -> RectInstance {
    let (w, h) = cell.size_px();
    let (x, y) = (f32::from(span.start_col) * w, f32::from(span.row) * h);
    let width = f32::from(span.end_col.saturating_sub(span.start_col)) * w;
    let (pos, size) = match span.look {
        SpanLook::Tint | SpanLook::TintUnderGlyph => ([x, y], [width, h]),
        SpanLook::Underline => ([x, y + h - cell.stroke], [width, cell.stroke]),
    };
    RectInstance {
        pos,
        size,
        color: rgba(span.color),
    }
}

/// The thumb's width, and the gap an overlay thumb leaves to the grid's
/// right edge, in CSS px.
const THUMB: f32 = 7.0;
const THUMB_GAP: f32 = 2.0;

/// The thumb, if it shows: in the middle of the track right of the grid,
/// or — with no track — over the grid's right edge; as far down the grid
/// and as tall as its fractions say. It stands still on the pane while the
/// rows move by the Frame's offset.
fn thumb(frame: &Frame, cell: &CellLayout, rects: &mut Vec<RectInstance>) {
    let Some(thumb) = frame.bar.thumb.filter(|thumb| thumb.shown) else {
        return;
    };
    let (w, h) = cell.size_px();
    let columns = frame.rows.first().map_or(0, |row| row.cells.len());
    let extra = usize::from(frame.offset_px > 0.0);
    let grid = (
        columns as f32 * w,
        frame.rows.len().saturating_sub(extra) as f32 * h,
    );
    let width = (THUMB * cell.scale).round().max(1.0);
    let track = frame.bar.track_px as f32;
    let x = if track > 0.0 {
        grid.0 + ((track - width) / 2.0).round().max(0.0)
    } else {
        grid.0 - width - (THUMB_GAP * cell.scale).round()
    };
    rects.push(RectInstance {
        pos: [x, (thumb.top * grid.1).round() + frame.offset_px.round()],
        size: [width, (thumb.height * grid.1).round().max(1.0)],
        color: rgba(thumb.color),
    });
}

/// A beam, underline or hollow cursor.
fn cursor(frame: &Frame, cell: &CellLayout, rects: &mut Vec<RectInstance>) {
    let (w, h) = cell.size_px();
    let Some(cursor) = frame.cursor else {
        return;
    };
    let (x, y, stroke) = (
        f32::from(cursor.col) * w,
        f32::from(cursor.row) * h,
        cell.stroke,
    );
    let wide = f32::from(cursor.columns) * w;
    let color = rgba(cursor.color);
    let mut edge = |pos, size| rects.push(RectInstance { pos, size, color });
    match cursor.shape {
        CursorShape::Block => {}
        CursorShape::Beam => edge([x, y], [stroke, h]),
        CursorShape::Underline => edge([x, y + h - stroke], [wide, stroke]),
        CursorShape::Hollow => {
            edge([x, y], [wide, stroke]);
            edge([x, y + h - stroke], [wide, stroke]);
            edge([x, y], [stroke, h]);
            edge([x + wide - stroke, y], [stroke, h]);
        }
    }
}
