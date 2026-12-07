//! The terminals: one entry per terminal, keyed by the lifecycle's session
//! id. Each entry is a feeder — a thread that owns the terminal's screen
//! (keepdeck-vt) and runs its machine ([`crate::domain::terminal`])
//! directly, fed through one ordered inbox: the program's output, its exit,
//! the terminal's size and its release, in the order they came. Every piece
//! of output is read and decided as it comes, with no wait for more, and
//! each Frame is built on that thread. A panic on a feeder's thread takes
//! down that terminal's screen alone ([`Out::Fell`]).
//!
//! It decides nothing: what a piece of output, a size or a release means is
//! the machine's; the history limit is the setting's; who hears a Frame, a
//! size or a fall is whoever gave the outlet.

mod feeder;
mod ordered_write;

use std::collections::BTreeMap;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use keepdeck_lifecycle_api::SessionId;

pub use self::ordered_write::OrderedWrite;

use self::feeder::{Feeder, Inbound};
use super::packer::Packer;
use super::render_loop::lock;
use crate::domain::frame::Frame;
use crate::domain::terminal::{self, Event, Grid};
use crate::domain::theme::TerminalTheme;

/// What a terminal hands out, on its feeder's thread.
#[derive(Clone, Debug, PartialEq)]
pub enum Out {
    /// The Frame its live screen shows now.
    Frame(Arc<Frame>),
    /// The size its PTY is to have.
    PtySize(Grid),
    /// A panic took its screen down: no Frame comes any more, and the last
    /// one stays shown. Its program's output is read and dropped, a size
    /// still reaches its PTY, and a release still frees it.
    Fell,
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
    packer: Arc<Packer>,
    theme: TerminalTheme,
    out: Outs,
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

/// One terminal's feeder: its inbox, and its thread.
struct Entry {
    inbox: Sender<Inbound>,
    thread: JoinHandle<()>,
}

impl Terminals {
    /// No terminal yet; each screen opened in `theme`'s colours with
    /// `history` rows of history. `out` is called on a feeder's thread, for
    /// that terminal — a released one's too, until its feeder has read what
    /// came before the release: it must not block. Starts the history's
    /// packer; an error if its thread does not start.
    pub fn new(
        theme: TerminalTheme,
        history: usize,
        out: impl Fn(SessionId, Out) + Send + Sync + 'static,
    ) -> io::Result<Terminals> {
        Ok(Terminals {
            table: Mutex::new(Table {
                feeders: BTreeMap::new(),
                released: Vec::new(),
                history,
            }),
            packer: Arc::new(Packer::start()?),
            theme,
            out: Arc::new(out),
            closing: Arc::new(AtomicBool::new(false)),
        })
    }

    /// Opens `session`'s terminal: a screen of `grid`, alive, its PTY at
    /// that size, and its feeder started — the screen is built there.
    pub fn open(&self, session: SessionId, grid: Grid) -> Result<(), OpenError> {
        let mut table = lock(&self.table);
        if table.feeders.contains_key(&session) {
            return Err(OpenError::Open);
        }
        let (inbox, inbound) = mpsc::channel();
        let setup = terminal::setup(grid, table.history, &self.theme);
        let feeder = Feeder::new(
            session,
            grid,
            self.theme.clone(),
            Arc::clone(&self.packer),
            inbox.clone(),
            Arc::clone(&self.out),
            Arc::clone(&self.closing),
        );
        let thread = thread::Builder::new()
            .name("keepdeck-terminal-feeder".into())
            .spawn(move || feeder.run(setup, inbound))
            .map_err(|_| OpenError::NoThread)?;
        table.feeders.insert(session, Entry { inbox, thread });
        Ok(())
    }

    /// The program's bytes, read in order on `session`'s feeder.
    pub fn output(&self, session: SessionId, bytes: Vec<u8>) {
        self.send(session, Inbound::Output(bytes));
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
    /// the table at once, and its feeder reads what came before — handing
    /// out what that shows, so the outlet may still hear of `session` —
    /// then frees the screen and ends.
    pub fn release(&self, session: SessionId) {
        let mut table = lock(&self.table);
        if let Some(entry) = table.feeders.remove(&session) {
            let _ = entry.inbox.send(Inbound::Event(Event::Release));
            table.released.retain(|entry| !entry.thread.is_finished());
            table.released.push(entry);
        }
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
        self.closing.store(true, Ordering::Relaxed);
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
