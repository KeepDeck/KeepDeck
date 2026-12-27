//! The word under a pointer, read along the pieces its line is held in.
//!
//! - **Past its own piece** it is followed only from the edge it reaches, and
//!   only into a piece that goes on with no line break between: the piece
//!   after the edge tells that itself. A word inside its piece has no other
//!   read for it.
//! - **On the alternate screen** each row is a piece, and one goes on from the
//!   row above even after a program erased the end of that: the text above has
//!   to reach the edge too ([`short`]), but for the cells a wide cluster left
//!   there when it went to the next row ([`gap`]).
//! - **A line break the frame shows** takes no record to tell it again, while
//!   the screen is of the frame's revision: where the next piece is not in
//!   memory, the word ends there.
//! - **Between the steps** are kept, of the history alone, the word in its own
//!   piece and how far it goes each way ([`Reach`]): no text, and no piece is
//!   read twice for it. The live screen's piece is read anew each time.
//! - **It stands** on the row that ends it too, where that one is of another
//!   piece: were it otherwise, the word might go on there. Where the frame
//!   drew a line break the screen has none now, or the other way round, what
//!   is read is not the word that was seen.

use std::ops::ControlFlow;

use keepdeck_vt::{LineNo, LineText, Toward, VtEmulator};

use super::{beside, Lines, Moment, Seen, Untold};
use crate::domain::display::Drawn;
use crate::domain::frame::TextPoint;
use crate::domain::pointer::Place;
use crate::domain::selection::{run_on, word_at, Unit, Word, LINE_END};

/// A reading of the word under a pointer.
#[derive(Clone, Debug)]
pub struct WordRead {
    seen: Seen,
    /// The revision the frame was made at.
    drawn: u64,
    row: Unit,
    cell: u32,
    /// What the history's piece under the pointer has.
    own: Option<Own>,
    older: Reach,
    newer: Reach,
    lines: Lines,
}

/// The word in the piece under the pointer.
#[derive(Clone, Copy, Debug)]
struct Own {
    /// None past the view's last column.
    word: Option<Word>,
    /// The piece continues the one before it.
    continues: bool,
    /// The word reaches the end of the piece's text.
    ends: bool,
    /// The piece's [`gap`] and [`short`].
    gap: u32,
    short: u32,
}

impl WordRead {
    pub fn of(drawn: &Drawn, place: &Place) -> WordRead {
        let line = place.row.start.line;
        WordRead {
            // Which of them it stands on is known once it is read.
            seen: Seen::of(drawn, place, |_| true),
            drawn: drawn.source.revision,
            row: place.row,
            cell: place.word_cell(u32::from(drawn.source.cols)),
            own: None,
            older: Reach::of(line, Toward::Older),
            newer: Reach::of(line, Toward::Newer),
            lines: Lines::default(),
        }
    }

    /// The word, read on `screen` as it is `now`; none past the view's last
    /// column.
    pub fn step(&mut self, screen: &mut VtEmulator, now: Moment) -> Result<Option<Word>, Untold> {
        let line = self.row.start.line;
        if self.seen.begin(screen, now)? {
            self.own = None;
            self.older = Reach::of(line, Toward::Older);
            self.newer = Reach::of(line, Toward::Newer);
            self.lines = Lines::default();
        }
        let own = self.own(screen)?;
        let under = self.seen.under;
        self.seen
            .check(screen, |index, _| index == under, |_| true)?;
        // Spaces stay on their row.
        let Some(word) = own.word.filter(|word| !word.blank) else {
            return Ok(own.word);
        };
        let mut unit = word.unit;
        let (mut from, mut to) = (unit.start, unit.end);
        if unit.start.col == 0 {
            if self.seen.tears(line, own.continues) {
                return Err(Untold::Changed);
            }
            if own.continues {
                let older = self
                    .older
                    .go(screen, &mut self.lines, &self.seen, own.gap, false)?;
                unit.start = older.end.unwrap_or(unit.start);
                from = older.stands.unwrap_or(from);
            }
        }
        if own.ends {
            let current = now.revision == self.drawn;
            let newer = self
                .newer
                .go(screen, &mut self.lines, &self.seen, own.short, current)?;
            unit.end = newer.end.unwrap_or(unit.end);
            to = newer.stands.unwrap_or(to);
        }
        // A word goes on into the next row while nothing there ends it.
        self.seen.check(
            screen,
            |index, row| index == under || row.touches(from, to),
            |_| true,
        )?;
        // Some of it may have been evicted since it was read.
        let first = TextPoint {
            line: screen.view().first(),
            col: 0,
        };
        unit.start = unit.start.max(first);
        Ok(Some(Word { unit, ..word }))
    }

    /// Reads the word in the piece under the pointer, unless it is kept.
    fn own(&mut self, screen: &mut VtEmulator) -> Result<Own, Untold> {
        if let Some(own) = self.own {
            return Ok(own);
        }
        let (row, cell, cols) = (self.row, self.cell, u32::from(self.seen.cols));
        let line = row.start.line;
        let (live, width) = (screen.view().live(), screen.view().cols() as u32);
        let mut own = None;
        self.lines.follow(screen, line, Toward::Newer, |_, text| {
            let word = word_at(text, line, cell, row, cols);
            own = Some(Own {
                word,
                continues: text.continues(),
                ends: word.is_some_and(|word| word.unit.end.col == text.cell_at(text.text().len())),
                gap: gap(text),
                short: short(text, line < live, width),
            });
            ControlFlow::Break(())
        })?;
        let own = own.ok_or(Untold::Changed)?;
        if line < live {
            self.own = Some(own);
        }
        Ok(own)
    }
}

/// The cells a cluster at the start of `text` leaves empty before it when it
/// does not fit there: one less than it takes.
fn gap(text: &LineText<'_>) -> u32 {
    let first = text.clusters().next();
    first.map_or(0, |first| first.cells.end - first.cells.start - 1)
}

/// How many cells short of the edge the text of a piece ends, the next piece's
/// [`gap`] at most when that goes on from it. One of the `history` was divided
/// from the next where the line went on, and its row need not have been full:
/// none. Else it is a row of the alternate screen, `width` wide; one that lost
/// its end to a narrower screen is short of any.
fn short(text: &LineText<'_>, history: bool, width: u32) -> u32 {
    if history || text.filled() {
        return 0;
    }
    match width.saturating_sub(text.cell_at(text.text().len())) {
        0 => u32::MAX,
        free => free,
    }
}

/// How far a word goes past its own piece one way.
#[derive(Clone, Copy, Debug)]
struct Reach {
    toward: Toward,
    /// The farthest piece it has text of, or its own.
    edge: LineNo,
    /// Where it ends in that piece; none in its own.
    end: Option<TextPoint>,
    /// As far as the rows it stands on go; none for those of its own piece.
    stands: Option<TextPoint>,
    /// What the farthest piece has at the edge the word comes to: its [`gap`]
    /// toward older ones, how [`short`] it is toward newer; none for its own.
    side: Option<u32>,
    /// It ends there: no other piece is to be read.
    over: bool,
}

impl Reach {
    /// From piece `line`, its own, whose edge it reaches.
    fn of(line: LineNo, toward: Toward) -> Reach {
        Reach {
            toward,
            edge: line,
            end: None,
            stands: None,
            side: None,
            over: false,
        }
    }

    /// Past piece `at`, of the same line as the one before, which has `side`
    /// at the edge between them; `short` is how short the piece is.
    fn pass(&mut self, at: LineNo, text: &LineText<'_>, side: u32, short: u32) {
        let point = |col| TextPoint { line: at, col };
        let gap = gap(text);
        let (meet, next) = match self.toward {
            Toward::Older => (short <= side, gap),
            Toward::Newer => (side <= gap, short),
        };
        let Some(run) = run_on(text, self.toward).filter(|_| meet) else {
            // A separator stands at the edge, or cells erased there.
            self.stands = Some(point(match self.toward {
                Toward::Older => LINE_END,
                Toward::Newer => 0,
            }));
            self.over = true;
            return;
        };
        self.edge = at;
        self.end = Some(point(run.edge));
        self.stands = self.end;
        self.side = Some(next);
        self.over = !run.all || (self.toward == Toward::Older && !text.continues());
    }

    /// Goes on to where the word ends that way. What it passed of the history
    /// is kept for the next time, when a record has to be loaded first; what
    /// it passed of the live screen is not. `own` is what its own piece has at
    /// its edge. With `current`, the screen is of the revision `seen` was drawn
    /// at.
    fn go(
        &mut self,
        screen: &mut VtEmulator,
        lines: &mut Lines,
        seen: &Seen,
        own: u32,
        current: bool,
    ) -> Result<Reach, Untold> {
        let (live, width) = (screen.view().live(), screen.view().cols() as u32);
        let toward = self.toward;
        let mut now = *self;
        let Some(from) = beside(now.edge, toward).filter(|_| !now.over) else {
            return Ok(now);
        };
        let mut torn = false;
        let read = lines.pieces(screen, from, toward, |at, text| {
            torn = seen.tears(at, text.continues());
            if torn {
                return ControlFlow::Break(());
            }
            if toward == Toward::Older || text.continues() {
                let side = now.side.unwrap_or(own);
                now.pass(at, text, side, short(text, at < live, width));
            } else {
                now.over = true;
            }
            if at < live {
                *self = now;
            }
            if now.over {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        });
        if torn {
            return Err(Untold::Changed);
        }
        match read {
            Err(Untold::Need(_)) if current && toward == Toward::Newer && seen.breaks(now.edge) => {
                Ok(now)
            }
            Err(untold) => Err(untold),
            Ok(_) => Ok(now),
        }
    }
}
