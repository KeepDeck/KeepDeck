//! The word under a pointer, read along the pieces its line is held in.
//!
//! - **Past its own piece** it is followed only from the edge it reaches, and
//!   only into a piece that goes on with no line break between: the piece
//!   after the edge tells that itself. A word inside its piece has no other
//!   read for it.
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
                let older = self.older.go(screen, &mut self.lines, &self.seen, false)?;
                unit.start = older.end.unwrap_or(unit.start);
                from = older.stands.unwrap_or(from);
            }
        }
        if own.ends {
            let current = now.revision == self.drawn;
            let newer = self
                .newer
                .go(screen, &mut self.lines, &self.seen, current)?;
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
        let live = screen.view().live();
        let mut own = None;
        self.lines.follow(screen, line, Toward::Newer, |_, text| {
            let word = word_at(text, line, cell, row, cols);
            own = Some(Own {
                word,
                continues: text.continues(),
                ends: word.is_some_and(|word| word.unit.end.col == text.cell_at(text.text().len())),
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
            over: false,
        }
    }

    /// Past piece `at`, of the same line as the one before.
    fn pass(&mut self, at: LineNo, text: &LineText<'_>) {
        let point = |col| TextPoint { line: at, col };
        let Some(run) = run_on(text, self.toward) else {
            // What it starts or ends with there is a separator.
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
        self.over = !run.all || (self.toward == Toward::Older && !text.continues());
    }

    /// Goes on to where the word ends that way. What it passed of the history
    /// is kept for the next time, when a record has to be loaded first; what
    /// it passed of the live screen is not. With `current`, the screen is of
    /// the revision `seen` was drawn at.
    fn go(
        &mut self,
        screen: &mut VtEmulator,
        lines: &mut Lines,
        seen: &Seen,
        current: bool,
    ) -> Result<Reach, Untold> {
        let (live, toward) = (screen.view().live(), self.toward);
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
                now.pass(at, text);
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
