//! The terminals: one entry per terminal, keyed by the lifecycle's session
//! id. Each entry is a feeder — a thread that owns the terminal's screen
//! (keepdeck-vt) and runs its machine ([`crate::domain::terminal`])
//! directly, fed through one ordered inbox: the program's output, its exit,
//! the terminal's size, the input for its program and its release, in the
//! order they came. Every piece of output is read and decided as it comes,
//! with no wait for more, and each Frame is built on that thread. The
//! screen answers its program's queries whether or not any view shows it:
//! the answers and the input go to the terminal's [`PtyWriter`] in the
//! order they arose, and the size its program is to hear goes there too.
//! What its program writes for the clipboard goes to the [`Clipboard`]
//! port. A panic on a feeder's thread takes down that terminal's screen alone
//! ([`Out::Fell`]).
//!
//! At most [`OUTPUT_IN_FLIGHT`] bytes of a terminal's output are handed to
//! its feeder and not read yet; past that the program's side waits, so a
//! program that writes faster than its screen reads fills the PTY side's
//! queue — where the PTY feature decides what happens — and not this
//! terminal's inbox.
//!
//! It decides nothing: what a piece of output, a size or a release means is
//! the machine's; what input sends is the keys'; the history limit is the
//! setting's; who hears a Frame, a fact or a fall is whoever gave the
//! outlet, how bytes reach the PTY is whoever gave the writer, and how a
//! text reaches the clipboard is whoever gave the clipboard.

mod feeder;
mod ordered_write;

use std::collections::BTreeMap;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread::{self, JoinHandle};

use keepdeck_lifecycle_api::SessionId;

pub use self::ordered_write::OrderedWrite;

use self::feeder::{Feeder, Inbound};
use super::packer::Packer;
use super::render_loop::lock;
use crate::domain::clipboard::Clipboard;
use crate::domain::frame::Frame;
use crate::domain::keys::Input;
use crate::domain::terminal::{self, Event, Grid, PtyWriter};
use crate::domain::theme::TerminalTheme;

/// How many bytes of a terminal's output may be in flight — handed to its
/// feeder and not read yet — before [`Terminals::output`] waits.
pub const OUTPUT_IN_FLIGHT: usize = 256 * 1024;

/// What a terminal hands out, on its feeder's thread.
#[derive(Clone, Debug, PartialEq)]
pub enum Out {
    /// The Frame its live screen shows now.
    Frame(Arc<Frame>),
    /// What its program reported about itself — its title, its directory,
    /// a prompt's mark — as read, in order; of the titles, only a new one,
    /// the last of its piece ([`crate::domain::reports`]).
    Fact(keepdeck_vt::Fact),
    /// A panic took its screen down: no Frame and no fact comes any more,
    /// and the last Frame stays shown. Its program's output is read and
    /// dropped, its queries go unanswered and its input unwritten, a size
    /// still reaches its PTY, and a release still frees it.
    Fell,
    /// Its release is done: what came before the release has been read and
    /// handed out, and its screen and history are gone. Its last word:
    /// nothing of it comes after.
    Freed,
}

/// Why a terminal was not opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenError {
    /// The session has a terminal open already.
    Open,
    /// Its feeder's thread did not start.
    NoThread,
}

/// The outlet every terminal hands out through.
type Outs = Arc<dyn Fn(SessionId, Out) + Send + Sync>;

/// Every open terminal. Dropping it is the app closing: every feeder — a
/// released one still reading what came before its release too — ends
/// before its next message, nothing released, and the drop waits for each,
/// so the outlet is called no more once it returns.
pub struct Terminals {
    table: Mutex<Table>,
    common: Common,
}

/// What every feeder is given alike: the theme its screen is shown in, the
/// histories' packer, the outlet, the clipboard, and the flag the app's
/// closing sets.
#[derive(Clone)]
struct Common {
    theme: TerminalTheme,
    packer: Arc<Packer>,
    out: Outs,
    clipboard: Arc<dyn Clipboard>,
    /// Set once the app closes; each feeder reads it before each message.
    closing: Arc<AtomicBool>,
}

/// The feeders by session, those released and still reading what came
/// before, and the history limit a new screen starts with — under one lock,
/// so a feeder opened while the limit changes misses neither.
struct Table {
    feeders: BTreeMap<SessionId, Entry>,
    released: Vec<Entry>,
    history: usize,
}

/// One terminal's feeder: its inbox, its output in flight, and its thread.
struct Entry {
    inbox: Sender<Inbound>,
    credit: Arc<Credit>,
    thread: JoinHandle<()>,
}

/// One terminal's output in flight: counted in by [`Terminals::output`],
/// out by its feeder as each piece is read (or dropped by a fallen screen),
/// and closed once nothing will read it — at its release, and when its
/// feeder ends, however that comes.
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
    /// No terminal yet; each screen opened in `theme`'s colours with
    /// `history` rows of history, its program's texts for the clipboard
    /// written to `clipboard`. `out` is called on a feeder's thread, for
    /// that terminal — a released one's too, until its feeder has read what
    /// came before the release and said [`Out::Freed`]: it must not block.
    /// Starts the history's packer; an error if its thread does not start.
    pub fn new(
        theme: TerminalTheme,
        history: usize,
        clipboard: Arc<dyn Clipboard>,
        out: impl Fn(SessionId, Out) + Send + Sync + 'static,
    ) -> io::Result<Terminals> {
        Ok(Terminals {
            table: Mutex::new(Table {
                feeders: BTreeMap::new(),
                released: Vec::new(),
                history,
            }),
            common: Common {
                theme,
                packer: Arc::new(Packer::start()?),
                out: Arc::new(out),
                clipboard,
                closing: Arc::new(AtomicBool::new(false)),
            },
        })
    }

    /// Opens `session`'s terminal: a screen of `grid`, alive, its PTY `pty`
    /// at that size, and its feeder started — the screen is built there.
    pub fn open(
        &self,
        session: SessionId,
        grid: Grid,
        pty: Box<dyn PtyWriter>,
    ) -> Result<(), OpenError> {
        let mut table = lock(&self.table);
        if table.feeders.contains_key(&session) {
            return Err(OpenError::Open);
        }
        let (inbox, inbound) = mpsc::channel();
        let credit = Arc::new(Credit::default());
        let setup = terminal::setup(grid, table.history, &self.common.theme);
        let feeder = Feeder::new(
            session,
            grid,
            pty,
            inbox.clone(),
            Arc::clone(&credit),
            self.common.clone(),
        );
        let thread = thread::Builder::new()
            .name("keepdeck-terminal-feeder".into())
            .spawn(move || feeder.run(setup, inbound))
            .map_err(|_| OpenError::NoThread)?;
        table.feeders.insert(
            session,
            Entry {
                inbox,
                credit,
                thread,
            },
        );
        Ok(())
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
            self.send(session, Inbound::Output(bytes));
        }
    }

    /// `input` for `session`'s program, written by its screen's modes in
    /// the order it comes, after the answers to what was read before it.
    pub fn input(&self, session: SessionId, input: Input) {
        self.send(session, Inbound::Input(input));
    }

    /// `session`'s terminal takes `grid`.
    pub fn resize(&self, session: SessionId, grid: Grid) {
        self.send(session, Inbound::Event(Event::Resized(grid)));
    }

    /// `session`'s program ended; its screen and history stay.
    pub fn exited(&self, session: SessionId) {
        self.send(session, Inbound::Event(Event::Exited));
    }

    /// The lifecycle's command for `session` is done: its terminal leaves
    /// the table at once, an output waiting to be let in returns, and its
    /// feeder reads what came before — handing out what that shows, so the
    /// outlet may still hear of `session` — then frees the screen, hands out
    /// [`Out::Freed`] last, and ends. Whether `session` had a terminal open.
    pub fn release(&self, session: SessionId) -> bool {
        let mut table = lock(&self.table);
        let Some(entry) = table.feeders.remove(&session) else {
            return false;
        };
        entry.credit.close();
        let _ = entry.inbox.send(Inbound::Event(Event::Release));
        table.released.retain(|entry| !entry.thread.is_finished());
        table.released.push(entry);
        true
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

impl Drop for Terminals {
    fn drop(&mut self) {
        self.common.closing.store(true, Ordering::Relaxed);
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
    }
}

#[cfg(test)]
mod tests;
