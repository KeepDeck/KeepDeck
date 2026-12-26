//! The emulator: bytes in, the screen, the modes, the replies and the changed
//! lines out. It reads the bytes as xterm 5.5 does and applies each action as
//! xterm's `InputHandler` does (`apply`).

pub(crate) mod apply;
mod osc;

#[cfg(test)]
mod check;
#[cfg(test)]
mod tests;

use crate::buffers::Buffers;
use crate::charset::Charsets;
use crate::encode::{self, MouseReports};
use crate::modes::ScreenModes;
use crate::parser::{Flow, Parser};
use crate::pen::Pen;
use crate::record::{GeometryDone, ReadDone};
use crate::screen::exact_store;
use std::ops::ControlFlow;

use crate::{
    Changes, Colors, CursorShape, CursorState, Fact, Finished, HeldRecords, LineNo, LineText,
    Modes, MouseEvent, Need, PackJob, PackOutcome, Packed, Palette, ProtectedTail,
    ReadAvailability, ReadFinish, ReadJob, ReadKind, ReadOutcome, Receipt, Refusal, RenderView,
    Reserve, RowId, ScanStop, Shift, ShowError, Snapshot, SpillJob, SpillOutcome, Toward, Wheel,
    WindowAction, WindowFacts, WindowOutcome, WindowSignal,
};

/// What the emulator starts with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Setup {
    /// Clamped to at least 2.
    pub cols: usize,
    /// Clamped to at least 1.
    pub rows: usize,
    /// How many rows of history the main screen keeps at first, counted at
    /// the width each line arrived at (`set_history_limit` changes it).
    pub scrollback: usize,
    /// The base colours.
    pub palette: Palette,
    /// LNM's start value: a line feed also returns to column 0 (xterm's
    /// `convertEol`).
    pub new_line_mode: bool,
    /// Whether the cursor starts blinking (xterm's `cursorBlink`).
    pub cursor_blink: bool,
}

/// The smallest screen: xterm's `MINIMUM_COLS` and `MINIMUM_ROWS`.
const MIN_COLS: usize = 2;
const MIN_ROWS: usize = 1;

pub struct VtEmulator {
    parser: Parser,
    state: State,
}

/// Everything the parser's actions change, apart from the parser so the two
/// borrow separately.
struct State {
    buffers: Buffers,
    pen: Pen,
    charsets: Charsets,
    modes: Modes,
    screen_modes: ScreenModes,
    /// LNM: survives RIS and DECSTR, as xterm's option does.
    new_line_mode: bool,
    cursor: Cursor,
    /// Whether the terminal has the focus, as the caller last said; RIS
    /// keeps it.
    focused: bool,
    /// The last mouse event reported, which a move to the same place does
    /// not repeat.
    mouse_reports: MouseReports,
    /// The span of the last printed cluster, or 0 when nothing may join it
    /// (xterm's `precedingJoinState`).
    join: usize,
    /// The last action printed: a print continues its run, which xterm
    /// prints in one call however the input was cut, so it does not begin
    /// one. A resize ends the run, as xterm's next write prints anew.
    printing: bool,
    responses: Vec<u8>,
    facts: Vec<Fact>,
    /// Treat every held line as changed at the next take.
    all_changed: bool,
    /// The base colours, which a restore (OSC 104, 110–112) goes back to.
    palette: Palette,
    colors: Colors,
    /// The cluster REP repeats, copied out of its cell.
    repeat: Vec<char>,
    /// The action being applied set mode 2026 (`?2026h`), opening a
    /// synchronized update or one already open: the read stops right after
    /// it.
    opened: bool,
}

/// How the cursor is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Cursor {
    shape: CursorShape,
    blink: bool,
    hidden: bool,
}

impl VtEmulator {
    pub fn new(setup: Setup) -> Self {
        let cols = setup.cols.max(MIN_COLS);
        let rows = setup.rows.max(MIN_ROWS);
        Self {
            parser: Parser::new(),
            state: State {
                buffers: Buffers::new(cols, rows, setup.scrollback),
                pen: Pen::default(),
                charsets: Charsets::default(),
                modes: Modes::default(),
                screen_modes: ScreenModes::default(),
                new_line_mode: setup.new_line_mode,
                cursor: Cursor {
                    shape: CursorShape::Block,
                    blink: setup.cursor_blink,
                    hidden: false,
                },
                focused: false,
                mouse_reports: MouseReports::default(),
                join: 0,
                printing: false,
                responses: Vec::new(),
                facts: Vec::new(),
                all_changed: false,
                palette: setup.palette,
                colors: Colors::new(&setup.palette),
                repeat: Vec::new(),
                opened: false,
            },
        }
    }

    /// Reads the program's bytes. The read stops right after a sequence that
    /// opens a synchronized update (`?2026h`, also while one is open) or
    /// closes an open one (`?2026l`, DECSTR or RIS), so the caller can show
    /// what stands before an update, and an update whole; it calls again
    /// with the rest. After a stop, `modes().synchronized_output` tells an
    /// opening (set) from a closing (clear).
    ///
    /// `Some(n)`: the read stopped after the first `n` bytes —
    /// `Some(bytes.len())` when the sequence ends them. `None`: every byte
    /// was read and nothing stopped it. The emulator holds no timer and no
    /// rule about showing: it only reports where it stopped.
    #[must_use]
    pub fn process(&mut self, bytes: &[u8]) -> Option<usize> {
        let state = &mut self.state;
        let mut stopped = false;
        let read = self.parser.advance(bytes, |action| {
            let flow = state.apply(action);
            stopped |= flow == Flow::Stop;
            flow
        });
        stopped.then_some(read)
    }

    /// The report of a mouse event under the program's mouse protocol, in
    /// SGR, or `None` when it reports nothing — no event without SGR
    /// ([`crate::MouseProtocol::reported`]). The bytes are the caller's to
    /// send; they never join the replies.
    pub fn report_mouse(&mut self, event: &MouseEvent) -> Option<Vec<u8>> {
        let state = &mut self.state;
        let protocol = state.modes.mouse;
        state
            .mouse_reports
            .report(event, protocol, state.buffers.active())
    }

    /// What a wheel turn of `lines` whole lines over `event`'s cell does
    /// (`event.button` is the wheel; `Up` turns toward older output).
    /// `lines` is xterm's `getLinesScrolled`: the turn's delta in rows, times
    /// the fast-scroll factor while Option is held (`fastScrollModifier`
    /// `alt`, `fastScrollSensitivity` 5), with whole lines taken after the
    /// factor — the caller's, who knows the row height. A report or arrow
    /// keys need a whole line; a scroll of the view does not: the caller
    /// scrolls it by the turn's points, as xterm's viewport does. Shift held
    /// does nothing, as in xterm.
    pub fn wheel(&mut self, event: &MouseEvent, lines: u32) -> Wheel {
        let state = &mut self.state;
        let modes = state.modes;
        state
            .mouse_reports
            .wheel(event, lines, modes, state.buffers.active())
    }

    /// The arrow keys that walk the shell's cursor to screen cell (`col`,
    /// `row`) on an Option+click, as xterm sends them; `None` for none.
    pub fn move_to_cell(&self, col: usize, row: usize) -> Option<Vec<u8>> {
        let state = &self.state;
        encode::move_to_cell(
            state.buffers.active(),
            col,
            row,
            state.modes.cursor_keys_app,
        )
    }

    /// Closes an open synchronized update, as the caller does when the
    /// program keeps one open too long. Nothing when none is open.
    pub fn end_synchronized_update(&mut self) {
        self.state.modes.synchronized_output = false;
    }

    /// Resizes the screen, clamped to at least 2×1. A request for the current
    /// size does nothing.
    pub fn resize(&mut self, cols: usize, rows: usize) {
        let state = &mut self.state;
        let screen = state.buffers.active();
        if (cols, rows) == (screen.cols(), screen.rows()) {
            return;
        }
        state.buffers.resize(cols.max(MIN_COLS), rows.max(MIN_ROWS));
        state.all_changed = true;
        state.printing = false;
    }

    /// The shown screen, borrowed: a view as wide as the screen.
    pub fn view(&self) -> RenderView<'_> {
        self.render(self.state.buffers.active().cols())
    }

    /// Borrow a view for [`RenderView::step`] without preparing history
    /// counts. Its total height and row text may still require reads.
    pub fn view_for_step(&self, width: usize) -> RenderView<'_> {
        self.render(width.max(1))
    }

    /// The shown screen as a view `width` columns wide (at least 1) reads
    /// it: the history's lines laid out at `width`, as xterm's reflow lays
    /// them, and the screen's rows — the newest line's above it with them —
    /// cut to it or filled with empty cells, each keeping its id; the
    /// screen stays the program's size. At the screen's width it is
    /// [`view`](Self::view). The history's rows at `width` are counted
    /// first, a block at a time, and kept while a block holds the same
    /// lines; a block keeps one other width counted, so a view at a third
    /// counts anew each time.
    pub fn view_at(&mut self, width: usize) -> RenderView<'_> {
        exact_store(self.try_view_at(width))
    }

    /// Like [`view_at`](Self::view_at), but returns the record needed for an
    /// exact height. Retrying reuses completed block counts. A known height
    /// does not guarantee that the rows' text is available.
    pub fn try_view_at(&mut self, width: usize) -> Result<RenderView<'_>, Need> {
        let width = width.max(1);
        self.state.buffers.active_mut().try_count(width)?;
        Ok(self.render(width))
    }

    /// The protected fresh history tail for `rows` displayed history rows at
    /// the current screen width, using the standard line wrapping. The live
    /// screen and open line remain in the ring outside the stored history.
    /// Returns `Need` when exact geometry or a body is unavailable instead of
    /// changing the reported boundary.
    pub fn protected_tail(&self, rows: usize) -> Result<ProtectedTail, Need> {
        self.state.buffers.main().protected_tail(rows)
    }

    /// The protected fresh history tail for `rows` displayed history rows at
    /// `width`.
    pub fn protected_tail_at(&self, width: usize, rows: usize) -> Result<ProtectedTail, Need> {
        self.state
            .buffers
            .main()
            .protected_tail_at(width.max(1), rows)
    }

    /// Applies one owner-chosen memory-window action when `rows` displayed
    /// history rows still have `expected` as their protected tail at the
    /// store's width. Defers before changing anything on an open frame,
    /// unavailable exact geometry, unsettled width, or what else holds its
    /// blocks as the action tells; stale decisions change nothing. A trim that
    /// leaves a trimmed head reports its concrete `Need` in `AppliedNeed`
    /// instead of repeating the completed trim.
    pub fn apply_window(
        &mut self,
        action: WindowAction,
        rows: usize,
        expected: ProtectedTail,
    ) -> WindowOutcome {
        self.state
            .buffers
            .main_mut()
            .apply_window(action, rows, expected)
    }

    /// Whether the main history has a pending frame (set-aside lines not yet
    /// matched by a frame close), in which case window facts report
    /// [`WindowBoundary::FrameOpen`](crate::WindowBoundary::FrameOpen).
    pub fn has_pending_frame(&self) -> bool {
        self.state.buffers.main().has_pending()
    }

    /// The cheap material-change signal for window-policy scheduling: no
    /// block, row or line scan and no protected-tail computation.
    pub fn window_signal(&self) -> WindowSignal {
        self.state.buffers.main().window_signal()
    }

    /// Gathers one Pane's window-policy facts at the store's agreed width:
    /// boundary readiness, open frame, the write slot and every resident
    /// body of a closed block with its intervals, holds and executability.
    /// Does not copy or unpack bodies, walk lines, read disk or make a
    /// decision.
    pub fn window_facts(&self, rows: usize) -> WindowFacts {
        self.state.buffers.main().window_facts(rows)
    }

    /// The records on disk the main history's held lines are in, the oldest
    /// first, and the first line in memory alone. Walks all the blocks; reads
    /// nothing.
    pub fn held_records(&self) -> HeldRecords {
        self.state.buffers.main().held_records()
    }

    /// The records on disk that [`WindowAction::TrimShown`] may drop from the
    /// main history, in the order it frees them: the last line held of each
    /// and the bytes its file takes. None when all of them together take fewer
    /// than `needed`. Walks no block past the last one asked for.
    pub fn record_ends(&self, needed: u64) -> impl Iterator<Item = (LineNo, u64)> + '_ {
        self.state.buffers.main().record_ends(needed)
    }

    /// The shown screen as a view `width` wide reads it.
    fn render(&self, width: usize) -> RenderView<'_> {
        let state = &self.state;
        let screen = state.buffers.active();
        let cursor = CursorState {
            row: screen.y,
            col: screen.x,
            visible: !state.cursor.hidden,
            shape: state.cursor.shape,
            blink: state.cursor.blink,
        };
        RenderView::new(screen, width, cursor, &state.colors)
    }

    /// Ends a frame: the caller calls it when a batch of the program's
    /// output is read. History that ED3 or RIS set aside is matched to the
    /// lines printed since: lines printed again keep their numbers, a line
    /// that changed keeps the number of the one it replaces, and what did
    /// not come back goes. Every window `show` kept goes too: the caller
    /// shows each view it draws after it again, and a view it no longer
    /// draws keeps nothing unpacked. The emulator closes a frame itself
    /// before a resize and before the next ED3 or RIS; those closes keep
    /// the windows.
    pub fn close_frame(&mut self) {
        self.state.buffers.close_frame();
    }

    /// How many times ED3 or RIS wiped the main screen's history, counted as
    /// each comes, so a caller tells a line a wipe took from one the limit
    /// evicted. ED3 on the alternate screen wipes nothing, and eviction is
    /// no wipe.
    pub fn wipes(&self) -> u64 {
        self.state.buffers.main().wipes()
    }

    /// Whether a trim the owner chose ([`WindowAction::Trim`],
    /// [`WindowAction::TrimShown`]) dropped lines of the main screen's
    /// history since ED3 or RIS last wiped it. Lines past the limit, and
    /// those a wipe took, are not lost.
    pub fn history_lost(&self) -> bool {
        self.state.buffers.main().lost()
    }

    /// How many rows of history the main screen keeps, counted at the width
    /// each line arrived at. A lower limit evicts the oldest lines at once;
    /// a higher one keeps everything.
    pub fn set_history_limit(&mut self, rows: usize) {
        self.state.buffers.main_mut().set_history_limit(rows);
    }

    /// Visits the shown buffer's held lines with their texts, from line
    /// `from` (or the next held one that way) toward `toward`, until `visit`
    /// breaks. A packed block of the history is unpacked into the history's
    /// cache, which keeps the four read last. It ends as well at a line
    /// whose record is not in memory, and does not say so:
    /// [`try_scan`](Self::try_scan) does.
    pub fn scan(
        &mut self,
        from: LineNo,
        toward: Toward,
        visit: impl FnMut(LineNo, &LineText<'_>) -> ControlFlow<()>,
    ) {
        let _ = self.try_scan(from, toward, visit);
    }

    /// As [`scan`](Self::scan), telling how it ended: `Continue` past the
    /// last held line that way, else why it stopped before
    /// ([`ScanStop`]). On a miss nothing of the line it names was visited;
    /// once its record is loaded, another scan from that line goes on.
    ///
    /// Nothing is held for that line meanwhile. One evicted by then is passed
    /// over, as any line not held is: the first line visited has another
    /// number. After a wipe ([`wipes`](Self::wipes)) or a switch of the
    /// buffer the number may be another line's. While a frame is open
    /// ([`has_pending_frame`](Self::has_pending_frame)) the lines it set
    /// aside are not held, and none is needed for them.
    pub fn try_scan(
        &mut self,
        from: LineNo,
        toward: Toward,
        mut visit: impl FnMut(LineNo, &LineText<'_>) -> ControlFlow<()>,
    ) -> ControlFlow<ScanStop> {
        self.state
            .buffers
            .active_mut()
            .try_scan(from, toward, &mut visit)
    }

    /// The shown buffer's held lines from `from` to `last`, or to its newest
    /// with none told, as they stand now: whole lines, to read apart from the
    /// emulator and on any thread, whatever comes after. A line not held is
    /// passed over, as [`try_scan`](Self::try_scan) passes it, and so are
    /// those an open frame set aside.
    ///
    /// Nothing is read or unpacked for it. Lines of an accepted record come as
    /// the record's name alone; a closed block's text is shared, and stays in
    /// memory until its part is dropped; what still changes is copied.
    pub fn snapshot(&mut self, from: LineNo, last: Option<LineNo>) -> Snapshot {
        let end = last.map_or(u64::MAX, |last| last.0.saturating_add(1));
        self.state.buffers.active_mut().snapshot(from.0..end)
    }

    /// View `view` — any number the caller keeps for it — `width` wide (as
    /// [`view_at`](Self::view_at) reads it) shows `rows` held rows from
    /// `top`; for the bottom of the output, the screen's first row. The
    /// history's blocks holding them are unpacked into its cache (it keeps
    /// four), so a view read after it finds them unpacked, and none of them
    /// is packed while the window stands: one window a view, whatever its
    /// width, which the view's next `show` replaces, until
    /// [`close_frame`](Self::close_frame) forgets them all, or
    /// [`forget_view`](Self::forget_view) the view's. Call it before
    /// every frame built from the view, even when the view stands still:
    /// `scan`, a resize and the frame's close read packed blocks through
    /// the same cache and may push the shown ones out. The alternate
    /// screen's rows are numbered from the main screen's, so its view holds
    /// none of the history.
    pub fn show(&mut self, view: u64, width: usize, top: RowId, rows: usize) {
        self.state
            .buffers
            .main_mut()
            .show(view, width.max(1), top, rows);
    }

    /// Commit a complete, current frame's actual row IDs in display order.
    /// The caller checks the rendering attempt, screen and width. A rejected
    /// range leaves the previous window intact. A screen-only frame clears
    /// it, including on the alternate screen. To clear without a frame use
    /// [`forget_view`](Self::forget_view).
    pub fn show_prepared(
        &mut self,
        view: u64,
        rows: impl IntoIterator<Item = RowId>,
    ) -> Result<(), ShowError> {
        let buffers = &mut self.state.buffers;
        let window = buffers.active().prepared_window(rows.into_iter())?;
        buffers.main_mut().replace_window(view, window);
        Ok(())
    }

    /// Count the history `view` shows as used now, before a record past it is
    /// read: that one takes the place of another in the cache first. For a
    /// view that moved. One only drawn again where it stood must not call it:
    /// with every output it could push out the records another view's frame
    /// is still being read from.
    pub fn touch_shown(&mut self, view: u64) {
        self.state.buffers.main_mut().touch_window(view);
    }

    /// View `view` shows nothing any more, for good: the window its last
    /// [`show`](Self::show) kept goes now, not at the frame's close, so a
    /// screen that stays silent packs its blocks all the same. A view with
    /// no window changes nothing.
    pub fn forget_view(&mut self, view: u64) {
        self.state.buffers.main_mut().forget_view(view);
    }

    /// A closed block of the history to pack: the newest one that is not
    /// packed, not shown and not already out. `pack` it on any thread and
    /// hand the result to `install_packed` of this emulator. The caller
    /// installs the result of every job it takes: a block whose job never
    /// comes back stays out, and is never offered or packed again — it is
    /// read unpacked for as long as it is held.
    pub fn take_pack_job(&mut self) -> Option<PackJob> {
        self.state.buffers.main_mut().take_pack_job()
    }

    /// One non-blocking attempt to take a closed block for packing. Before
    /// the block goes out, `admit` receives the worst-case bytes its input
    /// and packed result can take and returns the caller's reservation token
    /// when it reserves them, or `None` when no room is available now.
    ///
    /// [`PackOutcome::Waiting`] leaves the same candidate packable for the
    /// next attempt, without setting it out or offering another block.
    /// Blocks over the input limit or with an unrepresentable reservation
    /// are skipped for good by later limited attempts while their body is
    /// unchanged; they stay readable and unpacked. [`PackOutcome::Issued`]
    /// carries the job and the token for that one block; hand it to
    /// [`install_packed`](Self::install_packed) as for [`take_pack_job`](Self::take_pack_job).
    /// The existing `take_pack_job` keeps its contract.
    pub fn take_pack_job_with<R>(
        &mut self,
        admit: impl FnOnce(u64) -> Option<R>,
    ) -> PackOutcome<R> {
        self.state.buffers.main_mut().take_pack_job_with(admit)
    }

    /// A packing comes back: the block it was made from keeps the packed
    /// body from now on, if the history still has it unpacked and no
    /// window shows it; a block a window shows is offered again once none
    /// does, and a result for a block that is gone is dropped. The last line
    /// of the block that keeps it, if one does.
    pub fn install_packed(&mut self, packed: Packed) -> Option<LineNo> {
        self.state.buffers.main_mut().install_packed(packed)
    }

    /// One packed block of the main history to spill, if the spill cell is
    /// free and the block lies fully before the newest `keep` held lines.
    ///
    /// The caller chooses `reserve` and guarantees that its
    /// `(session, generation)` pair stays unique among live owners and until
    /// every late response from a closed owner is impossible, and that `id`
    /// is unique within that pair. A late result of a closed owner must not
    /// be redirected to a new owner.
    ///
    /// A spill attempt ends in one of three ways, not more than one: pass the
    /// issued job to [`cancel_spill`](Self::cancel_spill) on this emulator to
    /// cancel it; pass its receipt to [`finish_spill`](Self::finish_spill) on
    /// this emulator to confirm it; or pass its [`Refusal`] to
    /// [`refuse_spill`](Self::refuse_spill) on this emulator when
    /// `prepare_spill` rejects the immutable job data. A successful
    /// confirmation needs no cancellation, and dropping the job alone does
    /// not free the spill cell. Use cancellation for an I/O error after
    /// preparation.
    pub fn take_spill_job(&mut self, reserve: Reserve, keep: usize) -> Option<SpillJob> {
        self.state.buffers.main_mut().take_spill_job(reserve, keep)
    }

    /// One packed block with serial `made` of the main history to spill, if
    /// the spill cell is free and that block lies fully before the newest
    /// `keep` held lines. A missing, changed or unavailable target returns
    /// `None`; another eligible earlier block is never substituted, and the
    /// spill cell is left unoccupied.
    pub fn take_spill_job_for(
        &mut self,
        reserve: Reserve,
        made: u64,
        keep: usize,
    ) -> Option<SpillJob> {
        self.state
            .buffers
            .main_mut()
            .take_spill_job_for(reserve, made, keep)
    }

    /// One non-blocking attempt to take a packed block for spilling. Before
    /// the block goes out, `admit` receives the worst-case bytes its prepared
    /// buffers and job data can take and returns the caller's reservation
    /// token when it reserves them, or `None` when no room is available now.
    /// An admission refusal leaves the spill cell unoccupied and the block
    /// available for a later attempt. A block whose pure preparation is
    /// permanently refused is returned as [`SpillOutcome::Refused`] without
    /// a budget token; pass its refusal to [`refuse_spill`](Self::refuse_spill)
    /// before taking later blocks.
    pub fn take_spill_job_with<R>(
        &mut self,
        reserve: Reserve,
        keep: usize,
        admit: impl FnOnce(u64) -> Option<R>,
    ) -> SpillOutcome<R> {
        self.state
            .buffers
            .main_mut()
            .take_spill_job_with(reserve, keep, admit)
    }

    /// One non-blocking targeted attempt to take packed block `made` for
    /// spilling, found by `first`, its oldest held line, as the window facts
    /// report it. The block holding `first` must have serial `made` even
    /// when an older eligible block exists; one that holds it with another
    /// serial is not taken in its place. A missing, changed or unavailable target
    /// returns [`SpillOutcome::NoJob`] without substituting another block,
    /// calling `admit`, or occupying the spill cell. An admission refusal
    /// returns [`SpillOutcome::Waiting`] without a cell, attempt change or
    /// reservation token; after a wake a fresh decision must be made before
    /// taking again. The block must lie wholly before the first line of
    /// `protected`, the protected tail the owner chose it by, which `rows`
    /// displayed history rows must still have at the store's width, as for
    /// [`apply_window`](Self::apply_window); a tail that moved meanwhile
    /// returns [`SpillOutcome::NoJob`] the same way.
    pub fn take_spill_job_for_with<R>(
        &mut self,
        reserve: Reserve,
        made: u64,
        first: LineNo,
        rows: usize,
        protected: ProtectedTail,
        admit: impl FnOnce(u64) -> Option<R>,
    ) -> SpillOutcome<R> {
        self.state
            .buffers
            .main_mut()
            .take_spill_job_for_with(reserve, made, first, rows, protected, admit)
    }

    /// Cancels a spill job if it is still the one the main history holds.
    ///
    /// To cancel an attempt, the caller must return its original job to the
    /// same emulator; cancellation is not required after a receipt is
    /// accepted or a refusal is applied. Dropping a job alone does not
    /// release its cell.
    pub fn cancel_spill(&mut self, job: SpillJob) -> Finished {
        self.state.buffers.main_mut().cancel_spill(job)
    }

    /// One accepted record to read, if the read cell is free, no frame is
    /// pending and a held fragment carries a record with exactly `reserve`.
    ///
    /// The caller must return this job to [`cancel_read`](Self::cancel_read)
    /// on the same emulator to free the read cell. Dropping the job or a
    /// copy of it does not free the cell. The reservation must stay unique
    /// among live owners until every late response from a closed owner is
    /// impossible; a late cancellation can only clear its own attempt.
    pub fn take_read_job(&mut self, reserve: Reserve) -> Option<ReadJob> {
        self.state.buffers.main_mut().take_read_job(reserve)
    }

    /// One non-blocking attempt to take an accepted record for `kind` of
    /// read. Before the read cell is occupied, `admit` receives the
    /// worst-case bytes the buffers and result can take and returns the
    /// caller's reservation token when it reserves them. A refusal leaves
    /// the read cell unoccupied and the record available for another try.
    pub fn take_read_job_with<R>(
        &mut self,
        reserve: Reserve,
        kind: ReadKind,
        admit: impl FnOnce(u64) -> Option<R>,
    ) -> ReadOutcome<R> {
        self.state
            .buffers
            .main_mut()
            .take_read_job_with(reserve, kind, admit)
    }

    /// Classifies why `reserve` can or cannot be taken for a read of `kind`
    /// now, without occupying the read cell or reserving memory.
    pub fn read_availability(
        &self,
        reserve: Reserve,
        kind: ReadKind,
    ) -> ReadAvailability {
        self.state
            .buffers
            .main()
            .read_availability(reserve, kind)
    }

    /// Cancels a read job if it is still the one the main history holds.
    ///
    /// A matching job frees the read cell even if its block has gone; a
    /// foreign or repeated cancellation leaves the cell untouched and
    /// returns `false`. Dropping a job or a copy of it is not cancellation.
    pub fn cancel_read(&mut self, job: ReadJob) -> bool {
        self.state.buffers.main_mut().cancel_read(job)
    }

    /// Installs a verified read body if `done` completes the main history's
    /// active read attempt and its recorded block is still held.
    ///
    /// A matching completion frees the read cell and installs its verified
    /// body into the cache without another unpack; if the recorded block is
    /// missing, pending or no longer matches, the cell is still freed and
    /// nothing is installed. A foreign or repeated completion leaves the
    /// occupied cell untouched and returns [`Finished::Stale`].
    pub fn finish_read(&mut self, done: ReadDone) -> Finished {
        self.state.buffers.main_mut().finish_read(done)
    }

    /// Completes a verified read with its explicit reason. A matching cell is
    /// freed once even when the record is temporarily pending or stale; only
    /// `Installed` installs the body, and `Pending` is the temporary obstacle
    /// to retry after the frame closes.
    pub fn finish_read_status(&mut self, done: ReadDone) -> ReadFinish {
        self.state.buffers.main_mut().finish_read_status(done)
    }

    /// Completes a verified geometry-only read. A matching cell is freed once;
    /// only `Installed` stores the verified forms, without replacing any
    /// cached body or the forms kept with it, and resolves the trimmed
    /// head's exact rows. `Pending` leaves the forms uninstalled for retry
    /// after the frame closes; foreign, repeated or missing responses are
    /// `Stale`. After `Installed`, the read cell is free, so the body can
    /// still be requested separately.
    pub fn finish_geometry_status(&mut self, done: GeometryDone) -> ReadFinish {
        self.state
            .buffers
            .main_mut()
            .finish_geometry_status(done)
    }

    /// Finishes a confirmed spill on the matching held block.
    ///
    /// This is the confirmation path for the receipt prepared from the job;
    /// it does not require cancelling the job. The caller must return the
    /// receipt to the same emulator that issued its job, and a late result of
    /// a closed owner must not be redirected to a new owner. The identity
    /// check against the spill cell is not a guarantee against misrouting a
    /// receipt after reservation identifiers were reused.
    pub fn finish_spill(&mut self, receipt: Receipt) -> Finished {
        self.state.buffers.main_mut().finish_spill(receipt)
    }

    /// Marks a packed block as permanently unspillable after a [`Refusal`].
    ///
    /// The caller must return the refusal to the same emulator that issued
    /// its job. A matching refusal frees the spill cell and marks the
    /// unrecorded packed block, whether held or pending; a non-matching
    /// refusal leaves the occupied cell untouched.
    pub fn refuse_spill(&mut self, refusal: Refusal) -> Finished {
        self.state.buffers.main_mut().refuse_spill(refusal)
    }

    /// Reserves of accepted records whose last held fragment has left the
    /// history since the last call. Each record appears once; the caller
    /// owns initiating its removal from the spill directory.
    pub fn take_released_records(&mut self) -> Vec<Reserve> {
        self.state.buffers.main_mut().take_released_records()
    }

    /// The modes the caller encodes input and draws by.
    pub fn modes(&self) -> Modes {
        Modes {
            alt_screen: self.state.buffers.alt_active(),
            ..self.state.modes
        }
    }

    /// The replies to the program, in order, since the last take.
    pub fn take_responses(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.state.responses)
    }

    /// What the program reported about itself since the last take, in
    /// order.
    pub fn take_facts(&mut self) -> Vec<Fact> {
        std::mem::take(&mut self.state.facts)
    }

    /// The lines that changed since the last take; the first take counts
    /// every line as changed, and until it nothing is recorded.
    pub fn take_changes(&mut self) -> Changes {
        let mut lines = Vec::new();
        let renumbered = self.state.buffers.take_changes(&mut lines);
        Changes {
            all: std::mem::take(&mut self.state.all_changed) | renumbered,
            lines,
        }
    }

    /// The text of the shown screen and its history that resizes gave other
    /// numbers since the last take, in order: a place from before it is
    /// carried through each in turn. A wipe, and the reprint after it, are not
    /// among them.
    pub fn take_shifts(&mut self) -> Vec<Shift> {
        self.state.buffers.take_shifts()
    }

    /// The terminal gained or lost the focus. A change is reported to a
    /// program that asked for focus reports (`?1004`), as xterm's textarea
    /// focus and blur do.
    pub fn set_focused(&mut self, focused: bool) {
        let state = &mut self.state;
        if state.focused != focused {
            state.focused = focused;
            if state.modes.focus_reporting {
                state.report_focus();
            }
        }
    }
}
