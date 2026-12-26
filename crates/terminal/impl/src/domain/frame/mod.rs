//! The Frame: what one pane shows at one moment, the inputs `prepare` makes
//! one from, the rows a viewport shows (`shown`), and what a gliding Frame
//! shows at a moment of its glide ([`glide_at()`]).

pub(crate) mod area;
mod build;
mod contrast;
mod glide;
mod print;
pub(crate) mod shown;

pub use build::{locate, Built, Located};
pub(crate) use build::{prepare, Prepared};
pub use glide::{glide_at, shown_at};
pub use print::RowPrint;

use std::sync::Arc;
use std::time::Duration;

use keepdeck_terminal_api::Grid;
use keepdeck_vt::{LineNo, RowId, ScrollExtent};

use crate::domain::links::Found;
use crate::domain::scroll::Segment;
use crate::domain::theme::Rgba;

/// What one pane shows at one moment: everything the painter draws, nothing it
/// decides. Equal Frames draw equal pixels (for the same pane size and
/// CellMetrics): a pane whose Frame equals the last one shown is not repainted
/// — unless the painter said its last draw left glyphs out. Its `link` draws
/// nothing beyond the highlight, and takes no part in that.
#[derive(Clone, Debug)]
pub struct Frame {
    /// Top to bottom: the screen's rows, one more when `offset_px` is above
    /// zero.
    pub rows: Vec<FrameRow>,
    /// How far the first row is drawn above the pane's top edge, physical px:
    /// 0 or more (the builder holds that), below one cell's height (the
    /// viewport's offset is, see [`Viewport::At`]).
    pub offset_px: f32,
    /// Where the cursor stands and how it looks. A Block cursor is already in
    /// its cells: they carry its colour, no lines, and their glyph in its own
    /// face and a colour that reads on it.
    pub cursor: Option<FrameCursor>,
    /// Highlighted runs, one per frame row they cover, drawn in this order,
    /// over the text or under its glyphs as their look says. Of them, a
    /// Block cursor's cells keep only the selection, under their glyphs.
    pub highlights: Vec<FrameSpan>,
    /// What no cell paints: the pane's clear colour (the theme's background).
    pub background: Rgba,
    /// The glide the view is in, if it glides: then the Frame holds every
    /// row the glide passes over, and what it shows at a moment is its cut
    /// then ([`glide_at()`]) — it is never drawn whole.
    pub glide: Option<FrameGlide>,
    /// The view's scrollbar: its track beside the grid, and its thumb.
    pub bar: FrameBar,
    /// The link under the pointer, underlined among `highlights`: where it
    /// led as last read by the time this Frame was made.
    pub link: Option<Arc<Found>>,
}

impl PartialEq for Frame {
    fn eq(&self, other: &Self) -> bool {
        let Self {
            rows,
            offset_px,
            cursor,
            highlights,
            background,
            glide,
            bar,
            link: _,
        } = self;
        *rows == other.rows
            && *offset_px == other.offset_px
            && *cursor == other.cursor
            && *highlights == other.highlights
            && *background == other.background
            && *glide == other.glide
            && *bar == other.bar
    }
}

/// A view's scrollbar as it is drawn: the track right of the grid,
/// physical px — none for a scroller drawn over the content — and the
/// thumb, while anything is held above the rows the view shows at the
/// bottom.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FrameBar {
    pub track_px: u32,
    pub thumb: Option<Thumb>,
}

/// Where the thumb stands along the grid's height, its top and its height
/// as fractions of it; whether it is drawn now, and in what colour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Thumb {
    pub top: f32,
    pub height: f32,
    pub shown: bool,
    pub color: Rgba,
}

/// A Frame's glide: where the view stands at any time, `segment` — physical
/// px from the Frame's first row's top to the view's top edge — until
/// `stop`, where it stands still, and the view's height, `rows` rows of
/// `row_px` each. The stop is the glide's in points, where the views
/// decide it: a segment in px alone would decay to its floor later.
/// `extent` is where the Frame's first row stands among the held ones: only
/// the thumb is cut from it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameGlide {
    pub segment: Segment,
    pub stop: Duration,
    pub rows: usize,
    pub row_px: f64,
    pub extent: ScrollExtent,
}

impl FrameGlide {
    /// Whether the glide still moves at `at`: until its stop.
    pub fn moving(&self, at: Duration) -> bool {
        at < self.stop
    }
}

/// One row: row `id.sub` of logical line `id.line`. A row cache keys by `id`
/// and keeps a row's instances only while its `cells` are equal: the same row
/// may have changed. Two rows are equal when they draw equal pixels: only
/// `id` and `cells` are compared.
#[derive(Clone, Debug)]
pub struct FrameRow {
    pub id: RowId,
    /// Where it starts in its line, in cells.
    pub start: u32,
    /// Where the next row of its line starts, shown or not; none when it is
    /// the line's last. Its cells may be more than it has of the line, or
    /// fewer.
    pub end: Option<u32>,
    /// It went on from the row above it with no line break between, though
    /// that one may be of the line before: a line may be held in parts.
    pub continues: bool,
    /// What it read as it was painted.
    pub print: RowPrint,
    /// The widths of its own cells, when composed text is laid over some of
    /// them; else its cells tell them.
    pub own_widths: Option<Box<[CellWidth]>>,
    pub cells: Vec<FrameCell>,
}

impl FrameRow {
    /// `cell` of a text composed laid over its own at `col`, if it has one.
    fn lay(&mut self, col: usize, cell: FrameCell) {
        if col < self.cells.len() {
            self.own_widths
                .get_or_insert_with(|| self.cells.iter().map(|own| own.width).collect());
            self.cells[col] = cell;
        }
    }

    /// Whether its own cell at `col` is a wide character's tail.
    pub(crate) fn tail_at(&self, col: usize) -> bool {
        let width = match &self.own_widths {
            Some(widths) => widths.get(col).copied(),
            None => self.cells.get(col).map(|cell| cell.width),
        };
        width == Some(CellWidth::WideTail)
    }
}

impl PartialEq for FrameRow {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && self.cells == other.cells
    }
}

impl Eq for FrameRow {}

/// One column of a row, every colour resolved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrameCell {
    pub text: CellText,
    pub width: CellWidth,
    pub fg: Rgba,
    pub bg: Rgba,
    pub style: CellStyle,
}

/// The grapheme a cell draws.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CellText {
    /// Nothing: a space, hidden text, the tail of a wide character.
    Blank,
    Char(char),
    /// A base character and its combining marks (VS16, ZWJ, accents), shaped
    /// as one cluster.
    Cluster(Box<str>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellWidth {
    Single,
    /// Its glyph spans this cell and the next.
    Wide,
    /// The second column of a wide character: no glyph of its own — its
    /// background and its lines (underline, overline, strike-through).
    WideTail,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CellStyle {
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub underline: Option<Underline>,
    /// SGR 53: a line along the cell's top, in its foreground.
    pub overline: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Underline {
    pub style: UnderlineStyle,
    pub color: Rgba,
}

/// SGR 4's styles: 4:1 single (and plain 4), 4:2 double (and 21), 4:3 curly,
/// 4:4 dotted, 4:5 dashed — and dashed for every cell of an OSC 8 link.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnderlineStyle {
    Single,
    Double,
    Curly,
    Dotted,
    Dashed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameCursor {
    /// The frame row and column it stands on.
    pub row: u16,
    pub col: u16,
    /// 2 on a wide character.
    pub columns: u16,
    pub shape: CursorShape,
    pub color: Rgba,
}

/// How the cursor is drawn: as the program shapes it (DECSCUSR) in a view
/// with the focus, and hollow — an outline of its cell — in one without.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorShape {
    Block,
    Underline,
    Beam,
    Hollow,
}

/// How a view draws its terminal's cursor: in the shape the program gives
/// it while the view has the focus — shown in the blink's on phase, not in
/// its off one — and hollow while it has not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorLook {
    Focused { on: bool },
    Unfocused,
}

/// A cell of a Frame: its row and its column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Caret {
    pub row: u16,
    pub col: u16,
}

/// Columns `start_col..end_col` (half-open) of one frame row, tinted or
/// underlined in `color`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameSpan {
    pub row: u16,
    pub start_col: u16,
    pub end_col: u16,
    pub color: Rgba,
    pub look: SpanLook,
}

/// How a span is drawn on its cells: a tint over the whole cell and its
/// glyph, a tint over the whole cell under its glyph, or a line along its
/// bottom (the link under the pointer, as xterm draws it — on an OSC 8
/// link, over its cells' dashes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpanLook {
    Tint,
    /// Over the cell's background and lines, under its glyph: the
    /// selection on a block cursor's cells, laid over the block.
    TintUnderGlyph,
    Underline,
}

// ---- the builder's inputs ----

/// What a view lays over the screen it shows: its search's hits on the
/// visible rows, then its other highlighted runs, the cursor's look, the
/// text an input method composes at the cursor and has not committed, and
/// its scrollbar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Overlay<'a> {
    pub found: Option<&'a [Highlight]>,
    pub highlights: &'a [Highlight],
    pub cursor: CursorLook,
    pub preedit: Option<&'a str>,
    pub bar: Bar,
}

impl<'a> Overlay<'a> {
    /// Its highlighted runs, the search's hits first.
    fn runs(&self) -> impl Iterator<Item = &'a Highlight> {
        self.found
            .unwrap_or_default()
            .iter()
            .chain(self.highlights)
    }
}

/// How a view draws its scrollbar: its track's width, physical px; whether
/// its thumb shows now; and the least part of the grid's height the thumb
/// takes, so a long history leaves it something to grab.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bar {
    pub track_px: u32,
    pub shown: bool,
    pub least: f32,
}

/// Which of the held rows a Frame shows, as many as its view is tall.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Viewport {
    /// The newest rows: the live screen, as the program drew it — with the
    /// history above it in a view taller than the screen, cut at its top in
    /// a shorter one.
    Bottom,
    /// History: row `top` in the first row, drawn `offset_px` physical px
    /// above the pane's top edge. Whoever makes one splits a pixel scroll
    /// position into whole rows (`top`) and the rest (`offset_px`), so
    /// `offset_px` is below one cell's height: the builder, which knows no
    /// cell size, takes it as it is.
    At { top: RowId, offset_px: f32 },
    /// A glide from where `At { top, offset_px }` stands, along `segment`
    /// (physical px, its offset counted from that place, positive toward
    /// newer rows) until `stop`, over rows of `row_px`: every row it passes
    /// over, to where it stops, is held in the Frame.
    Glide {
        top: RowId,
        offset_px: f32,
        segment: Segment,
        stop: Duration,
        row_px: f64,
    },
}

/// A highlighted run of text from `start` to `end`, in the `shape` it is
/// read in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Highlight {
    pub kind: HighlightKind,
    pub start: TextPoint,
    pub end: TextPoint,
    pub shape: Shape,
}

impl Highlight {
    /// Whether it covers anything: a rectangle some columns, a run some
    /// cells.
    pub fn has(&self) -> bool {
        match self.shape {
            Shape::Linear => self.start != self.end,
            Shape::Rect => self.start.col != self.end.col,
        }
    }
}

/// How a highlight's two points bound it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// In reading order: the start included, the end not.
    Linear,
    /// A rectangle at the view's width: on every row from the one holding
    /// the upper point to the one holding the lower, the same columns, from
    /// the left point's to the right one's.
    Rect,
}

/// What a highlight is; its colour and its look come from its kind: the
/// found text, the one the search stands on, the selection — tints, in
/// the theme's colours — and the link under the pointer, underlined in the
/// theme's foreground.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HighlightKind {
    Found,
    FoundCurrent,
    Selection,
    Link,
}

/// A place in the text: a logical line and a cell of it, counted along the
/// whole line, which means the same text at every width.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct TextPoint {
    pub line: LineNo,
    pub col: u32,
}

impl Frame {
    /// How far up its rows are drawn, physical px: its offset in whole pixels.
    /// Off the pixel grid every glyph would be blurred. What is on screen
    /// under a pointer is told by it too.
    pub fn shift_px(&self) -> f32 {
        self.offset_px.round()
    }

    /// The grid it is drawn at, in whole cells: the columns of its first row
    /// by the screen's rows, without the extra row a sub-row offset adds.
    pub fn grid(&self) -> Grid {
        let cols = self.rows.first().map_or(0, |row| row.cells.len());
        let extra = usize::from(self.offset_px > 0.0);
        Grid {
            cols: build::to_u16(cols),
            rows: build::to_u16(self.rows.len().saturating_sub(extra)),
        }
    }
}

#[cfg(test)]
mod tests;
