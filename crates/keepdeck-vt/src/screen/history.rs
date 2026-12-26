//! The main buffer's history: lines that leave the screen whole go to the
//! store, the open line — the newest line's rows above the screen while its
//! rest is on it — stays in the ring, and both count against the limit. The
//! held rows are the store's, then the ring's; a row is known by its line's
//! number and its place in the line (`RowId`). A view of another width than
//! the screen's holds the store's lines laid out at its width and the
//! ring's rows cut to it: the ring is the live screen, which keeps its own.

use std::borrow::Cow;
use std::ops::{ControlFlow, Range, RangeInclusive};

use super::{exact_store, Screen};
use crate::lines::{
    given_len, Closed, Finished, HeldPart, HeldRecords, LineStore, LineText, Need,
    ProtectedTail, Pulled, ReadAvailability, ReadJob, ReadKind, ReadFinish, ReadOutcome, Receipt,
    Refusal, Reserve, Returned, Scratch, SpillJob, SpillOutcome, Uneven, WindowAction,
    WindowBoundary, WindowFacts, WindowOutcome, WindowSignal, WindowWriteState, PIECE,
};
use crate::record::{GeometryDone, ReadDone};
use crate::{
    Cell, DisplayRow, DisplayRows, DisplayStop, LineNo, PackJob, PackOutcome, Packed, Row, RowId,
    RowStart, ScanStop, ScrollExtent, Seek, SeekFrom, SeekResult, Shift, ShowError, ShownRow,
    Snapshot, SnapshotPart, Toward,
};

/// The rows a line pulled back for a resize counts against the limit, by
/// its number: it keeps them when it goes back to the history.
pub(super) struct Arrival {
    line: u64,
    rows: u32,
}

impl Screen {
    /// Whether ED3 or RIS set lines aside that the frame's close has not
    /// matched yet.
    pub(crate) fn has_pending(&self) -> bool {
        self.store.as_ref().is_some_and(LineStore::has_pending)
    }

    /// The cheap window-policy material-change signal of the main history.
    pub(crate) fn window_signal(&self) -> WindowSignal {
        match &self.store {
            Some(store) => store.window_signal(self.wipes),
            None => WindowSignal::default(),
        }
    }

    /// The history's limit in rows, 0 for the alternate buffer.
    pub(crate) fn limit(&self) -> usize {
        self.store.as_ref().map_or(0, LineStore::limit)
    }

    /// How many times ED3 or RIS wiped the history; always 0 for the
    /// alternate buffer, which keeps none.
    pub(crate) fn wipes(&self) -> u64 {
        self.wipes
    }

    /// Lines above the screen go to the store, the oldest first: each line
    /// whose rows have all left the screen, and a piece of `PIECE` rows of a
    /// longer one still on it. Then the limit. The alternate buffer keeps no
    /// row above its screen. A line in `arrivals` counts the rows given there
    /// against the limit, and one a taller screen took and nothing changed
    /// since what it counted before.
    pub(super) fn settle(&mut self, arrivals: &[Arrival]) {
        let Some(store) = &mut self.store else {
            let history = self.ring.history();
            self.ring.lines.drain(..history);
            return;
        };
        loop {
            let history = self.ring.history();
            let end = self.ring.first_line_end(history.min(PIECE));
            let n = match end {
                Some(n) => n,
                None if history >= PIECE => PIECE,
                None => break,
            };
            let (rows, rest) = self.ring.lines.make_contiguous().split_at_mut(n);
            let mut changed = self.restructured;
            for row in rows.iter_mut() {
                changed |= row.take_changed();
                // The lines after it took other numbers since the last take.
                self.restructured |= row.take_rewrapped();
            }
            if end.is_none() {
                // The rest of the line is a line of its own now. The piece ends
                // in no line's end: the empty cells there stand in the text.
                self.restructured = true;
                let given = given_len(&rows[n - 1], &rest[0], self.cols);
                rows[n - 1].keep_given(given);
            }
            if changed {
                if let Some(record) = &mut self.stored_changes {
                    record.push(LineNo(self.base));
                }
            }
            let arrival = arrivals
                .binary_search_by_key(&self.base, |arrival| arrival.line)
                .ok()
                .map(|at| arrivals[at].rows);
            // Whatever takes the line, what it counted goes with it.
            let weight = self.taken.leave(self.base);
            // Its hash alone tells which of the two such a line counts: it
            // goes by only when both are over the limit.
            let least = weight.map_or(n as u32, |weight| weight.rows.min(n as u32));
            match (arrival, weight) {
                _ if arrival.unwrap_or(least) as usize > store.limit() => store.pass(self.base),
                (None, Some(weight)) => {
                    if let Some(counted) = store.push_again(rows, self.base, weight) {
                        self.departed.note(Uneven {
                            line: self.base,
                            rows: n as u32,
                            counted,
                        });
                    }
                }
                _ => store.push(rows, self.base, arrival),
            }
            self.base += 1;
            self.departed.add(n);
            let mut leaving = self.ring.lines.drain(..n);
            if self.ring.spare.is_none() {
                self.ring.spare = leaving.next();
            }
        }
        self.fit();
    }

    /// What the open line's rows above the screen count against the limit: a
    /// line a taller screen took, no more than the whole of it did before.
    /// The rows still on the screen may change it or give it its text back:
    /// what it is told once all of them left (`LineStore::push_again`), and
    /// an old line that left for it sooner would not come back.
    pub(super) fn open_count(&self) -> usize {
        let history = self.ring.history();
        self.taken
            .first(self.base)
            .map_or(history, |weight| history.min(weight.rows as usize))
    }

    /// Applies the limit: the oldest stored lines leave, then, with none
    /// left, the open line's first rows.
    fn fit(&mut self) {
        let open = self.open_count();
        let Some(store) = &mut self.store else {
            return;
        };
        if store.fit(open) > 0 {
            // The open line loses its start: it is not the one a taller
            // screen took any more, and each row of it counts.
            self.taken.leave(self.base);
            let over = store.fit(self.ring.history());
            self.ring.lines.drain(..over);
            self.departed.add(over);
            // The open line lost its start: its rows took other places.
            self.ring.lines[0].mark();
        }
    }

    /// A new history limit, applied at once: a lower one evicts, a higher
    /// one keeps everything.
    pub(crate) fn set_history_limit(&mut self, rows: usize) {
        if let Some(store) = &mut self.store {
            store.set_limit(rows);
            self.fit();
        }
    }

    /// `rows` more rows like screen row 0 leave the screen, as that many
    /// scrolls of a screen that does not change would send them: the open
    /// line grows. Rows the limit would drop whole are only counted.
    pub(super) fn grow_open(&mut self, mut rows: usize) {
        let Some(store) = &mut self.store else {
            return;
        };
        // Longer than any line a taller screen took, it counts all its rows:
        // those above the screen fill the history by now.
        self.taken.leave(self.base);
        let limit = store.limit();
        if limit < PIECE {
            // The open line keeps at most the limit's rows.
            let kept = rows.min(limit + 1);
            self.departed.add(rows - kept);
            rows = kept;
        } else {
            let history = self.ring.history();
            let pieces = (history + rows) / PIECE;
            let kept = limit / PIECE + 1;
            if pieces > kept + 1 {
                let skipped = pieces - kept - 1;
                self.ring.lines.drain(..history);
                store.pass(self.base + skipped as u64 - 1);
                self.base += skipped as u64;
                // The rows drained above are the first of these pieces.
                self.departed.add(skipped * PIECE);
                rows = history + rows - skipped * PIECE;
                self.restructured = true;
            }
        }
        let row = self.ring.lines[self.ring.history()].clone();
        while rows > 0 {
            let history = self.ring.history();
            let take = rows.min(PIECE - history);
            for _ in 0..take {
                self.ring.lines.insert(history, row.clone());
            }
            rows -= take;
            self.settle(&[]);
        }
    }

    /// ED3 (`CSI 3 J`): the history leaves. On the main buffer the rows
    /// above the screen go — the ring's first line keeps its number — and
    /// the stored lines are set aside: the frame's close matches the lines
    /// the program prints again to them (`close_frame`). A frame still open
    /// is closed first. Each counts as a wipe, a history empty already too.
    pub(crate) fn clear_history(&mut self) {
        if self.store.is_none() {
            return;
        }
        self.wipes += 1;
        self.lost = false;
        self.taken.clear();
        self.departed.forget_lines();
        if self.has_pending() {
            self.close_frame();
        }
        let history = self.ring.history();
        let ended = (1..=history).any(|row| !self.ring.lines[row].wrapped());
        self.ring.lines.drain(..history);
        self.departed.add(history);
        if ended {
            // The screen's lines take the numbers of the lines that left:
            // a reprint numbers them as they were.
            self.restructured = true;
        } else if self.ring.lines[0].wrapped() {
            // The open line lost its start.
            self.ring.lines[0].mark();
        }
        if let Some(store) = &mut self.store {
            store.set_aside(self.base);
        }
    }

    /// Ends a frame: lines set aside by ED3 or RIS are matched to the lines
    /// printed since (`LineStore::close_frame`), and the limit applied.
    pub(crate) fn close_frame(&mut self) {
        let Some(store) = &mut self.store else {
            return;
        };
        let rows = self.ring.rows;
        if let Closed::Matched { next, changed } = store.close_frame(rows) {
            if let Some(record) = &mut self.stored_changes {
                record.extend(changed);
            }
            self.base = next;
            self.renumbered = true;
        }
        self.fit();
    }

    /// Before a resize that changes the width: the newest stored lines, at
    /// most as many as the screen has rows, come back to the ring at the
    /// width they are laid out at, to be reflowed with it; `saved`, a ring
    /// index, moves down with the ring. When `continuation_only` (a width
    /// change that does not grow the height), only the continuation chain
    /// into the ring's first row comes back and the closed history stays in
    /// the store. A resize that changes only the height does not call it.
    /// Returns the rows each pulled line counts against the limit, by number.
    pub(super) fn pull_back(
        &mut self,
        rows: usize,
        saved: &mut usize,
        continuation_only: bool,
    ) -> Vec<Arrival> {
        let Some(store) = &mut self.store else {
            return Vec::new();
        };
        let mut pulled = Vec::new();
        if continuation_only {
            if self.ring.lines[0].wrapped() {
                for _ in 0..store.lines().min(rows) {
                    let Some(line) = store.pull() else {
                        break;
                    };
                    let wrapped = line.rows[0].wrapped();
                    pulled.push(line);
                    if !wrapped {
                        break;
                    }
                }
            }
        } else {
            for _ in 0..store.lines().min(rows) {
                pulled.extend(store.pull());
            }
        }
        self.adopt_pulled(pulled, saved, false).0
    }

    /// Takes lines from the store's tail until they give at least `need`
    /// rows at its current width, above the ring. When `partial` (a height
    /// growth at the same width), a last line taller than the remaining need
    /// is split at an item boundary, keeping its head in the store and
    /// returning only its tail rows. Adds their rows to `saved`; returns the
    /// pulled lines' arrivals in order and the rows actually taken. On every
    /// call path no arrivals were pulled before this: a continuation-only
    /// pull keeps none, and height growth pulls from the store only here.
    pub(super) fn pull_needed(
        &mut self,
        need: usize,
        saved: &mut usize,
        partial: bool,
    ) -> (Vec<Arrival>, usize) {
        let Some(store) = &mut self.store else {
            return (Vec::new(), 0);
        };
        // The ring's first line goes on with the row above it: what the
        // store holds of a line cut there joins it as that line's head.
        let joins = partial && self.ring.lines[0].wrapped();
        let mut pulled = Vec::new();
        let mut rows = 0;
        while rows < need {
            if partial {
                let remaining = need - rows;
                if let Some(tail) = store.split_last(remaining) {
                    pulled.push(tail);
                    break;
                }
            }
            let head = if joins { store.pull_head() } else { None };
            let Some(line) = head.or_else(|| store.pull()) else {
                break;
            };
            rows += line.rows.len();
            pulled.push(line);
        }
        self.adopt_pulled(pulled, saved, partial)
    }

    /// Fronts the ring with lines `pulled` newest first, and counts their
    /// rows in `saved`. The pulled lines and the ring keep their numbers
    /// only if each follows the one before and stays a line of its own; a
    /// head is one line with the ring's first and gives it its number, which
    /// the lines after it follow. With `weigh`, what they count is kept for a
    /// later resize.
    fn adopt_pulled(
        &mut self,
        mut pulled: Vec<Pulled>,
        saved: &mut usize,
        weigh: bool,
    ) -> (Vec<Arrival>, usize) {
        if pulled.is_empty() {
            return (Vec::new(), 0);
        }
        let split = pulled.iter().any(|line| line.arrival.is_none());
        pulled.reverse();
        let head = pulled.last().is_some_and(|line| line.head);
        let keeps = !split
            && pulled
                .windows(2)
                .all(|pair| pair[1].number == pair[0].number + 1)
            && pulled.iter().skip(1).all(|line| !line.rows[0].wrapped())
            && (head
                || pulled
                    .last()
                    .is_some_and(|last| last.number + 1 == self.base)
                    && !self.ring.lines[0].wrapped());
        // The rest of a head may have changed on the screen: only its weight,
        // which is compared, may tell what the two count.
        let arrivals = if keeps && !head {
            pulled
                .iter()
                .map(|line| Arrival {
                    line: line.number,
                    rows: line.arrival.expect("a whole pulled line has its arrival"),
                })
                .collect()
        } else {
            Vec::new()
        };
        let first = self.base;
        self.base = if keeps {
            pulled[0].number
        } else {
            self.store
                .as_ref()
                .map_or(self.base, |store| store.high())
                .max(self.base)
        };
        if split || head {
            self.renumbered = true;
        }
        self.shift(&pulled, first);
        if weigh {
            self.weigh(&pulled, first);
        }
        let mut count = 0;
        for line in pulled.into_iter().rev() {
            count += line.rows.len();
            for row in line.rows.into_iter().rev() {
                self.ring.lines.push_front(row);
            }
        }
        *saved += count;
        (arrivals, count)
    }

    /// Notes where `pulled`, oldest first and about to front the ring from
    /// `base` on, and the ring's lines after them stood: one that wraps goes
    /// on with the line before it, and any other comes right after that. The
    /// ring's first line had number `first`.
    fn shift(&mut self, pulled: &[Pulled], first: u64) {
        let Some(width) = self.store.as_ref().map(LineStore::width) else {
            return;
        };
        let mut from = (LineNo(first), 0);
        let mut next = &self.ring.lines[0];
        let mut shifts = Vec::new();
        for line in pulled.iter().rev() {
            let (number, cell) = line.start;
            let to = if next.wrapped() {
                (number, cell + line.cells(next, width))
            } else {
                (LineNo(number.0 + 1), 0)
            };
            shifts.push(Shift { from, to });
            (from, next) = (line.start, &line.rows[0]);
        }
        let to = (LineNo(self.base), 0);
        shifts.push(Shift { from, to });
        shifts.retain(|shift| shift.from != shift.to);
        self.shifts.extend(shifts);
    }

    /// Keeps what `pulled`, oldest first and about to front the ring from
    /// `base` on, count against the limit: each that stays a line of its own
    /// there, and a head for the line it is one with. The ring's first line
    /// had number `first`.
    fn weigh(&mut self, pulled: &[Pulled], first: u64) {
        let wraps = |line: &Pulled| line.rows[0].wrapped();
        let joined = self.ring.lines[0].wrapped();
        let mut number = self.base;
        let mut lines = Vec::new();
        for (at, line) in pulled.iter().enumerate() {
            // The first may continue a line the store still holds.
            let starts = at == 0 || !wraps(line);
            if at > 0 && starts {
                number += 1;
            }
            if starts && !pulled.get(at + 1).map_or(joined && !line.head, wraps) {
                lines.extend(line.weight().map(|weight| (number, weight)));
            }
        }
        // A first ring line that joined the last of them is no line now.
        self.taken.renumber(first + u64::from(joined), number + 1);
        self.taken.put_above(lines);
    }

    /// After a resize: the store lays its lines out at the new width, the
    /// tail it gave comes back to its line, and the lines above the screen go
    /// back to it; `saved`, a ring index, moves up with the ring. Lines whose
    /// record that takes are laid out when it is read.
    pub(super) fn push_back(&mut self, arrivals: &[Arrival], saved: &mut usize) {
        let Some(store) = &mut self.store else {
            return;
        };
        let _ = store.set_width(self.cols);
        let before = self.ring.history();
        self.return_tail();
        self.settle(arrivals);
        self.taken.cut(self.base + self.ring.line_count() as u64);
        let gone = before - self.ring.history();
        *saved = saved.saturating_sub(gone);
    }

    /// The first ring line's rows above the screen go back into the stored
    /// line a taller screen took them from, if they are still what it gave
    /// (`LineStore::return_tail`). Once that line is whole again, the lines
    /// after it take the numbers that follow it.
    fn return_tail(&mut self) {
        let Some(store) = &mut self.store else {
            return;
        };
        let history = self.ring.history();
        let end = self.ring.first_line_end(history);
        let n = end.unwrap_or(history);
        let rows = &self.ring.lines.make_contiguous()[..n];
        let boundary = store.boundary();
        let Some(returned) = store.return_tail(rows, end.is_some()) else {
            return;
        };
        // The ring's first line is one with its head again, and what is left of
        // it starts at the new boundary.
        let ring = (LineNo(self.base), 0);
        let joined = boundary.map(|to| Shift { from: ring, to });
        let left = store.boundary().map(|from| Shift { from, to: ring });
        self.shifts.extend(joined.into_iter().chain(left));
        self.ring.lines.drain(..n);
        self.departed.add(n);
        if let Returned::Whole { number } = returned {
            self.taken.renumber(self.base + 1, number + 1);
            self.base = number + 1;
        }
        self.renumbered = true;
    }

    // --- Numbers --------------------------------------------------------------

    /// Each ring row's id and the offset of its first cell in its line.
    pub(super) fn ring_ids(&self) -> impl Iterator<Item = (RowId, u32)> + '_ {
        let main = self.store.is_some();
        let cols = self.cols;
        let (mut line, mut sub, mut start) = (self.base, 0, 0);
        let mut above: Option<&Row> = None;
        self.ring.lines.iter().map(move |row| {
            match above {
                None => {}
                Some(above) if main && row.wrapped() => {
                    sub += 1;
                    start += given_len(above, row, cols) as u32;
                }
                Some(_) => (line, sub, start) = (line + 1, 0, 0),
            }
            above = Some(row);
            (
                RowId {
                    line: LineNo(line),
                    sub,
                },
                start,
            )
        })
    }

    /// Each ring row with its id, the offset of its first cell in its line,
    /// and that of the next row when it continues the line.
    fn ring_rows(&self) -> impl Iterator<Item = (RowId, u32, Option<u32>, &Row)> {
        let mut ids = self.ring_ids().peekable();
        self.ring.lines.iter().map_while(move |row| {
            let (id, start) = ids.next()?;
            let next = ids.peek().filter(|(next, _)| next.line == id.line);
            Some((id, start, next.map(|&(_, start)| start), row))
        })
    }

    /// The rows the store holds at `width`.
    fn stored_at(&self, width: usize) -> usize {
        exact_store(self.try_stored_at(width))
    }

    fn try_stored_at(&self, width: usize) -> Result<usize, Need> {
        match &self.store {
            Some(store) => Ok(store.rows_at(width)? as usize),
            None => Ok(0),
        }
    }

    /// The history's rows at `width` counted, for a view that wide to read
    /// (`LineStore::count`).
    fn count(&mut self, width: usize) {
        exact_store(self.try_count(width));
    }

    pub(crate) fn try_count(&mut self, width: usize) -> Result<(), Need> {
        if let Some(store) = &mut self.store {
            store.count(width)?;
            if width == store.width() {
                // count passes blocks laid out at the store's width, even
                // with a trimmed head.
                store.rows_at(width)?;
            }
        }
        Ok(())
    }

    /// How many rows a view `width` wide holds: the history's laid out at
    /// it, then the screen's.
    pub(crate) fn held_at(&self, width: usize) -> usize {
        exact_store(self.try_held_at(width))
    }

    pub(crate) fn try_held_at(&self, width: usize) -> Result<usize, Need> {
        Ok(self.try_stored_at(width)? + self.ring.lines.len())
    }

    /// The ring starts at `base`, even when its first row was wrapped
    /// from a stored piece. Crossing that boundary spends one step.
    pub(crate) fn step(&self, mut seek: Seek) -> SeekResult {
        let history = self.store.as_ref().filter(|store| store.lines() != 0);
        let start = match seek.from {
            SeekFrom::First if history.is_some() => None,
            SeekFrom::First => Some(0),
            SeekFrom::Last => self.ring.lines.len().checked_sub(1),
            SeekFrom::Row(id) if id.line.0 < self.base => None,
            SeekFrom::Row(id) => match self.ring_index(id) {
                Some(index) => Some(index),
                None => return SeekResult::Lost,
            },
        };
        if let Some(start) = start {
            let target = start as i128 + i128::from(seek.by);
            if target >= 0 || history.is_none() {
                return self.ring_step(seek, target, history.is_some());
            }
            // The final stored row is at -1 relative to the ring. A miss
            // here resumes in the store with this crossing already spent.
            seek.from = SeekFrom::Last;
            seek.remaining = (-1 - target) as u64;
        }

        let Some(store) = history else {
            return match seek.from {
                SeekFrom::Row(_) => SeekResult::Lost,
                _ => SeekResult::Empty,
            };
        };
        match store.seek(seek) {
            SeekResult::Reached {
                position,
                moved,
                first,
                last,
            } if !self.ring.lines.is_empty() => {
                if last && seek.by > moved {
                    let target = i128::from(seek.by) - i128::from(moved) - 1;
                    return self.ring_step(seek, target, true);
                }
                SeekResult::Reached {
                    position,
                    moved,
                    first,
                    last: false,
                }
            }
            result => result,
        }
    }

    fn ring_step(&self, seek: Seek, target: i128, history: bool) -> SeekResult {
        let last = self.ring.lines.len().saturating_sub(1);
        let at = target.clamp(0, last as i128) as usize;
        let Some((position, _)) = self.ring_ids().nth(at) else {
            return SeekResult::Empty;
        };
        SeekResult::Reached {
            position,
            moved: seek.moved(target.abs_diff(at as i128) as u64),
            first: !history && at == 0,
            last: at == last,
        }
    }

    /// Ring row `row` as a view `width` wide shows it: borrowed at the
    /// screen's width; else cut — a wide head the cut splits blanked — or
    /// filled with empty cells, as the alternate screen's cut does it.
    fn cut<'a>(&self, row: &'a Row, width: usize) -> Cow<'a, Row> {
        if width == self.cols {
            return Cow::Borrowed(row);
        }
        let mut row = row.clone();
        row.resize(width, &Cell::default());
        Cow::Owned(row)
    }

    /// The number of the first held line.
    pub(crate) fn first_line(&self) -> LineNo {
        LineNo(
            self.store
                .as_ref()
                .and_then(LineStore::first)
                .unwrap_or(self.base),
        )
    }

    /// The number of the ring's first line: those below it are stored.
    pub(crate) fn live_line(&self) -> LineNo {
        LineNo(self.base)
    }

    /// The protected fresh history tail for `rows` displayed history rows at
    /// the screen's width (`LineStore::protected_tail`).
    pub(crate) fn protected_tail(&self, rows: usize) -> Result<ProtectedTail, Need> {
        self.protected_tail_at(self.cols, rows)
    }

    /// The protected fresh history tail for `rows` displayed history rows at
    /// `width` (`LineStore::protected_tail`).
    pub(crate) fn protected_tail_at(
        &self,
        width: usize,
        rows: usize,
    ) -> Result<ProtectedTail, Need> {
        match &self.store {
            Some(store) => store.protected_tail(width.max(1), rows),
            None => Ok(ProtectedTail::Between { first: None }),
        }
    }

    /// Applies one owner-chosen release or trim at the store's current width
    /// when `rows` displayed history rows still have `expected` as their
    /// protected tail. A width not yet committed to the store defers.
    pub(crate) fn apply_window(
        &mut self,
        action: WindowAction,
        rows: usize,
        expected: ProtectedTail,
    ) -> WindowOutcome {
        let cols = self.cols;
        let Some(store) = &mut self.store else {
            return WindowOutcome::Deferred;
        };
        if cols != store.width() {
            return WindowOutcome::Deferred;
        }
        let outcome = store.apply_window(action, rows, expected);
        // A cleanup the person asked for drops lines on purpose: none lost.
        let trims = matches!(
            action,
            WindowAction::Trim { .. }
                | WindowAction::TrimShown { .. }
                | WindowAction::Evict { .. }
        );
        self.lost |= trims
            && matches!(
                outcome,
                WindowOutcome::Applied | WindowOutcome::AppliedNeed(_)
            );
        outcome
    }

    /// Whether [`Screen::apply_window`] dropped lines since the last wipe.
    pub(crate) fn lost(&self) -> bool {
        self.lost
    }

    /// Builds the window policy's facts at the store's agreed width.
    pub(crate) fn window_facts(&self, rows: usize) -> WindowFacts {
        let Some(store) = &self.store else {
            return WindowFacts {
                boundary: WindowBoundary::NotReady,
                write: WindowWriteState::Unavailable,
                bodies: Vec::new(),
                trim_before: None,
                first_recorded: None,
            };
        };
        let mut facts = store.window_facts(rows);
        if self.cols != store.width() {
            if !matches!(facts.boundary, WindowBoundary::FrameOpen) {
                facts.boundary = WindowBoundary::NotReady;
            }
            for body in &mut facts.bodies {
                body.trimmable = false;
            }
        }
        facts
    }

    /// The records of the history's held lines (`LineStore::held_records`).
    pub(crate) fn held_records(&self) -> HeldRecords {
        self.store
            .as_ref()
            .map(LineStore::held_records)
            .unwrap_or_default()
    }

    /// The records a cut may take, as it frees them (`LineStore::record_ends`).
    pub(crate) fn record_ends(&self, needed: u64) -> impl Iterator<Item = (LineNo, u64)> + '_ {
        self.store
            .iter()
            .flat_map(move |store| store.record_ends(needed))
    }

    /// The number the alternate buffer's first row takes.
    pub(crate) fn set_base(&mut self, base: LineNo) {
        if self.base != base.0 {
            self.base = base.0;
            self.renumbered = true;
        }
    }

    /// The line holding the screen's first row.
    pub(crate) fn screen_line(&self) -> LineNo {
        self.ring_ids()
            .nth(self.ring.history())
            .map_or(LineNo(self.base), |(id, _)| id.line)
    }

    /// The cursor's line, and the cursor's cell offset in it.
    pub(crate) fn cursor_point(&self) -> (LineNo, usize) {
        let (id, start) = self
            .ring_ids()
            .nth(self.ring.history() + self.y)
            .expect("the cursor's row is held");
        (id.line, start as usize + self.x)
    }

    /// Read directly from a line number. Only exhaustion of the stored
    /// fragments lets the walk continue at the first ring row.
    pub(crate) fn display_rows(&self, top: RowId, width: usize, limit: usize) -> DisplayRows<'_> {
        let mut rows = Vec::new();
        if limit == 0 {
            return DisplayRows {
                rows,
                history_rows: 0,
                stop: DisplayStop::Limit { next: top },
            };
        }
        let (start, history_rows) = if top.line.0 < self.base {
            let Some(mut walk) = self
                .store
                .as_ref()
                .and_then(|store| store.display_from(top, width))
            else {
                return DisplayRows {
                    rows,
                    history_rows: 0,
                    stop: DisplayStop::Lost,
                };
            };
            let stop = walk.visit_within(limit, |id, start, end, row| {
                rows.push(DisplayRow {
                    id,
                    start,
                    end,
                    row: Cow::Owned(row),
                });
            });
            let history_rows = rows.len();
            match stop {
                Err((need, next)) => {
                    return DisplayRows {
                        rows,
                        history_rows,
                        stop: DisplayStop::Need {
                            need,
                            next,
                            remaining: limit - history_rows,
                        },
                    };
                }
                Ok(Some(next)) => {
                    return DisplayRows {
                        rows,
                        history_rows,
                        stop: DisplayStop::Limit { next },
                    };
                }
                Ok(None) => (0, history_rows),
            }
        } else {
            let Some(at) = self.ring_index(top) else {
                return DisplayRows {
                    rows,
                    history_rows: 0,
                    stop: DisplayStop::Lost,
                };
            };
            (at, 0)
        };
        let mut ring = self.ring_rows().skip(start);
        for (id, start, end, row) in ring.by_ref().take(limit - history_rows) {
            rows.push(DisplayRow {
                id,
                start,
                end,
                row: self.cut(row, width),
            });
        }
        let stop = match ring.next() {
            Some((next, ..)) => DisplayStop::Limit { next },
            None => DisplayStop::End,
        };
        DisplayRows {
            rows,
            history_rows,
            stop,
        }
    }

    /// Held row `id` of a view `width` wide; none when no such row is held.
    /// Only its line is read, and nothing is counted. A stored link's address
    /// of more than `longest` bytes is not copied: its cells only say that
    /// there is one. The ring's rows are as they stand.
    pub(crate) fn held_row_of(
        &self,
        id: RowId,
        width: usize,
        longest: usize,
    ) -> Result<Option<ShownRow<'_>>, Need> {
        if id.line.0 >= self.base {
            let row = self.ring_rows().find(|(at, ..)| *at == id);
            return Ok(row.map(|(id, start, end, row)| ShownRow {
                id,
                start,
                end,
                row: self.cut(row, width),
            }));
        }
        let store = self.store.as_ref();
        let Some(mut walk) = store.and_then(|store| store.full_from(id, width, longest)) else {
            return Ok(None);
        };
        let mut read = None;
        walk.visit_within(1, |id, start, end, row| {
            read = Some(ShownRow {
                id,
                start,
                end,
                row: Cow::Owned(row),
            });
        })
        .map_err(|(need, _)| need)?;
        // A line with fewer rows than that gives its last.
        Ok(read.filter(|row| row.id == id))
    }

    /// The row of line `line` in a view `width` wide that holds its cell
    /// `cell`, its last for a cell past its end; none for a line not held.
    /// The ring's rows break where they do on the screen at every width.
    pub(crate) fn row_holding(
        &self,
        line: LineNo,
        cell: u32,
        width: usize,
    ) -> Result<Option<RowStart>, Need> {
        let found = if line.0 >= self.base {
            self.ring_ids()
                .skip_while(|(id, _)| id.line < line)
                .take_while(|&(id, start)| id.line == line && start <= cell)
                .last()
        } else if let Some(store) = &self.store {
            store.row_holding(line, cell, width)?
        } else {
            None
        };
        Ok(found.map(|(id, start)| RowStart { id, start }))
    }

    /// The record missing a little past line `line`, `toward` older or newer
    /// lines (`LineStore::missing_ahead`); none past the store's newest line,
    /// as the ring is always in memory.
    pub(crate) fn missing_ahead(&self, line: LineNo, toward: Toward, near: usize) -> Option<Need> {
        self.store.as_ref()?.missing_ahead(line, toward, near)
    }

    /// Held rows `range` of a view `width` wide, each with its id and the
    /// offsets in its line of its first cell and of the next row: the stored
    /// ones laid out at `width`, the ring's cut to it (`cut`) with the ids
    /// and offsets they have on the screen.
    pub(crate) fn held_rows_at(
        &self,
        range: Range<usize>,
        width: usize,
    ) -> impl Iterator<Item = ShownRow<'_>> {
        let stored = self.stored_at(width);
        let mut laid = Vec::new();
        if let (Some(store), true) = (&self.store, range.start < stored) {
            let want = range.end.min(stored) - range.start;
            let mut walk = exact_store(store.rows_from(range.start as u64, width));
            let result = walk.visit_within(want, |id, start, end, row| {
                laid.push(ShownRow {
                    id,
                    start,
                    end,
                    row: Cow::Owned(row),
                });
            });
            let _ = exact_store(result.map_err(|(need, _)| need));
        }
        let ring = range.start.saturating_sub(stored)..range.end.saturating_sub(stored);
        laid.into_iter().chain(
            self.ring_rows()
                .skip(ring.start)
                .take(ring.len())
                .map(move |(id, start, end, row)| ShownRow {
                    id,
                    start,
                    end,
                    row: self.cut(row, width),
                }),
        )
    }

    /// Held row `index` of a view `width` wide; it panics past
    /// `held_at(width)`.
    pub(crate) fn held_row_at(&self, index: usize, width: usize) -> Cow<'_, Row> {
        let stored = self.stored_at(width);
        if index >= stored {
            return self.cut(&self.ring.lines[index - stored], width);
        }
        self.held_rows_at(index..index + 1, width)
            .next()
            .expect("a stored row")
            .row
    }

    /// The index of the held row `id` in a view `width` wide: its line's
    /// last row past its rows, the next held line's first row for a line
    /// not held (0 below the first), and `held_at(width)` past the last.
    pub(crate) fn index_of_at(&self, id: RowId, width: usize) -> usize {
        if id.line.0 < self.base {
            return self.store.as_ref().map_or(0, |store| {
                exact_store(store.index_of(id.line.0, id.sub, width)) as usize
            });
        }
        let stored = self.stored_at(width);
        self.ring_index(id)
            .map_or_else(|| self.held_at(width), |at| stored + at)
    }

    /// Where row `top` stands in a view `width` wide, the history's part
    /// estimated where its exact rows are not at hand (`LineStore::extent`).
    pub(crate) fn extent_at(&self, top: RowId, width: usize) -> ScrollExtent {
        let (above, stored) = self
            .store
            .as_ref()
            .map_or((0, 0), |store| store.extent(top, width));
        let (above, stored) = (above as usize, stored as usize);
        let ring = self.ring.lines.len();
        ScrollExtent {
            above: if top.line.0 < self.base {
                above
            } else {
                stored.saturating_add(self.ring_index(top).unwrap_or(ring))
            },
            held: stored.saturating_add(ring),
        }
    }

    /// Ring position with a sub-row beyond the line clamped to its last.
    fn ring_index(&self, id: RowId) -> Option<usize> {
        let mut found = None;
        for (at, (row, _)) in self.ring_ids().enumerate() {
            if row.line == id.line {
                found = Some(at);
                if row.sub >= id.sub {
                    break;
                }
            } else if found.is_some() {
                break;
            }
        }
        found
    }

    // --- Packing --------------------------------------------------------------

    /// Validate the emitted IDs, without reading geometry or pinning any
    /// bodies. A stored line's last sub-row was established by layout.
    pub(crate) fn prepared_window(
        &self,
        mut rows: impl Iterator<Item = RowId>,
    ) -> Result<Option<RangeInclusive<LineNo>>, ShowError> {
        let first = rows.next().ok_or(ShowError::Empty)?;
        let mut ring = self.ring_ids().map(|(id, _)| id);
        let mut rows = rows.peekable();
        let window = if first.line.0 < self.base {
            let mut lines = self
                .store
                .as_ref()
                .and_then(|store| store.lines_after(first.line))
                .ok_or(ShowError::Lost)?;
            let mut previous = first;
            while let Some(row) = rows.next_if(|row| row.line.0 < self.base) {
                let follows = if row.line == previous.line {
                    previous.sub.checked_add(1) == Some(row.sub)
                } else {
                    row.sub == 0 && lines.next() == Some(row.line)
                };
                if !follows {
                    return Err(ShowError::Discontinuous);
                }
                previous = row;
            }
            // A frame crossing into the ring must exhaust stored lines.
            if rows.peek().is_some() && lines.next().is_some() {
                return Err(ShowError::Discontinuous);
            }
            Some(first.line..=previous.line)
        } else {
            if !ring.any(|id| id == first) {
                return Err(ShowError::Lost);
            }
            None
        };
        for row in rows {
            if ring.next() != Some(row) {
                return Err(ShowError::Discontinuous);
            }
        }
        Ok(window)
    }

    pub(crate) fn replace_window(&mut self, view: u64, lines: Option<RangeInclusive<LineNo>>) {
        if let Some(store) = &mut self.store {
            store.replace_window(view, lines);
        }
    }

    /// The bodies of view `view`'s window used now (`LineStore::touch_window`).
    pub(crate) fn touch_window(&mut self, view: u64) {
        if let Some(store) = &mut self.store {
            store.touch_window(view);
        }
    }

    /// View `view`, `width` wide, shows `rows` held rows from `top`: the
    /// stored lines among them stay unpacked — one window a view, until the
    /// frame's close (`LineStore::show`).
    pub(crate) fn show(&mut self, view: u64, width: usize, top: RowId, rows: usize) {
        self.count(width);
        let start = self.index_of_at(top, width) as u64;
        if let Some(store) = &mut self.store {
            exact_store(store.show(view, width, start..start + rows as u64));
        }
    }

    /// View `view`'s window gone (`LineStore::forget_view`).
    pub(crate) fn forget_view(&mut self, view: u64) {
        if let Some(store) = &mut self.store {
            store.forget_view(view);
        }
    }

    /// No window stands until a view is drawn again
    /// (`LineStore::forget_windows`).
    pub(crate) fn forget_windows(&mut self) {
        if let Some(store) = &mut self.store {
            store.forget_windows();
        }
    }

    /// A closed block of the history to pack (`LineStore::take_pack_job`).
    pub(crate) fn take_pack_job(&mut self) -> Option<PackJob> {
        self.store.as_mut()?.take_pack_job()
    }

    /// One non-blocking packing admission (`LineStore::take_pack_job_with`).
    pub(crate) fn take_pack_job_with<R>(
        &mut self,
        admit: impl FnOnce(u64) -> Option<R>,
    ) -> PackOutcome<R> {
        match self.store.as_mut() {
            Some(store) => store.take_pack_job_with(admit),
            None => PackOutcome::NoJob,
        }
    }

    /// A packing comes back (`LineStore::install`).
    pub(crate) fn install_packed(&mut self, packed: Packed) -> Option<LineNo> {
        self.store.as_mut()?.install(packed)
    }

    /// A packed block to spill (`LineStore::take_spill_job`).
    pub(crate) fn take_spill_job(&mut self, reserve: Reserve, keep: usize) -> Option<SpillJob> {
        self.store.as_mut()?.take_spill_job(reserve, keep)
    }

    /// The packed block `made` to spill (`LineStore::take_spill_job_for`).
    pub(crate) fn take_spill_job_for(
        &mut self,
        reserve: Reserve,
        made: u64,
        keep: usize,
    ) -> Option<SpillJob> {
        self.store
            .as_mut()?
            .take_spill_job_for(reserve, made, keep)
    }

    /// One non-blocking spill admission (`LineStore::take_spill_job_with`).
    pub(crate) fn take_spill_job_with<R>(
        &mut self,
        reserve: Reserve,
        keep: usize,
        admit: impl FnOnce(u64) -> Option<R>,
    ) -> SpillOutcome<R> {
        match &mut self.store {
            Some(store) => store.take_spill_job_with(reserve, keep, admit),
            None => SpillOutcome::NoJob,
        }
    }

    /// One targeted spill admission (`LineStore::take_spill_job_for_with`).
    pub(crate) fn take_spill_job_for_with<R>(
        &mut self,
        reserve: Reserve,
        made: u64,
        first: LineNo,
        rows: usize,
        protected: ProtectedTail,
        admit: impl FnOnce(u64) -> Option<R>,
    ) -> SpillOutcome<R> {
        match &mut self.store {
            Some(store) => {
                store.take_spill_job_for_with(reserve, made, first, rows, protected, admit)
            }
            None => SpillOutcome::NoJob,
        }
    }

    /// Cancels a spill job (`LineStore::cancel_spill`).
    pub(crate) fn cancel_spill(&mut self, job: SpillJob) -> Finished {
        match &mut self.store {
            Some(store) => store.cancel_spill(job),
            None => Finished::Stale,
        }
    }

    /// An accepted record to read (`LineStore::take_read_job`).
    pub(crate) fn take_read_job(&mut self, reserve: Reserve) -> Option<ReadJob> {
        self.store.as_mut()?.take_read_job(reserve)
    }

    /// One non-blocking read admission (`LineStore::take_read_job_with`).
    pub(crate) fn take_read_job_with<R>(
        &mut self,
        reserve: Reserve,
        kind: ReadKind,
        admit: impl FnOnce(u64) -> Option<R>,
    ) -> ReadOutcome<R> {
        match &mut self.store {
            Some(store) => store.take_read_job_with(reserve, kind, admit),
            None => ReadOutcome::NoJob,
        }
    }

    /// Classifies whether a record can be read now
    /// (`LineStore::read_availability`).
    pub(crate) fn read_availability(
        &self,
        reserve: Reserve,
        kind: ReadKind,
    ) -> ReadAvailability {
        match &self.store {
            Some(store) => store.read_availability(reserve, kind),
            None => ReadAvailability::Missing,
        }
    }

    /// Cancels a read job (`LineStore::cancel_read`).
    pub(crate) fn cancel_read(&mut self, job: ReadJob) -> bool {
        match &mut self.store {
            Some(store) => store.cancel_read(job),
            None => false,
        }
    }

    /// Installs a verified read (`LineStore::finish_read`).
    pub(crate) fn finish_read(&mut self, done: ReadDone) -> Finished {
        match &mut self.store {
            Some(store) => store.finish_read(done),
            None => Finished::Stale,
        }
    }

    /// Installs a verified read and reports the detailed reason
    /// (`LineStore::finish_read_status`).
    pub(crate) fn finish_read_status(&mut self, done: ReadDone) -> ReadFinish {
        match &mut self.store {
            Some(store) => store.finish_read_status(done),
            None => ReadFinish::Stale,
        }
    }

    /// Installs verified geometry forms and reports the detailed reason
    /// (`LineStore::finish_geometry_status`).
    pub(crate) fn finish_geometry_status(&mut self, done: GeometryDone) -> ReadFinish {
        match &mut self.store {
            Some(store) => store.finish_geometry_status(done),
            None => ReadFinish::Stale,
        }
    }

    /// Finishes a confirmed spill (`LineStore::finish_spill`).
    pub(crate) fn finish_spill(&mut self, receipt: Receipt) -> Finished {
        match &mut self.store {
            Some(store) => store.finish_spill(receipt),
            None => Finished::Stale,
        }
    }

    /// Marks a permanently refused block (`LineStore::refuse_spill`).
    pub(crate) fn refuse_spill(&mut self, refusal: Refusal) -> Finished {
        match &mut self.store {
            Some(store) => store.refuse_spill(refusal),
            None => Finished::Stale,
        }
    }

    /// Accepted records whose last held fragment has left
    /// (`LineStore::take_released_records`).
    pub(crate) fn take_released_records(&mut self) -> Vec<Reserve> {
        match &mut self.store {
            Some(store) => store.take_released_records(),
            None => Vec::new(),
        }
    }

    // --- Text -----------------------------------------------------------------

    /// Visits the held lines from `from` (or the next held one that way)
    /// toward `toward`, each with its text, until `visit` breaks or a record
    /// must be loaded. Packed lines are read through the store's cache.
    pub(crate) fn try_scan(
        &mut self,
        from: LineNo,
        toward: Toward,
        visit: &mut dyn FnMut(LineNo, &LineText<'_>) -> ControlFlow<()>,
    ) -> ControlFlow<ScanStop> {
        let lines = self.ring_lines();
        let mut scratch = Scratch::default();
        let Screen { store, ring, .. } = self;
        match toward {
            Toward::Newer => {
                if let Some(store) = store {
                    store.scan(from.0, toward, visit)?;
                }
                let ring_rows = ring.lines.make_contiguous();
                let newer = lines.iter().filter(|(line, _)| *line >= from);
                Self::visit_ring(ring_rows, newer, &mut scratch, visit)
            }
            Toward::Older => {
                let ring_rows = ring.lines.make_contiguous();
                let older = lines.iter().rev().filter(|(line, _)| *line <= from);
                Self::visit_ring(ring_rows, older, &mut scratch, visit)?;
                match store {
                    Some(store) => store.scan(from.0, toward, visit),
                    None => ControlFlow::Continue(()),
                }
            }
        }
    }

    /// The held lines numbered in `lines`, as they stand now, to read apart
    /// from the screen: the history's (`LineStore::snapshot`), then a copy of
    /// the ring's, with the cells their rows start at.
    pub(crate) fn snapshot(&mut self, lines: Range<u64>) -> Snapshot {
        let mut parts = Vec::new();
        if let Some(store) = &self.store {
            store.snapshot(lines.clone(), &mut parts);
        }
        let mut ring = self.ring_lines();
        ring.retain(|(line, _)| lines.contains(&line.0));
        if let Some(&(first, _)) = ring.first() {
            let starts: Vec<u32> = self.ring_ids().map(|(_, start)| start).collect();
            let rows: &[Row] = self.ring.lines.make_contiguous();
            parts.push(SnapshotPart::Held(HeldPart::screen(
                first,
                ring.into_iter()
                    .map(|(_, at)| (&rows[at.clone()], &starts[at])),
            )));
        }
        Snapshot::new(parts)
    }

    /// The ring's lines, each with the range of its rows.
    fn ring_lines(&self) -> Vec<(LineNo, Range<usize>)> {
        let mut lines: Vec<(LineNo, Range<usize>)> = Vec::new();
        for (at, (id, _)) in self.ring_ids().enumerate() {
            match lines.last_mut() {
                Some((line, rows)) if *line == id.line => rows.end = at + 1,
                _ => lines.push((id.line, at..at + 1)),
            }
        }
        lines
    }

    /// Visits the ring's `lines`, each its rows' range, with their texts.
    fn visit_ring<'l>(
        ring_rows: &[Row],
        lines: impl Iterator<Item = &'l (LineNo, Range<usize>)>,
        scratch: &mut Scratch,
        visit: &mut dyn FnMut(LineNo, &LineText<'_>) -> ControlFlow<()>,
    ) -> ControlFlow<ScanStop> {
        for (line, rows) in lines {
            let rows = &ring_rows[rows.start..rows.end];
            if visit(*line, &scratch.text(rows)).is_break() {
                return ControlFlow::Break(ScanStop::Visitor);
            }
        }
        ControlFlow::Continue(())
    }

    // --- Changes --------------------------------------------------------------

    /// Where resizes moved text since the last take, in order.
    pub(crate) fn take_shifts(&mut self) -> Vec<Shift> {
        std::mem::take(&mut self.shifts)
    }

    /// The held lines that changed since the last take, sorted, their rows'
    /// bits cleared; returns whether every held line counts as changed.
    /// Every one does at the first take: a taker that never took has seen
    /// none, so the lines stored before it are not recorded.
    pub(crate) fn take_changes(&mut self, lines: &mut Vec<LineNo>) -> bool {
        let never_taken = self.stored_changes.is_none();
        let renumbered = std::mem::take(&mut self.renumbered);
        let shifted = self
            .store
            .as_mut()
            .is_some_and(|store| store.take_trim_shifted());
        let all = renumbered | shifted | never_taken;
        let record = self.stored_changes.get_or_insert_with(Vec::new);
        if let Some(store) = &self.store {
            let first = store.first().unwrap_or(u64::MAX);
            lines.extend(
                record
                    .drain(..)
                    .filter(|line| line.0 >= first && store.holds(line.0)),
            );
        }
        let ids: Vec<RowId> = self.ring_ids().map(|(id, _)| id).collect();
        let main = self.store.is_some();
        let mut below = std::mem::take(&mut self.restructured);
        for (at, (row, id)) in self.ring.lines.iter_mut().zip(&ids).enumerate() {
            if row.take_rewrapped() && main {
                // The lines below take other numbers, and the line above
                // gained or lost this row.
                below = true;
                if at > 0 {
                    lines.push(ids[at - 1].line);
                }
            }
            if row.take_changed() || below {
                lines.push(id.line);
            }
        }
        lines.sort_unstable();
        lines.dedup();
        all
    }
}
