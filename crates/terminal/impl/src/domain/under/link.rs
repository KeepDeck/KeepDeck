//! The link under a pointer, or the one a click there opens, read by parts.
//!
//! - **The text around the cell** is all that is kept of the lines, from one
//!   character that ends a link to the next — for a reference, from one space
//!   to the next, as its whole word tells it — on across the seams
//!   ([`links::seam`]): no more than [`links::LONGEST`] of it and
//!   [`links::MAPPED`] of where its cells are. Of the history it stays
//!   between the steps; the live screen's is read anew. The next line is the
//!   next one held, though the numbers may skip some between.
//! - **An address is whole or none.** Past those bounds, or where the line
//!   goes on from one that is not held any more, there is none. A program's
//!   own wrap leaves no mark of it: where there may have been a line before
//!   and it is not held, all of the text may be the rest of an address, what
//!   reads as another inside it too, and there is none either. The alternate
//!   screen's first row starts what it shows: no line was before it.
//! - **It stands on every row that text reaches**, the row past either end
//!   too when it may go on there: a row rewritten may have made the address
//!   shorter. Where the next line starts a text of its own, as with the scheme
//!   of another URL or a list's marker, it stands on every row to the end of
//!   what tells that. All of them read as they were drawn.
//! - **That there is no reference** is told by fewer rows: those the terminal
//!   itself goes on through with the word around the cell. No name on the cell
//!   there is none of the whole word's, and what the lines a program wrapped it
//!   into became takes nothing from a link beside the cell.
//! - **Of an address drawn longer no part is told.** Where the screen's own
//!   wrap took the text over the edge of a line and does not any more, the
//!   text ends there now: what is left of it is not what was seen, though the
//!   rows may read the same.

use std::collections::BTreeMap;
use std::ops::{Bound, ControlFlow, RangeInclusive};

use keepdeck_vt::{LineNo, Toward, VtEmulator};

use super::{beside, Lines, Moment, Seen, Untold};
use crate::domain::display::Drawn;
use crate::domain::frame::TextPoint;
use crate::domain::links::{
    self, find, find_reference, names, At, Edges, Extent, FindReferences, Found, Part, TooLong,
};
use crate::domain::pointer::Place;
use crate::domain::selection::LINE_END;

/// A link read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkTold {
    pub found: Found,
    /// Every cell it stands on was in the frame, so all of it was seen as it
    /// is; else some of it lies past the frame, or past the edge of a view
    /// narrower than the screen, and nothing drawn tells that it is what it
    /// was.
    pub whole: bool,
}

/// Where a link is looked for.
#[derive(Clone, Copy, Debug)]
enum Try {
    /// Written on this cell of the row by the program.
    Row(TextPoint),
    /// A URL or a path in the text around this cell.
    Text(TextPoint),
    /// A reference in the words around this cell.
    Reference(TextPoint),
}

/// A reading of the link under a pointer.
#[derive(Clone, Debug)]
pub struct LinkRead {
    seen: Seen,
    /// The revision the frame was made at.
    drawn: u64,
    /// What names the references in a text.
    references: FindReferences,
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
    pub fn over(drawn: &Drawn, place: &Place, references: FindReferences) -> LinkRead {
        let tries = place
            .cell
            .map(|cell| [Try::Row(cell), Try::Text(cell), Try::Reference(cell)]);
        let tries = tries.into_iter().flatten().collect();
        LinkRead::of(drawn, place, references, tries)
    }

    /// Of the link a click at `place` opens: on its cell, else on one
    /// [`links::PAD`] from it along its row, those the program wrote first.
    pub fn near(drawn: &Drawn, place: &Place, references: FindReferences) -> LinkRead {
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
            on.map(Try::Reference),
            left.map(Try::Row),
            right.map(Try::Row),
            left.map(Try::Text),
            right.map(Try::Text),
            left.map(Try::Reference),
            right.map(Try::Reference),
        ];
        let tries = tries.into_iter().flatten().collect();
        LinkRead::of(drawn, place, references, tries)
    }

    fn of(drawn: &Drawn, place: &Place, references: FindReferences, tries: Vec<Try>) -> LinkRead {
        LinkRead {
            // Which of them it stands on is known once it is read.
            seen: Seen::of(drawn, place, |_| true),
            drawn: drawn.source.revision,
            references,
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
                Try::Text(cell) => self.in_text(screen, cell, Extent::Link)?,
                Try::Reference(cell) => self.in_text(screen, cell, Extent::Word)?,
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
        let row = view.row_of(id, links::LONGEST).map_err(Untold::Need)?;
        let row = row.ok_or(Untold::Changed)?;
        let found = links::hyperlink_at(&row, cell.col);
        Ok(found.map(|found| found.map(|found| LinkTold { found, whole: true })))
    }

    /// The URL or the path on `cell` in the text as far as a link goes, or the
    /// reference on it in the words.
    fn in_text(
        &mut self,
        screen: &mut VtEmulator,
        cell: TextPoint,
        extent: Extent,
    ) -> Result<Option<LinkTold>, Untold> {
        let kept = self.stretch.take();
        let stretch = self.stretch.insert(
            kept.filter(|kept| kept.extent == extent)
                .unwrap_or_else(|| Stretch::at(cell, extent)),
        );
        stretch.own(screen, &mut self.lines)?;
        if stretch.cell != cell && !stretch.holds(cell) {
            *stretch = Stretch::at(cell, extent);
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
        let under = self.seen.under;
        if extent == Extent::Word {
            let run = stretch.run(cell.line, top.line..=bottom.line);
            if stretch.torn(&run, &self.seen) {
                return Err(Untold::Changed);
            }
            let (from, to) = stretch.ends_of(&run);
            self.seen.check(
                screen,
                |index, row| index == under || row.touches(from, to),
                |_| true,
            )?;
            if !names(stretch.text(&run), cell, self.references) {
                return Ok(None);
            }
        }
        let lines = top.line..=bottom.line;
        if stretch.torn(&lines, &self.seen) {
            return Err(Untold::Changed);
        }
        let (from, to) = stretch.stands(&top, &bottom, screen.view().cols());
        self.seen.check(
            screen,
            |index, row| index == under || row.touches(from, to),
            |_| true,
        )?;
        let text = stretch.text(&lines);
        let found = match extent {
            Extent::Link => find(text, cell),
            Extent::Word => find_reference(text, cell, self.references),
        };
        let same = self.seen.revision == Some(self.drawn);
        Ok(found.map(|found| LinkTold {
            found,
            whole: self.seen.covers(screen, same, from, to),
        }))
    }
}

/// The text around a cell with nothing in it that ends its extent, by line, as
/// far as it was read.
#[derive(Clone, Debug)]
struct Stretch {
    cell: TextPoint,
    extent: Extent,
    parts: BTreeMap<LineNo, Read>,
    /// The lines a kept part of the history does not go on into or from: each
    /// by the part's line and the way from it.
    ends: Vec<(LineNo, Toward, Apart)>,
}

/// A line the text does not go on with, and its edges.
type Apart = (LineNo, Edges);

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
    /// There is no line beside that one.
    alone: bool,
    /// The line beside it, when it was read.
    apart: Option<Apart>,
}

impl End {
    /// The line beside the last one toward `toward`, if there may be one.
    fn beside(&self, toward: Toward) -> Option<LineNo> {
        match self.apart {
            Some((line, _)) => Some(line),
            None => beside(self.line, toward).filter(|_| !self.alone),
        }
    }
}

impl Stretch {
    fn at(cell: TextPoint, extent: Extent) -> Stretch {
        Stretch {
            cell,
            extent,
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
        let (TextPoint { line, col }, extent) = (self.cell, self.extent);
        if self.parts.contains_key(&line) {
            return Ok(());
        }
        let live = screen.view().live();
        let mut own = None;
        let held = lines.follow(screen, line, Toward::Newer, |_, text| {
            let part = Part::of(text, Edges::of(text), At::Cell(col), extent);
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
    /// its start may be in a line that is not held any more.
    fn reach(
        &mut self,
        screen: &mut VtEmulator,
        lines: &mut Lines,
        toward: Toward,
    ) -> Result<Option<End>, Untold> {
        let (live, extent) = (screen.view().live(), self.extent);
        let (mut bytes, mut mapped) = self.parts.values().fold((0, 0), |(bytes, mapped), read| {
            (bytes + read.part.bytes(), mapped + taken(&read.part))
        });
        let told = |line, apart| {
            let alone = false;
            Ok(Some(End { line, alone, apart }))
        };
        let mut edge = self.cell.line;
        loop {
            let part = &self.parts[&edge].part;
            if !open(part, toward) {
                return told(edge, None);
            }
            let mut near = part.edges;
            if let Some((next, edges)) = known(&self.parts, edge, toward, live) {
                if !joined(near, edges, toward) {
                    return told(edge, Some((next, edges)));
                }
                edge = next;
                continue;
            }
            let mut ends = self.ends.iter();
            if let Some(&(_, _, apart)) = ends.find(|end| (end.0, end.1) == (edge, toward)) {
                return told(edge, Some(apart));
            }
            let Some(next) = beside(edge, toward) else {
                break;
            };
            let (mut end, mut long) = (None, false);
            let parts = &mut self.parts;
            let held = lines.pieces(screen, next, toward, |at, text| {
                let edges = Edges::of(text);
                if !joined(near, edges, toward) {
                    end = Some((at, edges));
                    return ControlFlow::Break(());
                }
                let from = match toward {
                    Toward::Older => At::End,
                    Toward::Newer => At::Start,
                };
                let Ok(Some(part)) = Part::of(text, edges, from, extent) else {
                    long = true;
                    return ControlFlow::Break(());
                };
                bytes += part.bytes();
                mapped += taken(&part);
                if bytes > links::LONGEST || mapped > links::MAPPED {
                    long = true;
                    return ControlFlow::Break(());
                }
                let goes_on = open(&part, toward) && known(parts, at, toward, live).is_none();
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
            if let Some(apart) = end {
                if apart.0 < live && self.parts[&edge].kept {
                    self.ends.push((edge, toward, apart));
                }
                return told(edge, Some(apart));
            }
            if !held {
                break;
            }
        }
        // The line beside `edge` is not held, or there is none. The alternate
        // screen's numbers go on from the main one's, but its rows are all
        // there is of it.
        let alone = screen.modes().alt_screen || beside(edge, toward).is_none();
        let continues = self.parts[&edge].part.edges.continues();
        if toward == Toward::Older && (continues || !alone) {
            return Ok(None);
        }
        Ok(Some(End {
            line: edge,
            alone,
            apart: None,
        }))
    }

    /// The text of `lines`, by line.
    fn text(&self, lines: &RangeInclusive<LineNo>) -> impl Iterator<Item = (LineNo, &Part)> {
        let parts = self.parts.range(lines.clone());
        parts.map(|(&line, read)| (line, &read.part))
    }

    /// Those of `lines`, which the text goes on through, that the terminal
    /// itself goes on through from line `line` or to it.
    fn run(&self, line: LineNo, lines: RangeInclusive<LineNo>) -> RangeInclusive<LineNo> {
        let joins = |at: &LineNo| self.parts[at].part.edges.continues();
        let upper = self.parts.range(*lines.start()..=line);
        let first = upper.map(|(&at, _)| at).rev().find(|at| !joins(at));
        let lower = (Bound::Excluded(line), Bound::Included(*lines.end()));
        let lower = self.parts.range(lower).map(|(&at, _)| at);
        let last = lower.take_while(joins).last();
        first.unwrap_or(*lines.start())..=last.unwrap_or(line)
    }

    /// Whether the text of `lines` ends at the edge of a line where the
    /// screen's wrap took it on as it was `seen`. It does not now: the text
    /// would go on past that edge.
    fn torn(&self, lines: &RangeInclusive<LineNo>, seen: &Seen) -> bool {
        let (top, bottom) = (*lines.start(), *lines.end());
        let starts = self.parts[&top].part.cells.start == 0;
        let above = starts && seen.continued(top);
        let ends = self.parts[&bottom].part.last;
        above || (ends && seen.goes_on(bottom))
    }

    /// From where to where the text of `lines` is.
    fn ends_of(&self, lines: &RangeInclusive<LineNo>) -> (TextPoint, TextPoint) {
        let (top, bottom) = (*lines.start(), *lines.end());
        let from = TextPoint {
            line: top,
            col: self.parts[&top].part.cells.start,
        };
        let to = TextPoint {
            line: bottom,
            col: self.parts[&bottom].part.cells.end,
        };
        (from, to)
    }

    /// From where to where the text from `top` to `bottom` is, with the edge
    /// of the line beside it where what that one reads tells whether the text
    /// goes on: of the one after it, to the last cell of what tells it does
    /// not ([`Edges::starts`]). The screen is `cols` wide.
    fn stands(&self, top: &End, bottom: &End, cols: usize) -> (TextPoint, TextPoint) {
        let part = &self.parts[&top.line].part;
        let from = match top.beside(Toward::Older).filter(|_| part.first) {
            Some(line) => TextPoint {
                line,
                col: LINE_END,
            },
            None => TextPoint {
                line: top.line,
                col: part.cells.start,
            },
        };
        let part = &self.parts[&bottom.line].part;
        let full = (part.cells.end as usize).is_multiple_of(cols);
        let goes_on = part.last && part.edges.may_go_on(full);
        let to = match bottom.beside(Toward::Newer).filter(|_| goes_on) {
            Some(line) => TextPoint {
                line,
                col: bottom
                    .apart
                    .and_then(|(_, edges)| edges.starts())
                    .unwrap_or(0),
            },
            None => TextPoint {
                line: bottom.line,
                col: part.cells.end,
            },
        };
        (from, to)
    }
}

/// The line beside `line` toward `toward`, when a part of it is among
/// `parts`, and its edges. The numbers skip none from line `live` on, the
/// live screen's first; before it the parts read follow one another, whatever
/// their numbers.
fn known(
    parts: &BTreeMap<LineNo, Read>,
    line: LineNo,
    toward: Toward,
    live: LineNo,
) -> Option<(LineNo, Edges)> {
    let next = match toward {
        Toward::Older => parts.range(..line).next_back(),
        Toward::Newer => {
            let past = (Bound::Excluded(line), Bound::Unbounded);
            parts.range(past).next()
        }
    };
    next.filter(|(&at, _)| line <= live || beside(line, toward) == Some(at))
        .map(|(&at, read)| (at, read.part.edges))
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
