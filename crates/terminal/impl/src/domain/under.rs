//! The word and the line under a pointer, read on the screen by parts: a
//! part of the history may not be in memory, and the reading goes on once it
//! is loaded.
//!
//! - **What was seen decides.** The answer is of the frame the pointer was
//!   over: it is given only while the rows of that frame it stands on are
//!   the same ([`Seen`]). One of them otherwise, and no part of it is given.
//! - **A word** stands on every row it reaches, the one past its end too
//!   when it ends where its row does: there it would go on. All of them read
//!   as they were drawn.
//! - **A line** stands on its rows being where they were; only the one under
//!   the pointer has to read the same, as a program may be writing on the
//!   rest.
//! - **Between the parts** only numbers are kept: how far the reading came,
//!   and which rows were found the same. What the history holds stays as it
//!   is until the screen is of another revision, when all is read again; the
//!   live screen's part is read anew each time, so an answer's is of one
//!   moment.
//! - **A frame being printed again** after a wipe has its lines' numbers for
//!   a while only: nothing is read until it is closed.

use std::ops::ControlFlow;

use keepdeck_vt::{LineNo, Need, RowId, ScanStop, Toward, VtEmulator};

use super::display::Drawn;
use super::frame::{RowPrint, TextPoint};
use super::pointer::Place;
use super::selection::{word_at, Unit, Word, LINE_END};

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
    print: RowPrint,
    /// It was found the same in the history, which keeps it so.
    kept: bool,
}

/// What of a frame an answer may stand on, with the frame let go: its rows,
/// the one under the pointer among them.
#[derive(Clone, Debug)]
struct Seen {
    buffer: u64,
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
                print: row.print,
                kept: false,
            });
        }
        Seen {
            buffer: drawn.source.buffer,
            cols: drawn.source.cols,
            rows,
            under,
            revision: None,
        }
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
            let now = view.row_of(row.id).map_err(Untold::Need)?;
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

/// A reading of the word under a pointer. Its line is of one record, so it
/// is read whole each time.
#[derive(Clone, Debug)]
pub struct WordRead {
    seen: Seen,
    row: Unit,
    cell: u32,
    /// Its line was held, and is waited for.
    awaited: bool,
}

impl WordRead {
    pub fn of(drawn: &Drawn, place: &Place) -> WordRead {
        let line = place.row.start.line;
        WordRead {
            seen: Seen::of(drawn, place, |at| at == line),
            row: place.row,
            cell: place.word_cell(u32::from(drawn.source.cols)),
            awaited: false,
        }
    }

    /// The word, read on `screen` as it is `now`; none past the view's last
    /// column.
    pub fn step(&mut self, screen: &mut VtEmulator, now: Moment) -> Result<Option<Word>, Untold> {
        if self.seen.begin(screen, now)? {
            self.awaited = false;
        }
        let (row, cell) = (self.row, self.cell);
        let (line, cols) = (row.start.line, u32::from(self.seen.cols));
        let mut read = None;
        let end = screen.try_scan(line, Toward::Newer, |at, text| {
            read = (at == line).then(|| word_at(text, line, cell, row, cols));
            ControlFlow::Break(())
        });
        let Some(word) = read else {
            return Err(match end {
                ControlFlow::Break(ScanStop::Need { need, from, .. }) if from == line => {
                    self.awaited = true;
                    Untold::Need(need)
                }
                _ if self.awaited => Untold::Lost,
                _ => Untold::Changed,
            });
        };
        // Spaces stay on their row; a word goes on into the next while
        // nothing there ends it.
        let spread = word.filter(|word| !word.blank).map(|word| word.unit);
        let under = self.seen.under;
        let stands = |index: usize, row: &Mark| {
            index == under
                || spread.is_some_and(|unit| {
                    row.start <= unit.end.col && unit.start.col <= row.end.unwrap_or(LINE_END)
                })
        };
        self.seen.check(screen, stands, |_| true)?;
        Ok(word)
    }
}

/// A reading of the whole line under a pointer, along the pieces it is held
/// in.
#[derive(Clone, Debug)]
pub struct LineRead {
    seen: Seen,
    line: LineNo,
    older: Walk,
    newer: Walk,
    /// The piece a record is being loaded for.
    awaited: Option<LineNo>,
}

impl LineRead {
    pub fn of(drawn: &Drawn, place: &Place) -> LineRead {
        let line = place.row.start.line;
        LineRead {
            seen: Seen::of(drawn, place, |_| true),
            line,
            older: Walk::older(line),
            newer: Walk::newer(line),
            awaited: None,
        }
    }

    /// The line, read on `screen` as it is `now`: from the start of its first
    /// piece held to the end of its last.
    pub fn step(&mut self, screen: &mut VtEmulator, now: Moment) -> Result<Unit, Untold> {
        if self.seen.begin(screen, now)? {
            self.older = Walk::older(self.line);
            self.newer = Walk::newer(self.line);
            self.awaited = None;
        }
        let under = self.seen.under;
        let own = |index: usize| index == under;
        self.seen.check(screen, |index, _| own(index), own)?;
        let first = self.older.go(screen, &mut self.awaited)?;
        let last = self.newer.go(screen, &mut self.awaited)?;
        let pieces = first..=last;
        self.seen
            .check(screen, |_, row| pieces.contains(&row.id.line), own)?;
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
        let end = screen.try_scan(line, Toward::Older, |at, text| {
            joins = at == line && text.continues();
            ControlFlow::Break(())
        });
        match end {
            ControlFlow::Break(ScanStop::Need { need, from, .. }) if from == line => {
                return Err(Untold::Need(need));
            }
            _ if !joins => return Err(Untold::Changed),
            _ => {}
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
            next: line.0.checked_add(1).map(LineNo),
            crossed: false,
        }
    }

    /// Past piece `at`, which `continues` the one before it or starts a line.
    fn pass(&mut self, at: LineNo, continues: bool) {
        self.next = match self.toward {
            Toward::Older => {
                self.edge = at;
                at.0.checked_sub(1).map(LineNo).filter(|_| continues)
            }
            Toward::Newer => {
                if continues {
                    self.edge = at;
                }
                at.0.checked_add(1).map(LineNo).filter(|_| continues)
            }
        };
    }

    /// Goes on to the line's end that way: its last piece held. What it
    /// passed of the history is kept for the next time, when a record has to
    /// be loaded first; what it passed of the live screen is not. A line that
    /// is not held ends it, and never the one beyond is taken for it; the one
    /// `awaited`, gone while its record was loaded, leaves the line untold.
    fn go(
        &mut self,
        screen: &mut VtEmulator,
        awaited: &mut Option<LineNo>,
    ) -> Result<LineNo, Untold> {
        let live = screen.view().live();
        let mut now = *self;
        let Some(from) = now.next else {
            return Ok(now.edge);
        };
        let end = screen.try_scan(from, self.toward, |at, text| {
            if now.next != Some(at) {
                return ControlFlow::Break(());
            }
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
        });
        if let ControlFlow::Break(ScanStop::Need { need, from, .. }) = end {
            if now.next == Some(from) {
                *awaited = Some(from);
                return Err(Untold::Need(need));
            }
        }
        if now.next.is_some() && now.next == *awaited {
            return Err(Untold::Lost);
        }
        Ok(now.edge)
    }
}
