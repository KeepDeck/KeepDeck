//! The app's terminal core: the window's terminals, which a Pane session's
//! output is read into, and its doors for the page — the claim of a page
//! life, the layout's sizes, the input, the copy, the history's limit, the
//! release. One for the app, managed; the spawn door hands it to the PTY
//! feature as its `Screens` (`screens.rs`), and the terminals write the
//! clipboard through the clipboard plugin (`clipboard.rs`).
//!
//! It decides nothing. What a piece of output, a size, an input or a
//! release means is the terminal feature's; which session the PTY feature
//! drives is its own rule. This is the link: the window's terminals are
//! built at the first claim, a Pane session's screen is a terminal of them
//! written through the PTY feature's door, and what a terminal reports for
//! the page goes out on the window's one facts channel.

mod clipboard;
mod screens;
#[cfg(test)]
pub(crate) mod tests;

pub use clipboard::PluginClipboard;

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use keepdeck_lifecycle_api::SessionId;
use keepdeck_terminal::domain::clipboard::{Clipboard, Copied};
use keepdeck_terminal::domain::keys::Input;
use keepdeck_terminal::domain::layout::{Layout, ViewTerminal};
use keepdeck_terminal::domain::marker::{MarkerFormat, MARKER};
use keepdeck_terminal::domain::terminal::HISTORY_ROWS;
use keepdeck_terminal::domain::theme::TerminalTheme;
use keepdeck_terminal::infrastructure::terminals::{Out, Terminals};
use keepdeck_vt::Fact;
use serde::Serialize;
use tokio::sync::oneshot;
use ts_rs::TS;

use crate::session_machine::SessionMachine;

/// What a terminal tells the page, on the window's facts channel.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "terminal/")]
pub enum TerminalFact {
    /// The program named its terminal (OSC 0 or 2) — shown or hidden.
    Title { session: SessionId, title: String },
    /// A panic took the terminal's screen down: its last Frame stays, and
    /// no Frame or fact comes from it any more.
    Fell { session: SessionId },
    /// The released terminal's last word: nothing of it comes after.
    Freed { session: SessionId },
}

/// What a release did.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "terminal/")]
pub enum Released {
    /// The session's terminal — its screen and its history — is freed.
    Freed,
    /// The session had no terminal: a Bytes session, one released before,
    /// or none opened.
    Nothing,
}

/// Why a page life's claim was not answered: a code, for whoever words it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "terminal/")]
pub enum Unclaimed {
    /// The window's terminals did not start: a thread of theirs did not.
    NoThread,
}

/// Where the window's facts go: the channel of the page life that claimed
/// it last.
type FactSink = Box<dyn Fn(TerminalFact) + Send + Sync>;

/// The app's terminal core. Cheap to clone: every clone is the same core.
#[derive(Clone)]
pub struct TerminalCore {
    /// The PTY feature's doors, which a terminal writes its program through.
    sessions: SessionMachine,
    /// The clipboard the window's terminals write.
    clipboard: Arc<dyn Clipboard>,
    /// The window's terminals, once a page has claimed them.
    window: Arc<Mutex<Option<Window>>>,
}

/// The window's terminals and where their facts go.
struct Window {
    terminals: Arc<Terminals>,
    facts: Arc<Mutex<FactSink>>,
}

impl TerminalCore {
    /// No window's terminals yet: a Pane session opened before the page's
    /// claim is refused. Once built, they write `clipboard`.
    pub fn new(sessions: SessionMachine, clipboard: Arc<dyn Clipboard>) -> TerminalCore {
        TerminalCore {
            sessions,
            clipboard,
            window: Arc::default(),
        }
    }

    /// A page life claims the window's terminals: the first claim builds
    /// them in `theme`'s colours, with the default history; every claim
    /// after it is a new page life, whose views are its own, so the
    /// terminals and their display forget the views of the one before; and
    /// every claim makes `facts` the window's one facts channel. Answers the
    /// epoch marker's format.
    pub fn claim(&self, theme: TerminalTheme, facts: FactSink) -> Result<MarkerFormat, Unclaimed> {
        let mut window = lock(&self.window);
        match &*window {
            Some(window) => {
                *lock(&window.facts) = facts;
                window.terminals.connect();
            }
            None => {
                let facts = Arc::new(Mutex::new(facts));
                let terminals = Terminals::new(
                    theme,
                    HISTORY_ROWS,
                    Arc::clone(&self.clipboard),
                    outlet(Arc::clone(&facts)),
                )
                .map_err(|_| Unclaimed::NoThread)?;
                *window = Some(Window {
                    terminals: Arc::new(terminals),
                    facts,
                });
            }
        }
        Ok(MARKER)
    }

    /// The page's layout and the terminal and size of each view it shows:
    /// the layout placed on the window's display, and the window's
    /// terminals told, whose views decide what size each takes and what
    /// they draw.
    pub fn layout(&self, layout: Layout, views: &[ViewTerminal]) {
        if let Some(terminals) = self.terminals() {
            terminals.layout(layout, views);
        }
    }

    /// `input` for `session`'s program, in the order it comes.
    pub fn input(&self, session: SessionId, input: Input) {
        if let Some(terminals) = self.terminals() {
            terminals.input(session, input);
        }
    }

    /// The lifecycle's command for `session` is done: its terminal, if it
    /// has one, is freed.
    pub fn release(&self, session: SessionId) -> Released {
        match self.terminals() {
            Some(terminals) if terminals.release(session) => Released::Freed,
            _ => Released::Nothing,
        }
    }

    /// `session`'s whole shown buffer — its history and its screen — copied
    /// from its terminal straight to the clipboard, after everything given
    /// the terminal before and once an update its program holds open is
    /// shown: answers what was handed to the clipboard, once it is — not
    /// whether the system's clipboard took it. Nothing for a session with no
    /// terminal, and when the app closes or the terminal is released first.
    pub async fn copy(&self, session: SessionId) -> Copied {
        let (answer, answered) = oneshot::channel();
        match self.terminals() {
            Some(terminals) => terminals.copy(session, move |copied| {
                let _ = answer.send(copied);
            }),
            None => return Copied::Nothing,
        }
        answered.await.unwrap_or(Copied::Nothing)
    }

    /// Every terminal of the window keeps `rows` rows of history from now
    /// on, and so does each one opened after. Before the page's claim there
    /// are no terminals to tell: the page sets it once it has claimed them.
    pub fn set_history_limit(&self, rows: usize) {
        if let Some(terminals) = self.terminals() {
            terminals.set_history_limit(rows);
        }
    }

    /// The window's terminals, taken out of the lock: a terminal's output
    /// may wait for its feeder, and a wait under the lock would hold every
    /// door — the release that ends such a wait too.
    fn terminals(&self) -> Option<Arc<Terminals>> {
        lock(&self.window)
            .as_ref()
            .map(|window| Arc::clone(&window.terminals))
    }
}

/// What the window's terminals hand out, routed: a title, a fall and a
/// terminal's last word go to the page. The clipboard is the Clipboard
/// port's, and no request for it comes out; the directory, a prompt's marks
/// and the icon name have no reader yet.
fn outlet(facts: Arc<Mutex<FactSink>>) -> impl Fn(SessionId, Out) + Send + Sync + 'static {
    move |session, out| {
        let fact = match out {
            Out::Fact(Fact::Title(title)) => TerminalFact::Title { session, title },
            Out::Fell => TerminalFact::Fell { session },
            Out::Freed => TerminalFact::Freed { session },
            Out::Fact(
                Fact::Cwd(_) | Fact::Prompt { .. } | Fact::IconName(_) | Fact::Clipboard(_),
            ) => return,
        };
        (lock(&facts))(fact);
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A page life claims the window's terminals: the connect door. Answers
/// the format of the epoch marker the page renders.
#[tauri::command]
pub fn term_claim(
    core: tauri::State<'_, TerminalCore>,
    theme: TerminalTheme,
    facts: tauri::ipc::Channel<TerminalFact>,
) -> Result<MarkerFormat, Unclaimed> {
    core.claim(
        theme,
        Box::new(move |fact| {
            let _ = facts.send(fact);
        }),
    )
}

/// The page's layout of the terminal views, and each view's terminal and
/// size in cells.
#[tauri::command]
pub fn term_layout(
    core: tauri::State<'_, TerminalCore>,
    layout: Layout,
    terminals: Vec<ViewTerminal>,
) {
    core.layout(layout, &terminals);
}

/// Input for a terminal's program. A plain command: calls keep the order
/// they come in.
#[tauri::command]
pub fn term_input(core: tauri::State<'_, TerminalCore>, session: SessionId, input: Input) {
    core.input(session, input);
}

/// A terminal's whole shown buffer copied to the clipboard, answered with
/// what its terminal handed to the clipboard once it has. Never an error: an
/// async door that borrows the app's state answers a `Result`.
#[tauri::command]
pub async fn term_copy(
    core: tauri::State<'_, TerminalCore>,
    session: SessionId,
) -> Result<Copied, String> {
    Ok(core.copy(session).await)
}

/// How many rows of history each terminal keeps: the page's setting.
#[tauri::command]
pub fn term_history_limit(core: tauri::State<'_, TerminalCore>, rows: usize) {
    core.set_history_limit(rows);
}

/// The lifecycle's command for a session is done: its terminal is freed.
/// The only way a terminal's history goes.
#[tauri::command]
pub fn pty_release(core: tauri::State<'_, TerminalCore>, session: SessionId) -> Released {
    core.release(session)
}
