//! The rules that turn keepdeck-vt's screen into a Frame, each as xterm.js
//! draws it today but a focused block cursor's cells ([`frame_cell`]): which
//! rows are shown, every cell's text, width, colours and style, the cursor,
//! and the highlights laid over — and the text an input method composes,
//! laid over the cells at the cursor, and where the scrollbar's thumb stands.

use std::iter;
use std::ops::Range;

use keepdeck_vt::{
    clusters, Cell, CellFlags, Colors, CursorShape as VtCursorShape, DisplayRow, RenderView, RowId,
    ScrollExtent, SeekFrom, SeekResult, TermColor, UnderlineStyle as VtUnderline,
};

use super::contrast::readable;
use super::shown::{Placement, Plan, RowSource};
use super::{
    Bar, Caret, CellStyle, CellText, CellWidth, CursorLook, CursorShape, Frame, FrameBar,
    FrameCell, FrameCursor, FrameGlide, FrameRow, FrameSpan, Highlight, HighlightKind, Overlay,
    Shape, SpanLook, TextPoint, Thumb, Underline, UnderlineStyle, Viewport,
};
use crate::domain::theme::{Rgba, TerminalTheme};

/// A Frame, and where the text input stands in it: the cell after the text
/// composed at the cursor — the cursor's own when none is — whether the
/// program shows its cursor or hides it (DECTCEM), as xterm moves its
/// textarea; none while the cursor's line is not shown or it stands past
/// the view's width.
#[derive(Clone, Debug, PartialEq)]
pub struct Built {
    pub frame: Frame,
    pub caret: Option<Caret>,
}

/// The Frame `screen` shows through `viewport` in a view `rows` rows tall,
/// in the screen's colours, with `overlay` laid over in `theme`'s. Its
/// rows are known by the ids keepdeck-vt gives the screen's; its columns
/// are the view's: the history laid out at the view's width, the screen cut
/// to it (`RenderView::width`). The text composed is laid over the cells
/// from the cursor on, and the cursor is drawn after it. The search's hits
/// on the lines of the Frame's rows are laid first, the found text and the
/// one the search stands on, under the overlay's own highlights. The thumb
/// stands where the view does among the rows held ([`thumb_at`]).
pub fn build(
    screen: RenderView<'_>,
    viewport: Viewport,
    rows: usize,
    theme: &TerminalTheme,
    overlay: &Overlay<'_>,
) -> Built {
    let Indexed {
        start,
        end,
        standing,
    } = Indexed::of(&screen, viewport, rows);
    let display: Vec<_> = screen
        .rows(start..end)
        .map(|row| {
            RowSource::Read(DisplayRow {
                id: row.id,
                start: row.start,
                row: row.row,
            })
        })
        .collect();
    prepare_range(&screen, standing, rows, &display, theme, overlay)
        .finish(&[], theme)
        .0
}

/// Owned painting data. The screen may be borrowed again to find hits
/// before any highlights are applied.
pub(crate) struct Prepared {
    built: Built,
    starts: Vec<u32>,
    marks: Vec<Mark>,
}

impl Prepared {
    /// The rows painted, as the history is to keep them.
    pub(crate) fn ids(&self) -> impl Iterator<Item = RowId> + '_ {
        self.built.frame.rows.iter().map(|row| row.id)
    }

    /// The text its rows show.
    pub(crate) fn text(&self) -> Option<Range<TextPoint>> {
        text_of(&self.built.frame.rows, &self.starts)
    }

    /// Search produces linear hits. Lay them under the existing overlays,
    /// with the original cell offsets even where preedit replaced cells.
    /// The offsets, each row's start in its line, come with the frame.
    pub(crate) fn finish(
        mut self,
        hits: &[Highlight],
        theme: &TerminalTheme,
    ) -> (Built, Vec<u32>) {
        let frame = &mut self.built.frame;
        frame.highlights = spans(
            hits.iter().map(Mark::linear).chain(self.marks),
            &frame.rows,
            &self.starts,
            theme,
            block_cursor(frame.cursor),
        );
        (self.built, self.starts)
    }
}

/// The text `rows` show, each from its place of `starts` in its line.
pub(crate) fn text_of(rows: &[FrameRow], starts: &[u32]) -> Option<Range<TextPoint>> {
    let point = |row: &FrameRow, col| TextPoint {
        line: row.id.line,
        col,
    };
    let (first, last) = (rows.first()?, rows.last()?);
    let end = starts.last()?.saturating_add(last.cells.len() as u32);
    Some(point(first, *starts.first()?)..point(last, end))
}

/// Paint the display rows of a whole frame, standing at `placement`. The
/// history is counted for nothing but an overlay that needs it
/// ([`Overlay::needs_count`]).
pub(crate) fn prepare(
    screen: &RenderView<'_>,
    placement: Placement,
    rows: usize,
    display: &[RowSource<'_>],
    theme: &TerminalTheme,
    overlay: &Overlay<'_>,
) -> Prepared {
    let standing = Standing::read(screen, display, placement, rows.max(1));
    prepare_range(screen, standing, rows, display, theme, overlay)
}

fn prepare_range(
    screen: &RenderView<'_>,
    standing: Standing,
    rows: usize,
    display: &[RowSource<'_>],
    theme: &TerminalTheme,
    overlay: &Overlay<'_>,
) -> Prepared {
    let marks = overlay
        .runs()
        .filter_map(|highlight| Mark::resolve(screen, display, highlight))
        .collect();
    let bar = FrameBar {
        track_px: overlay.bar.track_px,
        thumb: thumb_at(
            standing.extent,
            standing.down(),
            rows.max(1),
            &overlay.bar,
            theme.scrollbar,
        ),
    };
    let paint = Paint {
        colors: screen.colors(),
        cursor: Cursor::of(screen),
        width: screen.width(),
        bar,
        offset_px: standing.offset_px,
        glide: standing.glide,
    };
    let (built, starts) = paint_rows(display, paint, theme, overlay);
    Prepared {
        built,
        starts,
        marks,
    }
}

struct Paint<'a> {
    colors: &'a Colors,
    cursor: Option<Cursor>,
    width: usize,
    bar: FrameBar,
    offset_px: f32,
    glide: Option<FrameGlide>,
}

fn paint_rows(
    display: &[RowSource<'_>],
    paint: Paint<'_>,
    theme: &TerminalTheme,
    overlay: &Overlay<'_>,
) -> (Built, Vec<u32>) {
    let colors = paint.colors;
    let background = rgba(colors.background());
    let at = paint.cursor.and_then(|cursor| cursor.at(display));
    let composed = at.zip(overlay.preedit.filter(|text| !text.is_empty()));
    let composed = composed.map(|(at, text)| {
        let room = (display.len(), paint.width);
        compose(text, at, room, theme, background)
    });
    let after = composed
        .as_ref()
        .map_or(at, |composed| Some(composed.caret));
    // The text input follows the cursor's cell, hidden or not; only a
    // cursor the program shows is drawn.
    let caret = after;
    let cursor = paint
        .cursor
        .filter(|cursor| cursor.visible)
        .and_then(|state| cursor(display, after?, overlay.cursor, state.shape, colors));
    let block = block_cursor(cursor);
    let mut starts = Vec::with_capacity(display.len());
    let mut rows: Vec<FrameRow> = display
        .iter()
        .enumerate()
        .map(|(index, shown)| {
            starts.push(shown.start());
            let cells = match shown {
                // The cursor and the text composed at it stand on the live
                // screen alone: nothing is laid over the history's cells.
                RowSource::Painted { row, .. } => row.cells.clone(),
                RowSource::Read(read) => {
                    let under_block = covered(block, to_u16(index));
                    let under_block = |col| under_block.contains(&to_u16(col));
                    let cells = read.row.cells().iter().enumerate();
                    cells
                        .map(|(col, cell)| frame_cell(cell, colors, under_block(col)))
                        .collect()
                }
            };
            FrameRow {
                id: shown.id(),
                cells,
            }
        })
        .collect();
    for (row, col, cell) in composed.into_iter().flat_map(|composed| composed.cells) {
        if let Some(slot) = rows.get_mut(row).and_then(|row| row.cells.get_mut(col)) {
            *slot = cell;
        }
    }
    let built = Built {
        frame: Frame {
            rows,
            offset_px: paint.offset_px,
            cursor,
            highlights: Vec::new(),
            background,
            glide: paint.glide,
            bar: paint.bar,
        },
        caret,
    };
    (built, starts)
}

/// The thumb of a view `rows` rows tall whose top stands `down` rows below
/// the row at `extent`, as `bar` draws it in `color`: as tall as the part of
/// the rows held the view shows — never less than `bar.least` of the grid —
/// and placed by [`thumb_top`]; none when nothing is held above the
/// bottom's rows.
fn thumb_at(
    extent: ScrollExtent,
    down: f64,
    rows: usize,
    bar: &Bar,
    color: crate::domain::theme::Rgba,
) -> Option<Thumb> {
    let bottom = extent.held.checked_sub(rows).filter(|&bottom| bottom > 0)?;
    let height = (rows as f32 / extent.held as f32).max(bar.least).min(1.0);
    Some(Thumb {
        top: thumb_top(extent.above as f64 + down, bottom, height),
        height,
        shown: bar.shown,
        color,
    })
}

/// Where a thumb `height` of the grid tall stands for a view whose top is
/// `top` rows down, of the `bottom` it can stand at: as far down the rest
/// of the grid as the view stands down those rows.
pub(super) fn thumb_top(top: f64, bottom: usize, height: f32) -> f32 {
    let down = (top / bottom.max(1) as f64).clamp(0.0, 1.0) as f32;
    down * (1.0 - height)
}

/// Where the rows a Frame of `viewport` in a view `rows` rows tall shows
/// start: the held index of its first row, and how far that row is drawn
/// above the pane's top edge, physical px — for a glide, where the view
/// stands as it starts.
pub fn origin(screen: &RenderView<'_>, viewport: Viewport, rows: usize) -> (usize, f64) {
    let shown = Indexed::of(screen, viewport, rows);
    match shown.standing.glide {
        Some(glide) => {
            let down = (glide.segment.o0 / glide.row_px).floor();
            let down = if down > 0.0 { down as usize } else { 0 };
            (
                shown.start + down,
                glide.segment.o0 - down as f64 * glide.row_px,
            )
        }
        None => (shown.start, f64::from(shown.standing.offset_px)),
    }
}

/// The rows `viewport` shows of `screen` in a view `rows` rows tall: the id
/// of the first, and how many — the rows [`build`] makes a Frame of, which
/// the history keeps unpacked while they are shown (keepdeck-vt's `show`).
pub fn window(screen: &RenderView<'_>, viewport: Viewport, rows: usize) -> (RowId, usize) {
    let shown = Indexed::of(screen, viewport, rows);
    let top = screen
        .rows(shown.start..shown.start + 1)
        .next()
        .expect("a viewport shows the screen's first row or one above it")
        .id;
    (top, shown.end - shown.start)
}

/// The screen's rows a Frame shows, `rows[start..end]`, counted from the
/// first held one, and how they stand.
struct Indexed {
    start: usize,
    end: usize,
    standing: Standing,
}

/// How far the first row of a Frame is drawn above the pane's top edge, and
/// the glide its rows are held for. `extent` is where the first stands for
/// the scrollbar alone, and may be an estimate: no row is found by it.
struct Standing {
    extent: ScrollExtent,
    offset_px: f32,
    glide: Option<FrameGlide>,
}

impl Indexed {
    /// A view of `rows` (one at least): `Bottom` shows the newest held rows.
    /// `At` shows as many from `top`, clamped to the rows held (a row no
    /// longer held gives way to the next held one, and a top past the
    /// newest rows' first is that one), and one more when it is drawn a part
    /// of a row up and a row is held below; with none below there is nothing
    /// to offset by. `Glide` holds the rows `At` would show wherever the
    /// glide passes — from its seated place to where it stops, clamped to
    /// the rows held — with the glide counted from the first of them.
    fn of(screen: &RenderView<'_>, viewport: Viewport, rows: usize) -> Self {
        let plan = Plan::of(viewport, rows);
        let held = screen.held();
        let bottom = held.saturating_sub(plan.rows);
        let top = plan.top.map_or(bottom, |id| screen.index_of(id).min(bottom));
        let start = top.saturating_sub(plan.above);
        let end = top.saturating_add(plan.from_top).min(held);
        let extent = ScrollExtent { above: start, held };
        let placement = plan.place(top - start, end - start);
        Self {
            start,
            end,
            standing: Standing::placed(extent, placement),
        }
    }
}

impl Standing {
    /// Rows already read, in a view of `rows`, with none counted: the
    /// scrollbar takes an estimate, held to the track's end while the view
    /// is at the bottom.
    fn read(
        screen: &RenderView<'_>,
        display: &[RowSource<'_>],
        placement: Placement,
        rows: usize,
    ) -> Self {
        let Some(first) = display.first().map(RowSource::id) else {
            return Self::placed(ScrollExtent { above: 0, held: 0 }, placement);
        };
        let mut extent = screen.scroll_extent(first);
        if placement.bottom {
            extent.above = extent.held.saturating_sub(rows);
        }
        Self::placed(extent, placement)
    }

    fn placed(extent: ScrollExtent, placement: Placement) -> Self {
        Self {
            extent,
            offset_px: placement.offset_px,
            glide: placement.glide.map(|glide| glide.standing(extent)),
        }
    }

    /// How far below the first row the view stands: where a glide starts
    /// from, in whole rows, as a view that does not glide counts it.
    fn down(&self) -> f64 {
        self.glide.as_ref().map_or(0.0, |glide| {
            (glide.segment.o0 / glide.row_px).floor().max(0.0)
        })
    }
}

#[derive(Clone, Copy)]
struct Cursor {
    id: RowId,
    col: usize,
    visible: bool,
    shape: VtCursorShape,
}

impl Cursor {
    /// The cursor is always in the live ring. A pending wrap stands on
    /// the program's last column even in a wider view.
    fn of(screen: &RenderView<'_>) -> Option<Self> {
        let state = screen.cursor();
        let back = screen
            .visible_rows()
            .checked_sub(1)?
            .checked_sub(state.row)?;
        let step = screen.step(SeekFrom::Last, -i64::try_from(back).ok()?);
        let SeekResult::Reached { position, .. } = step else {
            return None;
        };
        Some(Self {
            id: position,
            col: state.col.min(screen.cols().saturating_sub(1)),
            visible: state.visible,
            shape: state.shape,
        })
    }

    fn at(self, display: &[RowSource<'_>]) -> Option<Caret> {
        let row = display.binary_search_by_key(&self.id, RowSource::id).ok()?;
        (self.col < display[row].cols()).then(|| Caret {
            row: to_u16(row),
            col: to_u16(self.col),
        })
    }
}

/// The cursor drawn at `at` (its cell, or the cell after the text
/// composed; none while the program hides it, though the caret still
/// stands there) when `look` draws it: in
/// the program's shape in a view with the focus — not in the blink's off
/// phase — and hollow in a view without; two columns wide on a wide
/// character, in the screen's cursor colour.
fn cursor(
    display: &[RowSource<'_>],
    at: Caret,
    look: CursorLook,
    program: VtCursorShape,
    colors: &Colors,
) -> Option<FrameCursor> {
    let shape = match look {
        CursorLook::Focused { on: true } => shape(program),
        CursorLook::Focused { on: false } => return None,
        CursorLook::Unfocused => CursorShape::Hollow,
    };
    let col = usize::from(at.col);
    let row = display.get(usize::from(at.row))?;
    let columns = if row.wide(col)? && col + 1 < row.cols() {
        2
    } else {
        1
    };
    Some(FrameCursor {
        row: at.row,
        col: at.col,
        columns,
        shape,
        color: rgba(colors.cursor()),
    })
}

fn block_cursor(cursor: Option<FrameCursor>) -> Option<FrameCursor> {
    cursor.filter(|cursor| cursor.shape == CursorShape::Block)
}

/// The text an input method composes, laid over the Frame's cells: each
/// cell it takes by row and column, and the cell after it.
struct Composed {
    cells: Vec<(usize, usize, FrameCell)>,
    caret: Caret,
}

/// `text` laid from `at` on, in a Frame of `room` (rows, columns): each
/// cluster on as many cells as the screen would give it, the row ended
/// where the next cluster does not fit, and what falls past the last row
/// cut — in the theme's foreground, underlined, on an opaque `background`,
/// over whatever the cells show. The cursor stands after it, on the row's
/// last column once the row is full.
fn compose(
    text: &str,
    at: Caret,
    (rows, width): (usize, usize),
    theme: &TerminalTheme,
    background: Rgba,
) -> Composed {
    let cell = |text, width| FrameCell {
        text,
        width,
        fg: theme.foreground,
        bg: background,
        style: CellStyle {
            underline: Some(Underline {
                style: UnderlineStyle::Single,
                color: theme.foreground,
            }),
            ..CellStyle::default()
        },
    };
    let (mut row, mut col) = (usize::from(at.row), usize::from(at.col));
    let mut cells = Vec::new();
    for (cluster, span) in clusters(text, width.max(1)) {
        if col + span > width {
            row += 1;
            col = 0;
        }
        if row >= rows {
            break;
        }
        let mut chars = cluster.chars();
        let text = match (chars.next(), chars.next()) {
            (Some(' '), None) => CellText::Blank,
            (Some(char), None) => CellText::Char(char),
            _ => CellText::Cluster(cluster.into()),
        };
        let first = if span > 1 {
            CellWidth::Wide
        } else {
            CellWidth::Single
        };
        cells.push((row, col, cell(text, first)));
        for tail in 1..span {
            cells.push((row, col + tail, cell(CellText::Blank, CellWidth::WideTail)));
        }
        col += span;
    }
    let last_col = width.saturating_sub(1);
    let caret = if row >= rows {
        (rows.saturating_sub(1), last_col)
    } else {
        (row, col.min(last_col))
    };
    Composed {
        cells,
        caret: Caret {
            row: to_u16(caret.0),
            col: to_u16(caret.1),
        },
    }
}

/// DECSCUSR's shape.
fn shape(shape: VtCursorShape) -> CursorShape {
    match shape {
        VtCursorShape::Block => CursorShape::Block,
        VtCursorShape::Underline => CursorShape::Underline,
        VtCursorShape::Bar => CursorShape::Beam,
    }
}

/// The columns of frame row `row` that `cursor` stands on: its own and, on
/// a wide character, the next one; none on another row or with no cursor.
/// The cells a focused block draws on ([`frame_cell`]) and the ones it
/// splits each span at ([`around`]) are these, so the two always agree.
fn covered(cursor: Option<FrameCursor>, row: u16) -> Range<u16> {
    cursor
        .filter(|cursor| cursor.row == row)
        .map_or(0..0, |cursor| {
            cursor.col..cursor.col.saturating_add(cursor.columns)
        })
}

/// One cell as it is drawn. Hidden text keeps only its background — no
/// underline, strike or overline; an underline is drawn in the style
/// [`underline_style`] gives it, in its own colour (SGR 58) or the cell's
/// foreground.
///
/// Under a focused block cursor in its blink's on phase the block is a
/// rectangle under the glyph: the cell is in the cursor's colour, and its
/// glyph keeps its face and its own colour — moved until it reads on the
/// cursor's ([`readable`]). The block hides the cell's lines: no underline
/// of any style, no link's dashes, no strike-through, no overline. Hidden
/// text stays blank under it.
fn frame_cell(cell: &Cell, colors: &Colors, under_block_cursor: bool) -> FrameCell {
    let flags = cell.flags();
    let hidden = flags.hidden();
    let width = if flags.wide_char_spacer() {
        CellWidth::WideTail
    } else if flags.wide_char() {
        CellWidth::Wide
    } else {
        CellWidth::Single
    };
    let text = if hidden || width == CellWidth::WideTail {
        CellText::Blank
    } else {
        text(cell)
    };
    let (fg, bg) = colours(cell, colors);
    let face = CellStyle {
        bold: flags.bold(),
        italic: flags.italic(),
        ..CellStyle::default()
    };
    if under_block_cursor {
        let cursor = rgba(colors.cursor());
        return FrameCell {
            text,
            width,
            fg: readable(fg, cursor),
            bg: cursor,
            style: face,
        };
    }
    let underline = underline_style(cell);
    let underline_color = underline_colour(cell, colors, fg);
    FrameCell {
        text,
        width,
        fg,
        bg,
        style: CellStyle {
            strike: flags.strike() && !hidden,
            underline: underline.map(|style| Underline {
                style,
                color: underline_color,
            }),
            overline: flags.overline() && !hidden,
            ..face
        },
    }
}

/// The style a cell's underline is drawn in, as xterm 5.5 draws it:
///
/// - **Hidden text** (SGR 8): none — xterm draws no glyph for it
///   (`TextureAtlas.ts:449-451`).
/// - **A cell written under an OSC 8 link**, whatever its URI: dashed,
///   always — with SGR 4 in any style or without it, under the pointer or
///   not. xterm gives a cell with a link the dashed style
///   (`ExtendedAttrs.underlineStyle`), which makes it underlined
///   (`AttributeData.isUnderline`; `AttributeData.ts:38-43, 152-158`). The
///   link under the pointer is underlined again, over it (a [`FrameSpan`]).
/// - **Else** SGR 4's style.
///
/// A cell under a focused block cursor has none ([`frame_cell`]).
fn underline_style(cell: &Cell) -> Option<UnderlineStyle> {
    let flags = cell.flags();
    if flags.hidden() {
        return None;
    }
    if cell.has_hyperlink() {
        return Some(UnderlineStyle::Dashed);
    }
    match flags.underline_style() {
        VtUnderline::None => None,
        VtUnderline::Single => Some(UnderlineStyle::Single),
        VtUnderline::Double => Some(UnderlineStyle::Double),
        VtUnderline::Curly => Some(UnderlineStyle::Curly),
        VtUnderline::Dotted => Some(UnderlineStyle::Dotted),
        VtUnderline::Dashed => Some(UnderlineStyle::Dashed),
    }
}

/// A character and its combining marks are one cluster; a space with none is
/// nothing to draw.
fn text(cell: &Cell) -> CellText {
    let marks = cell.joined();
    if !marks.is_empty() {
        CellText::Cluster(
            iter::once(cell.base())
                .chain(marks.iter().copied())
                .collect(),
        )
    } else if cell.base() == ' ' {
        CellText::Blank
    } else {
        CellText::Char(cell.base())
    }
}

/// An underline's colour as xterm's renderer picks it
/// (`TextureAtlas.ts:524-537`): SGR 58's colour when the cell has one — an
/// index made bright by bold like the text's, never swapped by inverse, and
/// never dimmed by faint, which xterm applies to the glyph's colour alone —
/// else the drawn foreground, faint already.
fn underline_colour(cell: &Cell, colors: &Colors, fg: Rgba) -> Rgba {
    match cell.underline_color() {
        None => fg,
        Some(color) => resolve(bright(color, cell.flags()), fg, colors),
    }
}

/// A cell's foreground and background, in xterm.js's order: inverse swaps the
/// two codes, each keeping its own default; bold then makes the foreground
/// bright when it is one of the eight base colours (`drawBoldTextInBrightColors`),
/// never the background; faint halves the foreground's alpha, rounding up
/// (xterm.js's dim opacity of 0.5).
fn colours(cell: &Cell, colors: &Colors) -> (Rgba, Rgba) {
    let flags = cell.flags();
    let foreground = rgba(colors.foreground());
    let background = rgba(colors.background());
    let ((fg, fg_default), (bg, bg_default)) = if flags.inverse() {
        ((cell.bg(), background), (cell.fg(), foreground))
    } else {
        ((cell.fg(), foreground), (cell.bg(), background))
    };
    let fg = resolve(bright(fg, flags), fg_default, colors);
    let bg = resolve(bg, bg_default, colors);
    (faint(fg, flags.faint()), bg)
}

/// `color` as bold draws it: one of the eight base colours becomes its
/// bright one (`drawBoldTextInBrightColors`).
fn bright(color: TermColor, flags: CellFlags) -> TermColor {
    match color {
        TermColor::Indexed(index) if flags.bold() && index < 8 => TermColor::Indexed(index + 8),
        color => color,
    }
}

/// A faint colour: its alpha halved, rounding up (xterm.js's dim opacity of
/// 0.5).
fn faint(color: Rgba, faint: bool) -> Rgba {
    if faint {
        Rgba {
            a: color.a.div_ceil(2),
            ..color
        }
    } else {
        color
    }
}

/// A colour code in the screen's colours: `Default` is `default`, an index
/// the screen's 256 colours, and a 24-bit colour itself.
fn resolve(color: TermColor, default: Rgba, colors: &Colors) -> Rgba {
    match color {
        TermColor::Default => default,
        TermColor::Indexed(index) => rgba(colors.indexed(index)),
        TermColor::Rgb { r, g, b } => rgba([r, g, b]),
    }
}

/// An opaque colour.
fn rgba([r, g, b]: [u8; 3]) -> Rgba {
    Rgba { r, g, b, a: 255 }
}

/// Rectangle corners can both be outside the displayed rows. Resolve them
/// while the resident view is available, before clipping to the frame.
struct Mark {
    kind: HighlightKind,
    bounds: Bounds,
}

enum Bounds {
    Linear(TextPoint, TextPoint),
    /// The same columns of these rows, counted from the Frame's first; they
    /// may go on past its last.
    Rect { rows: Range<usize>, cols: Range<u32> },
}

impl Mark {
    fn linear(highlight: &Highlight) -> Self {
        Self {
            kind: highlight.kind,
            bounds: Bounds::Linear(
                highlight.start.min(highlight.end),
                highlight.start.max(highlight.end),
            ),
        }
    }

    fn resolve(
        screen: &RenderView<'_>,
        display: &[RowSource<'_>],
        highlight: &Highlight,
    ) -> Option<Self> {
        let bounds = match highlight.shape {
            Shape::Linear => return Some(Self::linear(highlight)),
            Shape::Rect => Self::rect(screen, display, highlight)?,
        };
        Some(Self {
            kind: highlight.kind,
            bounds,
        })
    }

    /// The one highlight laid by counting the rows held: its corners and the
    /// Frame's first row from the first held one.
    fn rect(
        screen: &RenderView<'_>,
        display: &[RowSource<'_>],
        highlight: &Highlight,
    ) -> Option<Bounds> {
        let first = screen.index_of(display.first()?.id());
        let a = locate(screen, highlight.start)?;
        let b = locate(screen, highlight.end)?;
        let (top, bottom) = (a.row.min(b.row), a.row.max(b.row));
        Some(Bounds::Rect {
            rows: top.saturating_sub(first)..(bottom + 1).saturating_sub(first),
            cols: a.col.min(b.col)..a.col.max(b.col),
        })
    }
}

/// Each highlight as one span per frame row it covers, in its kind's colour
/// and look, in the order given, split at a focused `block` cursor's cells
/// ([`around`]); an empty one draws nothing.
///
/// - **Linear:** start and end put in reading order, each row clipped to its
///   columns. A point's column counts along its whole line: a row of the
///   line shows the cells from its own start (`starts`, by row). The rows
///   go in line order: the first the run covers is found by halving them.
/// - **Rect:** each point stands on the row of its line that holds its cell
///   at the view's width ([`locate`]); every row from the upper one to the
///   lower one spans the same columns, from the left point's to the right
///   one's.
fn spans(
    highlights: impl IntoIterator<Item = Mark>,
    rows: &[FrameRow],
    starts: &[u32],
    theme: &TerminalTheme,
    block: Option<FrameCursor>,
) -> Vec<FrameSpan> {
    let mut spans = Vec::new();
    for highlight in highlights {
        // On a block cursor's cells, the selection lies under the glyph; the
        // block hides the others.
        let (color, look, on_block) = match highlight.kind {
            HighlightKind::Found => (theme.found, SpanLook::Tint, None),
            HighlightKind::FoundCurrent => (theme.found_current, SpanLook::Tint, None),
            HighlightKind::Selection => (
                theme.selection,
                SpanLook::Tint,
                Some(SpanLook::TintUnderGlyph),
            ),
            HighlightKind::Link => (theme.foreground, SpanLook::Underline, None),
        };
        let span = |index: usize, start_col: u32, end_col: u32| {
            let span = FrameSpan {
                row: to_u16(index),
                start_col: to_u16(start_col as usize),
                end_col: to_u16(end_col as usize),
                color,
                look,
            };
            (start_col < end_col).then_some((span, on_block))
        };
        match highlight.bounds {
            Bounds::Linear(start, end) => {
                let at = rows.partition_point(|row| row.id.line < start.line);
                let covered = rows[at..].iter().zip(&starts[at..]);
                let covered = (at..)
                    .zip(covered)
                    .take_while(|(_, (row, _))| row.id.line <= end.line);
                spans.extend(covered.filter_map(|(index, (row, &row_start))| {
                    let line = row.id.line;
                    let cols = row.cells.len() as u32;
                    let from = if line == start.line { start.col } else { 0 };
                    let to = if line == end.line { end.col } else { u32::MAX };
                    let clip = |col: u32| col.saturating_sub(row_start).min(cols);
                    span(index, clip(from), clip(to))
                }));
            }
            Bounds::Rect {
                rows: covered,
                cols,
            } => {
                let covered = rows
                    .iter()
                    .enumerate()
                    .take(covered.end)
                    .skip(covered.start);
                spans.extend(covered.filter_map(|(index, row)| {
                    let width = row.cells.len() as u32;
                    span(index, cols.start.min(width), cols.end.min(width))
                }));
            }
        }
    }
    spans
        .into_iter()
        .flat_map(|(span, on_block)| around(span, block, on_block))
        .collect()
}

/// `span` split at the cells a focused `block` cursor covers on its row:
/// the parts beside them as they are, and the part on them in `on_block`'s
/// look — none when the block hides it — each when it is not empty, in
/// column order. The block is a rectangle on its cells under their glyphs:
/// it hides the line under a link and the found text's tints, and the
/// selection lies over it, under the glyph.
fn around(
    span: FrameSpan,
    block: Option<FrameCursor>,
    on_block: Option<SpanLook>,
) -> impl Iterator<Item = FrameSpan> {
    let under_block = covered(block, span.row);
    let part = |start_col: u16, end_col: u16, look: Option<SpanLook>| {
        look.filter(|_| start_col < end_col).map(|look| FrameSpan {
            start_col,
            end_col,
            look,
            ..span
        })
    };
    [
        part(
            span.start_col,
            span.end_col.min(under_block.start),
            Some(span.look),
        ),
        part(
            span.start_col.max(under_block.start),
            span.end_col.min(under_block.end),
            on_block,
        ),
        part(
            span.start_col.max(under_block.end),
            span.end_col,
            Some(span.look),
        ),
    ]
    .into_iter()
    .flatten()
}

/// A text point at a view's width: the held row it stands on, and its
/// column there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Located {
    pub row: usize,
    pub col: u32,
}

/// Where `point` stands at `screen`'s width: on the row of its line that
/// holds its cell — the line's last row for a cell past its end, the
/// column no farther than the row's end — none for a line not held.
pub fn locate(screen: &RenderView<'_>, point: TextPoint) -> Option<Located> {
    /// How many rows are laid out at a time: a line rarely has more.
    const BATCH: usize = 8;
    let held = screen.held();
    let mut at = screen.index_of(keepdeck_vt::RowId {
        line: point.line,
        sub: 0,
    });
    let mut found = None;
    'rows: while at < held {
        let batch = at..(at + BATCH).min(held);
        for row in screen.rows(batch.clone()) {
            if row.id.line != point.line || (found.is_some() && row.start > point.col) {
                break 'rows;
            }
            found = Some((at, row.start));
            at += 1;
        }
        if at < batch.end {
            break;
        }
    }
    let (row, start) = found?;
    let width = u32::try_from(screen.width()).unwrap_or(u32::MAX);
    Some(Located {
        row,
        col: point.col.saturating_sub(start).min(width),
    })
}

/// A frame row or column as the Frame counts it.
pub(super) fn to_u16(n: usize) -> u16 {
    u16::try_from(n).unwrap_or(u16::MAX)
}
