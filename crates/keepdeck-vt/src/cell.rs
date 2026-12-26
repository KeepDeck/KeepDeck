//! A screen cell and a row of them.

use std::sync::Arc;

use crate::{width, CellFlags, TermColor};

/// The marker of an empty cell's text: a cell never written, erased, a blank
/// a wide pair left, padding after a wide cluster, or a wide cluster's
/// spacer. NUL is never printed, so no cluster starts with it.
const EMPTY: char = '\0';

/// One column of the screen: a grapheme cluster (or nothing) and how it is
/// drawn.
#[derive(Debug, PartialEq, Default)]
pub struct Cell {
    /// The cluster's first code point, or `EMPTY`.
    ch: char,
    fg: TermColor,
    bg: TermColor,
    flags: CellFlags,
    /// What few cells carry.
    extra: Option<Box<CellExtra>>,
}

// A row clones a cell for every blank it writes and every cell it copies:
// what every cell holds is cloned inline wherever that happens, and the rare
// extra apart, so the hot loops do not hang on how the compiler splits the
// crate into units.
impl Clone for Cell {
    #[inline]
    fn clone(&self) -> Self {
        Self {
            ch: self.ch,
            fg: self.fg,
            bg: self.bg,
            flags: self.flags,
            extra: self.extra.as_deref().map(clone_extra),
        }
    }
}

#[cold]
#[inline(never)]
fn clone_extra(extra: &CellExtra) -> Box<CellExtra> {
    Box::new(extra.clone())
}

#[derive(Debug, Clone, PartialEq, Default)]
struct CellExtra {
    /// The cluster's code points after the first.
    joined: Vec<char>,
    underline_color: Option<TermColor>,
    hyperlink: Option<Arc<str>>,
}

impl Cell {
    /// A cell with these attributes: `ch` `EMPTY` for an empty one.
    pub(crate) fn new(
        ch: char,
        fg: TermColor,
        bg: TermColor,
        flags: CellFlags,
        underline_color: Option<TermColor>,
        hyperlink: Option<Arc<str>>,
    ) -> Self {
        let extra = (underline_color.is_some() || hyperlink.is_some()).then(|| {
            Box::new(CellExtra {
                joined: Vec::new(),
                underline_color,
                hyperlink,
            })
        });
        Self {
            ch,
            fg,
            bg,
            flags,
            extra,
        }
    }

    /// The marker of an empty cell's text, for building one.
    pub(crate) const EMPTY: char = EMPTY;

    /// The cluster's first code point; a space for an empty cell.
    pub fn base(&self) -> char {
        if self.ch == EMPTY {
            ' '
        } else {
            self.ch
        }
    }

    /// The cluster's other code points: marks, selectors, joiners.
    pub fn joined(&self) -> &[char] {
        self.extra.as_ref().map_or(&[], |extra| &extra.joined)
    }

    pub fn fg(&self) -> TermColor {
        self.fg
    }

    pub fn bg(&self) -> TermColor {
        self.bg
    }

    pub fn flags(&self) -> CellFlags {
        self.flags
    }

    /// The underline's own colour (SGR 58); `None` draws it in the text's.
    pub fn underline_color(&self) -> Option<TermColor> {
        self.extra.as_ref().and_then(|extra| extra.underline_color)
    }

    /// Whether to draw the OSC 8 decoration, even on a display-only cell.
    pub fn has_hyperlink(&self) -> bool {
        self.flags.contains(CellFlags::LINK_MARKER) || self.hyperlink().is_some()
    }

    /// The actual OSC 8 URI. Display-only cells omit it.
    pub fn hyperlink(&self) -> Option<&str> {
        self.extra
            .as_ref()
            .and_then(|extra| extra.hyperlink.as_deref())
    }

    /// Whether `other` is this cell but for where their links go: both have
    /// one or neither does, a display-only cell's marker telling it too.
    pub(crate) fn same_but_address(&self, other: &Self) -> bool {
        self.but_address() == other.but_address()
    }

    /// All the cell is made of but its link's address. No field is passed
    /// over: one more of them does not compile until it is compared here.
    fn but_address(&self) -> impl PartialEq + '_ {
        let Self {
            ch,
            fg,
            bg,
            flags,
            extra,
        } = self;
        let (joined, underline_color, link): (&[char], _, _) = match extra.as_deref() {
            None => (&[], None, false),
            Some(CellExtra {
                joined,
                underline_color,
                hyperlink,
            }) => (joined.as_slice(), *underline_color, hyperlink.is_some()),
        };
        let link = link || flags.contains(CellFlags::LINK_MARKER);
        let mut flags = *flags;
        flags.set(CellFlags::LINK_MARKER, false);
        (*ch, *fg, *bg, flags, joined, underline_color, link)
    }

    /// Whether the cell holds a cluster. A printed space does; an empty cell
    /// does not (xterm's `hasContent`).
    pub(crate) fn has_content(&self) -> bool {
        self.ch != EMPTY
    }

    pub(crate) fn is_wide(&self) -> bool {
        self.flags.wide_char()
    }

    pub(crate) fn is_spacer(&self) -> bool {
        self.flags.wide_char_spacer()
    }

    /// The columns xterm gives the cell (`getWidth`): 2 for a wide head, 0
    /// for a spacer, 1 otherwise.
    pub(crate) fn width(&self) -> usize {
        if self.is_wide() {
            2
        } else if self.is_spacer() {
            0
        } else {
            1
        }
    }

    pub(crate) fn flags_mut(&mut self) -> &mut CellFlags {
        &mut self.flags
    }

    /// The cluster's code points, in order.
    pub(crate) fn cluster(&self) -> impl Iterator<Item = char> + '_ {
        let first = self.has_content().then_some(self.ch);
        first.into_iter().chain(self.joined().iter().copied())
    }

    /// The columns the cluster takes on a row of `cols` (`width::span`).
    pub(crate) fn span(&self, cols: usize) -> usize {
        width::span(&self.cluster().collect::<String>(), cols)
    }

    /// The cell's one byte when it holds one ASCII code point and carries
    /// no underline colour or link: most text.
    pub(crate) fn ascii(&self) -> Option<u8> {
        (self.extra.is_none() && self.ch != EMPTY && self.ch.is_ascii()).then_some(self.ch as u8)
    }

    /// How many code points the cluster holds.
    pub(crate) fn cluster_len(&self) -> usize {
        usize::from(self.has_content()) + self.joined().len()
    }

    /// Adds `c` to the cell's cluster.
    pub(crate) fn join(&mut self, c: char) {
        self.extra.get_or_insert_with(Box::default).joined.push(c);
    }

    /// A cell in this one's attributes holding `cluster`: its first code
    /// point, the rest joined. No code point leaves it empty.
    pub(crate) fn holding(&self, mut cluster: impl Iterator<Item = char>) -> Self {
        let mut cell = Self {
            ch: cluster.next().unwrap_or(EMPTY),
            ..self.clone()
        };
        for c in cluster {
            cell.join(c);
        }
        cell
    }
}

/// A row of the screen, or of the history above it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Row {
    cells: Vec<Cell>,
    /// This row continues the one above: the line wrapped into it.
    wrapped: bool,
    /// Its cells, its `wrapped` flag or its place changed since the last
    /// take of changes.
    changed: bool,
    /// Its `wrapped` flag changed since the last take: the lines below it
    /// may have other numbers.
    rewrapped: bool,
    /// What [`filled`](Self::filled) answers once the row's cells alone do
    /// not tell it: they were written at another width, or came back from the
    /// history. None since a cell was written.
    filled: Option<bool>,
    /// How many of its cells its line has, once the line is cut below it: the
    /// row there, which goes on with the line, tells it. None before that.
    given: Option<u16>,
}

impl Row {
    /// `cols` copies of `fill`.
    pub(crate) fn new(cols: usize, fill: &Cell, wrapped: bool) -> Self {
        Self {
            cells: vec![fill.clone(); cols],
            wrapped,
            changed: true,
            rewrapped: false,
            filled: None,
            given: None,
        }
    }

    /// A row of `cells`, changed.
    pub(crate) fn of(cells: Vec<Cell>, wrapped: bool) -> Self {
        Self {
            cells,
            wrapped,
            changed: true,
            rewrapped: false,
            filled: None,
            given: None,
        }
    }

    pub fn cells(&self) -> &[Cell] {
        &self.cells
    }

    /// Whether this row continues the one above it (it holds the rest of a
    /// line that wrapped).
    pub fn wrapped(&self) -> bool {
        self.wrapped
    }

    pub(crate) fn cells_mut(&mut self) -> &mut Vec<Cell> {
        self.written();
        &mut self.cells
    }

    /// Its cells are written: they changed, and tell themselves whether they
    /// fill the row.
    fn written(&mut self) {
        self.changed = true;
        self.filled = None;
        self.given = None;
    }

    /// Whether the row was full when its cells were written: its last
    /// cluster, padding included, ended at its last column. A change of the
    /// width keeps the answer. For a line it is asked of its last row.
    pub(crate) fn filled(&self) -> bool {
        self.filled.unwrap_or_else(|| {
            let cols = self.cells.len();
            cols > 0 && self.covered_len(cols) == cols
        })
    }

    /// Gives the row the answer of the one its line ended in before: the
    /// line was laid out again.
    pub(crate) fn keep_filled(&mut self, filled: bool) {
        self.filled = Some(filled);
    }

    /// How many of its cells its line has at least, whatever they hold: none
    /// unless the line is cut below it.
    pub(crate) fn given(&self) -> usize {
        self.given.map_or(0, usize::from)
    }

    /// Its line is cut below it and has its first `given` cells.
    pub(crate) fn keep_given(&mut self, given: usize) {
        self.given = u16::try_from(given).ok();
    }

    pub(crate) fn set_wrapped(&mut self, wrapped: bool) {
        if self.wrapped != wrapped {
            self.changed = true;
            self.rewrapped = true;
            self.wrapped = wrapped;
        }
    }

    pub(crate) fn mark(&mut self) {
        self.changed = true;
    }

    pub(crate) fn take_changed(&mut self) -> bool {
        std::mem::take(&mut self.changed)
    }

    pub(crate) fn take_rewrapped(&mut self) -> bool {
        std::mem::take(&mut self.rewrapped)
    }

    /// Every cell becomes `fill` and the row no longer wraps; it keeps its
    /// allocation.
    pub(crate) fn reset(&mut self, cols: usize, fill: &Cell, wrapped: bool) {
        self.cells.clear();
        self.cells.resize(cols, fill.clone());
        self.rewrapped |= self.wrapped != wrapped;
        self.wrapped = wrapped;
        self.written();
    }

    /// xterm's `getTrimmedLength`: the column after the last cell with
    /// content, counting a wide head's spacer.
    pub(crate) fn trimmed_len(&self) -> usize {
        self.cells
            .iter()
            .rposition(Cell::has_content)
            .map_or(0, |at| at + self.cells[at].width())
    }

    /// The column after the last cluster of its first `cols` cells, the
    /// cluster's padding included.
    pub(crate) fn covered_len(&self, cols: usize) -> usize {
        let cells = &self.cells[..cols];
        cells
            .iter()
            .rposition(Cell::has_content)
            .map_or(0, |at| match &cells[at] {
                head if head.width() == 2 => (at + head.span(cols)).min(cols),
                _ => at + 1,
            })
    }

    /// Cells `start..end` are about to be written: a wide pair the write cuts
    /// in half loses its other half too, which becomes `blank`. No cell is
    /// ever left half a pair.
    pub(crate) fn cut_pairs(&mut self, start: usize, end: usize, blank: &Cell) {
        let cells = &mut self.cells;
        if start > 0 && cells.get(start - 1).is_some_and(Cell::is_wide) {
            cells[start - 1] = blank.clone();
        }
        if end < cells.len() && cells[end - 1].is_wide() {
            cells[end] = blank.clone();
        }
        self.written();
    }

    /// `replaceCells`: cells `start..end` become `fill`; with `respect_protect`
    /// protected cells stay (DECSED, DECSEL).
    pub(crate) fn replace_cells(
        &mut self,
        start: usize,
        end: usize,
        fill: &Cell,
        respect_protect: bool,
    ) {
        let len = self.cells.len();
        let end = end.min(len);
        if start >= end {
            return;
        }
        let kept = |cell: &Cell| respect_protect && cell.flags.protected();
        if start > 0 && self.cells[start - 1].is_wide() && !kept(&self.cells[start - 1]) {
            self.cells[start - 1] = fill.clone();
        }
        if end < len && self.cells[end - 1].is_wide() && !kept(&self.cells[end]) {
            self.cells[end] = fill.clone();
        }
        for cell in &mut self.cells[start..end] {
            if !kept(cell) {
                *cell = fill.clone();
            }
        }
        self.written();
    }

    /// `insertCells`: `n` cells of `fill` go in at `pos`; the cells pushed
    /// past the end leave. A pair cut at `pos` or at the end is blanked.
    pub(crate) fn insert_cells(&mut self, pos: usize, n: usize, fill: &Cell) {
        let len = self.cells.len();
        let pos = pos % len;
        if pos > 0 && self.cells[pos - 1].is_wide() {
            // The pair's head goes, and its spacer with it: moved right it
            // would be a tail with no head.
            self.cells[pos - 1] = fill.clone();
            self.cells[pos] = fill.clone();
        }
        let n = n.min(len - pos);
        self.cells[pos..].rotate_right(n);
        for cell in &mut self.cells[pos..pos + n] {
            *cell = fill.clone();
        }
        if self.cells[len - 1].is_wide() {
            self.cells[len - 1] = fill.clone();
        }
        self.written();
    }

    /// `deleteCells`: `n` cells leave at `pos` and `fill` comes in at the end.
    /// A pair cut at `pos` is blanked.
    pub(crate) fn delete_cells(&mut self, pos: usize, n: usize, fill: &Cell) {
        let len = self.cells.len();
        let pos = pos % len;
        let n = n.min(len - pos);
        self.cells[pos..].rotate_left(n);
        for cell in &mut self.cells[len - n..] {
            *cell = fill.clone();
        }
        if pos > 0 && self.cells[pos - 1].is_wide() {
            self.cells[pos - 1] = fill.clone();
        }
        if self.cells[pos].is_spacer() {
            self.cells[pos] = fill.clone();
        }
        self.written();
    }

    /// Every cell becomes `fill`; with `respect_protect` protected cells stay.
    pub(crate) fn fill(&mut self, fill: &Cell, respect_protect: bool) {
        let end = self.cells.len();
        self.replace_cells(0, end, fill, respect_protect);
    }

    /// The row takes `cols` cells: new ones are `fill`; a cut that leaves a
    /// wide head at the end blanks it. Whether it was full is kept, but a row
    /// whose text is cut was not: the text after it does not follow what is
    /// left.
    pub(crate) fn resize(&mut self, cols: usize, fill: &Cell) {
        if cols == self.cells.len() {
            return;
        }
        self.filled = Some(self.trimmed_len() <= cols && self.filled());
        self.cells.resize(cols, fill.clone());
        if self.cells.last().is_some_and(Cell::is_wide) {
            self.cells[cols - 1] = fill.clone();
        }
        self.changed = true;
    }
}
