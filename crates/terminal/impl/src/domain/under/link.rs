//! The link under a pointer, or the one a click there opens, read by parts.
//!
//! - **The text around the cell** is all that is kept of the lines, from one
//!   character that ends a link to the next, on across the seams
//!   ([`links::seam`]): no more than [`links::LONGEST`] of it and
//!   [`links::MAPPED`] of where its cells are. Of the history it stays
//!   between the steps; the live screen's is read anew.
//! - **An address is whole or none.** Past those bounds, or where the line
//!   goes on from one that is not held any more, there is none. A program's
//!   own wrap leaves no mark of it: where the line before may have been one
//!   and is not held, what the text starts with may be the rest of an
//!   address, and is none either. The alternate screen's first row starts
//!   what it shows: no line was before it.
//! - **It stands on every row that text reaches**, the row past either end
//!   too when it may go on there: a row rewritten may have made the address
//!   shorter. All of them read as they were drawn.

use std::collections::BTreeMap;
use std::ops::ControlFlow;

use keepdeck_vt::{LineNo, Toward, VtEmulator};

use super::{beside, Lines, Moment, Seen, Untold};
use crate::domain::display::Drawn;
use crate::domain::frame::TextPoint;
use crate::domain::links::{self, find, At, Edges, Found, Part, TooLong};
use crate::domain::pointer::Place;
use crate::domain::selection::LINE_END;

/// A link read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkTold {
    pub found: Found,
    /// Every row it stands on was in the frame, so all of it was seen as it
    /// is; else some of it lies past the frame, and nothing drawn tells that
    /// it is what it was.
    pub whole: bool,
}

/// Where a link is looked for.
#[derive(Clone, Copy, Debug)]
enum Try {
    /// Written on this cell of the row by the program.
    Row(TextPoint),
    /// In the text around this cell.
    Text(TextPoint),
}

/// A reading of the link under a pointer.
#[derive(Clone, Debug)]
pub struct LinkRead {
    seen: Seen,
    /// The revision the frame was made at.
    drawn: u64,
    tries: Vec<Try>,
    /// How many of them found none. Those before stay so: they tell by the
    /// row under the pointer, which is the same at every step, or by the text
    /// the next one reads on.
    turn: usize,
    stretch: Option<Stretch>,
    lines: Lines,
}

impl LinkRead {
    /// Of the link on the very cell of `place`: what the pointer is over.
    pub fn over(drawn: &Drawn, place: &Place) -> LinkRead {
        let tries = place.cell.map(|cell| [Try::Row(cell), Try::Text(cell)]);
        LinkRead::of(drawn, place, tries.into_iter().flatten().collect())
    }

    /// Of the link a click at `place` opens: on its cell, else on one
    /// [`links::PAD`] from it along its row, those the program wrote first.
    pub fn near(drawn: &Drawn, place: &Place) -> LinkRead {
        let row = place.row.start.col..place.row.end.col;
        let cell = |col: Option<u32>| {
            let line = place.row.start.line;
            col.filter(|col| row.contains(col))
                .map(|col| TextPoint { line, col })
        };
        let spot = place.spot.map(|spot| spot.col);
        let on = cell(spot);
        let left = cell(spot.and_then(|col| col.checked_sub(links::PAD)));
        let right = cell(spot.and_then(|col| col.checked_add(links::PAD)));
        let tries = [
            on.map(Try::Row),
            on.map(Try::Text),
            left.map(Try::Row),
            right.map(Try::Row),
            left.map(Try::Text),
            right.map(Try::Text),
        ];
        LinkRead::of(drawn, place, tries.into_iter().flatten().collect())
    }

    fn of(drawn: &Drawn, place: &Place, tries: Vec<Try>) -> LinkRead {
        LinkRead {
            // Which of them it stands on is known once it is read.
            seen: Seen::of(drawn, place, |_| true),
            drawn: drawn.source.revision,
            tries,
            turn: 0,
            stretch: None,
            lines: Lines::default(),
        }
    }

    /// The link, read on `screen` as it is `now`.
    pub fn step(
        &mut self,
        screen: &mut VtEmulator,
        now: Moment,
    ) -> Result<Option<LinkTold>, Untold> {
        if self.seen.begin(screen, now)? {
            self.turn = 0;
            self.stretch = None;
            self.lines = Lines::default();
        }
        if let Some(stretch) = &mut self.stretch {
            stretch.forget_live();
        }
        let under = self.seen.under;
        self.seen
            .check(screen, |index, _| index == under, |_| true)?;
        // The row was drawn without where its hyperlinks lead, and another
        // may stand there since under the same text.
        if now.revision != self.drawn && !self.seen.rows[under].print.tells_uris() {
            return Ok(None);
        }
        while let Some(&next) = self.tries.get(self.turn) {
            let told = match next {
                Try::Row(cell) => match self.on_row(screen, cell)? {
                    Ok(told) => told,
                    // It is there, and no other is opened for it.
                    Err(TooLong) => return Ok(None),
                },
                Try::Text(cell) => self.in_text(screen, cell)?,
            };
            if told.is_some() {
                return Ok(told);
            }
            self.turn += 1;
        }
        Ok(None)
    }

    /// The hyperlink the program wrote on `cell` of the row under the
    /// pointer, found the same already.
    fn on_row(
        &self,
        screen: &VtEmulator,
        cell: TextPoint,
    ) -> Result<Result<Option<LinkTold>, TooLong>, Untold> {
        let view = screen.view_for_step(usize::from(self.seen.cols));
        let id = self.seen.rows[self.seen.under].id;
        let row = view.row_of(id).map_err(Untold::Need)?;
        let row = row.ok_or(Untold::Changed)?;
        let found = links::hyperlink_at(&row, cell.col);
        Ok(found.map(|found| found.map(|found| LinkTold { found, whole: true })))
    }

    /// The URL or the path on `cell` in the text.
    fn in_text(
        &mut self,
        screen: &mut VtEmulator,
        cell: TextPoint,
    ) -> Result<Option<LinkTold>, Untold> {
        let stretch = self.stretch.get_or_insert_with(|| Stretch::at(cell));
        stretch.own(screen, &mut self.lines)?;
        if stretch.cell != cell && !stretch.holds(cell) {
            *stretch = Stretch::at(cell);
            stretch.own(screen, &mut self.lines)?;
        }
        if !stretch.holds(cell) {
            return Ok(None);
        }
        let Some(top) = stretch.reach(screen, &mut self.lines, Toward::Older)? else {
            return Ok(None);
        };
        let Some(bottom) = stretch.reach(screen, &mut self.lines, Toward::Newer)? else {
            return Ok(None);
        };
        let (from, to) = stretch.stands(&top, &bottom);
        let under = self.seen.under;
        self.seen.check(
            screen,
            |index, row| index == under || row.touches(from, to),
            |_| true,
        )?;
        let parts = stretch.parts.range(top.line..=bottom.line);
        let found = find(parts.map(|(&line, read)| (line, &read.part)), cell);
        // Nothing tells that it starts there.
        let rest = |found: &Found| top.past == Past::Unheld && found.start == stretch.start(&top);
        Ok(found.filter(|found| !rest(found)).map(|found| LinkTold {
            found,
            whole: self.seen.covers(from, to),
        }))
    }
}

/// The text around a cell with nothing in it that ends a link, by line, as
/// far as it was read.
#[derive(Clone, Debug)]
struct Stretch {
    cell: TextPoint,
    parts: BTreeMap<LineNo, Read>,
    /// The lines of the history a kept part does not go on into or from.
    ends: Vec<(LineNo, Edges)>,
}

#[derive(Clone, Debug)]
struct Read {
    part: Part,
    /// It is of the history, which keeps it so.
    kept: bool,
}

/// How far the text goes one way.
#[derive(Clone, Copy, Debug)]
struct End {
    /// The last line it reaches.
    line: LineNo,
    past: Past,
}

/// What tells that the text goes no further than a line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Past {
    /// That line, or the one beside it.
    Told,
    /// Nothing: there may have been a line beside it, and it is not held.
    Unheld,
    /// There is no line beside it.
    Nothing,
}

impl Stretch {
    fn at(cell: TextPoint) -> Stretch {
        Stretch {
            cell,
            parts: BTreeMap::new(),
            ends: Vec::new(),
        }
    }

    fn forget_live(&mut self) {
        self.parts.retain(|_, read| read.kept);
    }

    /// Whether the text around `cell`, of the same line, is this one.
    fn holds(&self, cell: TextPoint) -> bool {
        let own = self.parts.get(&self.cell.line);
        own.is_some_and(|own| own.part.holds(cell.col))
    }

    /// Reads the part of the cell's own line, unless it is kept: none where
    /// no link can be.
    fn own(&mut self, screen: &mut VtEmulator, lines: &mut Lines) -> Result<(), Untold> {
        let TextPoint { line, col } = self.cell;
        if self.parts.contains_key(&line) {
            return Ok(());
        }
        let (cols, live) = around(screen);
        let mut own = None;
        let held = lines.follow(screen, line, Toward::Newer, |_, text| {
            let part = Part::of(text, Edges::of(text, cols), At::Cell(col));
            own = part.ok().flatten();
            ControlFlow::Break(())
        })?;
        if !held {
            return Err(Untold::Changed);
        }
        if let Some(part) = own {
            let kept = line < live;
            self.parts.insert(line, Read { part, kept });
        }
        Ok(())
    }

    /// Goes on from the own line, whose part is read, across the seams toward
    /// `toward`, to where the text ends. None when it is more than is read, or
    /// its start is not held any more.
    fn reach(
        &mut self,
        screen: &mut VtEmulator,
        lines: &mut Lines,
        toward: Toward,
    ) -> Result<Option<End>, Untold> {
        let (cols, live) = around(screen);
        let (mut bytes, mut mapped) = self.parts.values().fold((0, 0), |(bytes, mapped), read| {
            (bytes + read.part.bytes(), mapped + taken(&read.part))
        });
        let told = |line| {
            let past = Past::Told;
            Ok(Some(End { line, past }))
        };
        let mut edge = self.cell.line;
        loop {
            let part = &self.parts[&edge].part;
            if !open(part, toward) {
                return told(edge);
            }
            let mut near = part.edges;
            let Some(next) = beside(edge, toward) else {
                break;
            };
            if let Some(read) = self.parts.get(&next) {
                if !joined(near, read.part.edges, toward) {
                    return told(edge);
                }
                edge = next;
                continue;
            }
            let end = self.ends.iter().find(|(line, _)| *line == next);
            if end.is_some_and(|&(_, edges)| !joined(near, edges, toward)) {
                return told(edge);
            }
            let (mut end, mut long) = (None, false);
            let parts = &mut self.parts;
            let held = lines.follow(screen, next, toward, |at, text| {
                let edges = Edges::of(text, cols);
                if !joined(near, edges, toward) {
                    end = Some((at, edges));
                    return ControlFlow::Break(());
                }
                let from = match toward {
                    Toward::Older => At::End,
                    Toward::Newer => At::Start,
                };
                let Ok(Some(part)) = Part::of(text, edges, from) else {
                    long = true;
                    return ControlFlow::Break(());
                };
                bytes += part.bytes();
                mapped += taken(&part);
                if bytes > links::LONGEST || mapped > links::MAPPED {
                    long = true;
                    return ControlFlow::Break(());
                }
                let unread = |line: LineNo| !parts.contains_key(&line);
                let goes_on = open(&part, toward) && beside(at, toward).is_some_and(unread);
                let kept = at < live;
                parts.insert(at, Read { part, kept });
                (near, edge) = (edges, at);
                if goes_on {
                    ControlFlow::Continue(())
                } else {
                    ControlFlow::Break(())
                }
            })?;
            if long {
                return Ok(None);
            }
            if let Some((line, edges)) = end {
                if line < live && self.parts[&edge].kept {
                    self.ends.push((line, edges));
                }
                return told(edge);
            }
            if !held {
                break;
            }
        }
        // The line beside `edge` is not held, or there is none.
        if toward == Toward::Older && self.parts[&edge].part.edges.continues() {
            return Ok(None);
        }
        // The alternate screen's numbers go on from the main one's, but its
        // rows are all there is of it.
        let alone = screen.modes().alt_screen || beside(edge, toward).is_none();
        let past = if alone { Past::Nothing } else { Past::Unheld };
        Ok(Some(End { line: edge, past }))
    }

    /// Where the text that goes up to `top` starts.
    fn start(&self, top: &End) -> TextPoint {
        TextPoint {
            line: top.line,
            col: self.parts[&top.line].part.cells.start,
        }
    }

    /// From where to where the text from `top` to `bottom` is, with the edge
    /// of the line beside it where what that one reads tells whether the text
    /// goes on.
    fn stands(&self, top: &End, bottom: &End) -> (TextPoint, TextPoint) {
        let next = |end: &End, toward| {
            let next = beside(end.line, toward);
            next.filter(|_| end.past != Past::Nothing)
        };
        let part = &self.parts[&top.line].part;
        let from = match next(top, Toward::Older).filter(|_| part.first) {
            Some(line) => TextPoint {
                line,
                col: LINE_END,
            },
            None => self.start(top),
        };
        let part = &self.parts[&bottom.line].part;
        let goes_on = part.last && part.edges.brims();
        let to = match next(bottom, Toward::Newer).filter(|_| goes_on) {
            Some(line) => TextPoint { line, col: 0 },
            None => TextPoint {
                line: bottom.line,
                col: part.cells.end,
            },
        };
        (from, to)
    }
}

/// The columns a program on `screen` wraps at, and the live screen's first
/// line.
fn around(screen: &VtEmulator) -> (usize, LineNo) {
    let view = screen.view();
    (view.cols(), view.live())
}

/// Whether `part` reaches its line's edge toward `toward`, where the next
/// line may go on.
fn open(part: &Part, toward: Toward) -> bool {
    match toward {
        Toward::Older => part.first,
        Toward::Newer => part.last,
    }
}

/// Whether the text goes on between a line of `near` and the next one toward
/// `toward`, of `next`.
fn joined(near: Edges, next: Edges, toward: Toward) -> bool {
    let seam = match toward {
        Toward::Older => links::seam(next, near),
        Toward::Newer => links::seam(near, next),
    };
    seam.is_some()
}

/// The bytes a part read takes besides its text.
fn taken(part: &Part) -> usize {
    size_of::<(LineNo, Read)>() + part.mapped()
}
