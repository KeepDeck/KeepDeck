//! The word, the line and the link under a pointer, read on the screen by parts: a
//! part of the history may not be in memory, and the reading goes on once it
//! is loaded.
//!
//! - **What was seen decides.** The answer is of the frame the pointer was
//!   over: it is given only while the rows of that frame it stands on are
//!   the same ([`Seen`]). One of them otherwise, and no part of it is given.
//! - **A word** stands on every row it reaches, the one past its end too
//!   when it ends where its row does: there it would go on. All of them read
//!   as they were drawn. It goes on over the pieces its line is held in
//!   ([`word`]).
//! - **A line** stands on its rows being where they were; only the one under
//!   the pointer has to read the same, as a program may be writing on the
//!   rest. Once the screen is of another revision than the frame, all of them
//!   drawn have to: a history printed again may have another text there.
//! - **A link** stands on every row the text it was found in reaches
//!   ([`link`]).
//! - **Between the parts** are kept how far the reading came and which rows
//!   were found the same, and of a link the text around it: no line whole.
//!   What the history holds stays as it is until the screen is of another
//!   revision, when all is read again; the live screen's part is read anew
//!   each time, so an answer's is of one moment.
//! - **A frame being printed again** after a wipe has its lines' numbers for
//!   a while only: nothing is read until it is closed.

mod link;
mod word;

pub use link::{LinkRead, LinkTold};
pub use word::WordRead;

use std::ops::ControlFlow;

use keepdeck_vt::{LineNo, LineText, Need, RowId, ScanStop, Toward, VtEmulator};

use super::display::Drawn;
use super::frame::{RowPrint, TextPoint};
use super::links::LONGEST;
use super::pointer::Place;
use super::selection::{Kind, Unit, Word, LINE_END};

/// Why a reading has no answer. The first two wait: the same reading goes on
/// when asked again. The others are its end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Untold {
    /// This record has to be loaded first.
    Need(Need),
    /// The screen's frame has to be closed first.
    Open,
    /// The frame drawn does not show what is there now.
    Changed,
    /// What was waited for is not held any more.
    Lost,
}

/// The screen as the views last observed it: which of its buffers is shown,
/// and its revision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Moment {
    pub buffer: u64,
    pub revision: u64,
}

/// A row as it was drawn.
#[derive(Clone, Copy, Debug)]
struct Mark {
    id: RowId,
    start: u32,
    end: Option<u32>,
    /// Where the cells the view had of it end.
    seen: u32,
    /// It went on from the row above it with no line break between.
    continues: bool,
    print: RowPrint,
    /// It was found the same in the history, which keeps it so.
    kept: bool,
}

impl Mark {
    /// Whether what goes from `from` to `to` has cells on it, or ends where
    /// it starts, or starts where it ends.
    fn touches(&self, from: TextPoint, to: TextPoint) -> bool {
        let line = self.id.line;
        let start = TextPoint {
            line,
            col: self.start,
        };
        let end = TextPoint {
            line,
            col: self.end.unwrap_or(LINE_END),
        };
        start <= to && from <= end
    }

    /// Whether what goes to `to` comes to cells of it past those the view had:
    /// a view narrower than the screen cuts them off. Of a line's last row only
    /// `cut` tells that there may be some.
    fn hides(&self, to: TextPoint, cut: bool) -> bool {
        let hidden = TextPoint {
            line: self.id.line,
            col: self.seen,
        };
        self.end.map_or(cut, |end| self.seen < end) && hidden <= to
    }
}

/// What of a frame an answer may stand on, with the frame let go: its rows,
/// the one under the pointer among them.
#[derive(Clone, Debug)]
struct Seen {
    buffer: u64,
    cut_from: Option<LineNo>,
    /// The width its rows were laid out at.
    cols: u16,
    rows: Vec<Mark>,
    /// The row under the pointer, by its place in `rows`.
    under: usize,
    /// The revision what is kept was read at.
    revision: Option<u64>,
}

impl Seen {
    /// The rows of `drawn` that `wanted` takes; the one of `place` is always
    /// among them.
    fn of(drawn: &Drawn, place: &Place, wanted: impl Fn(LineNo) -> bool) -> Seen {
        let mut rows = Vec::new();
        let mut under = 0;
        for (index, row) in drawn.frame.rows.iter().enumerate() {
            if index == place.index {
                under = rows.len();
            } else if !wanted(row.id.line) {
                continue;
            }
            rows.push(Mark {
                id: row.id,
                start: row.start,
                end: row.end,
                seen: row.start.saturating_add(row.cells.len() as u32),
                continues: row.continues,
                print: row.print,
                kept: false,
            });
        }
        Seen {
            buffer: drawn.source.buffer,
            cut_from: drawn.source.cut_from,
            cols: drawn.source.cols,
            rows,
            under,
            revision: None,
        }
    }

    /// Whether line `line` went on from the line before it with no line break
    /// between, when it was drawn from its start; none when it was not.
    fn joins(&self, line: LineNo) -> Option<bool> {
        let start = RowId { line, sub: 0 };
        let row = self.rows.iter().find(|row| row.id == start);
        row.map(|row| row.continues)
    }

    /// Whether line `line` was drawn from its start, and went on there from the
    /// line before it with no line break between.
    fn continued(&self, line: LineNo) -> bool {
        self.joins(line) == Some(true)
    }

    /// Whether line `line`, which `continues` the one before it now or does
    /// not, was drawn otherwise.
    fn tears(&self, line: LineNo, continues: bool) -> bool {
        self.joins(line).is_some_and(|joins| joins != continues)
    }

    /// The row drawn after line `line`, when the line was drawn to its end.
    fn after(&self, line: LineNo) -> Option<&Mark> {
        let last = self.rows.iter().rposition(|row| row.id.line == line);
        last.filter(|&last| self.rows[last].end.is_none())
            .and_then(|last| self.rows.get(last + 1))
    }

    /// Whether a line break was drawn after line `line`.
    fn breaks(&self, line: LineNo) -> bool {
        self.after(line).is_some_and(|next| !next.continues)
    }

    /// Whether line `line` was drawn going on into the next one with no line
    /// break between.
    fn goes_on(&self, line: LineNo) -> bool {
        self.after(line).is_some_and(|next| next.continues)
    }

    /// Whether the frame, of which it took all the rows, had all of what goes
    /// from `from` to `to` on `screen`: no row past them is touched
    /// ([`Mark::touches`]), and of those touched no cell is hidden
    /// ([`Mark::hides`]). The history's rows are laid out at the view's width,
    /// but a row in history now may have been clipped on the live screen.
    fn covers(&self, screen: &VtEmulator, same: bool, from: TextPoint, to: TextPoint) -> bool {
        let (Some(top), Some(bottom)) = (self.rows.first(), self.rows.last()) else {
            return false;
        };
        // Where the row above ends, and the row below starts.
        let above = if top.start > 0 {
            Some(TextPoint {
                line: top.id.line,
                col: top.start,
            })
        } else {
            beside(top.id.line, Toward::Older).map(|line| TextPoint {
                line,
                col: LINE_END,
            })
        };
        let below = match bottom.end {
            Some(col) => Some(TextPoint {
                line: bottom.id.line,
                col,
            }),
            None => beside(bottom.id.line, Toward::Newer).map(|line| TextPoint { line, col: 0 }),
        };
        let within = above.is_none_or(|end| end < from) && below.is_none_or(|start| to < start);
        let view = screen.view();
        let narrow = usize::from(self.cols) < view.cols();
        let cut = |row: &Mark| {
            self.cut_from.is_some_and(|first| row.id.line >= first)
                || (narrow && !(same && row.id.line < view.live()))
        };
        let hidden = |row: &Mark| row.touches(from, to) && row.hides(to, cut(row));
        within && !self.rows.iter().any(hidden)
    }

    /// Whether the reading starts anew on `screen` as it is `now`: nothing
    /// read before stands.
    fn begin(&mut self, screen: &VtEmulator, now: Moment) -> Result<bool, Untold> {
        if now.buffer != self.buffer {
            return Err(Untold::Changed);
        }
        if screen.has_pending_frame() {
            return Err(Untold::Open);
        }
        let anew = self.revision.replace(now.revision) != Some(now.revision);
        if anew {
            for row in &mut self.rows {
                row.kept = false;
            }
        }
        Ok(anew)
    }

    /// Whether the rows `stands` takes, by their place, are on `screen` where
    /// they were drawn, and those `reads` takes read the same there. The
    /// history's come first: past them nothing has to be loaded, and the live
    /// ones are all looked at in one go.
    fn check(
        &mut self,
        screen: &VtEmulator,
        stands: impl Fn(usize, &Mark) -> bool,
        reads: impl Fn(usize) -> bool,
    ) -> Result<(), Untold> {
        let view = screen.view_for_step(usize::from(self.cols));
        let (first, live) = (view.first(), view.live());
        for (index, row) in self.rows.iter_mut().enumerate() {
            if !stands(index, row) {
                continue;
            }
            if row.id.line < first {
                return Err(Untold::Changed);
            }
            if row.kept {
                continue;
            }
            let now = view.row_of(row.id, LONGEST).map_err(Untold::Need)?;
            let same = now.is_some_and(|now| {
                now.start == row.start
                    && now.end == row.end
                    && (!reads(index) || row.print.matches(&now.row))
            });
            if !same {
                return Err(Untold::Changed);
            }
            row.kept = row.id.line < live;
        }
        Ok(())
    }
}

/// The number after `line`'s toward `toward`.
fn beside(line: LineNo, toward: Toward) -> Option<LineNo> {
    let next = match toward {
        Toward::Older => line.0.checked_sub(1),
        Toward::Newer => line.0.checked_add(1),
    };
    next.map(LineNo)
}

/// The way a reading goes along the lines, across the loads of their records.
#[derive(Clone, Copy, Debug, Default)]
struct Lines {
    /// The line a record is being loaded for.
    awaited: Option<LineNo>,
}

impl Lines {
    /// Has `visit` read line `from` and those after it toward `toward`, one
    /// by one, until it breaks: whether it did before a line that is not
    /// held. Never is the one beyond taken for that line; and the one waited
    /// for, gone while its record was loaded, leaves the reading untold.
    fn follow(
        &mut self,
        screen: &mut VtEmulator,
        from: LineNo,
        toward: Toward,
        visit: impl FnMut(LineNo, &LineText<'_>) -> ControlFlow<()>,
    ) -> Result<bool, Untold> {
        self.along(screen, from, toward, false, visit)
    }

    /// The same for a line's pieces, and for what goes on past them, from one
    /// of them on, or past it. The numbers may skip some: a change of the
    /// width gives those it takes to the screen anew. `visit` is given the
    /// next line held, and tells whether it goes on.
    fn pieces(
        &mut self,
        screen: &mut VtEmulator,
        from: LineNo,
        toward: Toward,
        visit: impl FnMut(LineNo, &LineText<'_>) -> ControlFlow<()>,
    ) -> Result<bool, Untold> {
        self.along(screen, from, toward, true, visit)
    }

    /// Reads on as [`follow`](Self::follow) does, past numbers no line has
    /// when it `skips` them, but for the one waited for.
    fn along(
        &mut self,
        screen: &mut VtEmulator,
        from: LineNo,
        toward: Toward,
        skips: bool,
        mut visit: impl FnMut(LineNo, &LineText<'_>) -> ControlFlow<()>,
    ) -> Result<bool, Untold> {
        let awaited = self.awaited;
        let is_next =
            |next: Option<LineNo>, at: LineNo| next == Some(at) || (skips && next != awaited);
        let mut next = Some(from);
        let mut broke = false;
        let end = screen.try_scan(from, toward, |at, text| {
            if !is_next(next, at) {
                return ControlFlow::Break(());
            }
            next = beside(at, toward);
            let flow = visit(at, text);
            broke = flow.is_break();
            flow
        });
        if broke {
            return Ok(true);
        }
        if let ControlFlow::Break(ScanStop::Need { need, from, .. }) = end {
            if is_next(next, from) {
                self.awaited = Some(from);
                return Err(Untold::Need(need));
            }
        }
        if next.is_some() && next == awaited {
            return Err(Untold::Lost);
        }
        Ok(false)
    }
}

/// What a selection takes whole where the pointer is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grain {
    Word,
    Line,
}

impl Grain {
    /// What a selection of `kind` takes; none by cells.
    pub fn of(kind: Kind) -> Option<Grain> {
        match kind {
            Kind::Cells => None,
            Kind::Words => Some(Grain::Word),
            Kind::Lines => Some(Grain::Line),
        }
    }

    /// The kind of a selection that takes it.
    pub fn kind(self) -> Kind {
        match self {
            Grain::Word => Kind::Words,
            Grain::Line => Kind::Lines,
        }
    }
}

/// What was read for a selection: the word, none past the view's last
/// column, or the line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Taken {
    Word(Option<Word>),
    Line(Unit),
}

/// A reading of what a selection takes under a pointer.
#[derive(Clone, Debug)]
pub enum TextRead {
    Word(WordRead),
    Line(LineRead),
}

impl TextRead {
    pub fn of(grain: Grain, drawn: &Drawn, place: &Place) -> TextRead {
        match grain {
            Grain::Word => TextRead::Word(WordRead::of(drawn, place)),
            Grain::Line => TextRead::Line(LineRead::of(drawn, place)),
        }
    }

    /// What it takes, read on `screen` as it is `now`.
    pub fn step(&mut self, screen: &mut VtEmulator, now: Moment) -> Result<Taken, Untold> {
        match self {
            TextRead::Word(read) => read.step(screen, now).map(Taken::Word),
            TextRead::Line(read) => read.step(screen, now).map(Taken::Line),
        }
    }
}

/// A reading of the whole line under a pointer, along the pieces it is held
/// in.
#[derive(Clone, Debug)]
pub struct LineRead {
    seen: Seen,
    /// The revision the frame was made at.
    drawn: u64,
    line: LineNo,
    older: Walk,
    newer: Walk,
    lines: Lines,
}

impl LineRead {
    pub fn of(drawn: &Drawn, place: &Place) -> LineRead {
        let line = place.row.start.line;
        LineRead {
            seen: Seen::of(drawn, place, |_| true),
            drawn: drawn.source.revision,
            line,
            older: Walk::older(line),
            newer: Walk::newer(line),
            lines: Lines::default(),
        }
    }

    /// The line, read on `screen` as it is `now`: from the start of its first
    /// piece held to the end of its last.
    pub fn step(&mut self, screen: &mut VtEmulator, now: Moment) -> Result<Unit, Untold> {
        if self.seen.begin(screen, now)? {
            self.older = Walk::older(self.line);
            self.newer = Walk::newer(self.line);
            self.lines = Lines::default();
        }
        let under = self.seen.under;
        let own = |index: usize| index == under;
        self.seen.check(screen, |index, _| own(index), own)?;
        let first = self.older.go(screen, &mut self.lines)?;
        let last = self.newer.go(screen, &mut self.lines)?;
        let pieces = first..=last;
        let revised = now.revision != self.drawn;
        self.seen.check(
            screen,
            |_, row| pieces.contains(&row.id.line),
            |index| revised || own(index),
        )?;
        self.rejoin(screen)?;
        Ok(Unit {
            start: TextPoint {
                // Some of it may have been evicted since it was read.
                line: first.max(screen.view().first()),
                col: 0,
            },
            end: TextPoint {
                line: last,
                col: LINE_END,
            },
        })
    }

    /// Whether the line still goes on from the older pieces kept, when it was
    /// on the live screen as they were read: a program may have written it
    /// over.
    fn rejoin(&mut self, screen: &mut VtEmulator) -> Result<(), Untold> {
        if !self.older.crossed {
            return Ok(());
        }
        let line = self.line;
        let mut joins = false;
        self.lines.follow(screen, line, Toward::Older, |_, text| {
            joins = text.continues();
            ControlFlow::Break(())
        })?;
        if !joins {
            return Err(Untold::Changed);
        }
        self.older.crossed = line >= screen.view().live();
        Ok(())
    }
}

/// How far along a line's pieces one way a reading came.
#[derive(Clone, Copy, Debug)]
struct Walk {
    toward: Toward,
    /// The farthest piece known to be the line's.
    edge: LineNo,
    /// The next to read; none once `edge` is the line's end that way.
    next: Option<LineNo>,
    /// It passed the live screen before what it keeps of the history.
    crossed: bool,
}

impl Walk {
    /// From `line` itself: whether it continues the one before is told by it.
    fn older(line: LineNo) -> Walk {
        Walk {
            toward: Toward::Older,
            edge: line,
            next: Some(line),
            crossed: false,
        }
    }

    /// From the piece after `line`: whether it continues it is told by that
    /// one.
    fn newer(line: LineNo) -> Walk {
        Walk {
            toward: Toward::Newer,
            edge: line,
            next: beside(line, Toward::Newer),
            crossed: false,
        }
    }

    /// Past piece `at`, which `continues` the one before it or starts a line.
    fn pass(&mut self, at: LineNo, continues: bool) {
        if continues || self.toward == Toward::Older {
            self.edge = at;
        }
        self.next = beside(at, self.toward).filter(|_| continues);
    }

    /// Goes on to the line's end that way: its last piece held. What it
    /// passed of the history is kept for the next time, when a record has to
    /// be loaded first; what it passed of the live screen is not.
    fn go(&mut self, screen: &mut VtEmulator, lines: &mut Lines) -> Result<LineNo, Untold> {
        let (live, toward) = (screen.view().live(), self.toward);
        let mut now = *self;
        let Some(from) = now.next else {
            return Ok(now.edge);
        };
        lines.pieces(screen, from, toward, |at, text| {
            now.pass(at, text.continues());
            if at < live {
                *self = now;
            } else {
                now.crossed = true;
            }
            match now.next {
                Some(_) => ControlFlow::Continue(()),
                None => ControlFlow::Break(()),
            }
        })?;
        Ok(now.edge)
    }
}
