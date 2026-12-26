//! The app's terminal core: the window's terminals, which a Pane session's
//! output is read into, the window's display they are shown on, and its
//! doors for the page — the claim of a page life, the layout, the input,
//! the copy, a view's search, the history's limit, the release — and what
//! freezes the terminals' sizes, for the links that tell it. One for the
//! app, managed; the spawn door hands it to the PTY feature as its `Screens`
//! (`screens.rs`), the terminals write the clipboard through the clipboard
//! plugin (`clipboard.rs`), and the display is attached below the window's
//! page (`window.rs`; on macOS, `macos.rs`).
//!
//! It decides nothing. What a piece of output, a size, an input or a
//! release means is the terminal feature's; which session the PTY feature
//! drives is its own rule; where a layout shows is the display's. This is
//! the link: the window's terminals are built at the first claim, and the
//! display attached to them then; a Pane session's screen is a terminal of
//! them written through the PTY feature's door; and what a terminal or the
//! display reports for the page goes out on the window's one facts channel.

mod clipboard;
pub(crate) mod history_dir;
mod history_owner;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(test, feature = "host-harness"))]
pub(crate) mod recording;
mod screens;
#[cfg(test)]
pub(crate) mod tests;
mod window;

pub use clipboard::PluginClipboard;
#[cfg(target_os = "macos")]
pub use macos::web_content_gone;
pub use window::{WindowDisplay, WindowFacts};

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Once, PoisonError};

use keepdeck_lifecycle_api::SessionId;
use keepdeck_tasks::domain::model::task_keys_in;
use keepdeck_terminal::domain::clipboard::{Clipboard, Copied};
use keepdeck_terminal::domain::display::ScrollerStyle;
use keepdeck_terminal::domain::gesture::CssPoint;
use keepdeck_terminal::domain::keys::{Entry, Input};
use keepdeck_terminal::domain::layout::{Layout, ViewId, ViewTerminal};
use keepdeck_terminal::domain::links::Link;
use keepdeck_terminal::domain::marker::{MarkerFormat, MARKER};
use keepdeck_terminal::domain::metrics::{CellMetrics, TextSize};
use keepdeck_terminal::domain::pointer::CursorKind;
use keepdeck_terminal::domain::search::{Findings, Search};
use keepdeck_terminal::domain::selection::Select;
use keepdeck_terminal::domain::terminal::{FreezeBy, Frozen, HISTORY_ROWS, WAITS};
use keepdeck_terminal::domain::theme::TerminalTheme;
use keepdeck_terminal::domain::views::BLINK;
use keepdeck_terminal::infrastructure::packer::HistoryUsage;
use keepdeck_terminal::infrastructure::terminals::{
    Cleanup, CleanupReport, HistorySetup, Out, Terminals, Took,
};
use keepdeck_terminal_api::CellFacts;
use keepdeck_vt::Fact;
use serde::Serialize;
use tokio::sync::oneshot;
use ts_rs::TS;

use crate::session_machine::SessionMachine;

/// What a terminal or the window's display tells the page, on the window's
/// facts channel.
#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "terminal/")]
pub enum TerminalFact {
    /// The program named its terminal (OSC 0 or 2) — shown or hidden.
    Title { session: SessionId, title: String },
    /// OSC 7501, scoped to the PTY that emitted it, even when hidden.
    ProgramStatus {
        session: SessionId,
        state: String,
        app: Option<String>,
        id: Option<String>,
        reason: Option<String>,
        progress: Option<u8>,
    },
    /// A panic took the terminal's screen down: its last Frame stays, and
    /// no Frame or fact comes from it any more.
    Fell { session: SessionId },
    /// The released terminal's last word: nothing of it comes after.
    Freed { session: SessionId },
    /// The terminal's program wrote its first bytes: it is launched. Said
    /// once.
    Launched { session: SessionId },
    /// Input was written to the terminal's program: the person's key, and
    /// whether it only moved around, or text, the person's or the deck's.
    Entered { session: SessionId, entry: Entry },
    /// The text input of `view`, the view with the focus, stands at the
    /// cell `col`, `row` of its Frame: the cursor's, after the text an input
    /// method composes.
    Caret { view: ViewId, col: u16, row: u16 },
    /// Whether `view` has a selection changed: what a copy of the view
    /// reads.
    Selected { view: ViewId, has: bool },
    /// What the pointer over `view` shows changed: the cursor it shows, and
    /// whether a link is under it.
    Hover {
        view: ViewId,
        cursor: CursorKind,
        link: bool,
    },
    /// What `view`'s search tells changed: its count and the hit it stands
    /// on, its query refused, or its end.
    Found { view: ViewId, findings: Findings },
    /// `view`, as `session`'s terminal shows through it, has gone without
    /// the frame it is to show for a while, or does so no more: told as it
    /// changes. It names the session, as a new page life counts its views
    /// from the first again.
    Late {
        session: SessionId,
        view: ViewId,
        late: bool,
    },
    /// The frame `view` is to show, as `session`'s terminal shows through
    /// it, could not be read from the history, and the last one stays; or it
    /// shows one again: told as it changes.
    Unreadable {
        session: SessionId,
        view: ViewId,
        unreadable: bool,
    },
    /// The person sent `view`, as `session`'s terminal shows through it, to a
    /// search's hit, or its scrollbar's thumb to a row, and what that takes of
    /// the history could not be read: it stays where it stood. Told once for
    /// each.
    Unreached { session: SessionId, view: ViewId },
    /// The terminal's history lost lines for want of memory or of room on
    /// the disk, or was wiped since and lacks none: told as it changes. Lines
    /// past its limit are not lost.
    HistoryLost { session: SessionId, lost: bool },
    /// The display's cell, in physical px at the window's scale: what a
    /// hole's size is counted in.
    CellMetrics { cell: CellMetrics },
    /// The window's backing scale: CSS px to physical px.
    Scale { scale: f64 },
    /// Whether the page lets the display below it show through: told once
    /// the display is attached, and never when it is not.
    Transparency { on: bool },
    /// How the system shows scrollbars, as the user set it, and the width
    /// in CSS px a view's scrollbar takes beside its grid in that style.
    ScrollerStyle { style: ScrollerStyle, track: f64 },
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

/// What the history on the disk takes, as the page asks it: the directory
/// still being prepared, unavailable — no line goes to the disk — or ready,
/// with what the files of every session generation take, zero before any.
#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "terminal/")]
pub enum HistoryStorage {
    Preparing,
    Unavailable,
    Ready { usage: HistoryUsage },
}

/// What a cleanup of the history the page asked came to: the terminals were
/// not there to ask — before the page's claim, or shutting down — or the
/// report of every terminal open then, with what remains on the disk when
/// the worker could tell it.
#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "terminal/")]
pub enum HistoryCleanup {
    Unavailable,
    Done { report: CleanupReport },
}

/// Why a page life's claim was not answered: a code, for whoever words it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "terminal/")]
pub enum Unclaimed {
    /// The window's terminals did not start: a thread of theirs did not, or
    /// the app is shutting down.
    NoThread,
}

/// Where the window's facts go: the channel of the page life that claimed
/// it last.
type FactSink = Box<dyn Fn(TerminalFact) + Send + Sync>;

/// Where what the window's display says a hole's cells are counted with
/// goes: in the app, the arrangement's machine.
type CellSink = dyn Fn(CellFacts) + Send + Sync;

/// The app's terminal core. Cheap to clone: every clone is the same core.
#[derive(Clone)]
pub struct TerminalCore {
    /// The PTY feature's doors, which a terminal writes its program through.
    sessions: SessionMachine,
    /// The clipboard the window's terminals write.
    clipboard: Arc<dyn Clipboard>,
    /// How the window's display is attached, at the first claim.
    display: Arc<dyn WindowDisplay>,
    /// Where what the display says a hole's cells are counted with goes.
    cell_to: Arc<CellSink>,
    /// The window's terminals, once a page has claimed them.
    window: Arc<Mutex<Option<Window>>>,
    /// What freezes the terminals' sizes, kept for the terminals the first
    /// claim builds. Taken under the window's lock, after it.
    frozen: Arc<Mutex<Frozen>>,
    /// The per-instance temporary history directory state.
    history: history_owner::HistoryOwner,
    /// Set once shutdown starts: no later claim may build new terminals.
    shutdown: Arc<AtomicBool>,
    /// Serializes the one shutdown through its full terminal-then-directory order.
    stop: Arc<Once>,
}

/// The window's terminals, where their facts go, and what the window's
/// display said of itself.
struct Window {
    terminals: Arc<Terminals>,
    facts: Arc<Mutex<FactSink>>,
    told: WindowFacts,
}

impl TerminalCore {
    /// No window's terminals yet: a Pane session opened before the page's
    /// claim is refused. Once built, they write `clipboard`, and are shown
    /// on the display `display` attaches; what that display says a hole's
    /// cells are counted with goes to `cell_to`, in the call it says it in.
    pub fn new(
        sessions: SessionMachine,
        clipboard: Arc<dyn Clipboard>,
        display: Box<dyn WindowDisplay>,
        cell_to: Box<CellSink>,
    ) -> TerminalCore {
        let window: Arc<Mutex<Option<Window>>> = Arc::default();
        let shutdown = Arc::new(AtomicBool::new(false));
        let ready_window = Arc::downgrade(&window);
        let ready_shutdown = Arc::clone(&shutdown);
        let history = history_owner::HistoryOwner::new(move |path| {
            let Some(window) = ready_window.upgrade() else {
                return;
            };
            let window = lock(&window);
            if ready_shutdown.load(Ordering::SeqCst) {
                return;
            }
            if let Some(window) = &*window {
                let _ = window.terminals.publish_history(path);
            }
        });
        TerminalCore {
            sessions,
            clipboard,
            display: Arc::from(display),
            cell_to: Arc::from(cell_to),
            window,
            frozen: Arc::default(),
            history,
            shutdown,
            stop: Arc::new(Once::new()),
        }
    }

    /// Starts the one background preparation of this instance's temporary
    /// history directory after the instance has been admitted. The root
    /// choice belongs to the app setup; failures leave terminals running
    /// without history.
    pub(crate) fn start_history<R: tauri::Runtime>(&self, app: &tauri::AppHandle<R>) {
        self.history.start(history_owner::app_root(app));
    }

    /// Repeats safely on every exit event and runs the whole shutdown once:
    /// closes admission immediately, explicitly closes the window's terminals
    /// even while other Arcs remain so their feeders finish and their history
    /// worker stops with all sessions closed, then takes and closes the ready
    /// history directory outside every state lock. An in-flight preparation
    /// is not waited for; its late success closes itself in its background
    /// thread. Concurrent callers wait for that one owner to finish before
    /// returning.
    pub(crate) fn shutdown(&self) {
        self.stop.call_once(|| {
            let window = {
                let mut window = lock(&self.window);
                self.shutdown.store(true, Ordering::SeqCst);
                window.take()
            };
            if let Some(window) = window {
                window.terminals.close();
            }
            let history = self.history.shutdown();
            if let Some(dir) = history {
                history_owner::close_history(dir);
            }
        });
    }

    /// A page life claims the window's terminals, and every claim makes
    /// `facts` the window's one facts channel. The first claim builds them
    /// in `theme`'s colours, with the default history, frozen by what
    /// freezes their sizes so far ([`TerminalCore::freeze`]), and attaches
    /// the window's display to them at `text` — before it answers, so before
    /// the page's first layout; what the display says of itself as it
    /// attaches goes to `facts`, and what a hole's cells are counted with
    /// to where the core sends it. Its failure is logged, and final: the
    /// terminals run with no display. Every claim after it is a new page
    /// life, whose views are its own, and it hears what the display said
    /// as it stands; its theme and text are the first's, which no page life
    /// changes. The page life before it is gone with its sessions and its
    /// terminals: the new page starts its own, so every live session is
    /// stopped, and every terminal is freed — the display forgetting the
    /// views of the one before — its last word heard on the new channel.
    /// Answers the epoch marker's format.
    pub fn claim(
        &self,
        theme: TerminalTheme,
        text: TextSize,
        facts: FactSink,
    ) -> Result<MarkerFormat, Unclaimed> {
        let mut window = lock(&self.window);
        if self.shutdown.load(Ordering::SeqCst) {
            return Err(Unclaimed::NoThread);
        }
        match &*window {
            Some(window) => {
                self.sessions.page_gone();
                *lock(&window.facts) = facts;
                window.terminals.page_gone();
                window.told.replay();
            }
            None => {
                let facts = Arc::new(Mutex::new(facts));
                let history = HistorySetup {
                    rows: HISTORY_ROWS,
                    path: self.history.ready_path(),
                };
                let terminals = Terminals::new_with_history(
                    theme,
                    history,
                    WAITS,
                    BLINK,
                    Arc::clone(&self.clipboard),
                    task_keys_in,
                    outlet(Arc::clone(&facts)),
                )
                .map_err(|_| Unclaimed::NoThread)?;
                for by in lock(&self.frozen).reasons() {
                    terminals.freeze(by, true);
                }
                let terminals = Arc::new(terminals);
                let told = WindowFacts::new(
                    Arc::clone(&facts),
                    Arc::clone(&terminals),
                    Arc::clone(&self.cell_to),
                );
                if let Some(port) = self.display.attach(text, told.clone(), &terminals) {
                    terminals.attach(port);
                }
                *window = Some(Window {
                    terminals,
                    facts,
                    told,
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

    /// `by` freezes the terminals' sizes from now, or no longer, as `on`
    /// says: the window's terminals hear it once a page has claimed them,
    /// and those the first claim builds start with every reason told
    /// before it. What a frozen size means is the terminal feature's.
    pub fn freeze(&self, by: FreezeBy, on: bool) {
        let window = lock(&self.window);
        let mut frozen = lock(&self.frozen);
        *frozen = frozen.with(by, on);
        if let Some(window) = &*window {
            window.terminals.freeze(by, on);
        }
    }

    /// The page's web content process died: its sessions are stopped and
    /// its terminals freed, their views gone, as a new page life's claim
    /// would, before the page loaded again claims. Only the window on macOS
    /// says so.
    #[cfg(any(target_os = "macos", test))]
    pub fn page_gone(&self) {
        self.sessions.page_gone();
        if let Some(terminals) = self.terminals() {
            terminals.page_gone();
        }
    }

    /// `input` for `session`'s terminal, in the order it comes: whether it
    /// has one to take it — none before the first claim — or the view the
    /// input names is gone.
    pub fn input(&self, session: SessionId, input: Input) -> Took {
        match self.terminals() {
            Some(terminals) => terminals.input(session, input),
            None => Took::NoTerminal,
        }
    }

    /// The lifecycle's command for `session` is done: its terminal, if it
    /// has one still — the end of its page life frees it too — is freed.
    pub fn release(&self, session: SessionId) -> Released {
        match self.terminals() {
            Some(terminals) if terminals.release(session) => Released::Freed,
            _ => Released::Nothing,
        }
    }

    /// `session`'s whole shown buffer — its history and its screen — or,
    /// with a `view`, that view's selection, copied from its terminal
    /// straight to the clipboard, after everything given the terminal
    /// before and once an update its program holds open is shown: answers
    /// what was handed to the clipboard, once it is — not whether the
    /// system's clipboard took it. Nothing for a session with no terminal,
    /// a view that selects nothing or is gone, and when the app closes, the
    /// terminal is released or a later text takes this one's place first.
    pub async fn copy(&self, session: SessionId, view: Option<ViewId>) -> Copied {
        let (answer, answered) = oneshot::channel();
        let done = move |copied| {
            let _ = answer.send(copied);
        };
        match (self.terminals(), view) {
            (Some(terminals), None) => terminals.copy(session, done),
            (Some(terminals), Some(view)) => terminals.copy_view(session, view, done),
            (None, _) => return Copied::Nothing,
        }
        answered.await.unwrap_or(Copied::Nothing)
    }

    /// `select` in `view` of `session`'s terminal, in the order its input
    /// comes: whether it has one to take it — none before the first claim
    /// — or `view` is gone.
    pub fn select(&self, session: SessionId, view: ViewId, select: Select) -> Took {
        match self.terminals() {
            Some(terminals) => terminals.select(session, view, select),
            None => Took::NoTerminal,
        }
    }

    /// `search` asked of `view`'s search in `session`'s terminal, in the
    /// order its input comes: whether it has one to take it — none before
    /// the first claim — or `view` is gone. What the search finds comes
    /// back as the view's [`TerminalFact::Found`].
    pub fn search(&self, session: SessionId, view: ViewId, search: Search) -> Took {
        match self.terminals() {
            Some(terminals) => terminals.search(session, view, search),
            None => Took::NoTerminal,
        }
    }

    /// The link a click at `point` of `view` of `session`'s terminal opens,
    /// once the terminal has read what was given it before: none for a
    /// session with no terminal or a view gone, and when the app closes or
    /// the terminal is released first.
    pub async fn link(&self, session: SessionId, view: ViewId, point: CssPoint) -> Option<Link> {
        let (answer, answered) = oneshot::channel();
        self.terminals()?.link(session, view, point, move |link| {
            let _ = answer.send(link);
        });
        answered.await.ok().flatten()
    }

    /// The page claims the window's scroll gesture for `view`, the pointer
    /// at `point` over it. Nothing before the first claim.
    pub fn wheel(&self, view: ViewId, point: CssPoint) {
        if let Some(terminals) = self.terminals() {
            terminals.claim(view, point);
        }
    }

    /// Every terminal of the window keeps `rows` rows of history from now
    /// on, and so does each one opened after. Before the page's claim there
    /// are no terminals to tell: the page sets it once it has claimed them.
    pub fn set_history_limit(&self, rows: usize) {
        if let Some(terminals) = self.terminals() {
            terminals.set_history_limit(rows);
        }
    }

    /// What the history on the disk takes now: the directory's state and,
    /// once ready, the worker's last published counts. Nothing here waits
    /// for the disk, the worker or a feeder; before the page's claim there
    /// are no files, so a ready directory counts zero.
    pub fn history_usage(&self) -> HistoryStorage {
        match self.history.status() {
            history_owner::HistoryStatus::Preparing => HistoryStorage::Preparing,
            history_owner::HistoryStatus::Unavailable => HistoryStorage::Unavailable,
            history_owner::HistoryStatus::Ready => HistoryStorage::Ready {
                usage: self
                    .terminals()
                    .map(|terminals| terminals.history_usage())
                    .unwrap_or_else(HistoryUsage::empty),
            },
        }
    }

    /// Cleans the history of every terminal up as `cleanup` says, and answers
    /// what came of it once each answered, with a bounded wait for disk usage.
    /// Unavailable if no terminals exist or the report channel closes. No worker or
    /// feeder waits here, and no lock is held across the wait.
    pub async fn clean_history(&self, cleanup: Cleanup) -> HistoryCleanup {
        let Some(terminals) = self.terminals() else {
            return HistoryCleanup::Unavailable;
        };
        let (answer, answered) = oneshot::channel();
        let (removed, remaining) = oneshot::channel();
        terminals.clean_history(
            cleanup,
            move |report| {
                let _ = answer.send(report);
            },
            move |usage| {
                let _ = removed.send(usage);
            },
        );
        drop(terminals);
        let Ok(mut report) = answered.await else {
            return HistoryCleanup::Unavailable;
        };
        // One Storage refresh interval. Later snapshots cover a slow disk
        // without repeating a cut that may already have removed lines.
        report.usage = tokio::time::timeout(std::time::Duration::from_secs(2), remaining)
            .await
            .ok()
            .and_then(Result::ok);
        HistoryCleanup::Done { report }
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

/// What the window's terminals hand out, routed: a title, a fall, a
/// terminal's last word, its launch, the person's entry, whether its history
/// lost lines, and what its views say — where the caret stands, whether one
/// selects, what the pointer shows over one, what its search finds, whether
/// its frame is late or cannot be read, that it could not be taken where the
/// person sent it — go to the page, from the terminal's feeder thread. The
/// clipboard is the Clipboard port's, and no request for it comes out; the
/// directory, a prompt's marks and the icon name have no reader yet.
fn outlet(facts: Arc<Mutex<FactSink>>) -> impl Fn(SessionId, Out) + Send + Sync + 'static {
    move |session, out| {
        let fact = match out {
            Out::Fact(Fact::Title(title)) => TerminalFact::Title { session, title },
            Out::Fact(Fact::ProgramStatus(status)) => TerminalFact::ProgramStatus {
                session,
                state: status.state,
                app: status.app,
                id: status.id,
                reason: status.reason,
                progress: status.progress,
            },
            Out::Fell => TerminalFact::Fell { session },
            Out::Freed => TerminalFact::Freed { session },
            Out::Launched => TerminalFact::Launched { session },
            Out::Entered(entry) => TerminalFact::Entered { session, entry },
            Out::Caret { view, caret } => TerminalFact::Caret {
                view,
                col: caret.col,
                row: caret.row,
            },
            Out::Selected { view, has } => TerminalFact::Selected { view, has },
            Out::Hovered { view, hover } => TerminalFact::Hover {
                view,
                cursor: hover.cursor,
                link: hover.link,
            },
            Out::Found { view, findings } => TerminalFact::Found { view, findings },
            Out::Late { view, late } => TerminalFact::Late {
                session,
                view,
                late,
            },
            Out::Unreadable { view, unreadable } => TerminalFact::Unreadable {
                session,
                view,
                unreadable,
            },
            Out::Unreached { view } => TerminalFact::Unreached { session, view },
            Out::HistoryLost { lost } => TerminalFact::HistoryLost { session, lost },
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

/// How the app's window attaches its display: below its page on macOS — the
/// window the hook built, from its slot in `app`'s state — and nowhere
/// elsewhere.
pub fn window_display(app: &tauri::AppHandle) -> Box<dyn WindowDisplay> {
    #[cfg(target_os = "macos")]
    {
        use tauri::Manager as _;
        let window = app.state::<crate::window_frame::MainWindow<tauri::Wry>>();
        Box::new(macos::MacWindow::new(window.inner().clone()))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = app;
        Box::new(window::NoDisplay)
    }
}

/// A page life claims the window's terminals, its text at `text`: the
/// connect door. A sync command, so on the main thread, where the window's
/// display is attached. Answers the format of the epoch marker the page
/// renders.
#[tauri::command]
pub fn term_claim(
    core: tauri::State<'_, TerminalCore>,
    theme: TerminalTheme,
    text: TextSize,
    facts: tauri::ipc::Channel<TerminalFact>,
) -> Result<MarkerFormat, Unclaimed> {
    core.claim(
        theme,
        text,
        Box::new(move |fact| {
            let _ = facts.send(fact);
        }),
    )
}

/// The page's layout of the terminal views, and each view's terminal and,
/// for a tile's view, its hole's form — counted at the layout's stage area
/// by the views themselves. A sync command: layouts reach the display in
/// the order the page sends them.
#[tauri::command]
pub fn term_layout(
    core: tauri::State<'_, TerminalCore>,
    layout: Layout,
    terminals: Vec<ViewTerminal>,
) {
    core.layout(layout, &terminals);
}

/// Input for a terminal: a key, text, a paste, a composition, the focus,
/// dropped paths, a paste of the pasteboard. A plain command: calls keep
/// the order they come in. Answers whether the session has a terminal to
/// take it, or the view the input names is gone.
#[tauri::command]
pub fn term_input(core: tauri::State<'_, TerminalCore>, session: SessionId, input: Input) -> Took {
    core.input(session, input)
}

/// A terminal's whole shown buffer, or a view's selection, copied to the
/// clipboard, answered with what its terminal handed to the clipboard once
/// it has. Never an error: an async door that borrows the app's state
/// answers a `Result`.
#[tauri::command]
pub async fn term_copy(
    core: tauri::State<'_, TerminalCore>,
    session: SessionId,
    view: Option<ViewId>,
) -> Result<Copied, String> {
    Ok(core.copy(session, view).await)
}

/// A selection the page asks of a terminal's view: all of it. A plain
/// command, in the order of the terminal's input. Answers whether the
/// session has a terminal to take it, or the view is gone.
#[tauri::command]
pub fn term_select(
    core: tauri::State<'_, TerminalCore>,
    session: SessionId,
    view: ViewId,
    select: Select,
) -> Took {
    core.select(session, view, select)
}

/// A search the page asks of a terminal's view: a Find, a step to an older
/// or a newer hit, its end. A plain command, in the order of the terminal's
/// input, as each edit of the query is a Find. Answers whether the session
/// has a terminal to take it, or the view is gone; what the search finds
/// comes back on the window's facts channel.
#[tauri::command]
pub fn term_search(
    core: tauri::State<'_, TerminalCore>,
    session: SessionId,
    view: ViewId,
    search: Search,
) -> Took {
    core.search(session, view, search)
}

/// The link a click at a point of a terminal's view opens, if any. Never an
/// error: an async door that borrows the app's state answers a `Result`.
#[tauri::command]
pub async fn term_link(
    core: tauri::State<'_, TerminalCore>,
    session: SessionId,
    view: ViewId,
    point: CssPoint,
) -> Result<Option<Link>, String> {
    Ok(core.link(session, view, point).await)
}

/// The page claims the window's scroll gesture for a view, the pointer at a
/// point over it: the wheel's door.
#[tauri::command]
pub fn term_wheel(core: tauri::State<'_, TerminalCore>, view: ViewId, point: CssPoint) {
    core.wheel(view, point);
}

/// How many rows of history each terminal keeps: the page's setting.
#[tauri::command]
pub fn term_history_limit(core: tauri::State<'_, TerminalCore>, rows: usize) {
    core.set_history_limit(rows);
}

/// What the history on the disk takes: its directory's state and the counts
/// of every session generation. A sync command: it reads published counts
/// and waits for nothing.
#[tauri::command]
pub fn term_history_usage(core: tauri::State<'_, TerminalCore>) -> HistoryStorage {
    core.history_usage()
}

/// Cleans the history of every terminal up — clears it, or only tries the
/// files whose removal failed again, as the page says — and answers the
/// report. Never an error: an async door that borrows the app's state answers
/// a `Result`.
#[tauri::command]
pub async fn term_clean_history(
    core: tauri::State<'_, TerminalCore>,
    cleanup: Cleanup,
) -> Result<HistoryCleanup, String> {
    Ok(core.clean_history(cleanup).await)
}

/// The lifecycle's command for a session is done: its terminal is freed.
/// One of the two ways a terminal's history goes, the end of the page life
/// it was opened in the other.
#[tauri::command]
pub fn pty_release(core: tauri::State<'_, TerminalCore>, session: SessionId) -> Released {
    core.release(session)
}
