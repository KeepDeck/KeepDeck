//! The rules that turn keepdeck-vt's screen into a Frame, each as xterm.js
//! draws it today: which rows are shown, every cell's text, width, colours and
//! style, the cursor, and the highlights laid over — and the text an input
//! method composes, laid over the cells at the cursor.

use std::iter;
use std::time::Duration;

use keepdeck_vt::{
    clusters, Cell, CellFlags, Colors, CursorShape as VtCursorShape, RenderView, RowId, TermColor,
    UnderlineStyle as VtUnderline,
};

use super::{
    Caret, CellStyle, CellText, CellWidth, CursorLook, CursorShape, Frame, FrameCell, FrameCursor,
    FrameGlide, FrameRow, FrameSpan, Highlight, HighlightKind, Overlay, Underline, UnderlineStyle,
    Viewport,
};
use crate::domain::scroll::{offset_at, Segment};
use crate::domain::theme::{Rgba, TerminalTheme};

/// A Frame, and where the text input stands in it: the cell after the text
/// composed at the cursor — the cursor's own when none is; none while the
/// program hides its cursor (DECTCEM) or the cursor's line is not shown.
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
/// from the cursor on, and the cursor is drawn after it.
pub fn build(
    screen: RenderView<'_>,
    viewport: Viewport,
    rows: usize,
    theme: &TerminalTheme,
    overlay: &Overlay<'_>,
) -> Built {
    let shown = Shown::of(&screen, viewport, rows);
    let colors = screen.colors();
    let background = rgba(colors.background());
    let at = cursor_at(&screen, &shown);
    let composed = at.zip(overlay.preedit.filter(|text| !text.is_empty()));
    let composed = composed.map(|(at, text)| {
        let room = (shown.end - shown.start, screen.width());
        compose(text, at, room, theme, background)
    });
    let after = composed
        .as_ref()
        .map_or(at, |composed| Some(composed.caret));
    let caret = after.filter(|_| screen.cursor().visible);
    let cursor = cursor(&screen, &shown, caret, overlay.cursor);
    let block = cursor.filter(|cursor| cursor.shape == CursorShape::Block);
    let mut starts = Vec::with_capacity(shown.end - shown.start);
    let mut rows: Vec<FrameRow> = screen
        .rows(shown.start..shown.end)
        .enumerate()
        .map(|(index, shown)| {
            starts.push(shown.start);
            FrameRow {
                id: shown.id,
                cells: shown
                    .row
                    .cells()
                    .iter()
                    .enumerate()
                    .map(|(col, cell)| {
                        let under_block = block.is_some_and(|cursor| covers(&cursor, index, col));
                        frame_cell(cell, colors, theme, under_block)
                    })
                    .collect(),
            }
        })
        .collect();
    for (row, col, cell) in composed.into_iter().flat_map(|composed| composed.cells) {
        if let Some(slot) = rows.get_mut(row).and_then(|row| row.cells.get_mut(col)) {
            *slot = cell;
        }
    }
    let highlights = spans(overlay.highlights, &rows, &starts, theme);
    Built {
        frame: Frame {
            rows,
            offset_px: shown.offset_px,
            cursor,
            highlights,
            background,
            glide: shown.glide,
        },
        caret,
    }
}

/// The rows `viewport` shows of `screen` in a view `rows` rows tall: the id
/// of the first, and how many — the rows [`build`] makes a Frame of, which
/// the history keeps unpacked while they are shown (keepdeck-vt's `show`).
pub fn window(screen: &RenderView<'_>, viewport: Viewport, rows: usize) -> (RowId, usize) {
    let shown = Shown::of(screen, viewport, rows);
    let top = screen
        .rows(shown.start..shown.start + 1)
        .next()
        .expect("a viewport shows the screen's first row or one above it")
        .id;
    (top, shown.end - shown.start)
}

/// The screen's rows a Frame shows, `rows[start..end]`, how far the first
/// is drawn above the pane's top edge, and the glide they are held for.
struct Shown {
    start: usize,
    end: usize,
    offset_px: f32,
    glide: Option<FrameGlide>,
}

impl Shown {
    /// A view of `rows` (one at least): `Bottom` shows the newest held rows.
    /// `At` shows as many from `top`, clamped to the rows held (a row no
    /// longer held gives way to the next held one, and a top past the
    /// newest rows' first is that one), and one more when it is drawn a part
    /// of a row up and a row is held below; with none below there is nothing
    /// to offset by. `Glide` holds the rows `At` would show wherever the
    /// glide passes — from its seated place to where it stops, clamped to
    /// the rows held — with the glide counted from the first of them.
    fn of(screen: &RenderView<'_>, viewport: Viewport, rows: usize) -> Shown {
        let held = screen.held();
        let rows = rows.max(1);
        let bottom = held.saturating_sub(rows);
        match viewport {
            Viewport::Bottom => Shown {
                start: bottom,
                end: held,
                offset_px: 0.0,
                glide: None,
            },
            Viewport::At { top, offset_px } => {
                let start = screen.index_of(top).min(bottom);
                let end = (start + rows).min(held);
                if offset_px > 0.0 && offset_px.is_finite() && end < held {
                    Shown {
                        start,
                        end: end + 1,
                        offset_px,
                        glide: None,
                    }
                } else {
                    Shown {
                        start,
                        end,
                        offset_px: 0.0,
                        glide: None,
                    }
                }
            }
            Viewport::Glide {
                top,
                offset_px,
                segment,
                stop,
                row_px,
            } => {
                if !(row_px > 0.0 && row_px.is_finite()) {
                    return Shown::of(screen, Viewport::At { top, offset_px }, rows);
                }
                let offset = if offset_px > 0.0 && offset_px.is_finite() {
                    f64::from(offset_px)
                } else {
                    0.0
                };
                let seated = screen.index_of(top).min(bottom) as f64 * row_px + offset;
                let travel = travel(&segment, stop);
                let lowest = (seated + travel.min(0.0)).max(0.0);
                let highest = seated + travel.max(0.0);
                let start = ((lowest / row_px).floor() as usize).min(bottom);
                let end = ((highest / row_px).ceil() as usize)
                    .saturating_add(rows)
                    .min(held);
                let segment = Segment {
                    o0: seated - start as f64 * row_px,
                    ..segment
                };
                Shown {
                    start,
                    end,
                    offset_px: 0.0,
                    glide: Some(FrameGlide {
                        segment,
                        stop,
                        rows,
                        row_px,
                    }),
                }
            }
        }
    }
}

/// How far `segment`'s glide goes from where it starts to `stop`, signed;
/// nothing for a glide that is no number.
fn travel(segment: &Segment, stop: Duration) -> f64 {
    let travel = offset_at(segment, stop) - segment.o0;
    if travel.is_finite() {
        travel
    } else {
        0.0
    }
}

/// The cursor's cell in the Frame — where the text composed is laid,
/// whether the program shows the cursor or not — when its line is shown:
/// on the screen's last column while a wrap is pending, whatever the view's
/// width; none past the view's last column.
fn cursor_at(screen: &RenderView<'_>, shown: &Shown) -> Option<Caret> {
    let state = screen.cursor();
    let at = screen.visible_start() + state.row;
    if at < shown.start || at >= shown.end {
        return None;
    }
    let col = state.col.min(screen.cols().saturating_sub(1));
    // Past a narrower view's cut: every row of the view is `width` cells.
    if col >= screen.width() {
        return None;
    }
    Some(Caret {
        row: to_u16(at - shown.start),
        col: to_u16(col),
    })
}

/// The cursor drawn at `at` (its cell, or the cell after the text
/// composed; none while the program hides it) when `look` draws it: in
/// the program's shape in a view with the focus — not in the blink's off
/// phase — and hollow in a view without; two columns wide on a wide
/// character, in the screen's cursor colour.
fn cursor(
    screen: &RenderView<'_>,
    shown: &Shown,
    at: Option<Caret>,
    look: CursorLook,
) -> Option<FrameCursor> {
    let at = at?;
    let shape = match look {
        CursorLook::Focused { on: true } => shape(screen.cursor().shape),
        CursorLook::Focused { on: false } => return None,
        CursorLook::Unfocused => CursorShape::Hollow,
    };
    let col = usize::from(at.col);
    let row = screen.row(shown.start + usize::from(at.row));
    let wide = row
        .cells()
        .get(col)
        .is_some_and(|cell| cell.flags().wide_char());
    let columns = if wide && col + 1 < screen.width() {
        2
    } else {
        1
    };
    Some(FrameCursor {
        row: at.row,
        col: at.col,
        columns,
        shape,
        color: rgba(screen.colors().cursor()),
    })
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

/// Whether `cursor` stands on column `col` of frame row `row`.
fn covers(cursor: &FrameCursor, row: usize, col: usize) -> bool {
    let first = usize::from(cursor.col);
    usize::from(cursor.row) == row && col >= first && col < first + usize::from(cursor.columns)
}

/// One cell as it is drawn. Hidden text keeps only its background; a block
/// cursor paints its cell in the cursor's colour with the theme's cursor text;
/// an underline is drawn in its own colour (SGR 58) or the cell's foreground.
fn frame_cell(
    cell: &Cell,
    colors: &Colors,
    theme: &TerminalTheme,
    under_block_cursor: bool,
) -> FrameCell {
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
    let (fg, bg) = if under_block_cursor {
        (theme.cursor_text, rgba(colors.cursor()))
    } else {
        colours(cell, colors)
    };
    let underline = match flags.underline_style() {
        _ if hidden => None,
        VtUnderline::None => None,
        VtUnderline::Single => Some(UnderlineStyle::Single),
        VtUnderline::Double => Some(UnderlineStyle::Double),
        VtUnderline::Curly => Some(UnderlineStyle::Curly),
        VtUnderline::Dotted => Some(UnderlineStyle::Dotted),
        VtUnderline::Dashed => Some(UnderlineStyle::Dashed),
    };
    let underline_color = underline_colour(cell, colors, fg);
    FrameCell {
        text,
        width,
        fg,
        bg,
        style: CellStyle {
            bold: flags.bold(),
            italic: flags.italic(),
            strike: flags.strike() && !hidden,
            underline: underline.map(|style| Underline {
                style,
                color: underline_color,
            }),
        },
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
/// (`TextureAtlas.ts:524-535`): SGR 58's colour when the cell has one — an
/// index made bright by bold like the text's, never swapped by inverse — else
/// the drawn foreground; faint halves its alpha as it does the glyph's.
fn underline_colour(cell: &Cell, colors: &Colors, fg: Rgba) -> Rgba {
    let flags = cell.flags();
    let color = match cell.underline_color() {
        None => return fg,
        Some(color) => resolve(bright(color, flags), fg, colors),
    };
    faint(color, flags.faint())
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

/// Each highlight, start and end put in reading order, as one span per frame
/// row it covers, clipped to the row's columns, in the theme's colour for its
/// kind and in the order given; an empty one draws nothing. A point's column
/// counts along its whole line: a row of the line shows the cells from its
/// own start (`starts`, by row).
fn spans(
    highlights: &[Highlight],
    rows: &[FrameRow],
    starts: &[u32],
    theme: &TerminalTheme,
) -> Vec<FrameSpan> {
    highlights
        .iter()
        .flat_map(|highlight| {
            let start = highlight.start.min(highlight.end);
            let end = highlight.start.max(highlight.end);
            let color = match highlight.kind {
                HighlightKind::Selection => theme.selection,
            };
            rows.iter()
                .zip(starts)
                .enumerate()
                .filter_map(move |(index, (row, &row_start))| {
                    let line = row.id.line;
                    if line < start.line || line > end.line {
                        return None;
                    }
                    let cols = row.cells.len() as u32;
                    let from = if line == start.line { start.col } else { 0 };
                    let to = if line == end.line { end.col } else { u32::MAX };
                    let clip = |col: u32| col.saturating_sub(row_start).min(cols);
                    let (start_col, end_col) = (clip(from), clip(to));
                    (start_col < end_col).then(|| FrameSpan {
                        row: to_u16(index),
                        start_col: to_u16(start_col as usize),
                        end_col: to_u16(end_col as usize),
                        color,
                    })
                })
        })
        .collect()
}

/// A frame row or column as the Frame counts it.
fn to_u16(n: usize) -> u16 {
    u16::try_from(n).unwrap_or(u16::MAX)
}
