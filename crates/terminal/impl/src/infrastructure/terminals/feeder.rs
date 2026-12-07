//! One terminal's feeder: the thread that owns its screen and runs its
//! machine. Before each message of its inbox it steps every timer of the
//! machine's that has come due, so a backlog of output holds no timer back;
//! with nothing waiting, it waits for the next message or the next timer.
//! Each message and each timer is handled inside a guard, so a panic takes
//! down this screen alone; each piece of output is out of flight once
//! handled, read or not. It hands the emulator's facts to the machine as
//! read and carries out what the machine asks, in order. After each piece
//! of output it writes the screen's answers to the PTY, hands out what
//! the program reported about itself and puts what it wrote for the
//! clipboard there; input is written by the screen's
//! modes as it comes, in the inbox's order, so an answer and the input
//! around it reach the program in the order they arose. It decides
//! nothing.

use std::panic::{self, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::Instant;

use keepdeck_fsm::Next;
use keepdeck_fsm_runtime::Timers;
use keepdeck_lifecycle_api::SessionId;
use keepdeck_vt::{Packed, Setup, VtEmulator};

use super::{Common, Credit, Out, Outs};
use crate::domain::clipboard::Clipboard;
use crate::domain::frame::{self, Viewport};
use crate::domain::keys::{self, Input};
use crate::domain::reports::{self, Report};
use crate::domain::terminal::{self, Effect, Event, Grid, PtyWriter, Terminal};
use crate::domain::theme::TerminalTheme;
use crate::infrastructure::packer::Packer;

/// What reaches a feeder, in order.
pub(super) enum Inbound {
    /// The program's bytes.
    Output(Vec<u8>),
    /// An event for the machine from the world: a size, the exit, the
    /// release.
    Event(Event),
    /// Input for the program.
    Input(Input),
    /// A block of the history, packed.
    Packed(Packed),
    /// The history limit changed.
    HistoryLimit(usize),
    /// The app is closing: it wakes a feeder that waits, to end with
    /// nothing released.
    Stop,
}

/// Whether the feeder goes on.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Flow {
    On,
    End,
}

pub(super) struct Feeder {
    session: SessionId,
    /// None until it is built, and once a panic took it down.
    screen: Option<VtEmulator>,
    machine: Terminal,
    timers: Timers<Event>,
    /// Its PTY: the answers and the input, in order, and its size.
    pty: Box<dyn PtyWriter>,
    /// The title it handed out last.
    title: Option<String>,
    /// Its output in flight: each piece leaves it once handled, and the
    /// feeder's end closes it.
    credit: Arc<Credit>,
    theme: TerminalTheme,
    packer: Arc<Packer>,
    /// Its own inbox, where the packer's replies come back. It keeps the
    /// inbox open: the feeder ends on `Free` or as the app closes, never on
    /// a closed inbox.
    inbox: Sender<Inbound>,
    out: Outs,
    clipboard: Arc<dyn Clipboard>,
    /// Set once the app closes: read before each message, so the end
    /// overtakes a backlog.
    closing: Arc<AtomicBool>,
}

impl Feeder {
    /// A terminal of `grid`, its PTY `pty` at that size; its screen is
    /// built on the feeder's own thread ([`Feeder::build`]).
    pub fn new(
        session: SessionId,
        grid: Grid,
        pty: Box<dyn PtyWriter>,
        inbox: Sender<Inbound>,
        credit: Arc<Credit>,
        common: Common,
    ) -> Feeder {
        let Common {
            theme,
            packer,
            out,
            clipboard,
            closing,
        } = common;
        Feeder {
            session,
            screen: None,
            machine: Terminal::new(grid),
            timers: Timers::default(),
            pty,
            title: None,
            credit,
            theme,
            packer,
            inbox,
            out,
            clipboard,
            closing,
        }
    }

    /// The screen `setup` makes built, then until the machine frees it or
    /// the app closes: the timers due by now stepped, soonest first, then
    /// the next message handled — waiting for it, or for the next timer,
    /// when none waits.
    pub fn run(mut self, setup: Setup, inbound: Receiver<Inbound>) {
        self.build(setup);
        loop {
            if self.timers_due() == Flow::End {
                return;
            }
            let message = match self.timers.next() {
                Some(at) => {
                    match inbound.recv_timeout(at.saturating_duration_since(Instant::now())) {
                        Ok(message) => message,
                        Err(RecvTimeoutError::Timeout) => continue,
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                }
                None => match inbound.recv() {
                    Ok(message) => message,
                    Err(_) => return,
                },
            };
            if self.closing.load(Ordering::Relaxed) {
                return;
            }
            let output = match &message {
                Inbound::Output(bytes) => Some(bytes.len()),
                _ => None,
            };
            let flow = self.guarded(|feeder| feeder.handle(message));
            if let Some(len) = output {
                self.credit.read(len);
            }
            if flow == Flow::End {
                return;
            }
        }
    }

    /// The screen `setup` makes, built under a guard as everything else the
    /// emulator does is: one that panics while it is built leaves the
    /// terminal fallen from the start.
    fn build(&mut self, setup: Setup) {
        match panic::catch_unwind(AssertUnwindSafe(|| VtEmulator::new(setup))) {
            Ok(screen) => self.screen = Some(screen),
            Err(_) => self.fell(),
        }
    }

    /// Every timer due by now, each stepped in its own guard.
    fn timers_due(&mut self) -> Flow {
        while let Some(event) = self.timers.due(Instant::now()) {
            if self.guarded(|feeder| feeder.step(event)) == Flow::End {
                return Flow::End;
            }
        }
        Flow::On
    }

    /// `work`, and the screen dropped if it panicked: its history is lost
    /// and it may be half changed. [`Out::Fell`] is said once, when the
    /// screen goes. The machine was assigned before any effect ran, so it
    /// stays whole and goes on.
    fn guarded(&mut self, work: impl FnOnce(&mut Feeder) -> Flow) -> Flow {
        match panic::catch_unwind(AssertUnwindSafe(|| work(self))) {
            Ok(flow) => flow,
            Err(_) => {
                if self.screen.take().is_some() {
                    self.fell();
                }
                Flow::On
            }
        }
    }

    /// [`Out::Fell`]: the screen is gone.
    fn fell(&self) {
        self.say(Out::Fell);
    }

    /// A word the feeder must get past whatever the outlet does: one that
    /// panics loses only the word.
    fn say(&self, word: Out) {
        let (out, session) = (&self.out, self.session);
        let _ = panic::catch_unwind(AssertUnwindSafe(|| out(session, word)));
    }

    fn handle(&mut self, message: Inbound) -> Flow {
        match message {
            Inbound::Output(bytes) => self.output(&bytes),
            Inbound::Event(event) => self.step(event),
            Inbound::Input(input) => {
                // A fallen screen has no modes to write it by.
                if let Some(screen) = &self.screen {
                    for bytes in keys::writes(&input, screen.modes()) {
                        self.pty.write(bytes);
                    }
                }
                Flow::On
            }
            Inbound::Packed(packed) => {
                // After a fall there is no history to keep it.
                if let Some(screen) = &mut self.screen {
                    screen.install_packed(packed);
                }
                Flow::On
            }
            Inbound::HistoryLimit(rows) => {
                if let Some(screen) = &mut self.screen {
                    screen.set_history_limit(rows);
                }
                Flow::On
            }
            Inbound::Stop => Flow::End,
        }
    }

    /// The program's bytes, read piece by piece: the emulator stops right
    /// after a sequence that opens or closes a synchronized update. After
    /// each piece its answers go to the PTY at once — an open update holds
    /// only the Frames — and what the program reported is handed out, or
    /// put on the clipboard, as the domain's reports say (a title only
    /// when it changed); then
    /// the piece goes to the machine with its length and the emulator's two
    /// facts as they are. A fallen screen drops the bytes, so the program
    /// never waits on it.
    fn output(&mut self, bytes: &[u8]) -> Flow {
        let mut rest = bytes;
        while !rest.is_empty() {
            let Some(screen) = &mut self.screen else {
                break;
            };
            let stop = screen.process(rest);
            let read = stop.unwrap_or(rest.len());
            rest = &rest[read..];
            let answers = screen.take_responses();
            if !answers.is_empty() {
                self.pty.write(answers);
            }
            for report in reports::told(&mut self.title, screen.take_facts()) {
                match report {
                    Report::Out(fact) => (self.out)(self.session, Out::Fact(fact)),
                    Report::Clipboard(text) => self.clipboard.write(text),
                }
            }
            let fed = Event::Fed {
                read,
                stopped: stop.is_some(),
                held: screen.modes().synchronized_output,
            };
            if self.step(fed) == Flow::End {
                return Flow::End;
            }
        }
        Flow::On
    }

    /// `event` told to the machine: its state taken, the timers it owes now
    /// armed, and what it asks carried out in order. The timers are owed
    /// before the effects run, so an effect that panics leaves none of them
    /// unarmed.
    fn step(&mut self, event: Event) -> Flow {
        let Next { state, effects } = terminal::update(&self.machine, event);
        if let Some(state) = state {
            self.machine = state;
        }
        self.timers
            .owe(terminal::work(&self.machine), Instant::now());
        let mut flow = Flow::On;
        for effect in effects {
            if self.carry_out(effect) == Flow::End {
                flow = Flow::End;
            }
        }
        flow
    }

    /// What the machine asks. One that needs the screen does nothing once
    /// it has fallen.
    fn carry_out(&mut self, effect: Effect) -> Flow {
        match effect {
            Effect::Show => self.show(),
            Effect::EndUpdate => {
                if let Some(screen) = &mut self.screen {
                    screen.end_synchronized_update();
                }
            }
            Effect::Resize(grid) => {
                if let Some(screen) = &mut self.screen {
                    screen.resize(grid.cols.into(), grid.rows.into());
                }
            }
            Effect::PtySize(grid) => self.pty.resize(grid),
            Effect::Free => {
                self.screen = None;
                self.say(Out::Freed);
                return Flow::End;
            }
        }
        Flow::On
    }

    /// The frame of output closed, the rows the live screen shows kept
    /// unpacked, its Frame handed out, and every block of the history the
    /// emulator has to pack sent to the packer, each reply coming back
    /// through this inbox.
    fn show(&mut self) {
        let Some(screen) = &mut self.screen else {
            return;
        };
        screen.close_frame();
        let height = screen.view().visible_rows();
        let (top, rows) = frame::window(&screen.view(), Viewport::Bottom, height);
        screen.show(top, rows);
        let shown = frame::build(screen.view(), Viewport::Bottom, height, &self.theme, &[]);
        (self.out)(self.session, Out::Frame(Arc::new(shown)));
        while let Some(job) = screen.take_pack_job() {
            let inbox = self.inbox.clone();
            self.packer.pack(job, move |packed| {
                let _ = inbox.send(Inbound::Packed(packed));
            });
        }
    }
}

impl Drop for Feeder {
    /// However the feeder ends — freed, the app closing, a panic — nothing
    /// reads its terminal's output any more: an output waiting returns.
    fn drop(&mut self) {
        self.credit.close();
    }
}

#[cfg(test)]
mod tests;
