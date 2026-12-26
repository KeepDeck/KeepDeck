//! One terminal's feeder: the thread that owns its screen and runs its two
//! machines — the terminal's ([`crate::domain::terminal`]) and its views'
//! ([`crate::domain::views`]). Before each message of its inbox it steps
//! every timer of theirs that has come due, so a backlog of output holds no
//! timer back; with nothing waiting, it waits for the next message or the
//! sooner of their next timers. Each message and each timer is handled
//! inside a guard, so a panic takes down this screen alone; each piece of
//! output is out of flight once handled, read or not — or, while the
//! history's window holds the output back, once it lets it in again: only
//! whoever sends the output waits then, never this inbox. The replies that only
//! give back what was asked for — a packed block, a budget wake, a record
//! written — wait ahead of the inbox ([`ahead`]): each message received
//! has those waiting by then handled first, once.
//!
//! It hands the emulator's facts to the terminal's machine as read and
//! carries out what each machine asks, in order. What one machine asks
//! that is the other's to hear — the screen shown, a size the views chose,
//! a wheel turn the screen says scrolls a view, a view drawn — goes to the
//! other as its own event, on a queue stepped once the current effects are
//! carried out: one machine is never stepped inside the other's step.
//!
//! After each piece of output it writes the screen's answers to the PTY,
//! hands out what the program reported about itself and puts what it wrote
//! for the clipboard there; input goes where the keys' route says — a
//! view's, or the program's — and what goes to the program is written by
//! the screen's modes when the terminal's machine says it may go: at once,
//! in the inbox's order, so an answer and the input around it reach the
//! program in the order they arose, or — the deck's, before its program
//! reads input — kept until the machine says, then written in order. What
//! the person wrote is handed out as it was written. A paste of the
//! pasteboard reads it through the clipboard, and what it pastes comes back
//! through the inbox, after what came meanwhile. Whether the terminal holds an
//! update open is its machine's fact, handed to the views as their own
//! event as it changes, before the effects of the step that changed it. A
//! view is drawn only when the views machine asks: where it stands is
//! seated against the history in that step, its Frame built at its size —
//! the screen read at the view's width — and shown on the display while
//! the view shows this terminal; what its views tell of a view — its caret,
//! its selection, what the pointer shows over it, its search — is handed
//! out while the view shows this terminal too; a view the page let go
//! keeps none of the screen's rows from packing. A copy is
//! asked of the terminal's machine in the inbox's order and waits until the
//! machine says the screen is shown whole; what it reads is taken then, and
//! its text made elsewhere a part at a time ([`copying`]). A new history
//! limit is set on the screen at once and told to the terminal's machine,
//! which says whether to show it. A view's search reads the screen's lines
//! here as its views ask: a Find that offers the selection is given its
//! text first, when the views say; the live lines are read at once, what they hold told before anything else
//! queued, so the change that asked draws it; a page that has to wait is kept
//! here as far as it is read ([`Readings`]); a chunk of the history is
//! read and what it found posted to this inbox, behind whatever waits
//! there. The exact height a thumb's jump takes is counted here a portion at
//! a time, as the queue of jumps ([`crate::domain::jumps`]) says, each next
//! one behind whatever waits in this inbox. The link under a pointer is read
//! here too, and so are the word and the line a selection takes; a reading
//! that cannot be told yet is kept until its view says it goes on
//! ([`hovering`], [`taking`]). So is the link a click asks for, and whoever
//! waits for it ([`opening`]). It decides nothing.

mod ahead;
#[cfg(feature = "bench-window")]
pub(super) mod between;
mod copying;
mod hovering;
mod jumping;
mod opening;
mod reading;
mod seating;
mod spilling;
mod taking;
mod window;

pub(super) use self::opening::LinkAnswer;
pub(super) use self::window::WINDOW_ROWS;

use std::collections::{BTreeMap, VecDeque};
use std::panic::{self, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use keepdeck_fsm::Next;
use keepdeck_fsm_runtime::Timers;
use keepdeck_lifecycle_api::SessionId;
use keepdeck_vt::{
    MouseTracking, PackOutcome, Packed, SeekFrom, SeekResult, Setup, VtEmulator, Wheel,
};

use self::ahead::Ahead;
use super::ordered_clipboard::OrderedClipboard;
use super::shown::Shown;
use super::{Cleared, Common, Credit, Out, Outs, Retried};
use crate::domain::clipboard::{self, Copied, PasteboardNext, PasteboardRead, Turn};
use crate::domain::copies::{self, Copies};
use crate::domain::display::{Drawn, DrawnThumb, FrameSource};
use crate::domain::frame::{Caret, Thumb};
use crate::domain::gesture::CssPoint;
use crate::domain::jumps::{self, Jumps};
use crate::domain::keys::{self, Input, Route, Writer};
use crate::domain::layout::ViewId;
use crate::domain::packing::{Kind, Priority as WaitPriority, Sender as PackingSender};
use crate::domain::reads::{self, AttemptId, Reads};
use crate::domain::spilling::{self as spills, Records, Spilling};
use crate::domain::pointer::Pointer;
use crate::domain::reports::{self, Report};
use crate::domain::search::{self, History, PageStop, Readings, Search};
use crate::domain::selection::Select;
use crate::domain::terminal::{self, Effect, Event, Grid, PtyWriter, Terminal};
use crate::domain::theme::TerminalTheme;
use crate::domain::window::overload;
use crate::domain::under::TextRead;
use crate::domain::views::opening::ClickId;
use crate::domain::views::published::Published;
use crate::domain::views::taking::{Ask, Ended, Part};
use crate::domain::views::{self, Draw, Views};
use crate::infrastructure::packer::{
    CopyOutcome, Packer, Reserved, SpillReadResult, SpillRemoveResult, SpillWriteResult,
};

/// Which frame of a view a pointer is read in: the one on screen for what
/// the person does, the one last shown for what is read again after it.
type Shows = fn(&Feeder, ViewId) -> Option<Drawn>;

/// What reaches a feeder, in order.
pub(super) enum Inbound {
    /// The program's bytes, and the turn of what they put on the clipboard.
    Output(Turn, Vec<u8>),
    /// An event for the terminal's machine from the world: a size, what
    /// freezes it, the exit, the release.
    Event(Event),
    /// An event for its views from the world: the layout, the display's
    /// cell, a new page life, the gesture.
    View(views::Event),
    /// Input for the program.
    Input(Input),
    /// A wake addressed to this terminal's exact session/generation pair and
    /// work kind: retry that request, or withdraw only that waiting kind if
    /// nothing is offered now.
    Wake(Kind),
    /// The history run path became ready after this terminal opened: retry
    /// history packing without new output.
    Ready,
    /// A block of the history, packed, carrying its reservation until it is
    /// installed or discarded.
    Packed(PackedReply),
    /// A read need or cancellation from a consumer of this terminal.
    Read(reads::Event),
    /// The worker started this spill read attempt; arrives before its result.
    ReadStarted(AttemptId),
    /// The worker finished a spill read attempt with this result.
    ReadFinished(SpillReadResult),
    /// An event for the queue of thumb jumps: a pass that let this inbox's
    /// other messages through has its turn.
    Jumps(jumps::Event),
    /// The worker finished a spill write attempt with this result.
    SpillWritten(SpillWriteResult),
    /// The worker finished a spill removal attempt with this result.
    SpillRemoved(SpillRemoveResult),
    /// Another terminal's history files went off the disk, after the last
    /// write of this one's failed.
    RoomFreed,
    /// The history limit changed.
    HistoryLimit(usize),
    /// Internal coalesced window-policy continuation, posted to this
    /// feeder's own inbox at most once while one is pending.
    WindowContinue,
    /// Copy the shown buffer, or a view's selection, to the clipboard, asked
    /// for at this turn, and tell what was handed to it.
    Copy(Turn, Copying, Answer),
    /// The packer's thread read a portion of the copy asked for at this turn.
    CopyRead(Turn, CopyOutcome),
    /// Clean the history up as the person asked, and tell what came of it.
    Clear(ClearAnswer),
    /// Try once more to remove the files whose removal got stuck, cutting
    /// nothing, and tell it was asked.
    RetryRemovals(RetryAnswer),
    /// Select all of a view's buffer.
    Select { view: ViewId, select: Select },
    /// The link a click at `point` of `view` opens, to `answer`.
    Link {
        view: ViewId,
        point: CssPoint,
        answer: LinkAnswer,
    },
    /// What the page asks of a view's search.
    Search { view: ViewId, search: Search },
    /// The app is closing: it wakes a feeder that waits, to end with
    /// nothing released.
    Stop,
    /// Replies wait ahead of this inbox ([`Ahead`]): the feeder takes them
    /// before every message, and this one only wakes it for them.
    Ahead,
}

/// A packed block and the budget reservation that must outlive its install.
pub(super) struct PackedReply {
    packed: Packed,
    reservation: Reserved,
}

/// What a copy reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Copying {
    /// The whole shown buffer.
    Buffer,
    /// A view's selection.
    Selection(ViewId),
}

/// Who waits to hear what a copy handed to the clipboard.
pub(super) type Answer = Box<dyn FnOnce(Copied) + Send>;

/// Who waits to hear what an ask of the history came to: told once, and told
/// `closed` if the feeder ends, or falls, before it answers.
pub(super) struct OnceAnswer<T: Send + 'static> {
    done: Option<Box<dyn FnOnce(T) + Send>>,
    closed: Option<T>,
}

impl<T: Send + 'static> OnceAnswer<T> {
    pub(super) fn new(done: impl FnOnce(T) + Send + 'static, closed: T) -> Self {
        Self {
            done: Some(Box::new(done)),
            closed: Some(closed),
        }
    }

    pub(super) fn tell(mut self, told: T) {
        if let Some(done) = self.done.take() {
            done(told);
        }
    }
}

impl<T: Send + 'static> Drop for OnceAnswer<T> {
    fn drop(&mut self) {
        if let (Some(done), Some(closed)) = (self.done.take(), self.closed.take()) {
            done(closed);
        }
    }
}

/// Who waits to hear what a cleanup of the history came to.
pub(super) type ClearAnswer = OnceAnswer<Cleared>;

/// Who waits to hear that the stuck removals were asked again.
pub(super) type RetryAnswer = OnceAnswer<Retried>;

/// Whether the feeder goes on.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Flow {
    On,
    End,
}

/// One step of the feeder's: an event for one of its machines, the
/// history's packing, or its end.
enum Step {
    Terminal(Event),
    Views(views::Event),
    Jumps(jumps::Event),
    Copies(copies::Event),
    Spilling(spills::Event),
    Overload(overload::Event),
    /// Every block of the history the emulator has to pack sent to the
    /// packer, once the views drew what they show now: a block a view
    /// shows is not one to pack.
    Pack,
    /// What lies under a view's still pointer read again, once the frame
    /// just shown is told.
    Under { view: ViewId, pointer: Pointer },
    /// A drag's pointer read again there.
    Hit { view: ViewId, pointer: Pointer },
    /// The reading for a part of a view's selection gone on with.
    Take { view: ViewId, ask: Ask },
    /// The reading for a click on a view gone on with.
    GoOpen { view: ViewId, click: ClickId },
    /// Retry the coalesced read needs after a frame close or ready signal.
    Reads,
    /// The terminal is freed and its views let go: the screen goes, its
    /// last word is handed out, and the feeder ends.
    Gone,
}

pub(super) struct Feeder {
    session: SessionId,
    /// This opening of the terminal: its exact budget sender and wake
    /// address.
    sender: PackingSender,
    /// None until it is built, and once a panic took it down.
    screen: Option<VtEmulator>,
    machine: Terminal,
    timers: Timers<Event>,
    views: Views,
    view_timers: Timers<views::Event>,
    /// Its PTY: the answers and the input, in order, and its size.
    pty: Box<dyn PtyWriter>,
    /// The title it handed out last.
    title: Option<String>,
    /// Whether it said last that its history lost lines.
    lost: bool,
    /// Its output in flight: each piece leaves it once handled, or once the
    /// window holds the output no longer ([`Feeder::return_credit`]), and the
    /// feeder's end closes it.
    credit: Arc<Credit>,
    /// The bytes handled and still counted in flight, as the window held the
    /// output then: no more than may be in flight at all.
    unreturned: usize,
    theme: TerminalTheme,
    packer: Arc<Packer>,
    /// Its own inbox, where the packer's replies come back. It keeps the
    /// inbox open: the feeder ends on `Free` or as the app closes, never on
    /// a closed inbox.
    inbox: Sender<Inbound>,
    /// The replies that wait ahead of its inbox, closed as it ends.
    ahead: Arc<Ahead>,
    /// Those taken last, handled one by one: kept empty for the next take.
    taken: Vec<Inbound>,
    out: Outs,
    clipboard: Arc<OrderedClipboard>,
    /// Where its views are shown.
    shown: Arc<Shown>,
    /// How far the copy being made is.
    copies: Copies,
    /// What that copy holds, and who waits for it: dropped unheard as the
    /// feeder ends.
    copying: BTreeMap<Turn, copying::Pending>,
    /// The input for the program handed to the terminal's machine now:
    /// what it says to write or keep.
    handed: Option<Input>,
    /// The input the machine said to keep, in order, until it says to
    /// write it.
    kept: VecDeque<Input>,
    /// Set once the app closes: read before each message, so the end
    /// overtakes a backlog.
    closing: Arc<AtomicBool>,
    /// Whether the budget holds a waiting request for this sender.
    pack_waiting: bool,
    /// Coalesced read needs and the one issued read attempt.
    reads: Reads,
    /// Frame consumer requests never reuse an ID, even across views.
    next_frame_request: Option<u64>,
    /// The thumb jumps that wait for the exact height.
    jumps: Jumps,
    /// What their current pass counts.
    counted: Option<jumping::Counted>,
    /// What is read so far for the pages of the views' searches.
    pages: BTreeMap<ViewId, Readings>,
    /// The readings of the links under the views' pointers that wait for a
    /// record, one a view at most.
    texts: BTreeMap<ViewId, hovering::Parked>,
    /// The readings for the views' selections that are not over, each by the
    /// part it is for.
    takings: BTreeMap<(ViewId, Part), TextRead>,
    /// The clicks that wait for their links.
    clicks: BTreeMap<ClickId, opening::Click>,
    /// No two clicks have one ID.
    next_click: u64,
    /// Whether the budget holds a waiting request for this sender's reads.
    read_waiting: bool,
    /// Pure spill-write, record and removal decisions for this generation.
    spilling: Spilling,
    /// The records those decisions are about.
    spill_records: Records,
    spill_timers: Timers<spills::Event>,
    /// The history's memory window: what of it stays in memory, is written
    /// to disk or goes.
    window: window::WindowDriver,
    /// Whether a write's answer is taken in the middle of an output
    /// ([`between`]).
    #[cfg(feature = "bench-window")]
    between: bool,
}

impl Feeder {
    /// A terminal of `grid`, its PTY `pty` at that size, and no view yet;
    /// its screen is built on the feeder's own thread ([`Feeder::build`]).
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
            shown,
            closing,
        } = common;
        Feeder {
            session,
            // `run` sets the opening's exact pair before any message; direct
            // feeder harnesses have no terminal open to collide with.
            sender: PackingSender {
                session,
                generation: 0,
            },
            screen: None,
            machine: Terminal::new(grid),
            timers: Timers::default(),
            views: Views::new(grid),
            view_timers: Timers::default(),
            pty,
            title: None,
            lost: false,
            credit,
            unreturned: 0,
            theme,
            packer,
            ahead: Ahead::new(inbox.clone()),
            taken: Vec::new(),
            inbox,
            out,
            clipboard,
            shown,
            copies: Copies::default(),
            copying: BTreeMap::new(),
            handed: None,
            kept: VecDeque::new(),
            closing,
            pack_waiting: false,
            reads: Reads::new(),
            next_frame_request: Some(0),
            jumps: Jumps::default(),
            counted: None,
            pages: BTreeMap::new(),
            texts: BTreeMap::new(),
            takings: BTreeMap::new(),
            clicks: BTreeMap::new(),
            next_click: 0,
            read_waiting: false,
            spilling: Spilling::new(),
            spill_records: Records::default(),
            spill_timers: Timers::default(),
            window: window::WindowDriver::new(),
            #[cfg(feature = "bench-window")]
            between: between::asked(),
        }
    }

    /// The screen `setup` makes built under this opening's exact sender
    /// pair, then until the machine frees it or the app closes: the timers
    /// due by now stepped, soonest first, then the next message handled —
    /// waiting for it, or for the next timer, when none waits.
    pub fn run(mut self, setup: Setup, inbound: Receiver<Inbound>, sender: PackingSender) {
        self.sender = sender;
        self.build(setup);
        // What the terminal's machine owes from its open.
        self.timers
            .owe(terminal::work(&self.machine), Instant::now());
        loop {
            if self.timers_due() == Flow::End {
                return;
            }
            if self.window_output_is_due() {
                let flow = self.guarded(|feeder| {
                    feeder.window_after_event();
                    Flow::On
                });
                if flow == Flow::End {
                    return;
                }
            }
            let next = [
                self.timers.next(),
                self.view_timers.next(),
                self.spill_timers.next(),
                self.window.timers.next(),
                self.window_output_deadline(),
            ]
            .into_iter()
            .flatten()
            .min();
            let message = match next {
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
            if self.receive(message) == Flow::End {
                return;
            }
        }
    }

    /// A budget wake for this opening, handed to it ahead of its inbox:
    /// whether it may still take one.
    pub(super) fn waker(&self) -> impl Fn(Kind) -> bool + Send + 'static {
        let ahead = Arc::clone(&self.ahead);
        move |kind| ahead.send(Inbound::Wake(kind))
    }

    /// One message received from the inbox: first every reply waiting ahead
    /// of it by now, each handled on its own, then the message itself, but
    /// for the nudge, which only woke the feeder. The app's closing, read
    /// before each, ends it with the rest dropped.
    fn receive(&mut self, message: Inbound) -> Flow {
        if self.closing.load(Ordering::Relaxed) {
            return Flow::End;
        }
        let nudge = matches!(message, Inbound::Ahead);
        if self.replies_ahead(nudge) == Flow::End {
            return Flow::End;
        }
        if nudge {
            return Flow::On;
        }
        if self.closing.load(Ordering::Relaxed) {
            return Flow::End;
        }
        let output = match &message {
            Inbound::Output(_, bytes) => Some(bytes.len()),
            _ => None,
        };
        let flow = self.guarded(|feeder| feeder.handle(message));
        if let Some(len) = output {
            self.unreturned += len;
            self.return_credit();
        }
        flow
    }

    /// What was handled of the output leaves its flight, unless the window
    /// holds the output back: then it stays counted, so whoever sends it
    /// waits once the flight is full, and leaves it at once when the window
    /// lets the output in — which needs no output to come.
    fn return_credit(&mut self) {
        if self.unreturned == 0 {
            return;
        }
        if self.window.holds_output() {
            #[cfg(feature = "bench-window")]
            self.window.output_kept();
            return;
        }
        let read = std::mem::take(&mut self.unreturned);
        #[cfg(feature = "bench-window")]
        self.window.output_returned(read);
        self.credit.read(read);
    }

    /// Takes the replies waiting ahead of the inbox now — once, not until
    /// none is left, so the message received has its turn — and handles
    /// each as a message of its own. `nudge`: the nudge for them was
    /// received.
    fn replies_ahead(&mut self, nudge: bool) -> Flow {
        let mut taken = std::mem::take(&mut self.taken);
        self.ahead.take(&mut taken, nudge);
        let mut flow = Flow::On;
        for reply in taken.drain(..) {
            if self.closing.load(Ordering::Relaxed) {
                flow = Flow::End;
                break;
            }
            flow = self.guarded(|feeder| feeder.handle(reply));
            if flow == Flow::End {
                break;
            }
        }
        // What is left after an end is dropped with the drain, its
        // reservations given back.
        self.taken = taken;
        flow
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

    /// Every timer due by now, of whichever machine, each stepped in its own
    /// guard.
    fn timers_due(&mut self) -> Flow {
        loop {
            let now = Instant::now();
            let step = match self.timers.due(now) {
                Some(event) => Step::Terminal(event),
                None => match self.view_timers.due(now) {
                    Some(event) => Step::Views(event),
                    None => match self.spill_timers.due(now) {
                        Some(event) => Step::Spilling(event),
                        None => match self.window.timers.due(now) {
                            Some(event) => Step::Overload(event),
                            None => return Flow::On,
                        },
                    },
                },
            };
            let flow = self.guarded(|feeder| {
                let flow = feeder.steps(step);
                if flow == Flow::On {
                    feeder.window_after_event();
                    feeder.drain_released();
                }
                flow
            });
            if flow == Flow::End {
                return Flow::End;
            }
        }
    }

    /// `work`, and the screen dropped if it panicked: its history is lost
    /// and it may be half changed. [`Out::Fell`] is said once, when the
    /// screen goes. Each machine was assigned before any effect of its ran,
    /// so it stays whole and goes on.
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

    /// [`Out::Fell`]: the screen is gone, which the views and the copies are
    /// told first, each in a guard of its own, so nothing of theirs waits for
    /// it any more. Nor does the output: there is no history to hold it for.
    ///
    /// Nor does the shared budget: the work that fell may have been the answer
    /// to a wake, which the budget sends once and keeps a share for until it is
    /// answered. So the requests that wait for a pack, a read and a write are
    /// withdrawn here, and a copy's as the copies are told. What was granted
    /// stays reserved until its job is done with.
    fn fell(&mut self) {
        self.step_overload(overload::Event::Hindered);
        self.guarded(|feeder| {
            // With no screen there is nothing to pack, which withdraws it.
            feeder.pack();
            feeder.withdraw_read_wait();
            feeder.window_wait_clear();
            Flow::On
        });
        self.guarded(|feeder| feeder.steps(Step::Views(views::Event::Fell)));
        self.guarded(|feeder| feeder.steps(Step::Copies(copies::Event::Fell)));
        self.say(Out::Fell);
    }

    /// A word the feeder must get past whatever the outlet does: one that
    /// panics loses only the word.
    fn say(&self, word: Out) {
        let (out, session) = (&self.out, self.session);
        let _ = panic::catch_unwind(AssertUnwindSafe(|| out(session, word)));
    }

    fn handle(&mut self, message: Inbound) -> Flow {
        let flow = self.dispatch(message);
        if flow == Flow::On {
            self.window_after_event();
            self.drain_released();
        }
        flow
    }

    fn dispatch(&mut self, message: Inbound) -> Flow {
        match message {
            Inbound::Output(turn, bytes) => {
                let flow = self.output(turn, &bytes);
                if flow == Flow::On {
                    self.spill_output();
                }
                flow
            }
            Inbound::Event(event) => self.steps(Step::Terminal(event)),
            Inbound::View(event) => self.steps(Step::Views(event)),
            Inbound::Input(input) => self.input(input),
            Inbound::Packed(reply) => {
                let PackedReply {
                    packed,
                    reservation,
                } = reply;
                // After a fall there is no history to keep it; the reservation
                // is released after the install or drop either way.
                let kept = match &mut self.screen {
                    Some(screen) => screen.install_packed(packed),
                    None => None,
                };
                drop(reservation);
                if let Some(last) = kept {
                    self.window_packed(last);
                }
                self.window_delay_changed();
                Flow::On
            }
            Inbound::Wake(kind) => self.wake(kind),
            // Only received, never handled: `receive` takes the replies.
            Inbound::Ahead => Flow::On,
            Inbound::Ready => {
                let flow = self.run_steps(VecDeque::from([Step::Pack, Step::Reads]));
                if flow == Flow::On {
                    self.spill_ready();
                }
                flow
            }
            Inbound::Read(event) => self.read_event(event),
            Inbound::ReadStarted(attempt) => self.read_started(attempt),
            Inbound::ReadFinished(result) => self.read_finished(result),
            Inbound::Jumps(event) => self.steps(Step::Jumps(event)),
            Inbound::SpillWritten(result) => self.spill_written(result),
            Inbound::SpillRemoved(result) => self.spill_removed(result),
            Inbound::RoomFreed => self.spill_room_freed(),
            Inbound::HistoryLimit(rows) => {
                let Some(screen) = &mut self.screen else {
                    return Flow::On;
                };
                screen.set_history_limit(rows);
                let flow = self.steps(Step::Terminal(Event::Limited));
                self.window_facts_changed();
                flow
            }
            Inbound::WindowContinue => {
                self.window.continuation_started();
                self.window_turn()
            }
            Inbound::Copy(turn, reads, answer) => self.ask_copy(turn, reads, answer),
            Inbound::CopyRead(turn, outcome) => self.copy_read(turn, outcome),
            Inbound::Clear(answer) => self.clear(answer),
            Inbound::RetryRemovals(answer) => {
                if self.screen.is_none() {
                    answer.tell(Retried::Closed);
                    return Flow::On;
                }
                self.spill_resumed(spills::Event::Cleaned);
                answer.tell(Retried::Asked);
                Flow::On
            }
            Inbound::Select {
                view,
                select: Select::All,
            } => {
                let Some(screen) = &self.screen else {
                    return Flow::On;
                };
                let screen = screen.view();
                let SeekResult::Reached { position: last, .. } = screen.step(SeekFrom::Last, 0)
                else {
                    return Flow::On;
                };
                let all = views::Event::SelectAll {
                    view,
                    first: screen.first(),
                    last: last.line,
                };
                self.steps(Step::Views(all))
            }
            Inbound::Link {
                view,
                point,
                answer,
            } => self.open(view, point, answer),
            Inbound::Search { view, search } => {
                self.steps(Step::Views(views::Event::Search { view, search }))
            }
            Inbound::Stop => Flow::End,
        }
    }

    /// What `view` shows with `drawn` on screen, while the screen and the view
    /// are still as it was drawn of them.
    fn seen(&mut self, view: ViewId, drawn: &Drawn) -> Option<views::Seen> {
        let screen = self.screen.as_ref()?;
        let drawn = DrawnThumb::of(drawn)?;
        self.views.observe(seating::facts(screen));
        self.views.seen(view, drawn, screen.view().first())
    }

    /// Whether the program hears the mouse; none for a fallen screen.
    fn tracking(&self) -> Option<bool> {
        let mouse = self.screen.as_ref()?.modes().mouse;
        Some(mouse.reported() != MouseTracking::Off)
    }

    /// The frame on screen in `view`: what the person points at.
    fn on_screen(&self, view: ViewId) -> Option<Drawn> {
        self.shown.drawn(self.session, view)
    }

    /// The frame last shown in `view`, as it stands now, before it is drawn:
    /// what is read again because of it, with no other read to come after.
    fn just_shown(&self, view: ViewId) -> Option<Drawn> {
        self.views.latest(view, crate::infrastructure::now())
    }

    /// Whether `drawn` still tells where `view`'s text is ([`Views::fits`]),
    /// on a screen that has not fallen.
    fn tells(&mut self, view: ViewId, drawn: &Drawn) -> bool {
        let Some(screen) = &self.screen else {
            return false;
        };
        self.views.observe(seating::facts(screen));
        self.views.fits(view, &drawn.source)
    }

    /// `input` where the keys' route says: what goes to the program handed
    /// to the terminal's machine, which says whether it is written now or
    /// kept; what a view hears to the views — the pointer with what lies
    /// under it; a paste of the pasteboard read from it. What the person
    /// wrote through a view the views say writes nothing is dropped
    /// ([`views::writes`]).
    fn input(&mut self, input: Input) -> Flow {
        let at = crate::infrastructure::now();
        match keys::route(input) {
            Route::Program(input) if !views::writes(&self.views, input.view()) => Flow::On,
            Route::Pasteboard { view } if !views::writes(&self.views, view) => Flow::On,
            Route::Program(input) => {
                let writer = input.writer();
                self.handed = Some(input);
                let flow = self.steps(Step::Terminal(Event::Input(writer)));
                self.handed = None;
                flow
            }
            Route::Page { view, toward } => {
                self.steps(Step::Views(views::Event::Page { view, toward, at }))
            }
            Route::Compose { view, text } => {
                self.steps(Step::Views(views::Event::Preedit { view, text }))
            }
            Route::Focus { view, on } => self.steps(Step::Views(views::Event::Focus { view, on })),
            Route::Pasteboard { .. } => {
                let (port, inbox) = (Arc::clone(&self.clipboard), self.inbox.clone());
                self.clipboard.text(Box::new(move |text| {
                    paste(port, inbox, PasteboardRead::Text(text));
                }));
                Flow::On
            }
            Route::Pointer { view, pointer } => {
                let mut queue = VecDeque::new();
                if pointer.free() {
                    self.hover(view, pointer, hovering::Asked::Moved, &mut queue);
                } else {
                    self.touch(view, pointer, Self::on_screen, &mut queue);
                }
                self.run_steps(queue)
            }
        }
    }

    /// `input` written by the screen's modes as they are now, and what it
    /// entered handed out; the views told input went to the program,
    /// and by whom — only when bytes went. A fallen screen has no modes to
    /// write it by.
    fn write(&mut self, input: &Input, queue: &mut VecDeque<Step>) {
        let Some(screen) = &self.screen else {
            return;
        };
        let writes = keys::writes(input, screen.modes());
        if writes.is_empty() {
            return;
        }
        let entry = keys::entry(input, &writes);
        for bytes in writes {
            self.pty.write(bytes);
        }
        queue.push_back(Step::Views(views::Event::Wrote(input.writer())));
        if let Some(entry) = entry {
            (self.out)(self.session, Out::Entered(entry));
        }
    }

    /// The program's bytes, read piece by piece: the emulator stops right
    /// after a sequence that opens or closes a synchronized update. After
    /// each piece its answers go to the PTY at once — an open update holds
    /// only the Frames — and what the program reported is handed out, or
    /// put on the clipboard at the bytes' `turn`, as the domain's reports
    /// say (a title only when it changed); then the piece goes to the machine
    /// with its length and the emulator's two facts as they are. A fallen
    /// screen drops the bytes, so the program never waits on it.
    fn output(&mut self, turn: Turn, bytes: &[u8]) -> Flow {
        let mut rest = bytes;
        #[cfg(feature = "bench-window")]
        let mut between = between::Between::new();
        while !rest.is_empty() {
            #[cfg(feature = "bench-window")]
            let stop = self.process_between(rest, &mut between);
            let Some(screen) = &mut self.screen else {
                break;
            };
            #[cfg(not(feature = "bench-window"))]
            let stop = screen.process(rest);
            self.views.observe(seating::facts(screen));
            let read = stop.unwrap_or(rest.len());
            rest = &rest[read..];
            let answers = screen.take_responses();
            if !answers.is_empty() {
                self.pty.write(answers);
            }
            for report in reports::told(&mut self.title, screen.take_facts()) {
                match report {
                    Report::Out(fact) => (self.out)(self.session, Out::Fact(fact)),
                    Report::Clipboard(text) => {
                        self.clipboard.write(turn, text);
                    }
                }
            }
            let fed = Event::Fed {
                read,
                stopped: stop.is_some(),
                held: screen.modes().synchronized_output,
            };
            if self.steps(Step::Terminal(fed)) == Flow::End {
                return Flow::End;
            }
            #[cfg(feature = "bench-window")]
            if self.run_steps(std::mem::take(&mut between.owed)) == Flow::End {
                return Flow::End;
            }
        }
        Flow::On
    }

    /// `first` stepped, then every step its effects queue for the other
    /// machine, in order, until none is left or the feeder ends.
    fn steps(&mut self, first: Step) -> Flow {
        self.run_steps(VecDeque::from([first]))
    }

    fn run_steps(&mut self, mut queue: VecDeque<Step>) -> Flow {
        if queue.is_empty() {
            return Flow::On;
        }
        // A read may replace the installed record. Finish every delivery
        // and its queued work first, including any terminal close.
        let mut reads_due = false;
        loop {
            while let Some(step) = queue.pop_front() {
                match step {
                    Step::Terminal(event) => self.step(event, &mut queue),
                    Step::Views(event) => self.step_views(event, &mut queue),
                    Step::Jumps(event) => self.step_jumps(event, &mut queue),
                    Step::Copies(event) => self.step_copies(event, &mut queue),
                    Step::Spilling(event) => {
                        self.spill_event(event);
                    }
                    Step::Overload(event) => self.step_overload(event),
                    Step::Pack => self.pack(),
                    Step::Under { view, pointer } => {
                        self.hover(view, pointer, hovering::Asked::Still, &mut queue);
                    }
                    Step::Hit { view, pointer } => {
                        self.touch(view, pointer, Self::just_shown, &mut queue);
                    }
                    Step::Take { view, ask } => self.take(view, ask, &mut queue),
                    Step::GoOpen { view, click } => self.go_open(view, click, &mut queue),
                    Step::Reads => reads_due = true,
                    Step::Gone => {
                        self.shown.forget(self.session);
                        self.screen = None;
                        self.say(Out::Freed);
                        return Flow::End;
                    }
                }
            }
            if !reads_due {
                break;
            }
            reads_due = false;
            self.drive_reads(&mut queue);
        }
        self.drain_released();
        Flow::On
    }

    /// `event` told to the terminal's machine: its state taken, the timers
    /// it owes now armed, and what it asks carried out in order. The timers
    /// are owed before the effects run, so an effect that panics leaves
    /// none of them unarmed.
    fn step(&mut self, event: Event, queue: &mut VecDeque<Step>) {
        let Next { state, effects } = terminal::update(&self.machine, event);
        let held = self.machine.holds();
        if let Some(state) = state {
            self.machine = state;
        }
        if self.machine.holds() != held {
            queue.push_back(Step::Views(views::Event::Held(!held)));
        }
        self.timers
            .owe(terminal::work(&self.machine), Instant::now());
        for effect in effects {
            self.carry_out(effect, queue);
        }
    }

    /// What the terminal's machine asks. One that needs the screen does
    /// nothing once it has fallen.
    fn carry_out(&mut self, effect: Effect, queue: &mut VecDeque<Step>) {
        match effect {
            Effect::Show => self.show(queue),
            Effect::EndUpdate => {
                if let Some(screen) = &mut self.screen {
                    screen.end_synchronized_update();
                }
            }
            Effect::Resize(grid) => {
                if let Some(screen) = &mut self.screen {
                    screen.resize(grid.cols.into(), grid.rows.into());
                    // Lines read for a page may have other numbers now.
                    self.pages.values_mut().for_each(Readings::clear);
                    self.views.observe(seating::facts(screen));
                    queue.push_back(Step::Reads);
                }
                self.window_facts_changed();
            }
            Effect::PtySize(grid) => self.pty.resize(grid),
            // Its views are let go first, while their routes still name it.
            Effect::Free => queue.extend([Step::Views(views::Event::Free), Step::Gone]),
            Effect::Copy => queue.push_back(Step::Copies(copies::Event::Shown)),
            Effect::Spoke => (self.out)(self.session, Out::Launched),
            Effect::Write => {
                if let Some(input) = self.handed.take() {
                    self.write(&input, queue);
                }
            }
            Effect::Hold => self.kept.extend(self.handed.take()),
            Effect::WriteHeld => {
                for input in std::mem::take(&mut self.kept) {
                    self.write(&input, queue);
                }
            }
        }
    }

    /// The frame of output closed, the page told whether the history lost
    /// lines when that changed, the views told which buffer the screen
    /// shows and what its history holds, and whether the program asks the
    /// cursor to blink, then that the screen changed now; a count that waited
    /// for the close begun, and the history packed once they drew.
    fn show(&mut self, queue: &mut VecDeque<Step>) {
        let Some(screen) = &mut self.screen else {
            return;
        };
        screen.close_frame();
        let lost = screen.history_lost();
        if lost != self.lost {
            self.lost = lost;
            (self.out)(self.session, Out::HistoryLost { lost });
        }
        self.views.observe(seating::facts(screen));
        let at = crate::infrastructure::now();
        let buffer = views::Event::Buffer {
            alt: screen.modes().alt_screen,
            history: History::of(screen),
            shifts: screen.take_shifts(),
            at,
        };
        let blinks = views::Event::Blinks(screen.view().cursor().blink);
        let changed = views::Event::Changed { at };
        queue.extend([
            Step::Views(buffer),
            Step::Views(blinks),
            Step::Views(changed),
            Step::Jumps(jumps::Event::Closed),
            Step::Pack,
            Step::Reads,
        ]);
    }

    /// Handles one budget wake for `kind`. A late wake for a request that
    /// was already answered is ignored so it cannot reserve a second job.
    /// A packing wake retries with the candidate VT offers now; a read wake
    /// retries the current read need; a write wake has the window policy
    /// decide anew on the write that was waiting for admission; a copy's wake
    /// sends the part that waits.
    fn wake(&mut self, kind: Kind) -> Flow {
        match kind {
            Kind::Packing => {
                if !self.packer.is_waiting(self.sender, kind) {
                    return Flow::On;
                }
                self.pack_waiting = true;
                self.steps(Step::Pack)
            }
            Kind::Read => self.steps(Step::Reads),
            // The request the budget woke decides at once, among the replies
            // ahead: until it answers, its share of the budget is kept for
            // it, and behind a large one, which passes only alone, everyone
            // waits. So it does not wait behind this terminal's output.
            Kind::Write if self.window_write_wake() => self.window_turn(),
            Kind::Write => Flow::On,
            Kind::Copy => self.steps(Step::Copies(copies::Event::Room)),
        }
    }

    /// Every block of the history the emulator has to pack, each admitted
    /// through the shared budget before it is taken. A refusal leaves the
    /// candidate with VT and stops issuing until a Wake; a NoJob after a
    /// wake or an outstanding request withdraws it so the next head can run.
    /// Each issued reservation travels with its reply until install or drop.
    fn pack(&mut self) {
        let Self {
            screen,
            packer,
            ahead,
            sender,
            pack_waiting,
            ..
        } = self;
        let sender = *sender;
        let packer = &**packer;
        loop {
            let outcome = match screen.as_mut() {
                Some(screen) => screen.take_pack_job_with(|estimate| {
                    packer.reserve(sender, Kind::Packing, estimate, WaitPriority::Background)
                }),
                None => PackOutcome::NoJob,
            };
            match outcome {
                PackOutcome::NoJob => {
                    if *pack_waiting {
                        packer.withdraw(sender, Kind::Packing);
                        *pack_waiting = false;
                    }
                    return;
                }
                PackOutcome::Waiting => {
                    *pack_waiting = true;
                    return;
                }
                PackOutcome::Issued { job, token } => {
                    *pack_waiting = false;
                    let reply = Arc::clone(ahead);
                    let sent = packer.pack_reserved(job, token, move |packed, reservation| {
                        let _ = reply.send(Inbound::Packed(PackedReply {
                            packed,
                            reservation,
                        }));
                    });
                    if !sent {
                        return;
                    }
                }
            }
        }
    }

    /// `event` told to the views' machine, as [`Feeder::step`] tells the
    /// terminal's. What it changed of the views' waits for the exact height
    /// goes to the queue of jumps, as the next steps.
    fn step_views(&mut self, event: views::Event, queue: &mut VecDeque<Step>) {
        let Next { state, effects } = views::update(&self.views, event);
        if let Some(state) = state {
            let before = std::mem::replace(&mut self.views, state);
            let told = views::jump::told(&before, &self.views);
            queue.extend(told.into_iter().map(Step::Jumps));
        }
        self.view_timers
            .owe(views::work(&self.views), Instant::now());
        for effect in effects {
            self.carry_out_views(effect, queue);
        }
    }

    /// What the views' machine asks.
    fn carry_out_views(&mut self, effect: views::Effect, queue: &mut VecDeque<Step>) {
        match effect {
            views::Effect::Size(grid) => queue.push_back(Step::Terminal(Event::Resized(grid))),
            views::Effect::Draw(draw) => self.draw(&draw, queue),
            views::Effect::Refresh(draw) => {
                if let Err(views::seating::Miss::Corner(_)) = self.refresh(&draw, queue) {
                    let view = draw.view;
                    queue.push_front(Step::Views(views::Event::Unrefreshed { view }));
                }
            }
            views::Effect::Anchor { view, attempt } => {
                if let Some(screen) = &self.screen {
                    self.views.observe(seating::facts(screen));
                    let tail = views::relative::Tail::at(&screen.view(), screen.wipes());
                    self.views.anchored(view, attempt, tail);
                }
            }
            views::Effect::Resume(draw) => self.hold_frame(&draw, queue),
            views::Effect::ContinueRead {
                view,
                attempt,
                need,
                progress,
            } => self.request_frame_read(view, attempt, need, Some(progress), None, queue),
            views::Effect::RequestRead { view, request, need } => {
                self.submit_frame_read(view, request, need, queue);
            }
            views::Effect::CancelRead { view, request } => {
                self.queue_read(
                    reads::Event::Cancel {
                        source: reads::Source::Frame(view),
                        request,
                    },
                    queue,
                );
            }
            views::Effect::LookAhead {
                view,
                attempt,
                toward,
            } => self.look_ahead(view, attempt, toward, queue),
            views::Effect::ReadAhead {
                view,
                request,
                record,
            } => self.read_ahead(view, request, record, queue),
            views::Effect::CancelAhead { view, request } => {
                self.queue_read(
                    reads::Event::Cancel {
                        source: reads::Source::Ahead(view),
                        request,
                    },
                    queue,
                );
            }
            views::Effect::ReadCount {
                view,
                request,
                need,
            } => self.queue_read(
                reading::needed(
                    reads::Source::Count(view),
                    request,
                    need,
                    reads::Priority::Background,
                ),
                queue,
            ),
            views::Effect::CancelCount { view, request } => {
                self.queue_read(
                    reads::Event::Cancel {
                        source: reads::Source::Count(view),
                        request,
                    },
                    queue,
                );
            }
            views::Effect::ReadPage {
                view,
                request,
                need,
                priority,
            } => self.queue_read(
                reading::needed(reads::Source::Page(view), request, need, priority),
                queue,
            ),
            views::Effect::CancelPage { view, request } => {
                self.queue_read(
                    reads::Event::Cancel {
                        source: reads::Source::Page(view),
                        request,
                    },
                    queue,
                );
            }
            views::Effect::Turn {
                view,
                event,
                lines,
                by,
                at,
            } => {
                let Some(screen) = &mut self.screen else {
                    return;
                };
                match screen.wheel(&event, lines) {
                    Wheel::Send(bytes) => self.pty.write(bytes),
                    Wheel::ScrollView => {
                        queue.push_back(Step::Views(views::Event::Scrolled { view, by, at }));
                    }
                    Wheel::Nothing => {}
                }
            }
            views::Effect::Late { view, late } => {
                self.tell_frame(view, late, Out::Late { view, late });
            }
            views::Effect::Unreadable { view, unreadable } => {
                self.tell_frame(view, unreadable, Out::Unreadable { view, unreadable });
            }
            views::Effect::Unreached { view } => self.tell(view, Out::Unreached { view }),
            views::Effect::Release(view) => self.shown.release(self.session, view),
            views::Effect::Gone(view) => {
                self.pages.remove(&view);
                if let Some(screen) = &mut self.screen {
                    screen.forget_view(view.0);
                }
            }
            views::Effect::Focused(focused) => {
                let Some(screen) = &mut self.screen else {
                    return;
                };
                screen.set_focused(focused);
                let answers = screen.take_responses();
                if !answers.is_empty() {
                    self.pty.write(answers);
                }
            }
            views::Effect::Caret { view, caret } => self.tell(view, Out::Caret { view, caret }),
            views::Effect::Report { event, press } => {
                let Some(screen) = &mut self.screen else {
                    return;
                };
                if let Some(bytes) = screen.report_mouse(&event) {
                    self.pty.write(bytes);
                    let heard = press.map(|(view, button)| views::Event::Heard { view, button });
                    queue.extend(heard.map(Step::Views));
                }
            }
            views::Effect::Cursor(cell) => {
                let Some(screen) = &self.screen else {
                    return;
                };
                if let Some(bytes) = screen.move_to_cell(cell.col, cell.row) {
                    self.pty.write(bytes);
                    queue.push_back(Step::Views(views::Event::Wrote(Writer::Person)));
                }
            }
            views::Effect::Hit { view, pointer } => {
                queue.push_back(Step::Hit { view, pointer });
            }
            views::Effect::Under { view, pointer } => {
                queue.push_back(Step::Under { view, pointer });
            }
            views::Effect::ReadText {
                view,
                request,
                reserve,
                priority,
            } => self.queue_read(
                reads::Event::Need {
                    source: reads::Source::Text(view),
                    request,
                    reserve,
                    kind: reads::ReadKind::Full,
                    priority,
                },
                queue,
            ),
            views::Effect::DropText { view, request } => self.drop_text(view, request, queue),
            views::Effect::Take { view, ask } => queue.push_back(Step::Take { view, ask }),
            views::Effect::GoOpen { view, click } => {
                queue.push_back(Step::GoOpen { view, click });
            }
            views::Effect::Opened { click, link } => self.opened(click, link),
            views::Effect::GoOn {
                view,
                request,
                pointer,
            } => self.go_on(view, request, pointer, queue),
            views::Effect::Selected { view, has } => self.tell(view, Out::Selected { view, has }),
            views::Effect::SelectionRead { view, ended } => {
                queue.push_back(Step::Copies(copies::Event::Selected {
                    view,
                    stands: ended != Ended::Dropped,
                }));
            }
            views::Effect::Offer {
                view,
                search,
                selection,
            } => {
                let search = match &mut self.screen {
                    Some(screen) => search::offer(search, screen, selection),
                    None => search,
                };
                queue.push_back(Step::Views(views::Event::Offered { view, search }));
            }
            views::Effect::Hovered { view, hover } => self.tell(view, Out::Hovered { view, hover }),
            views::Effect::Scan { view, chunk } => {
                let Some(screen) = &mut self.screen else {
                    return;
                };
                let scanned = views::Event::Scanned {
                    view,
                    attempt: chunk.attempt,
                    scanned: chunk.read(screen),
                };
                // Behind what waits: output and input are read between two
                // chunks.
                let _ = self.inbox.send(Inbound::View(scanned));
            }
            views::Effect::Page {
                view,
                page,
                refused,
                ready,
            } => {
                let Some(screen) = &mut self.screen else {
                    return;
                };
                let readings = self.pages.entry(view).or_default();
                let event = match readings.read(&page, refused, ready, screen) {
                    Ok(scanned) => views::Event::Paged {
                        view,
                        page,
                        scanned,
                    },
                    Err(stop) => {
                        if stop == PageStop::More {
                            // Behind what waits, as a chunk is.
                            let on = views::Event::PageOn {
                                view,
                                page: page.clone(),
                            };
                            let _ = self.inbox.send(Inbound::View(on));
                        }
                        views::Event::PageStopped { view, page, stop }
                    }
                };
                // Before the screen's change that asked it draws.
                queue.push_front(Step::Views(event));
            }
            views::Effect::KeepPages { view, left } => {
                if let Some(readings) = self.pages.get_mut(&view) {
                    readings.keep(&left);
                }
            }
            views::Effect::Found { view, findings } => {
                self.tell(view, Out::Found { view, findings })
            }
        }
    }

    /// `out`, a fact of `view`'s, handed out while `view` shows this
    /// terminal: none once the page let it go, or a layout moved it.
    fn tell(&self, view: ViewId, out: Out) {
        let (outs, session) = (&self.out, self.session);
        self.shown.tell(session, view, || outs(session, out));
    }

    /// `out`, whether the frame of `view` is late or cannot be read, handed
    /// out as [`Feeder::tell`] does while it is `on`. That it is over is handed
    /// out whatever `view` shows by now: the page may hear that it is on only
    /// once it shows again a view it had hidden, and nothing else would end it
    /// there.
    fn tell_frame(&self, view: ViewId, on: bool, out: Out) {
        if on {
            self.tell(view, out);
        } else {
            (self.out)(self.session, out);
        }
    }

    /// `draw`'s view seated against the history and its Frame painted, the
    /// rows it shows kept unpacked as its own window — all on the screen as
    /// a view of its width reads it — then shown and the view told where it
    /// stands, before anything else queued, so no later draw of the view
    /// starts from where it stood before. A fallen screen draws nothing,
    /// and neither does a frame that did not come out whole: the last one
    /// stays, without another search's tints, and the view is told so at
    /// once.
    fn draw(&mut self, draw: &Draw, queue: &mut VecDeque<Step>) {
        let Some((seated, made)) = self.whole_frame(draw, queue) else {
            self.step_views(views::Event::Undrawn { view: draw.view }, queue);
            if self.views.shows_other_tints(draw.view) {
                // A miss is not told: the whole frame was just tried.
                let _ = self.refresh(draw, queue);
            }
            return;
        };
        let position = seated.position.told(|top| made.prepared.start_of(top));
        let (caret, thumb) = self.put(draw, made);
        queue.push_front(Step::Views(views::Event::Seated {
            view: draw.view,
            attempt: seated.attempt,
            position,
            used: draw.by,
            caret,
            thumb,
        }));
    }

    /// The frame on screen in `draw`'s view shown again with what `draw`
    /// lays over it, and the view told; or what it misses, with nothing shown
    /// or asked for. Its rows are those of the frame shown last, so it never
    /// brings back one from before.
    fn refresh(
        &mut self,
        draw: &Draw,
        queue: &mut VecDeque<Step>,
    ) -> Result<(), views::seating::Miss> {
        let made = self.refreshed_frame(draw)?;
        let (caret, thumb) = self.put(draw, made);
        queue.push_front(Step::Views(views::Event::Refreshed {
            view: draw.view,
            caret,
            thumb,
        }));
        Ok(())
    }

    /// `made`, tinted, shown in `draw`'s view and kept by the views as what
    /// it shows; where its text input and its thumb stand.
    fn put(&mut self, draw: &Draw, made: seating::Made) -> (Option<Caret>, Option<Thumb>) {
        let found = draw.found.as_deref();
        let tints = found.map_or_else(Vec::new, |found| found.tinted(&made.hits));
        let built = made.prepared.finish(&tints, &self.theme);
        let thumb = built.frame.bar.thumb;
        // Nothing was observed since the rows were read.
        let source = FrameSource {
            session: self.session,
            revision: self.views.revision(),
            buffer: self.views.buffer(),
            cols: draw.cols,
            rows: draw.rows,
            metrics: draw.metrics,
        };
        let frame = Arc::new(built.frame);
        if self.shown.show(draw.view, Arc::clone(&frame), source) {
            let needle = draw.needle().cloned();
            let published = Published::new(frame, source, made.origin, needle, made.tints);
            self.views.publish(draw.view, published);
        }
        (built.caret, thumb)
    }
}

/// A paste of the pasteboard carried on by what `read` found, as the
/// domain says: the next read through `clipboard`, or the person's paste
/// sent to the terminal's `inbox` — after whatever came there meanwhile.
fn paste(clipboard: Arc<OrderedClipboard>, inbox: Sender<Inbound>, read: PasteboardRead) {
    match clipboard::pasteboard(read) {
        PasteboardNext::Paste(input) => {
            let _ = inbox.send(Inbound::Input(input));
        }
        PasteboardNext::ReadImageFile => {
            let port = Arc::clone(&clipboard);
            port.image_file(Box::new(move |path| {
                paste(clipboard, inbox, PasteboardRead::ImageFile(path));
            }));
        }
        PasteboardNext::Nothing => {}
    }
}

impl Drop for Feeder {
    /// However the feeder ends — freed, the app closing, a panic — nothing
    /// reads its terminal's output any more: an output waiting returns, and
    /// after its last Reserve this opening's waiting packing request is gone
    /// and its session is closed on the packer worker.
    fn drop(&mut self) {
        self.ahead.close();
        self.packer.gone(self.sender);
        self.credit.close();
        #[cfg(feature = "bench-window")]
        self.tell_cycle("end");
    }
}

#[cfg(test)]
mod tests;
