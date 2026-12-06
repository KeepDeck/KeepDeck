//! The rules that turn keepdeck-vt's screen into a Frame, each as xterm.js
//! draws it today: which rows are shown, every cell's text, width, colours and
//! style, the cursor, and the highlights laid over.

use std::iter;

use keepdeck_vt::{
    Cell, CellFlags, Colors, CursorShape as VtCursorShape, LineNo, RenderView, TermColor,
    UnderlineStyle as VtUnderline,
};

use super::{
    CellStyle, CellText, CellWidth, CursorShape, Frame, FrameCell, FrameCursor, FrameRow,
    FrameSpan, Highlight, HighlightKind, Underline, UnderlineStyle, Viewport,
};
use crate::domain::theme::{Rgba, TerminalTheme};

/// The Frame `screen` shows through `viewport`, in the screen's colours, with
/// `highlights` laid over in `theme`'s. Its rows are numbered as keepdeck-vt
/// numbers the screen's (`screen.first()` the first's).
pub fn build(
    screen: RenderView<'_>,
    viewport: Viewport,
    theme: &TerminalTheme,
    highlights: &[Highlight],
) -> Frame {
    let shown = Shown::of(&screen, viewport);
    let colors = screen.colors();
    let cursor = cursor(&screen, &shown);
    let block = cursor.filter(|cursor| cursor.shape == CursorShape::Block);
    let rows: Vec<FrameRow> = screen
        .rows(shown.start..shown.end)
        .enumerate()
        .map(|(index, row)| FrameRow {
            line: LineNo(screen.first().0 + (shown.start + index) as u64),
            cells: row
                .cells()
                .iter()
                .enumerate()
                .map(|(col, cell)| {
                    let under_block = block.is_some_and(|cursor| covers(&cursor, index, col));
                    frame_cell(cell, colors, theme, under_block)
                })
                .collect(),
        })
        .collect();
    let highlights = spans(highlights, &rows, theme);
    Frame {
        rows,
        offset_px: shown.offset_px,
        cursor,
        highlights,
        background: rgba(colors.background()),
    }
}

/// The screen's rows a Frame shows, `rows[start..end]`, and how far the first
/// is drawn above the pane's top edge.
struct Shown {
    start: usize,
    end: usize,
    offset_px: f32,
}

impl Shown {
    /// `Bottom` shows the screen. `At` shows as many rows from `top`, clamped
    /// to the lines held, and one more when it is drawn a part of a row up and
    /// a row is held below; with none below there is nothing to offset by.
    fn of(screen: &RenderView<'_>, viewport: Viewport) -> Shown {
        let held = screen.held();
        let bottom = screen.visible_start();
        match viewport {
            Viewport::Bottom => Shown {
                start: bottom,
                end: held,
                offset_px: 0.0,
            },
            Viewport::At { top, offset_px } => {
                let start = usize::try_from(top.0.saturating_sub(screen.first().0))
                    .map_or(bottom, |from_first| from_first.min(bottom));
                let end = start + (held - bottom);
                if offset_px > 0.0 && offset_px.is_finite() && end < held {
                    Shown {
                        start,
                        end: end + 1,
                        offset_px,
                    }
                } else {
                    Shown {
                        start,
                        end,
                        offset_px: 0.0,
                    }
                }
            }
        }
    }
}

/// The cursor, when the program shows it (DECTCEM) and its line is shown: on
/// the last column while a wrap is pending, two columns wide on a wide
/// character, in the screen's cursor colour.
fn cursor(screen: &RenderView<'_>, shown: &Shown) -> Option<FrameCursor> {
    let state = screen.cursor();
    let at = screen.visible_start() + state.row;
    if !state.visible || at < shown.start || at >= shown.end {
        return None;
    }
    let cells = screen.row(at).cells();
    let last = cells.len().checked_sub(1)?;
    let col = state.col.min(last);
    let columns = if cells[col].flags().wide_char() && col < last {
        2
    } else {
        1
    };
    Some(FrameCursor {
        row: to_u16(at - shown.start),
        col: to_u16(col),
        columns,
        shape: shape(state.shape),
        color: rgba(screen.colors().cursor()),
    })
}

/// DECSCUSR's shape; the Frame draws no blink.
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
/// kind and in the order given; an empty one draws nothing.
fn spans(highlights: &[Highlight], rows: &[FrameRow], theme: &TerminalTheme) -> Vec<FrameSpan> {
    highlights
        .iter()
        .flat_map(|highlight| {
            let start = highlight.start.min(highlight.end);
            let end = highlight.start.max(highlight.end);
            let color = match highlight.kind {
                HighlightKind::Selection => theme.selection,
            };
            rows.iter().enumerate().filter_map(move |(index, row)| {
                if row.line < start.line || row.line > end.line {
                    return None;
                }
                let cols = to_u16(row.cells.len());
                let start_col = if row.line == start.line {
                    start.col.min(cols)
                } else {
                    0
                };
                let end_col = if row.line == end.line {
                    end.col.min(cols)
                } else {
                    cols
                };
                (start_col < end_col).then_some(FrameSpan {
                    row: to_u16(index),
                    start_col,
                    end_col,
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
