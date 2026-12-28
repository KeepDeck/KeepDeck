//! The sessions machine's rules: every session of this launch is a row, and
//! stopping one is the stop rule — TERM, then after the grace a request
//! to KILL, then at most [`KILL_BOUND`] from that request for the exit to be
//! seen; past it, or when the KILL could not be sent, the stop is
//! «unconfirmed». An ended row stays until the app exits: «over» never comes
//! back, and ids are never reused, so a stop by id cannot touch a new session
//! of the same pane.
//!
//! Pure `update` and `work` on `keepdeck-fsm`; the handler that signals the
//! processes and the table that owns their handles carry it out. The row's
//! `tag` is whatever the app needs to say whose session it is — this feature
//! never reads it.

use super::mode::{Refused, SessionMode, Writer};
use keepdeck_fsm::{stay, to, Next, Owed};
use std::collections::BTreeMap;
use std::time::Duration;

/// How long a child of the app gets between being asked to stop and being
/// made to: the grace the app starts the machine with.
///
/// It has to cover the CLI's own shutdown, not just the shell's: an agent
/// flushes its transcript and releases the lock it holds on its session file
/// on the way out, and one killed before it can is exactly the state that
/// refuses to resume afterwards.
pub const STOP_GRACE: Duration = Duration::from_secs(3);

/// How long after the KILL request the exit must be seen.
pub const KILL_BOUND: Duration = Duration::from_secs(2);

/// A session's id: never reused within a launch, meaningless in the next.
pub type Id = u64;

/// How a session ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Over {
    /// It exited — on its own, or asked by TERM.
    Exited,
    /// It exited after the KILL.
    Forced,
    /// Its exit was not seen in time, or the KILL could not be sent. The row
    /// keeps no input and no report authority; a late exit is noted on it.
    Unconfirmed { exited_late: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Live,
    /// TERM is sent; the grace runs.
    Stopping,
    /// KILL is asked for; the bound runs from the request.
    Killing,
    Over(Over),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row<T> {
    pub tag: T,
    pub phase: Phase,
    /// The secret its process tree was given: whoever names it from this
    /// terminal speaks for its pane ([`judge_caller`]). None for a session
    /// that is no pane's, and for one that is not live.
    pub secret: Option<Secret>,
    /// Chosen at its start, for its life.
    pub mode: SessionMode,
    /// Its process was the client of a shared server that went on without it.
    pub served_on: bool,
}

/// A secret a session was started with. Its Debug prints nothing of it, so a
/// row's Debug cannot carry one into a log.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Secret(value.into())
    }

    /// The value itself, for the one door that has to find it in text to
    /// hide it there.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(…)")
    }
}

impl<T> Row<T> {
    /// The row moved on to `phase` — never back to live, so its secret,
    /// which counts only while it is live, is let go.
    fn moved_on(&mut self, phase: Phase) {
        self.phase = phase;
        self.secret = None;
    }

    pub fn over(&self) -> bool {
        matches!(self.phase, Phase::Over(_))
    }

    /// Releasing the launch slot requires an actual exit, even if the
    /// stop already answered Unconfirmed.
    pub fn exit_confirmed(&self) -> bool {
        matches!(self.phase, Phase::Over(Over::Exited | Over::Forced | Over::Unconfirmed { exited_late: true }))
    }

    /// Nothing of it is still to be written: its process was seen to end, and
    /// no server goes on that may write for it. Not so of an exit that came
    /// late, for whoever waited has gone on by then.
    pub fn has_written_all(&self) -> bool {
        matches!(self.phase, Phase::Over(Over::Exited | Over::Forced)) && !self.served_on
    }

    /// Input and reports are taken only from a live session.
    pub fn live(&self) -> bool {
        self.phase == Phase::Live
    }

    /// Whether `writer` may write to this session or resize it: only while it
    /// is live, and only its one writer — the page's doors for a Bytes
    /// session, the terminal engine's ordered write for a Pane one. A second
    /// writer would interleave a Pane session's answers to its program with
    /// input written around them.
    pub fn accepts(&self, writer: Writer) -> Result<(), Refused> {
        let one = match self.mode {
            SessionMode::Pane => Writer::Core,
            SessionMode::Bytes => Writer::Page,
        };
        if !self.live() {
            Err(Refused::NotLive)
        } else if writer != one {
            Err(Refused::NotItsWriter)
        } else {
            Ok(())
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sessions<T> {
    pub rows: BTreeMap<Id, Row<T>>,
    /// How long a session asked to stop is given before it is made to.
    grace: Duration,
}

impl<T> Sessions<T> {
    /// None yet; one asked to stop is given `grace` ([`STOP_GRACE`] in the
    /// app).
    pub fn new(grace: Duration) -> Self {
        Sessions {
            rows: BTreeMap::new(),
            grace,
        }
    }

    /// Tag of a registered session that can still receive calls.
    pub fn live_tag(&self, id: Id) -> Option<&T> {
        self.rows.get(&id).filter(|row| row.live()).map(|row| &row.tag)
    }

    /// Whether `writer` may drive session `id` ([`Row::accepts`]); one never
    /// registered is not live.
    pub fn accepts(&self, id: Id, writer: Writer) -> Result<(), Refused> {
        self.rows
            .get(&id)
            .map_or(Err(Refused::NotLive), |row| row.accepts(writer))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event<T> {
    /// The table holds the handle of a new session.
    Registered {
        id: Id,
        tag: T,
        secret: Option<Secret>,
        mode: SessionMode,
    },
    /// Its process exited, and whether the shared server it was a client of
    /// goes on.
    Exited {
        id: Id,
        served_on: bool,
    },
    /// The PTY reader disappeared without a confirmed child status.
    ReaderLost { id: Id },
    /// Stop this exact session. Asking again is safe.
    Stop {
        id: Id,
    },
    /// Nobody hears its output any more: the page's channel is gone, or its
    /// delivery fell. What that means is its mode's.
    Unheard {
        id: Id,
    },
    /// The page that started the sessions is gone — loaded again, or its
    /// web content died — and the page that comes next starts its own: every
    /// live session is stopped, of either mode.
    PageGone,
    /// The handler's word on the KILL it was asked to send.
    Killed {
        id: Id,
        sent: bool,
    },
    Grace {
        id: Id,
    },
    Bound {
        id: Id,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    Term { id: Id },
    Kill { id: Id },
}

/// Row `id` moved on to `phase`.
fn with<T: Clone>(sessions: &Sessions<T>, id: Id, phase: Phase) -> Next<Sessions<T>, Effect> {
    let mut next = sessions.clone();
    if let Some(row) = next.rows.get_mut(&id) {
        row.moved_on(phase);
    }
    to(next)
}

/// The process of row `id` was seen to end.
fn exited<T: Clone>(sessions: &Sessions<T>, id: Id, over: Over, served_on: bool) -> Next<Sessions<T>, Effect> {
    let mut next = sessions.clone();
    if let Some(row) = next.rows.get_mut(&id) {
        row.moved_on(Phase::Over(over));
        row.served_on = served_on;
    }
    to(next)
}

pub fn update<T: Clone>(sessions: &Sessions<T>, event: Event<T>) -> Next<Sessions<T>, Effect> {
    match event {
        Event::Registered {
            id,
            tag,
            secret,
            mode,
        } => {
            if sessions.rows.contains_key(&id) {
                return stay();
            }
            let mut next = sessions.clone();
            next.rows.insert(
                id,
                Row {
                    tag,
                    phase: Phase::Live,
                    secret,
                    mode,
                    served_on: false,
                },
            );
            to(next)
        }
        Event::PageGone => {
            let mut next = sessions.clone();
            let mut terms = Vec::new();
            for (&id, row) in next.rows.iter_mut().filter(|(_, row)| row.live()) {
                row.moved_on(Phase::Stopping);
                terms.push(Effect::Term { id });
            }
            if terms.is_empty() {
                return stay();
            }
            terms.into_iter().fold(to(next), Next::run)
        }
        event => {
            let id = match &event {
                Event::Exited { id, .. }
                | Event::ReaderLost { id }
                | Event::Stop { id }
                | Event::Unheard { id }
                | Event::Killed { id, .. }
                | Event::Grace { id }
                | Event::Bound { id } => *id,
                Event::Registered { .. } | Event::PageGone => unreachable!("handled above"),
            };
            let Some(row) = sessions.rows.get(&id) else {
                return stay();
            };
            match (row.phase, event) {
                // No reader remains to drain the terminal. Revoke authority
                // now and let the retained child handle settle this row.
                (Phase::Live | Phase::Stopping | Phase::Killing, Event::ReaderLost { .. }) => {
                    with(sessions, id, Phase::Over(Over::Unconfirmed { exited_late: false }))
                        .run(Effect::Kill { id })
                }
                (Phase::Live, Event::Stop { .. }) => {
                    with(sessions, id, Phase::Stopping).run(Effect::Term { id })
                }
                // A Bytes session's output is its page's alone: unheard, it
                // is stopped, as by a stop. A Pane session's goes to its
                // screen, which no page holds: it runs on until it is
                // stopped or ends.
                (Phase::Live, Event::Unheard { .. }) if row.mode == SessionMode::Bytes => {
                    with(sessions, id, Phase::Stopping).run(Effect::Term { id })
                }
                (Phase::Live | Phase::Stopping, Event::Exited { served_on, .. }) => {
                    exited(sessions, id, Over::Exited, served_on)
                }
                (Phase::Killing, Event::Exited { served_on, .. }) => {
                    exited(sessions, id, Over::Forced, served_on)
                }
                (Phase::Over(Over::Unconfirmed { exited_late: false }), Event::Exited { .. }) => {
                    with(
                        sessions,
                        id,
                        Phase::Over(Over::Unconfirmed { exited_late: true }),
                    )
                }
                (Phase::Stopping, Event::Grace { .. }) => {
                    with(sessions, id, Phase::Killing).run(Effect::Kill { id })
                }
                (Phase::Killing, Event::Killed { sent: false, .. } | Event::Bound { .. }) => with(
                    sessions,
                    id,
                    Phase::Over(Over::Unconfirmed { exited_late: false }),
                ),
                // A stop of one already stopping or over, a Pane session
                // unheard, a late word on a KILL, a timer of a phase left:
                // nothing changes.
                (
                    _,
                    Event::Stop { .. }
                    | Event::ReaderLost { .. }
                    | Event::Unheard { .. }
                    | Event::Exited { .. }
                    | Event::Killed { .. }
                    | Event::Grace { .. }
                    | Event::Bound { .. }
                    | Event::Registered { .. }
                    | Event::PageGone,
                ) => stay(),
            }
        }
    }
}

/// Why a caller does not speak for a pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CallerRefusal {
    /// It named no secret.
    NoSecret,
    /// Its process runs in no live terminal of a pane, or stands further from
    /// one than the door admits: in none at all, in one that is stopping or
    /// over, or in a session a terminal process started, at the MCP door.
    OutsideTerminal,
    /// The live session of its terminal holds another secret, or none.
    WrongSecret,
    /// Its terminal was never registered within [`CALLER_WAIT`]: the table
    /// holds it, the machine does not. A fault of the deck's, not the
    /// caller's.
    NeverRegistered,
    /// What it named as its process is not a process id.
    NamedNotAProcess,
    /// The process it named does not belong to its own terminal: it runs in
    /// another, in none, or only in a session a process there started — a
    /// daemon's worker naming itself.
    NamedOutside,
}

/// How a process stands to a terminal, as the kernel tells it
/// (`infrastructure::standing`). Ordered from the strictest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    /// It runs in the terminal's session.
    InTerminal,
    /// It left the session, and its parent runs in it: a helper an agent
    /// started detached, as kimi starts its MCP servers and opencode 2.x its
    /// `serve`.
    ChildOfTerminal,
    /// It runs in a session whose leader a process of the terminal started:
    /// a hook an agent ran detached.
    SessionFromTerminal,
}

impl Standing {
    /// It belongs to the terminal itself: runs in it, or was started from
    /// it. What a door admits that does not reach for hooks, and what a
    /// process named as the sender has to be.
    pub fn strict(self) -> bool {
        match self {
            Standing::InTerminal | Standing::ChildOfTerminal => true,
            Standing::SessionFromTerminal => false,
        }
    }
}

/// Where a caller's process runs, as the session table answers it: in the
/// terminal that is session `id`, of `pane`, and how it stands there; in no
/// terminal; or in none while a spawn is under way, whose process can run
/// before the table holds its terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallerPlace<P> {
    Terminal { id: Id, pane: P, standing: Standing },
    Outside,
    OutsideWhileSpawning,
}

/// The process a caller names as the one it speaks from, besides the one
/// the kernel names: nothing, a process — by its id as the caller wrote it,
/// by its place once located — or a name that is not a process id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Named<X> {
    None,
    Process(X),
    NotAProcess,
}

impl<X> Named<X> {
    pub fn map<Y>(self, f: impl FnOnce(X) -> Y) -> Named<Y> {
        match self {
            Named::None => Named::None,
            Named::Process(process) => Named::Process(f(process)),
            Named::NotAProcess => Named::NotAProcess,
        }
    }
}

/// The door a caller knocks at. Which standing it admits is this rule's, not
/// the door's; the pane's secret is one for both.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Door {
    /// KeepDeck's MCP server: commands, so only the terminal's own
    /// processes.
    Mcp,
    /// The bridge: reports, which agents send from hooks they run detached,
    /// so one session further out.
    Bridge,
}

impl Door {
    fn admits(self, standing: Standing) -> bool {
        match self {
            Door::Mcp => standing.strict(),
            Door::Bridge => true,
        }
    }
}

/// What the rule says of one caller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallerVerdict<P> {
    /// The pane and the exact PTY that passed the checks together.
    Admit { pane: P, id: Id },
    Refuse(CallerRefusal),
    /// Its process runs in no terminal while a spawn is under way: its own
    /// terminal may not be held yet. Too early to say.
    NotPlaced,
    /// Its process sits in the terminal of session `id`, which the table holds
    /// and the machine has not registered yet: too early to say. A row is
    /// never removed, so this can only mean "not registered yet", and once
    /// false it stays false.
    NotRegistered(Id),
}

/// How long an early caller is waited for, in all: for the spawn under way
/// to hand its terminal to the table, and for the machine to register that
/// terminal.
///
/// From below: the real window is one resumption of the spawn door after the
/// spawn and one hop of the machine's mailbox, far under a second unless the
/// runtime is starved. From above: under a client's handshake timeout
/// (opencode 1.19.6 waits 30 s). It cannot stack: both waits share this one
/// deadline, a machine that is gone ends the wait at once, and a registered
/// session never turns unregistered.
pub const CALLER_WAIT: Duration = Duration::from_secs(2);

/// Whether a caller at `door` speaks for a pane, by where its process runs,
/// the `secret` it named and the process it `named` as the one it speaks
/// from.
///
/// The terminal first: the pane is the one the process runs in, the door
/// decides how far from that terminal it may stand, and the secret only has
/// to be the one of that terminal's live session. So a secret
/// two sessions happen to hold still cannot name the other's pane.
///
/// A named process is held to more than the caller: it has to belong to the
/// same terminal itself, whatever the door. A daemon's worker that a pane's
/// agent left running may stand one session out like a hook does; naming
/// itself, it is refused, as it was when the named process was all the
/// bridge could judge.
///
/// A caller that named no secret, or named a process by something that is
/// not a process id, is refused before anything else and never waited for.
pub fn judge_caller<T, P: Copy>(
    sessions: &Sessions<T>,
    place: &CallerPlace<P>,
    secret: Option<&Secret>,
    named: &Named<CallerPlace<P>>,
    door: Door,
) -> CallerVerdict<P> {
    let Some(secret) = secret else {
        return CallerVerdict::Refuse(CallerRefusal::NoSecret);
    };
    let named = match *named {
        Named::None => None,
        Named::Process(place) => Some(place),
        Named::NotAProcess => return CallerVerdict::Refuse(CallerRefusal::NamedNotAProcess),
    };
    let (id, pane, standing) = match *place {
        CallerPlace::Terminal { id, pane, standing } => (id, pane, standing),
        CallerPlace::Outside => return CallerVerdict::Refuse(CallerRefusal::OutsideTerminal),
        CallerPlace::OutsideWhileSpawning => return CallerVerdict::NotPlaced,
    };
    let Some(row) = sessions.rows.get(&id) else {
        return CallerVerdict::NotRegistered(id);
    };
    if !row.live() || !door.admits(standing) {
        return CallerVerdict::Refuse(CallerRefusal::OutsideTerminal);
    }
    if row.secret.as_ref() != Some(secret) {
        return CallerVerdict::Refuse(CallerRefusal::WrongSecret);
    }
    match named {
        None => CallerVerdict::Admit { pane, id },
        Some(CallerPlace::Terminal {
            id: theirs,
            standing,
            ..
        }) if theirs == id && standing.strict() => CallerVerdict::Admit { pane, id },
        Some(
            CallerPlace::Terminal { .. } | CallerPlace::Outside | CallerPlace::OutsideWhileSpawning,
        ) => CallerVerdict::Refuse(CallerRefusal::NamedOutside),
    }
}

/// The verdict once the wait is spent: a caller still in no terminal is
/// outside it, and a terminal still unregistered is refused as never
/// registered. A decision, so it is here and not in the door that waited.
pub fn after_caller_wait<P>(verdict: CallerVerdict<P>) -> Result<(P, Id), CallerRefusal> {
    match verdict {
        CallerVerdict::Admit { pane, id } => Ok((pane, id)),
        CallerVerdict::Refuse(refusal) => Err(refusal),
        CallerVerdict::NotPlaced => Err(CallerRefusal::OutsideTerminal),
        CallerVerdict::NotRegistered(_) => Err(CallerRefusal::NeverRegistered),
    }
}

pub fn work<T>(sessions: &Sessions<T>) -> Owed<Effect, Event<T>>
where
    T: PartialEq,
{
    sessions
        .rows
        .iter()
        .fold(Owed::nothing(), |owed, (&id, row)| match row.phase {
            Phase::Stopping => owed.after(sessions.grace, Event::Grace { id }),
            Phase::Killing => owed.after(KILL_BOUND, Event::Bound { id }),
            Phase::Live | Phase::Over(_) => owed,
        })
}

#[cfg(test)]
mod tests;
