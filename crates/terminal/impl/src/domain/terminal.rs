//! One terminal: its life, when its screen is shown, and when its program
//! hears its size.
//!
//! - **Life.** Alive while its program runs, exited once it ends, released
//!   two ways only: on [`Event::Release`] — when the lifecycle's command for
//!   it is done — or on [`Event::PageGone`] — when the page life it was
//!   opened in ends. An exit frees nothing: the screen and its history stay
//!   until one of the two.
//! - **Synchronized output (DEC 2026).** No Frame while the program holds an
//!   update open. Output that came before the update's `?2026h` is shown at
//!   once; the update is shown whole when it closes. One the program leaves
//!   open ends [`Waits::hold`] after its last `?2026h`, or once [`HOLD_BYTES`] have
//!   been read inside it, as if it had closed. Whether an update is held is
//!   a fact of the terminal's ([`Terminal::holds`]): its views draw nothing
//!   meanwhile, and a copy of its screen waits for the update to be shown —
//!   what it reads is taken after that Show, before anything more is fed; a
//!   terminal released first copies nothing.
//! - **The resize-end wait.** The screen and its program take a new size
//!   together, after [`Waits::settle`] with no other resize, so a drag costs the
//!   program one redraw. A screen never stands at a size its program has not
//!   heard: a row the program fills to its edge at the size it knows would
//!   wrap its last cells into the next row's first columns, which the
//!   program never writes again. Meanwhile the views show the screen at its
//!   size, cut or with room to spare. A program that has exited hears
//!   nothing, so its screen takes a size at once.
//! - **A frozen size.** While anything freezes the size ([`FreezeBy`]: the
//!   person's gesture, the window not settled), the screen keeps its size,
//!   whether its program runs or has exited: a new size is only
//!   remembered, and nothing waits for quiet. Once the last reason is
//!   lifted, the size remembered waits for quiet anew and the screen and
//!   the program take it once — an exited one's screen at once. A gesture
//!   or a window that moves costs the program one redraw, and its screen's
//!   history is laid out anew once.
//! - **Input readiness.** The deck's input — a task's delivery, mail, an
//!   agent's `pane_write` — waits [`Waits::input`] from the terminal's open,
//!   so it lands once the program reads input, not in its boot screen; then
//!   what waited is written, in order. The person's input never waits.
//! - **First words.** The program's first output with bytes says it is
//!   launched, once ([`Effect::Spoke`]).
//! - **The history's limit.** A new limit may drop lines of the history at
//!   once: the screen is shown, so what shows it and searches it learns of
//!   them — unless an update is held, whose Show does.
//!
//! Whoever feeds the terminal hands each piece of output over as
//! [`Event::Fed`] with the emulator's facts as they are; the machine alone
//! decides what they mean. Time enters as the timers [`work`] names, fired
//! back as events. The terminal reaches its program through a port,
//! [`PtyWriter`]: the bytes it writes — its answers and its input — and the
//! size its program hears.

use std::time::Duration;

use keepdeck_fsm::{stay, to, Next, Owed};
use keepdeck_vt::Setup;

use super::keys::Writer;
use super::theme::TerminalTheme;

/// How long a terminal waits, for each thing it waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Waits {
    /// How long an update the program left open is held, from its last
    /// `?2026h`.
    pub hold: Duration,
    /// How long the size waits for quiet before the program hears it.
    pub settle: Duration,
    /// How long the deck's input waits from the terminal's open: until its
    /// program reads input.
    pub input: Duration,
}

/// The app's.
pub const WAITS: Waits = Waits {
    hold: Duration::from_millis(150),
    settle: Duration::from_millis(175),
    input: Duration::from_millis(1500),
};

/// How many bytes may be read inside an open update before it ends.
pub const HOLD_BYTES: usize = 2 * 1024 * 1024;

/// How many rows of history a screen keeps until the setting says
/// otherwise.
pub const HISTORY_ROWS: usize = 100_000;

/// A terminal's size in cells: the terminal's api holds it, as other
/// features count it too.
pub use keepdeck_terminal_api::Grid;

/// A terminal's PTY, as the terminal writes to it. Bytes go to the program
/// in the order given, each buffer whole, never interleaved with another,
/// and the caller never waits for them; a size reaches the PTY at once, not
/// behind the bytes.
pub trait PtyWriter: Send {
    /// `bytes` for the program, after every buffer given before.
    fn write(&self, bytes: Vec<u8>);
    /// The PTY takes `grid`.
    fn resize(&self, grid: Grid);
}

/// A hold's or a wait's attempt: what its timer names.
pub use super::attempt::Attempt;

/// An open update: its timer's attempt, and the bytes read inside it since
/// it opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hold {
    attempt: Attempt,
    read: usize,
}

/// A size waiting for quiet: the size, never the one the terminal has, and
/// its timer's attempt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settle {
    grid: Grid,
    attempt: Attempt,
}

/// What freezes a terminal's size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FreezeBy {
    /// The person's gesture over the deck's layout.
    Gesture,
    /// The window is not settled.
    Window,
}

/// The reasons a terminal's size is frozen now: none, one or both.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Frozen {
    gesture: bool,
    window: bool,
}

impl Frozen {
    /// These reasons, with `by` among them or not, as `on` says.
    pub fn with(self, by: FreezeBy, on: bool) -> Frozen {
        match by {
            FreezeBy::Gesture => Frozen {
                gesture: on,
                ..self
            },
            FreezeBy::Window => Frozen { window: on, ..self },
        }
    }

    /// Whether any reason freezes the size.
    pub fn any(self) -> bool {
        self.gesture || self.window
    }

    /// Each reason that freezes the size.
    pub fn reasons(self) -> impl Iterator<Item = FreezeBy> {
        [
            (FreezeBy::Gesture, self.gesture),
            (FreezeBy::Window, self.window),
        ]
        .into_iter()
        .filter_map(|(by, on)| on.then_some(by))
    }
}

/// One terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Terminal {
    /// Its screen is held, whether its program runs or has exited.
    Running {
        /// The program has ended: there is no PTY to tell a size.
        exited: bool,
        /// The program holds an update open.
        hold: Option<Hold>,
        /// A size waits for quiet before the screen and the PTY take it;
        /// while the size is frozen — an exited terminal's too — the size
        /// remembered until the last reason is lifted.
        settle: Option<Settle>,
        /// What freezes the size now.
        frozen: Frozen,
        /// The size the screen has, and the PTY — the PTY's last while the
        /// program ran.
        size: Grid,
        /// The last attempt given.
        last: Attempt,
        /// A copy waits for the update held open to be shown.
        copy: bool,
        /// The program has written its first bytes.
        spoke: bool,
        /// The deck's input no longer waits.
        ready: bool,
        /// How long it waits.
        waits: Waits,
    },
    /// Released: its screen and history are gone.
    Released,
}

/// What reaches a terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// A piece of output was read. `read`: its bytes; `stopped`: the emulator
    /// stopped the read at the piece's end, right after an update opened or
    /// closed; `held`: an update is open after the piece.
    Fed {
        read: usize,
        stopped: bool,
        held: bool,
    },
    /// A hold's timer.
    HoldOver(Attempt),
    /// The terminal's grid.
    Resized(Grid),
    /// A wait's timer.
    Settled(Attempt),
    /// `by` freezes the terminal's size from now, or no longer, as `on`
    /// says.
    Freeze { by: FreezeBy, on: bool },
    /// The program ended.
    Exited,
    /// The lifecycle's command for the terminal is done.
    Release,
    /// The page life the terminal was opened in has ended.
    PageGone,
    /// Copy the screen as it is shown.
    Copy,
    /// Input for the program, written by the person or the deck.
    Input(Writer),
    /// The readiness's timer: the deck's input waits no more.
    Ready,
    /// The history's oldest lines may be gone, by no output: its limit
    /// changed, or they made room on the disk.
    Limited,
}

/// What the terminal asks for, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Close the frame of output and hand over the Frame the screen shows.
    Show,
    /// End the update the program left open.
    EndUpdate,
    /// Resize the screen now.
    Resize(Grid),
    /// Tell the PTY its size.
    PtySize(Grid),
    /// The screen and its history go; the terminal's feeder ends.
    Free,
    /// Take what the copy asked for reads: the screen is shown whole now.
    Copy,
    /// The program's first bytes came: it is launched.
    Spoke,
    /// Write the input given now.
    Write,
    /// Keep the input given now, to write once the deck's input may go.
    Hold,
    /// Write every input kept, in order.
    WriteHeld,
}

impl Terminal {
    /// A terminal alive, nothing held or frozen, its screen and PTY at the
    /// size it started with, silent so far and not ready for the deck's
    /// input yet.
    pub fn new(size: Grid, waits: Waits) -> Terminal {
        Terminal::Running {
            exited: false,
            hold: None,
            settle: None,
            frozen: Frozen::default(),
            size,
            last: Attempt::default(),
            copy: false,
            spoke: false,
            ready: false,
            waits,
        }
    }

    /// Whether the program has written its first bytes.
    fn spoke(&self) -> bool {
        matches!(self, Terminal::Running { spoke: true, .. })
    }

    /// Whether the program holds an update open: meanwhile nothing of the
    /// screen is shown or read.
    pub fn holds(&self) -> bool {
        matches!(self, Terminal::Running { hold: Some(_), .. })
    }
}

/// What a terminal's screen starts with: `grid`, `history` rows of history,
/// `theme`'s palette, and the pane's options — a line feed also returns to
/// column 0 (xterm's `convertEol`), and the cursor blinks.
pub fn setup(grid: Grid, history: usize, theme: &TerminalTheme) -> Setup {
    Setup {
        cols: grid.cols.into(),
        rows: grid.rows.into(),
        scrollback: history,
        palette: theme.palette(),
        new_line_mode: true,
        cursor_blink: true,
    }
}

/// What `event` does to a terminal, and the effects it asks for, in order.
/// Every effect comes from here; [`work`] owes only timers. The program's
/// first words come before what the output that brought them asks; a copy
/// owed comes right after the Show that ends the update it waited for.
pub fn update(state: &Terminal, event: Event) -> Next<Terminal, Effect> {
    let Next {
        state: moved,
        mut effects,
    } = decide(state, event);
    if !state.spoke() && moved.is_some_and(|moved| moved.spoke()) {
        effects.insert(0, Effect::Spoke);
    }
    match moved.unwrap_or(*state) {
        Terminal::Running {
            exited,
            hold,
            settle,
            frozen,
            size,
            last,
            copy: true,
            spoke,
            ready,
            waits,
        } if effects.contains(&Effect::Show) => {
            let copied = Terminal::Running {
                exited,
                hold,
                settle,
                frozen,
                size,
                last,
                copy: false,
                spoke,
                ready,
                waits,
            };
            effects
                .into_iter()
                .fold(to(copied), Next::run)
                .run(Effect::Copy)
        }
        _ => Next {
            state: moved,
            effects,
        },
    }
}

/// What `event` does to a terminal, a copy owed aside.
fn decide(state: &Terminal, event: Event) -> Next<Terminal, Effect> {
    let Terminal::Running {
        exited,
        hold,
        settle,
        frozen,
        size,
        last,
        copy,
        spoke,
        ready,
        waits,
    } = *state
    else {
        // Released: nothing is held, waited for, shown, copied or written
        // any more.
        return stay();
    };
    let next = last.next();
    // Output with bytes: the program has spoken.
    let spoke = spoke || matches!(event, Event::Fed { read, .. } if read > 0);
    let running = |hold, settle, size, last| Terminal::Running {
        exited,
        hold,
        settle,
        frozen,
        size,
        last,
        copy,
        spoke,
        ready,
        waits,
    };
    // A screen changed is shown, unless an update is held: its Show does.
    let shown = |moved: Next<Terminal, Effect>| {
        if hold.is_some() {
            moved
        } else {
            moved.run(Effect::Show)
        }
    };
    match event {
        Event::Fed {
            read,
            stopped,
            held,
        } => {
            // An update held from here, with its own timeout and nothing
            // of it read yet.
            let opened = Hold {
                attempt: next,
                read: 0,
            };
            match (hold, held) {
                // Output with no update open, or the update it closed: shown,
                // the closed one whole.
                (_, false) => to(running(None, settle, size, last)).run(Effect::Show),
                (None, true) => {
                    let holding = to(running(Some(opened), settle, size, next));
                    if stopped {
                        // The piece ended with `?2026h`: what came before it
                        // is shown, then the update is held.
                        holding.run(Effect::Show)
                    } else {
                        // An update not seen opening is still never shown half.
                        holding
                    }
                }
                (Some(open), true) => {
                    let read = open.read.saturating_add(read);
                    match (read >= HOLD_BYTES, stopped) {
                        // The limit ends the update, as its timeout does.
                        (true, false) => to(running(None, settle, size, last))
                            .run(Effect::EndUpdate)
                            .run(Effect::Show),
                        // The limit came before the `?2026h` that ends the
                        // piece, and that one opens a new update: what stands
                        // is shown, and held anew; the mode stays set.
                        (true, true) => {
                            to(running(Some(opened), settle, size, next)).run(Effect::Show)
                        }
                        // A second `?2026h`: the timeout counts from it; the
                        // count goes on from the opening.
                        (false, true) => {
                            let rearmed = Hold {
                                attempt: next,
                                read,
                            };
                            to(running(Some(rearmed), settle, size, next))
                        }
                        // Output inside the update: its timeout runs on.
                        (false, false) => {
                            let grown = Hold {
                                attempt: open.attempt,
                                read,
                            };
                            to(running(Some(grown), settle, size, last))
                        }
                    }
                }
            }
        }
        Event::HoldOver(attempt) => match hold {
            Some(open) if open.attempt == attempt => to(running(None, settle, size, last))
                .run(Effect::EndUpdate)
                .run(Effect::Show),
            // A late timer of a hold re-armed or ended.
            _ => stay(),
        },
        // Back to the size the terminal has: nothing waits, and nothing is
        // remembered, any more.
        Event::Resized(grid) if grid == size => match settle {
            Some(_) => to(running(hold, None, size, last)),
            None => stay(),
        },
        // No PTY to tell: the screen takes the size at once — unless the
        // size is frozen.
        Event::Resized(grid) if exited && !frozen.any() => {
            shown(to(running(hold, None, grid, last)).run(Effect::Resize(grid)))
        }
        // Each resize restarts the wait — while the size is frozen, it is
        // only remembered; the screen keeps its size meanwhile.
        Event::Resized(grid) => {
            let waiting = Settle {
                grid,
                attempt: next,
            };
            to(running(hold, Some(waiting), size, next))
        }
        // Frozen: a wait's timer that fires anyway changes nothing; the
        // lift starts a wait of its own.
        Event::Settled(_) if frozen.any() => stay(),
        // Quiet: the screen and the PTY take the size together.
        Event::Settled(attempt) => match settle {
            Some(waited) if waited.attempt == attempt => {
                let grid = waited.grid;
                shown(
                    to(running(hold, None, grid, last))
                        .run(Effect::Resize(grid))
                        .run(Effect::PtySize(grid)),
                )
            }
            // A late timer of a wait restarted or dropped.
            _ => stay(),
        },
        Event::Freeze { by, on } => {
            let now = frozen.with(by, on);
            let reasons = |settle, size, last| Terminal::Running {
                exited,
                hold,
                settle,
                frozen: now,
                size,
                last,
                copy,
                spoke,
                ready,
                waits,
            };
            match settle {
                // The same reason again, or one not given lifted.
                _ if now == frozen => stay(),
                // The last reason lifted, no PTY to tell: the screen takes
                // the size remembered at once.
                Some(waited) if !now.any() && exited => {
                    let grid = waited.grid;
                    shown(to(reasons(None, grid, last)).run(Effect::Resize(grid)))
                }
                // The last reason lifted: the size remembered waits for
                // quiet anew, then the screen and the PTY take it together.
                Some(waited) if !now.any() => {
                    let waiting = Settle {
                        grid: waited.grid,
                        attempt: next,
                    };
                    to(reasons(Some(waiting), size, next))
                }
                // Still frozen, or no size remembered: only the reasons
                // change.
                _ => to(reasons(settle, size, last)),
            }
        }
        Event::Exited if exited => stay(),
        // No PTY to tell any more: a size still waiting is the screen's at
        // once — while the size is frozen, it stays remembered until the
        // lift. An open update still ends by its timeout or the limit.
        Event::Exited => {
            let ended = |settle, size| {
                to(Terminal::Running {
                    exited: true,
                    hold,
                    settle,
                    frozen,
                    size,
                    last,
                    copy,
                    spoke,
                    ready,
                    waits,
                })
            };
            match settle {
                Some(_) if frozen.any() => ended(settle, size),
                Some(waited) => shown(ended(None, waited.grid).run(Effect::Resize(waited.grid))),
                None => ended(None, size),
            }
        }
        // The two ways out — the lifecycle's command, or the end of the
        // page life it was opened in; an exit frees nothing.
        Event::Release | Event::PageGone => to(Terminal::Released).run(Effect::Free),
        // Never half an update: the copy waits for it to be shown.
        Event::Copy if hold.is_some() => to(Terminal::Running {
            exited,
            hold,
            settle,
            frozen,
            size,
            last,
            copy: true,
            spoke,
            ready,
            waits,
        }),
        Event::Copy => stay().run(Effect::Copy),
        // The deck's input waits until its program reads input; the
        // person's never waits.
        Event::Input(Writer::Deck) if !ready => stay().run(Effect::Hold),
        Event::Input(_) => stay().run(Effect::Write),
        Event::Ready if ready => stay(),
        Event::Ready => to(Terminal::Running {
            exited,
            hold,
            settle,
            frozen,
            size,
            last,
            copy,
            spoke,
            ready: true,
            waits,
        })
        .run(Effect::WriteHeld),
        // Never half an update: its Show shows what the limit dropped.
        Event::Limited if hold.is_some() => stay(),
        Event::Limited => stay().run(Effect::Show),
    }
}

/// Whether the terminal is still waiting to commit a pending size. A window
/// decision waits while this is true and resumes after the settled resize.
pub fn unsettled(state: &Terminal) -> bool {
    matches!(state, Terminal::Running { settle: Some(_), .. })
}

/// The timers a terminal's state needs: an open update's timeout, the
/// wait while a size waits for quiet and nothing freezes it — each names
/// its attempt, so a late one changes nothing — and the deck's input's wait
/// from the terminal's open, owed until it is over.
pub fn work(state: &Terminal) -> Owed<Effect, Event> {
    match state {
        Terminal::Running {
            hold,
            settle,
            frozen,
            ready,
            waits,
            ..
        } => {
            let mut owed = Owed::nothing();
            if !ready {
                owed = owed.after(waits.input, Event::Ready);
            }
            if let Some(open) = hold {
                owed = owed.after(waits.hold, Event::HoldOver(open.attempt));
            }
            // A frozen size waits for no quiet: it is only remembered.
            if let Some(waited) = settle.filter(|_| !frozen.any()) {
                owed = owed.after(waits.settle, Event::Settled(waited.attempt));
            }
            owed
        }
        Terminal::Released => Owed::nothing(),
    }
}

#[cfg(test)]
mod tests;
