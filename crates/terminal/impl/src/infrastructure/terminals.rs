//! The terminals: one entry per terminal, keyed by the lifecycle's session
//! id. Each entry is a feeder — a thread that owns the terminal's screen
//! (keepdeck-vt) and runs its two machines ([`crate::domain::terminal`],
//! [`crate::domain::views`]) directly, fed through one ordered inbox: the
//! program's output, its exit, the input for its program and the pointer
//! over its views, its views' layout and the display's cell, and its
//! release, and what freezes its size, in the order they came. Every
//! piece of output is read and decided as it comes, with no wait for more,
//! and each Frame is built on that thread — for a view that shows the
//! terminal, when its views ask: a terminal no view shows hands out no
//! Frame. The screen answers its program's queries whether or not any view
//! shows it: the answers and the input go to the terminal's [`PtyWriter`]
//! in the order they arose, and the size its program is to hear goes there
//! too. What its program writes for the clipboard goes to the
//! [`Clipboard`] port, and so does a copy of its shown buffer, asked through
//! the same inbox; a paste of the pasteboard reads it there. A panic on a feeder's thread takes down that terminal's
//! screen alone ([`Out::Fell`]); a released terminal's last word, once it
//! is gone, is [`Out::Freed`].
//!
//! The page's layout routes each view to a terminal (the routes' machine,
//! [`crate::domain::routes`]) and is placed on the display the app
//! attaches, where the views are shown: a
//! feeder shows a Frame in a view, or lets a view go, only while the view
//! is routed to its terminal. The window's scroll gesture runs on a thread
//! of its own ([`crate::domain::gesture`]), and what it asks of a view goes
//! to the feeder of the terminal the view is routed to.
//!
//! At most [`OUTPUT_IN_FLIGHT`] bytes of a terminal's output are handed to
//! its feeder and not read yet; past that the program's side waits, so a
//! program that writes faster than its screen reads fills the PTY side's
//! queue — where the PTY feature decides what happens — and not this
//! terminal's inbox.
//!
//! It decides nothing: what a piece of output, a size or a release means is
//! the terminal's machine's; which view is drawn, where it stands and at
//! what size is its views'; which terminal a view shows is the routes';
//! which view a gesture scrolls, and how, is the gesture's; what input
//! sends is the keys'; what a view's search finds, and when it reads, is
//! the search's and its views'; what a copy's text is, is the clipboard's; the
//! history limit is the setting's; who
//! hears a fact or a fall is whoever gave the outlet, how bytes reach the
//! PTY is whoever gave the writer, how a text reaches the clipboard is
//! whoever gave the clipboard, and where a Frame is drawn is whoever
//! attached the display.

mod cleanup;
mod feeder;
mod gesture;
mod ordered_clipboard;
mod ordered_write;
mod shown;

use std::collections::BTreeMap;
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, SendError, Sender};
use std::sync::{Arc, Condvar, Mutex, Once, PoisonError};
use std::thread::{self, JoinHandle};

use keepdeck_lifecycle_api::SessionId;

pub use self::cleanup::{Answered, Cleanup, CleanupReport, SessionAnswer};
#[cfg(feature = "bench-window")]
pub use self::feeder::between::{accepted_between, take_written_between};
pub use self::ordered_write::OrderedWrite;

use self::feeder::{Answer, ClearAnswer, Copying, Feeder, Inbound, LinkAnswer, RetryAnswer};
use self::gesture::Runner;
use self::ordered_clipboard::OrderedClipboard;
use self::shown::Shown;
use super::packer::{HistoryUsage, Packer};
use super::render_loop::lock;
use crate::domain::clipboard::{Clipboard, Copied, Turn, Turns};
use crate::domain::display::{Drawn, ScrollerStyle, TerminalDisplay};
use crate::domain::frame::Caret;
use crate::domain::gesture::{CssPoint, ScrollInput};
use crate::domain::keys::{self, Input};
use crate::domain::layout::{Layout, ViewId, ViewTerminal};
use crate::domain::links::Link;
use crate::domain::metrics::CellMetrics;
use crate::domain::packing::Sender as PackingSender;
use crate::domain::pointer::Hover;
use crate::domain::search::{Findings, Search};
use crate::domain::selection::Select;
use crate::domain::terminal::{self, Event, FreezeBy, Frozen, Grid, PtyWriter};
use crate::domain::theme::TerminalTheme;
use crate::domain::views::{self, Metrics};
use serde::Serialize;
use ts_rs::TS;

/// How many bytes of a terminal's output may be in flight — handed to its
/// feeder and not read yet, or read while its output is held back — before
/// [`Terminals::output`] waits.
pub const OUTPUT_IN_FLIGHT: usize = 256 * 1024;

/// What a terminal hands out, on its feeder's thread.
#[derive(Clone, Debug, PartialEq)]
pub enum Out {
    /// What its program reported about itself — its title, its directory,
    /// a prompt's mark — as read, in order; of the titles, only a new one,
    /// the last of its piece ([`crate::domain::reports`]).
    Fact(keepdeck_vt::Fact),
    /// A panic took its screen down: no Frame and no fact comes any more,
    /// and the last Frames stay shown. Its program's output is read and
    /// dropped, its queries go unanswered and its input unwritten, a size
    /// still reaches its PTY, and a release still frees it and lets its
    /// views go.
    Fell,
    /// Its last word: released, it read what came before, let go of its
    /// views and freed its screen. Nothing of it comes after.
    Freed,
    /// Its program wrote its first bytes: it is launched. Said once.
    Launched,
    /// Input was written to its program: the person's key, and whether it
    /// only moved around, or text, the person's or the deck's.
    Entered(keys::Entry),
    /// The text input of `view`, the view with the focus, stands at
    /// `caret` now: the cursor's cell, after the text an input method
    /// composes.
    Caret { view: ViewId, caret: Caret },
    /// Whether `view` has a selection changed: what a copy of it reads, or
    /// waits for while a word or a line of it is still read.
    Selected { view: ViewId, has: bool },
    /// What the pointer over `view` shows changed: its cursor, and whether
    /// a link is under it.
    Hovered { view: ViewId, hover: Hover },
    /// What `view`'s search tells the page changed: its count and the hit
    /// it stands on, its query refused, or its end.
    Found { view: ViewId, findings: Findings },
    /// `view` has gone without the frame it is to show for a while, or does
    /// so no more ([`views::LATE`]).
    Late { view: ViewId, late: bool },
    /// The frame `view` is to show could not be read, and the last one stays;
    /// or it shows one again.
    Unreadable { view: ViewId, unreadable: bool },
    /// The person sent `view` to a hit, or its thumb to a row, and what that
    /// takes of the history could not be read: it stays where it stood. Told
    /// once for each.
    Unreached { view: ViewId },
    /// Its history lost lines for want of memory or of room on the disk, or
    /// was wiped since and lacks none: told as it changes. Lines past its
    /// limit are not lost.
    HistoryLost { lost: bool },
}

/// What became of an input: a terminal took it — written, or kept to be
/// written in order — the session has none, or the view it names is gone:
/// the page let it go, and nothing went.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "terminal/")]
pub enum Took {
    Taken,
    NoTerminal,
    ViewGone,
}

/// What a cleanup of one terminal's history came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "terminal/")]
pub enum Cleared {
    /// The oldest history whose records are all on the disk went, and its
    /// files are to go; the views are shown anew. `kept` when whole records
    /// on the disk stay older than the protected tail, behind history that
    /// is in memory alone.
    Applied { kept: bool },
    /// No history could go: none of it is on the disk older than the
    /// protected tail, or the oldest is in memory alone. `kept` as above.
    Nothing { kept: bool },
    /// The cut could not be made now — the size is not settled, a frame is
    /// open, or the history moved — and was not made: nothing went.
    NotApplied,
    /// The session has no terminal, or it closed before it answered.
    Closed,
}

/// The rows of shown history each terminal's window keeps from memory
/// pressure: 5 000, but in a build of the history window's bench, which
/// prints it. Read only: nothing at run time changes it.
pub const HISTORY_WINDOW_ROWS: usize = feeder::WINDOW_ROWS;

/// What an ask to remove a terminal's stuck history files again came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "terminal/")]
pub enum Retried {
    /// Each file whose removal got stuck is asked to go once more; no line
    /// of the history went for it.
    Asked,
    /// The session has no terminal, or it closed before it answered.
    Closed,
}

/// Why a terminal was not opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenError {
    /// The session has a terminal open already.
    Open,
    /// Its feeder's thread did not start.
    NoThread,
    /// The terminals are closing or closed.
    Closed,
}

/// The outlet every terminal hands out through.
type Outs = Arc<dyn Fn(SessionId, Out) + Send + Sync>;

/// Every open terminal. Dropping it is the app closing: every feeder — a
/// released one still reading what came before its release too — ends
/// before its next message, nothing released, the history worker drains its
/// accepted jobs and stops, and the drop waits for both, so the outlet is
/// called no more and no worker uses history files once it returns.
pub struct Terminals {
    table: Arc<Mutex<Table>>,
    common: Common,
    /// The window's scroll gesture, on a thread of its own: stopped and
    /// waited for after the feeders.
    gesture: Mutex<Option<Runner>>,
    /// Runs the one shutdown path shared by explicit close and Drop.
    stop: Once,
}

/// What every feeder is given alike: the theme its screen is shown in, the
/// histories' packer, the outlet, the clipboard, where the views are shown,
/// and the flag the app's closing sets.
#[derive(Clone)]
struct Common {
    theme: TerminalTheme,
    packer: Arc<Packer>,
    out: Outs,
    clipboard: Arc<OrderedClipboard>,
    shown: Arc<Shown>,
    /// Set once the app closes; each feeder reads it before each message.
    closing: Arc<AtomicBool>,
}

/// The feeders by session, those released and still reading what came
/// before, the history limit a new screen starts with, the display's cell
/// a new terminal's views start with, what freezes a new terminal's size and
/// the clipboard's turns — under one lock, so a feeder opened while any
/// changes misses none, and turns go in the order of every inbox.
struct Table {
    feeders: BTreeMap<SessionId, Entry>,
    released: Vec<Entry>,
    history: usize,
    metrics: Option<Metrics>,
    style: Option<ScrollerStyle>,
    frozen: Frozen,
    /// The generation the next terminal opening gets.
    generation: u64,
    /// The turns of the texts for the clipboard, given here alone.
    turns: Turns,
}

impl Table {
    /// The `message` made of `what` and the next turn, into `session`'s
    /// inbox: the turn given and the message queued with the table held, so
    /// no other comes between the two. The inbox has no bound, so nothing is
    /// waited for. For a session not open, `what` back; a message its feeder,
    /// ended, takes no more comes back as well, to be dropped with the table
    /// let go.
    fn queue<T>(
        &mut self,
        session: SessionId,
        what: T,
        message: impl FnOnce(Turn, T) -> Inbound,
    ) -> Result<Result<(), SendError<Inbound>>, T> {
        let Some(entry) = self.feeders.get(&session) else {
            return Err(what);
        };
        Ok(entry.inbox.send(message(self.turns.next(), what)))
    }

    /// `entry`, out of the table already, let go and told so by `event`:
    /// an output waiting to be let in returns, and its feeder — kept until
    /// it ends — reads what came before, then hears `event`.
    fn let_go(&mut self, entry: Entry, event: Event) {
        entry.credit.close();
        let _ = entry.inbox.send(Inbound::Event(event));
        self.released.retain(|entry| !entry.thread.is_finished());
        self.released.push(entry);
    }
}

/// One terminal's feeder: its inbox, its output in flight, and its thread.
struct Entry {
    inbox: Sender<Inbound>,
    credit: Arc<Credit>,
    thread: JoinHandle<()>,
}

/// One terminal's output in flight: counted in by [`Terminals::output`],
/// out by its feeder as each piece is read (or dropped by a fallen screen) —
/// later, while the history's window holds the output back — and closed once
/// nothing will read it — at its release, and when its feeder ends, however
/// that comes.
#[derive(Default)]
struct Credit {
    flight: Mutex<Flight>,
    /// Told whenever the count goes down or the credit closes.
    moved: Condvar,
}

#[derive(Default)]
struct Flight {
    unread: usize,
    closed: bool,
}

impl Credit {
    /// Waits while [`OUTPUT_IN_FLIGHT`] or more bytes are unread, then counts
    /// `len` more in. False, with nothing counted, once it is closed.
    fn take(&self, len: usize) -> bool {
        let mut flight = lock(&self.flight);
        while flight.unread >= OUTPUT_IN_FLIGHT && !flight.closed {
            flight = self
                .moved
                .wait(flight)
                .unwrap_or_else(PoisonError::into_inner);
        }
        if flight.closed {
            return false;
        }
        flight.unread += len;
        true
    }

    /// `len` bytes no longer in flight.
    fn read(&self, len: usize) {
        let mut flight = lock(&self.flight);
        flight.unread = flight.unread.saturating_sub(len);
        self.moved.notify_all();
    }

    /// Nothing reads any more: whoever waits returns, and nobody waits
    /// again.
    fn close(&self) {
        lock(&self.flight).closed = true;
        self.moved.notify_all();
    }
}

impl Terminals {
    /// No terminal yet, and no display: a Frame goes nowhere until one is
    /// attached. Each screen opened in `theme`'s colours with `history`
    /// rows of history, its program's texts for the clipboard written to
    /// `clipboard`. `out` is called on a feeder's thread, for that terminal
    /// — a released one's too, until its feeder has read what came before
    /// the release: it must not block. Starts the history's packer; an
    /// error if its thread does not start.
    pub fn new(
        theme: TerminalTheme,
        history: usize,
        clipboard: Arc<dyn Clipboard>,
        out: impl Fn(SessionId, Out) + Send + Sync + 'static,
    ) -> io::Result<Terminals> {
        Self::new_with_history(theme, history, clipboard, out, None)
    }

    /// Like [`Terminals::new`], with the ready history run path when the
    /// owner prepared it before this instance existed. The path is handed
    /// only to the history worker, not retained by the terminals.
    pub fn new_with_history(
        theme: TerminalTheme,
        history: usize,
        clipboard: Arc<dyn Clipboard>,
        out: impl Fn(SessionId, Out) + Send + Sync + 'static,
        history_path: Option<PathBuf>,
    ) -> io::Result<Terminals> {
        let table = Arc::new(Mutex::new(Table {
            feeders: BTreeMap::new(),
            released: Vec::new(),
            history,
            metrics: None,
            style: None,
            frozen: Frozen::default(),
            generation: 1,
            turns: Turns::default(),
        }));
        let shown: Arc<Shown> = Arc::default();
        let gesture = Runner::start({
            let (table, shown) = (Arc::clone(&table), Arc::clone(&shown));
            move |view, event| {
                let Some(session) = shown.route(view) else {
                    return;
                };
                if let Some(entry) = lock(&table).feeders.get(&session) {
                    let _ = entry.inbox.send(Inbound::View(event));
                }
            }
        })?;
        Ok(Terminals {
            table,
            common: Common {
                theme,
                packer: Arc::new(Packer::start_with_history(history_path)?),
                out: Arc::new(out),
                clipboard: Arc::new(OrderedClipboard::over(clipboard)),
                shown,
                closing: Arc::new(AtomicBool::new(false)),
            },
            gesture: Mutex::new(Some(gesture)),
            stop: Once::new(),
        })
    }

    /// Publishes the ready history run path to the one history worker once,
    /// waking it even with no work, and wakes every already-open feeder so a
    /// late Ready retries history packing without new output. A closing or
    /// closed terminals instance rejects it, as does a repeated publication.
    pub fn publish_history(&self, path: PathBuf) -> bool {
        if self.common.closing.load(Ordering::Relaxed) {
            return false;
        }
        if !self.common.packer.publish_history(path) {
            return false;
        }
        let table = lock(&self.table);
        for entry in table.feeders.values() {
            let _ = entry.inbox.send(Inbound::Ready);
        }
        true
    }

    /// Opens `session`'s terminal: a screen of `grid`, alive, its PTY `pty`
    /// at that size, and its feeder started — the screen is built there.
    /// Its size is frozen by what freezes every terminal's now. Its views
    /// are those the last layout listed it with, if it listed any: no later
    /// layout is waited for to show it.
    pub fn open(
        &self,
        session: SessionId,
        grid: Grid,
        pty: Box<dyn PtyWriter>,
    ) -> Result<(), OpenError> {
        self.common.shown.opened(session, |listed| {
            let mut table = lock(&self.table);
            if self.common.closing.load(Ordering::Relaxed) {
                return Err(OpenError::Closed);
            }
            if table.feeders.contains_key(&session) {
                return Err(OpenError::Open);
            }
            let (inbox, inbound) = mpsc::channel();
            let credit = Arc::new(Credit::default());
            let setup = terminal::setup(grid, table.history, &self.common.theme);
            let generation = table.generation;
            table.generation = table
                .generation
                .checked_add(1)
                .ok_or(OpenError::Closed)?;
            let sender = PackingSender { session, generation };
            let feeder = Feeder::new(
                session,
                grid,
                pty,
                inbox.clone(),
                Arc::clone(&credit),
                self.common.clone(),
            );
            self.common.packer.register(sender, feeder.waker());
            let thread = thread::Builder::new()
                .name("keepdeck-terminal-feeder".into())
                .spawn(move || feeder.run(setup, inbound, sender))
                .map_err(|_| {
                    self.common.packer.unregister(sender);
                    OpenError::NoThread
                })?;
            for by in table.frozen.reasons() {
                let _ = inbox.send(Inbound::Event(Event::Freeze { by, on: true }));
            }
            if let Some(metrics) = table.metrics {
                let _ = inbox.send(Inbound::View(views::Event::Metrics(metrics)));
            }
            if let Some(style) = table.style {
                let _ = inbox.send(Inbound::View(views::Event::Scroller(style)));
            }
            if !listed.is_empty() {
                let _ = inbox.send(Inbound::View(views::Event::Laid(listed)));
            }
            table.feeders.insert(
                session,
                Entry {
                    inbox,
                    credit,
                    thread,
                },
            );
            Ok(())
        })
    }

    /// The program's bytes, read in order on `session`'s feeder. Waits
    /// while [`OUTPUT_IN_FLIGHT`] or more of its bytes are unread, and
    /// returns at the terminal's release, its bytes dropped: nothing will
    /// show them. Nothing — and no wait — for a session not open.
    pub fn output(&self, session: SessionId, bytes: Vec<u8>) {
        let Some(credit) = lock(&self.table)
            .feeders
            .get(&session)
            .map(|entry| Arc::clone(&entry.credit))
        else {
            return;
        };
        if credit.take(bytes.len()) {
            // The table is taken anew: the wait held nothing.
            let _ = lock(&self.table).queue(session, bytes, Inbound::Output);
        }
    }

    /// `input` for `session`'s terminal, in the order it comes: what goes
    /// to its program written by its screen's modes after the answers to
    /// what was read before it, or kept until its program reads input.
    /// Whether the session has a terminal to take it — and nothing for an
    /// input that names a view the page let go.
    pub fn input(&self, session: SessionId, input: Input) -> Took {
        match input.named() {
            Some(view) => self.take_unless_gone(session, view, Inbound::Input(input)),
            None => self.take(session, Inbound::Input(input)),
        }
    }

    /// The views are shown on `display` from now on: Frames before it went
    /// nowhere.
    pub fn attach(&self, display: Arc<dyn TerminalDisplay>) {
        self.common.shown.attach(display);
    }

    /// The page life every open terminal was opened in has ended — a new
    /// one begins, or none: no view is routed any more, the display forgets
    /// its own, and every terminal is let go as [`Terminals::release`] lets
    /// one go, told so as [`Event::PageGone`]: it leaves the table at once,
    /// an output waiting to be let in returns, and its feeder reads what
    /// came before, frees it — no view left routed to let go — and hands
    /// out [`Out::Freed`] last. What its end means is the terminal's
    /// machine's.
    pub fn page_gone(&self) {
        self.common.shown.connect(|| {
            let mut table = lock(&self.table);
            for entry in std::mem::take(&mut table.feeders).into_values() {
                table.let_go(entry, Event::PageGone);
            }
        });
    }

    /// The page's layout of its views, `layout` where they show and
    /// `listed` the terminal of each and its hole's form: each view routed
    /// to the terminal it is listed with first — none the page let go, in
    /// this layout or before — the layout placed on the display, which
    /// forgets each view let go, and every terminal told, when the
    /// person's gesture over the deck's layout took or let go its hold,
    /// that it freezes the size or no longer, then which views are gone,
    /// then which of its views are listed now, in order, with what their
    /// cells are counted from — none for a terminal no view shows; one
    /// opened after is told at its opening, the gesture's hold among what
    /// freezes its size. Every terminal hears of the views gone, not only
    /// the one each was routed to: a terminal keeps the row of a view a
    /// later layout moved to another, hidden, until it hears the view is
    /// gone. What size a terminal takes, which views are drawn and what a
    /// terminal forgets of a view gone, is its views'; what a frozen size
    /// means, its machine's; where the layout shows, the display's.
    pub fn layout(&self, layout: Layout, listed: &[ViewTerminal]) {
        let held = layout.held;
        self.common.shown.lay(layout, listed, |mut laid, gone| {
            let mut table = lock(&self.table);
            let frozen = table.frozen.with(FreezeBy::Gesture, held);
            let hold = (frozen != table.frozen).then_some(Event::Freeze {
                by: FreezeBy::Gesture,
                on: held,
            });
            table.frozen = frozen;
            for (session, entry) in &table.feeders {
                if let Some(hold) = hold {
                    let _ = entry.inbox.send(Inbound::Event(hold));
                }
                if !gone.is_empty() {
                    let gone = views::Event::Gone(gone.clone());
                    let _ = entry.inbox.send(Inbound::View(gone));
                }
                let views = laid.remove(session).unwrap_or_default();
                let _ = entry.inbox.send(Inbound::View(views::Event::Laid(views)));
            }
        });
    }

    /// A scroll event of the window, for the scroll gesture: what it asks
    /// of a view reaches the terminal the view is routed to, and a view
    /// routed to none hears nothing.
    pub fn scroll(&self, input: ScrollInput) {
        if let Some(gesture) = lock(&self.gesture).as_ref() {
            gesture.send(crate::domain::gesture::Event::Input(input));
        }
    }

    /// The page claims the window's scroll gesture for `view`, the pointer
    /// at `point` over it — none for a view the page let go.
    pub fn claim(&self, view: ViewId, point: CssPoint) {
        let claim = crate::domain::gesture::Event::Claim { view, point };
        let _ = self.common.shown.unless_gone(view, claim, |claim| {
            if let Some(gesture) = lock(&self.gesture).as_ref() {
                gesture.send(claim);
            }
        });
    }

    /// The display's cell is `cell` at `scale`: every terminal's views
    /// measure by it, and so do those of each one opened after.
    pub fn metrics(&self, cell: CellMetrics, scale: f64) {
        let metrics = Metrics { cell, scale };
        let mut table = lock(&self.table);
        table.metrics = Some(metrics);
        for entry in table.feeders.values() {
            let _ = entry
                .inbox
                .send(Inbound::View(views::Event::Metrics(metrics)));
        }
    }

    /// `by` freezes every terminal's size from now, or no longer, as `on`
    /// says — each one opened after's too, while it holds. What a frozen
    /// size means is the terminal's machine's.
    pub fn freeze(&self, by: FreezeBy, on: bool) {
        let mut table = lock(&self.table);
        table.frozen = table.frozen.with(by, on);
        for entry in table.feeders.values() {
            let _ = entry.inbox.send(Inbound::Event(Event::Freeze { by, on }));
        }
    }

    /// `session`'s program ended; its screen and history stay.
    pub fn exited(&self, session: SessionId) {
        self.send(session, Inbound::Event(Event::Exited));
    }

    /// The lifecycle's command for `session` is done — one of the two ways
    /// a terminal goes, the end of its page life ([`Terminals::page_gone`])
    /// the other: its terminal leaves the table at once, an output waiting
    /// to be let in returns, and its feeder reads what came before —
    /// showing and handing out what that shows, so the outlet may still
    /// hear of `session` — then lets go of every view that shows it, frees
    /// the screen, hands out [`Out::Freed`], and ends. Whether `session`
    /// had a terminal open.
    pub fn release(&self, session: SessionId) -> bool {
        let mut table = lock(&self.table);
        let Some(entry) = table.feeders.remove(&session) else {
            return false;
        };
        table.let_go(entry, Event::Release);
        true
    }

    /// `session`'s whole shown buffer copied to the clipboard, as it stands
    /// after everything given the terminal before and once an update its
    /// program holds open is shown; what comes while its text is made is not
    /// in it. `done` hears what was handed to the clipboard — a whole text, or
    /// nothing and why — on the feeder's thread: [`Copied::Nothing`] when
    /// another copy of the terminal is asked for before it is done, or a text
    /// of any terminal asked for after it is on the clipboard by then, and at
    /// once for a session not open. It is dropped unheard if the app closes or
    /// the terminal is released first.
    pub fn copy(&self, session: SessionId, done: impl FnOnce(Copied) + Send + 'static) {
        self.copying(session, Copying::Buffer, Box::new(done));
    }

    /// `view`'s selection in `session`'s terminal copied to the clipboard,
    /// as [`Terminals::copy`] copies the buffer, once the word or the line the
    /// selection takes is read: [`Copied::Nothing`] when the view selects
    /// nothing or the selection is dropped before that — at once for a view
    /// the page let go.
    pub fn copy_view(
        &self,
        session: SessionId,
        view: ViewId,
        done: impl FnOnce(Copied) + Send + 'static,
    ) {
        let done: Answer = Box::new(done);
        let copying = |done| self.copying(session, Copying::Selection(view), done);
        if let Err(done) = self.common.shown.unless_gone(view, done, copying) {
            done(Copied::Nothing);
        }
    }

    fn copying(&self, session: SessionId, copying: Copying, done: Answer) {
        let message = |turn, done| Inbound::Copy(turn, copying, done);
        let queued = lock(&self.table).queue(session, done, message);
        if let Err(done) = queued {
            done(Copied::Nothing);
        }
    }

    /// `select` in `view` of `session`'s terminal — nothing for a view the
    /// page let go.
    pub fn select(&self, session: SessionId, view: ViewId, select: Select) -> Took {
        self.take_unless_gone(session, view, Inbound::Select { view, select })
    }

    /// `search` asked of `view`'s search in `session`'s terminal, in the
    /// order it comes with the input; what the search tells the page comes
    /// out as [`Out::Found`]. Nothing for a view the page let go.
    pub fn search(&self, session: SessionId, view: ViewId, search: Search) -> Took {
        self.take_unless_gone(session, view, Inbound::Search { view, search })
    }

    /// The link a click at `point` of `view` of `session`'s terminal
    /// opens, to `done` on its feeder's thread, after everything given it
    /// before and what it reads of the history. The click is on the frame on
    /// screen now, whatever is shown by the time it is read. None at once for
    /// a session not open or a view the page let go, and none if the click is
    /// over before: another press, a view hidden, scrolled elsewhere or let
    /// go, the terminal released or the app closing. Told once, whatever
    /// comes.
    pub fn link(
        &self,
        session: SessionId,
        view: ViewId,
        point: CssPoint,
        done: impl FnOnce(Option<Link>) + Send + 'static,
    ) {
        let done = LinkAnswer::new(done);
        // Before `unless_gone`, which holds the same lock.
        let drawn = self.common.shown.drawn(session, view);
        let linking = |done| self.linking(session, view, point, drawn, done);
        if let Err(done) = self.common.shown.unless_gone(view, done, linking) {
            done.tell(None);
        }
    }

    fn linking(
        &self,
        session: SessionId,
        view: ViewId,
        point: CssPoint,
        drawn: Option<Drawn>,
        done: LinkAnswer,
    ) {
        match self.inbox(session) {
            Some(inbox) => {
                let _ = inbox.send(Inbound::Link {
                    view,
                    point,
                    drawn,
                    answer: done,
                });
            }
            None => done.tell(None),
        }
    }

    /// The display shows scrollbars in `style`: every terminal's views
    /// draw theirs so, and so do those of each one opened after.
    pub fn scroller(&self, style: ScrollerStyle) {
        let mut table = lock(&self.table);
        table.style = Some(style);
        for entry in table.feeders.values() {
            let _ = entry
                .inbox
                .send(Inbound::View(views::Event::Scroller(style)));
        }
    }

    /// `message`, which names `view`, into `session`'s inbox as
    /// [`Terminals::take`] puts it there — unless the page let `view` go:
    /// checked and sent under one lock, so no layout that lets it go comes
    /// between.
    fn take_unless_gone(&self, session: SessionId, view: ViewId, message: Inbound) -> Took {
        let taken = self
            .common
            .shown
            .unless_gone(view, message, |message| self.take(session, message));
        taken.unwrap_or(Took::ViewGone)
    }

    /// `message` into `session`'s inbox: whether the session has a
    /// terminal to take it.
    fn take(&self, session: SessionId, message: Inbound) -> Took {
        match lock(&self.table).feeders.get(&session) {
            Some(entry) => {
                let _ = entry.inbox.send(message);
                Took::Taken
            }
            None => Took::NoTerminal,
        }
    }

    /// `session`'s inbox, if it has a terminal: taken out of the table, so
    /// an answer for none is given with the table let go.
    fn inbox(&self, session: SessionId) -> Option<Sender<Inbound>> {
        lock(&self.table)
            .feeders
            .get(&session)
            .map(|entry| entry.inbox.clone())
    }

    /// Cleans `session`'s history up, as the person asked: its oldest lines
    /// whose records are all on the disk go, with no line told lost, and the
    /// files of those that could not be removed before are tried once more.
    /// `done` hears what came of it, on the feeder's thread; at once for a
    /// session not open.
    pub fn clear_history(&self, session: SessionId, done: impl FnOnce(Cleared) + Send + 'static) {
        let answer = ClearAnswer::new(done, Cleared::Closed);
        match self.inbox(session) {
            Some(inbox) => {
                let _ = inbox.send(Inbound::Clear(answer));
            }
            None => answer.tell(Cleared::Closed),
        }
    }

    /// Asks `session`'s terminal to try once more to remove the history files
    /// whose removal got stuck, and nothing else: no line of its history
    /// goes, however much was written since a cleanup. `done` hears it once,
    /// on the feeder's thread; at once for a session not open.
    pub fn retry_history_removals(
        &self,
        session: SessionId,
        done: impl FnOnce(Retried) + Send + 'static,
    ) {
        let answer = RetryAnswer::new(done, Retried::Closed);
        match self.inbox(session) {
            Some(inbox) => {
                let _ = inbox.send(Inbound::RetryRemovals(answer));
            }
            None => answer.tell(Retried::Closed),
        }
    }

    /// What the history files of every session generation of the instance
    /// take on the disk, those of terminals gone and not removed yet too: at
    /// once, with no wait for the disk, the history's worker or a feeder.
    pub fn history_usage(&self) -> HistoryUsage {
        self.common.packer.history_usage()
    }

    /// Every screen keeps `rows` rows of history from now on, and so does
    /// each one opened after.
    pub fn set_history_limit(&self, rows: usize) {
        let mut table = lock(&self.table);
        table.history = rows;
        for entry in table.feeders.values() {
            let _ = entry.inbox.send(Inbound::HistoryLimit(rows));
        }
    }

    /// `message` into `session`'s inbox; nothing for a session not open.
    fn send(&self, session: SessionId, message: Inbound) {
        if let Some(entry) = lock(&self.table).feeders.get(&session) {
            let _ = entry.inbox.send(message);
        }
    }
}

impl Terminals {
    /// Stops all feeders and the history worker exactly once, even while
    /// other Arcs to this value remain. Every state lock is released before
    /// messages are sent, threads are joined or worker file work runs, so a
    /// feeder that finishes on Stop never waits on a lock held here. The
    /// history worker is joined after the feeders, once their session closes
    /// are queued, and before this returns. Repeated calls wait only for the
    /// one shutdown already in progress and then do nothing.
    pub fn close(&self) {
        self.stop.call_once(|| {
            self.common.closing.store(true, Ordering::Relaxed);
            let gesture = {
                let mut slot = lock(&self.gesture);
                slot.take()
            };
            let (feeders, released) = {
                let mut table = lock(&self.table);
                let feeders = std::mem::take(&mut table.feeders);
                (feeders, std::mem::take(&mut table.released))
            };
            // Released ones too: one that waits must not hold the close.
            let entries: Vec<Entry> = feeders.into_values().chain(released).collect();
            for entry in &entries {
                let _ = entry.inbox.send(Inbound::Stop);
            }
            for entry in entries {
                let _ = entry.thread.join();
            }
            self.common.packer.shutdown();
            drop(gesture);
        });
    }
}

impl Drop for Terminals {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
mod tests;
