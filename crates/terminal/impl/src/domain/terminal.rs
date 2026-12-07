//! One terminal: its life, when its screen is shown, and when its program
//! hears its size.
//!
//! - **Life.** Alive while its program runs, exited once it ends, released
//!   only on [`Event::Release`] — when the lifecycle's command for it is done.
//!   An exit frees nothing: the screen and its history stay until the
//!   release.
//! - **Synchronized output (DEC 2026).** No Frame while the program holds an
//!   update open. Output that came before the update's `?2026h` is shown at
//!   once; the update is shown whole when it closes. One the program leaves
//!   open ends [`HOLD`] after its last `?2026h`, or once [`HOLD_BYTES`] have
//!   been read inside it, as if it had closed. Whether an update is held is
//!   a fact of the terminal's ([`Terminal::holds`]): its views draw nothing
//!   meanwhile, and a copy of its screen waits for the update to be shown —
//!   it reads the screen right after that Show; a terminal released first
//!   copies nothing.
//! - **The resize-end wait.** The screen takes a new size at once; the
//!   program hears it after [`SETTLE`] with no other resize, so a drag costs
//!   it one redraw.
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

use super::theme::TerminalTheme;

/// How long an update the program left open is held, from its last
/// `?2026h`.
pub const HOLD: Duration = Duration::from_millis(150);

/// How many bytes may be read inside an open update before it ends.
pub const HOLD_BYTES: usize = 2 * 1024 * 1024;

/// How long the size waits for quiet before the program hears it.
pub const SETTLE: Duration = Duration::from_millis(175);

/// How many rows of history a screen keeps until the setting says
/// otherwise.
pub const HISTORY_ROWS: usize = 10_000;

/// A terminal's size in cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grid {
    pub cols: u16,
    pub rows: u16,
}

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

/// A size waiting for quiet: the size, and its timer's attempt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settle {
    grid: Grid,
    attempt: Attempt,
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
        /// A size waits for quiet before the PTY hears it.
        settle: Option<Settle>,
        /// The size the PTY has.
        pty: Grid,
        /// The last attempt given.
        last: Attempt,
        /// A copy waits for the update held open to be shown.
        copy: bool,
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
    /// The program ended.
    Exited,
    /// The lifecycle's command for the terminal is done.
    Release,
    /// Copy the screen as it is shown.
    Copy,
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
    /// Read the screen for every copy asked so far: it is shown whole now.
    Copy,
}

impl Terminal {
    /// A terminal alive, nothing held, the PTY at the size it started with.
    pub fn new(pty: Grid) -> Terminal {
        Terminal::Running {
            exited: false,
            hold: None,
            settle: None,
            pty,
            last: Attempt::default(),
            copy: false,
        }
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
/// Every effect comes from here; [`work`] owes only timers. A copy owed
/// comes right after the Show that ends the update it waited for.
pub fn update(state: &Terminal, event: Event) -> Next<Terminal, Effect> {
    let Next {
        state: moved,
        effects,
    } = decide(state, event);
    match moved.unwrap_or(*state) {
        Terminal::Running {
            exited,
            hold,
            settle,
            pty,
            last,
            copy: true,
        } if effects.contains(&Effect::Show) => {
            let copied = Terminal::Running {
                exited,
                hold,
                settle,
                pty,
                last,
                copy: false,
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
        pty,
        last,
        copy,
    } = *state
    else {
        // Released: nothing is held, waited for, shown or copied any more.
        return stay();
    };
    let next = last.next();
    let running = |hold, settle, pty, last| Terminal::Running {
        exited,
        hold,
        settle,
        pty,
        last,
        copy,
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
                (_, false) => to(running(None, settle, pty, last)).run(Effect::Show),
                (None, true) => {
                    let holding = to(running(Some(opened), settle, pty, next));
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
                        (true, false) => to(running(None, settle, pty, last))
                            .run(Effect::EndUpdate)
                            .run(Effect::Show),
                        // The limit came before the `?2026h` that ends the
                        // piece, and that one opens a new update: what stands
                        // is shown, and held anew; the mode stays set.
                        (true, true) => {
                            to(running(Some(opened), settle, pty, next)).run(Effect::Show)
                        }
                        // A second `?2026h`: the timeout counts from it; the
                        // count goes on from the opening.
                        (false, true) => {
                            let rearmed = Hold {
                                attempt: next,
                                read,
                            };
                            to(running(Some(rearmed), settle, pty, next))
                        }
                        // Output inside the update: its timeout runs on.
                        (false, false) => {
                            let grown = Hold {
                                attempt: open.attempt,
                                read,
                            };
                            to(running(Some(grown), settle, pty, last))
                        }
                    }
                }
            }
        }
        Event::HoldOver(attempt) => match hold {
            Some(open) if open.attempt == attempt => to(running(None, settle, pty, last))
                .run(Effect::EndUpdate)
                .run(Effect::Show),
            // A late timer of a hold re-armed or ended.
            _ => stay(),
        },
        Event::Resized(grid) => {
            let resized = if exited {
                // No PTY to tell: nothing to wait for.
                stay()
            } else {
                // Each resize restarts the wait.
                let waiting = Settle {
                    grid,
                    attempt: next,
                };
                to(running(hold, Some(waiting), pty, next))
            }
            .run(Effect::Resize(grid));
            if hold.is_some() {
                resized
            } else {
                resized.run(Effect::Show)
            }
        }
        Event::Settled(attempt) => match settle {
            Some(waited) if waited.attempt == attempt => {
                if waited.grid == pty {
                    to(running(hold, None, pty, last))
                } else {
                    to(running(hold, None, waited.grid, last)).run(Effect::PtySize(waited.grid))
                }
            }
            // A late timer of a wait restarted or dropped.
            _ => stay(),
        },
        Event::Exited if exited => stay(),
        // No PTY to tell any more; an open update still ends by its timeout
        // or the limit.
        Event::Exited => to(Terminal::Running {
            exited: true,
            hold,
            settle: None,
            pty,
            last,
            copy,
        }),
        // The only way out: an exit frees nothing.
        Event::Release => to(Terminal::Released).run(Effect::Free),
        // Never half an update: the copy waits for it to be shown.
        Event::Copy if hold.is_some() => to(Terminal::Running {
            exited,
            hold,
            settle,
            pty,
            last,
            copy: true,
        }),
        Event::Copy => stay().run(Effect::Copy),
    }
}

/// The timers a terminal's state needs: an open update's timeout, and the
/// wait while a size waits for quiet; each names its attempt, so a late one
/// changes nothing.
pub fn work(state: &Terminal) -> Owed<Effect, Event> {
    match state {
        Terminal::Running { hold, settle, .. } => {
            let mut owed = Owed::nothing();
            if let Some(open) = hold {
                owed = owed.after(HOLD, Event::HoldOver(open.attempt));
            }
            if let Some(waited) = settle {
                owed = owed.after(SETTLE, Event::Settled(waited.attempt));
            }
            owed
        }
        Terminal::Released => Owed::nothing(),
    }
}

#[cfg(test)]
mod tests;
