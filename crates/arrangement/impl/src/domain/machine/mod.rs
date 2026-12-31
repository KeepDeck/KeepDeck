//! The arrangement's machine: one for the app. It holds what a frame is laid
//! with that only the world can tell it, how far it has heard the page, and
//! each team's shape — kept on disk, written as its work.
//!
//! The rules it holds:
//!
//! - THE CHROME IS THE PAGE'S. The numbers a frame is laid with are the
//!   page's cascade's; the page measures them and feeds them in. Until it
//!   has, there is no chrome, and no frame.
//! - THE CELL IS THE DISPLAY'S. What a hole's cells are counted with — the
//!   cell, the scale, the scrollbar's track — is what the window's display
//!   says of itself, told as it says it. Until it has, there is no cell. It
//!   is no message of the page's: it carries no number, and `seen` does not
//!   move for it.
//! - THE REFERENCE IS THE WINDOW'S. The least window the app is made comes
//!   with the machine's start and never changes.
//! - A NUMBER NEVER GOES BACK. Each message fed in carries its number; the
//!   machine takes one with a number above the last it took, and `seen`
//!   says which that was. An older message never overwrites a newer one.
//! - THE MEMBERS ARE THE DECK'S. The page tells the teams of its deck, each
//!   member in the deck's order and whether it is the lead, as it loaded
//!   (`Deck`), then each team whose members changed (`Roster`). A team of
//!   none is gone, on a deck as in a roster.
//! - A TEAM'S SHAPE FOLLOWS ITS MEMBERS. Whenever a team's members are
//!   told, its shape and its Undo step are reconciled with them — who left
//!   goes, each newcomer stands by its rule — and the shape so reconciled is
//!   the one kept. The even grid is no row of its own.
//! - A FORK STANDS AFTER ITS SOURCE. A fork's arrival — its source — is kept
//!   until the fork is on the deck; then it stands, and the arrival goes,
//!   in one revision. An arrival that names no source it can read keeps
//!   nothing: the fork stands as any newcomer does.
//! - ONLY A DECK THAT LOADED WHOLE FORGETS. A deck loaded whole, once the
//!   shapes' file is read, takes the rows of the teams it lacks with it,
//!   and the arrivals whose team does not hold their pane. A deck loaded
//!   otherwise forgets nothing.
//! - NOTHING IS WRITTEN BEFORE THE FILE IS READ. The file is read first;
//!   what it keeps joins what the machine heard meanwhile — an arrival heard
//!   meanwhile over the file's — and is written once, if it differs. A file
//!   that cannot be read is moved aside, and the shapes start anew; one a
//!   newer build wrote, or one that could not be moved aside, is left alone.
//!   Disk access failures are retried, with a temporary grid until the file
//!   is available. Shape edits wait and fork arrivals are retained meanwhile.
//! - WHAT IS KEPT IS WRITTEN AS WORK. Each change of what goes to disk — the
//!   shapes that are not the even grid, and the arrivals — is a new
//!   revision, and while one is not written, writing it is the machine's
//!   work; a write that failed is tried again after a pause.
//! - AN ARRIVAL IS ANSWERED ONCE IT IS WRITTEN, OR AT ONCE WITH WHY NOT.
//!   With nothing to wait for — the file not read, nothing written this run,
//!   or the last write failed and not yet tried again — at once, with the
//!   code; an arrival already written, at once; any other once its revision
//!   is written. Those waiting are told the code as soon as there is
//!   nothing left to wait for.
//! - THE PERSON CHOOSES A TEAM'S SHAPE. The even grid and Focus follow the
//!   team's offers. Focus gives the wide tile to the selected member, or
//!   to the team lead when the request names no pane. A selected pane that
//!   has left the team is refused. Choosing the current shape changes nothing,
//!   its step kept; another is the team's, and its step is the shape before
//!   it — as it was reconciled — and what changed it.
//! - A DIVIDER'S GESTURE RESHAPES ITS TEAM. A divider released, or
//!   double-clicked — or a corner, both its boundaries in one step — gives
//!   the team the tree its gesture lays — on the even grid, or a row this
//!   build cannot read, the tree its picture is fixed as — reconciled with
//!   the members, the even grid if it is one, its step the shape before
//!   it; a gesture that lays nothing new changes nothing, its step kept. A
//!   side released past its least size changes no shape: the members of it
//!   actually hidden by the page become the team's step. Each waits for the shapes'
//!   file, as the ⋯'s items do.
//! - A TILE MOVED BY ITS HEADER RESHAPES ITS TEAM AS IT STANDS. Its
//!   release is laid again, in the same queue, on the team's shape as it
//!   stands, by the rule its zone was laid by ([`zones`]): the tree it lays
//!   is the team's, as a divider's gesture's is, its step the shape before
//!   it and the tile moved — beside another, or trading places with it. A
//!   release where the tile stands already changes nothing; one whose pair
//!   is no longer two members on two tiles is refused as gone, and one that
//!   leaves a half under the least size as no room, nothing changed. It
//!   waits for the shapes' file, as the ⋯'s items do.
//! - UNDO TAKES BACK ONE STEP. A team's step — its shape before a change, or
//!   the members a gesture minimised — is reconciled with its members as its
//!   shape is, and taken back once; with none, Undo is refused. A team holds
//!   one step: a change replaces it. The members told never make nor drop
//!   one, and no step goes to disk: it is the session's.
//!
//! The chrome and `seen` are decided together: the page waits for a `seen`
//! at least its own message's number, and the frame door lays frames with
//! the chrome of that same state. The cell stands beside them, so that a
//! door reads the chrome, the cell and the reference of one state; the
//! shapes, the members and the arrivals too, so a door reconciles a team as
//! the machine does.
//!
//! [`zones`]: super::zones

mod rows;
mod visibility;
pub use visibility::{Visibility, VisibilityAttempt, VisibilityCommand};
pub mod store;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::time::Duration;

use keepdeck_fsm::{stay, to, Next, Owed};
use keepdeck_lifecycle_api::{Load, PaneId, TeamId};
use keepdeck_terminal_api::CellFacts;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

pub use super::reconcile::Member;

use super::chrome::{Chrome, Reference};
use super::gesture::corner::{corner_equalized, corner_released, CornerAsk, CornerBy};
use super::gesture::{equalized, released, TrackAsk};
use super::lead::{lead_of, lead_others, standard_focus};
use super::offers::{self, offers, Offers};
use super::reconcile::reconcile;
use super::shape::{Change, Shape, Step, Tree};
use super::tile::Reference3;
use super::zones::{moved, How, Moved, Standing, ZonesAsk};
use rows::doc_of;
use store::{Doc, Read};

/// The pause before retrying a failed read or write.
pub const STORE_RETRY: Duration = Duration::from_secs(3);

/// The id of an ask the machine answers: an arrival, or an intent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AskId(pub u64);

/// Where the shapes' file stands. Only Ready permits writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Store {
    Reading { attempt: u64 },
    ReadFailed { attempt: u64 },
    Quarantining { attempt: u64 },
    Ready,
    Newer,
    QuarantineFailed,
}

impl Store {
    /// A final base for reconciling rows and consuming arrivals. A protected
    /// file leaves the existing session-only editing behaviour in place.
    fn settled(self) -> bool {
        matches!(self, Self::Ready | Self::Newer | Self::QuarantineFailed)
    }
}

/// A persistent warning for the page, until the store recovers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "arrangement/")]
pub enum StorageIssue {
    RetryingRead,
    Newer,
    QuarantineFailed,
    RetryingWrite,
}

/// A team's row: its `shape`, and the step Undo takes back, if any. A team
/// with no row stands in the even grid with nothing to undo.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub shape: Shape,
    pub undo: Option<Step>,
}

/// An arrival's answer, owed once the revision `rev` is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Waiter {
    pub ask: AskId,
    pub rev: u64,
}

/// Why a write did not land: the disk refused it (`Failed`), or gave no
/// answer in time (`Unknown`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "arrangement/")]
pub enum SaveFault {
    Failed,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Write {
    Normal,
    Failed(SaveFault),
    Retrying,
}

#[derive(Clone, Debug, PartialEq)]
pub struct State {
    /// The page's chrome, as last taken; none before the page fed it.
    pub chrome: Option<Chrome>,
    /// The display's cell, as last taken; none before the display told it.
    pub cell: Option<CellFacts>,
    /// The reference window the machine was started with.
    pub reference: Reference,
    /// The number of the last message taken; 0 before any.
    pub seen: u64,
    /// Where the shapes' file stands.
    pub store: Store,
    /// How the deck of the last `Deck` loaded; none before one.
    pub deck: Option<Load>,
    /// Each team's members, in the deck's order, as last told.
    pub rosters: BTreeMap<TeamId, Vec<Member>>,
    /// The rows of the teams not in the even grid, or with a step to undo.
    pub rows: BTreeMap<TeamId, Row>,
    /// Each team's latest visibility attempt, pending or acknowledged.
    pub visibility: BTreeMap<TeamId, VisibilityAttempt>,
    /// The forks not yet on the deck, by team: newcomer → its source.
    pub arrivals: BTreeMap<TeamId, BTreeMap<PaneId, PaneId>>,
    /// The revision of what goes to disk; 0 before any change.
    pub rev: u64,
    /// The newest revision written, or read.
    pub saved: u64,
    /// The write's attempt: a new one after each pause.
    pub attempt: u64,
    /// Keep a write warning through the retry until the current revision lands.
    pub write: Write,
    /// The arrivals whose answer waits for a write.
    pub waiting: Vec<Waiter>,
}

impl State {
    /// The machine as it starts: the `reference` window, no chrome, no cell,
    /// nothing heard, the shapes' file not read.
    pub fn new(reference: Reference) -> State {
        State {
            chrome: None,
            cell: None,
            reference,
            seen: 0,
            store: Store::Reading { attempt: 0 },
            deck: None,
            rosters: BTreeMap::new(),
            rows: BTreeMap::new(),
            visibility: BTreeMap::new(),
            arrivals: BTreeMap::new(),
            rev: 0,
            saved: 0,
            attempt: 0,
            write: Write::Normal,
            waiting: Vec::new(),
        }
    }

    /// The shape of `team` reconciled with its `members`, in the deck's
    /// order: its row's shape — the even grid for a team with none —
    /// reconciled as the machine reconciles it, each member the lead as the
    /// machine holds it, a fork after its source as its arrival says.
    pub fn shape_of(&self, team: &TeamId, members: &[PaneId]) -> Shape {
        let Some(row) = self.rows.get(team) else {
            return Shape::Even;
        };
        self.reconciled(team, row.shape_for(members), members)
    }

    /// `shape` reconciled with `members` of `team`.
    pub(super) fn reconciled(&self, team: &TeamId, shape: &Shape, members: &[PaneId]) -> Shape {
        let roster = self.rosters.get(team).map_or(&[][..], Vec::as_slice);
        let members: Vec<Member> = members
            .iter()
            .map(|&pane| Member {
                pane,
                lead: roster
                    .iter()
                    .any(|member| member.pane == pane && member.lead),
            })
            .collect();
        let none = BTreeMap::new();
        let arrivals = self.arrivals.get(team).unwrap_or(&none);
        reconcile(shape, &members, arrivals, self.reference3().as_ref())
    }

    /// What a team's arrangement is judged in, once the machine holds the
    /// chrome and the cell.
    pub fn reference3(&self) -> Option<Reference3> {
        Some(Reference3 {
            reference: self.reference,
            chrome: self.chrome?,
            cell: self.cell?,
        })
    }

    /// Whether the stage can open, including on the temporary grid.
    pub fn read(&self) -> bool {
        !matches!(
            self.store,
            Store::Reading { attempt: 0 } | Store::Quarantining { attempt: 0 }
        )
    }

    fn storage_issue(&self) -> Option<StorageIssue> {
        match self.store {
            Store::Reading { attempt: 0 } | Store::Quarantining { attempt: 0 } => None,
            Store::Reading { .. } | Store::ReadFailed { .. } | Store::Quarantining { .. } => {
                Some(StorageIssue::RetryingRead)
            }
            Store::Newer => Some(StorageIssue::Newer),
            Store::QuarantineFailed => Some(StorageIssue::QuarantineFailed),
            Store::Ready if self.write != Write::Normal => Some(StorageIssue::RetryingWrite),
            Store::Ready => None,
        }
    }

    /// The panes of `team`'s members, in the deck's order.
    fn panes_of(&self, team: &TeamId) -> Vec<PaneId> {
        self.rosters
            .get(team)
            .map_or_else(Vec::new, |members| members.iter().map(|m| m.pane).collect())
    }

    /// Why an arrival heard now waits for no write, if nothing is to wait
    /// for: the file not read or written this run (`Off`); the last write
    /// failed, and not tried again yet (`Retrying`).
    fn held_back(&self) -> Option<Unsaved> {
        match (self.store, self.write) {
            (Store::Ready, Write::Normal | Write::Retrying) => None,
            (Store::Ready, Write::Failed(fault)) => Some(Unsaved::Retrying { fault }),
            _ => Some(Unsaved::Off),
        }
    }
}

/// A team's members, in the deck's order, as the page tells them.
#[derive(Clone, Debug, PartialEq)]
pub struct Roster {
    pub team: TeamId,
    pub members: Vec<Member>,
}

/// What the page asks of a team's arrangement.
#[derive(Clone, Debug, PartialEq, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "arrangement/")]
pub enum Intent {
    /// Take the team's step back.
    Undo,
    /// Lay the team in the even grid.
    EvenGrid,
    /// Focus the selected pane, defaulting to the team lead from a card.
    LeadOthers {
        #[ts(optional)]
        selected: Option<PaneId>,
    },
    /// The divider `track` names released with its boundary `by` px from
    /// the press.
    Resize { track: TrackAsk, by: f64 },
    /// The divider `track` names double-clicked: its split's parts equal.
    Equalize { track: TrackAsk },
    /// The corner `corner` names released with each boundary `by` px from
    /// the press.
    ResizeCorner { corner: CornerAsk, by: CornerBy },
    /// The corner `corner` names double-clicked: both boundaries' splits
    /// equal.
    EqualizeCorner { corner: CornerAsk },
    /// A divider's side — or a corner's sides — released past its least
    /// size: these members minimized.
    GestureMinimized { panes: Vec<PaneId> },
    /// The matching deck write landed with these members hidden or shown.
    VisibilityWritten {
        #[ts(type = "number")]
        attempt: u64,
        panes: Vec<PaneId>,
    },
    /// The tile `zones` names, moved by its header, released on the tile of
    /// `target`: trading places with it, or standing beside it, `how`.
    Move {
        zones: ZonesAsk,
        target: PaneId,
        how: How,
    },
}

/// How an intent went: the team's shape changed, and what its Undo takes
/// back now (`Applied`); the shape already in place (`Unchanged`), with the
/// wide tile to show for a repeated Focus;
/// the step taken back, the members it minimised to show again (`Undone`);
/// or refused, with why.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "arrangement/")]
pub enum Outcome {
    /// The page must write visibility before the step changes.
    Visibility(VisibilityCommand),
    Applied {
        step: UndoKind,
    },
    Unchanged {
        #[serde(skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        lead: Option<PaneId>,
    },
    Undone {
        unhide: Vec<PaneId>,
    },
    Refused {
        refusal: Refusal,
    },
}

/// An intent's outcome, and the version of the arrangement's state it was
/// answered in: a frame laid of that version or a newer one shows what the
/// outcome made.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "arrangement/")]
pub struct Answered {
    #[ts(type = "number")]
    pub rev: u64,
    pub outcome: Outcome,
}

/// Why an intent was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "arrangement/")]
pub enum Refusal {
    /// The shapes' file is not read yet: no shape is chosen before it is.
    NotRead,
    /// The team has no step to take back.
    NothingToUndo,
    /// The team stands in the even grid already.
    AlreadyEven,
    /// No member of the team is its lead.
    NoLead,
    /// The team has fewer members than lead + others lays: it lays `least`
    /// or more.
    TooFew {
        #[ts(type = "number")]
        least: usize,
    },
    /// A tile moved beside another would leave a half of the two under the
    /// least size, on the team's shape as it stands.
    NoRoom,
    /// A pane named by Focus or a move is no longer on the team's grid.
    PairGone,
}

/// What a team's Undo takes back: the even grid chosen, lead + others
/// around `lead`, the members a gesture minimised (`panes`), a divider or
/// a corner dragged or double-clicked (`Resized`), or the tile of `pane`
/// moved by its header — beside another (`Moved`), or trading places with
/// it (`Swapped`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "arrangement/")]
pub enum UndoKind {
    EvenGrid,
    LeadOthers { lead: PaneId },
    Minimized { panes: Vec<PaneId> },
    Resized,
    Moved { pane: PaneId },
    Swapped { pane: PaneId },
}

impl UndoKind {
    /// What Undo takes back when `step` is the team's.
    pub fn of(step: &Step) -> UndoKind {
        match step {
            Step::Shape {
                by: Change::EvenGrid,
                ..
            } => UndoKind::EvenGrid,
            Step::Shape {
                by: Change::LeadOthers { lead },
                ..
            } => UndoKind::LeadOthers { lead: *lead },
            Step::Shape {
                by: Change::Resized | Change::ResizedFocus { .. },
                ..
            } => UndoKind::Resized,
            Step::Shape {
                by: Change::Moved { pane },
                ..
            } => UndoKind::Moved { pane: *pane },
            Step::Shape {
                by: Change::Swapped { pane },
                ..
            } => UndoKind::Swapped { pane: *pane },
            Step::Minimized(panes) => UndoKind::Minimized {
                panes: panes.clone(),
            },
        }
    }
}

/// An arrival's answer: on disk (`Saved`), or not, and why.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "arrangement/")]
pub enum Arrival {
    Saved,
    NotSaved { unsaved: Unsaved },
}

/// Why an arrival is not on disk: nothing is written this run (`Off`); the
/// last write failed, and is tried again (`Retrying`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "arrangement/")]
pub enum Unsaved {
    Off,
    Retrying { fault: SaveFault },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The page's `chrome`, in the message numbered `n`.
    Chrome { n: u64, chrome: Chrome },
    /// What the window's display says a hole's cells are counted with.
    Cell(CellFacts),
    /// The page's deck as it `loaded`: every team's members, in the message
    /// numbered `n`; a team with none is gone, as a roster of none tells.
    Deck {
        n: u64,
        loaded: Load,
        rosters: Vec<Roster>,
    },
    /// A team's members now, in the message numbered `n`; none — the team
    /// is gone.
    Roster { n: u64, roster: Roster },
    /// The fork `pane` lands in `team` after its source `after` — none, when
    /// the source it named did not read: asked by `ask`, answered once it is
    /// on disk, or why not.
    Arrived {
        ask: AskId,
        team: TeamId,
        pane: PaneId,
        after: Option<PaneId>,
    },
    /// The page asks `intent` of `team`'s arrangement.
    Asked {
        ask: AskId,
        team: TeamId,
        intent: Intent,
    },
    /// What the read of the shapes' file found.
    Loaded { attempt: u64, read: Read },
    /// The pause after this failed read is over.
    RetryRead { attempt: u64 },
    /// Whether the unreadable file was moved aside.
    Quarantined { ok: bool },
    /// The revision `rev` is written, by the write of `attempt`.
    Saved { rev: u64, attempt: u64 },
    /// The write of `rev` in `attempt` did not land, and why.
    SaveFailed {
        rev: u64,
        attempt: u64,
        fault: SaveFault,
    },
    /// The pause after `attempt`'s failed write is over.
    Retry { attempt: u64 },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    /// Answer the intent `ask` with its `outcome`.
    Answer { ask: AskId, outcome: Outcome },
    /// Answer the arrival `ask`.
    Arrival { ask: AskId, arrival: Arrival },
    /// Read the shapes' file.
    Load { attempt: u64 },
    /// Move the unreadable file aside.
    Quarantine,
    /// Write `doc` as the revision `rev`, in `attempt`.
    Save { rev: u64, attempt: u64, doc: Doc },
}

pub fn update(state: &State, event: Event) -> Next<State, Effect> {
    match event {
        Event::Chrome { n, chrome } => {
            if n <= state.seen {
                return stay();
            }
            to(State {
                chrome: Some(chrome),
                seen: n,
                ..state.clone()
            })
        }
        Event::Cell(cell) => {
            if state.cell == Some(cell) {
                return stay();
            }
            to(State {
                cell: Some(cell),
                ..state.clone()
            })
        }
        Event::Deck { n, loaded, rosters } => {
            if n <= state.seen {
                return stay();
            }
            let mut next = state.clone();
            next.seen = n;
            next.deck = Some(loaded);
            next.visibility.clear();
            rows::forget_departed(&mut next, &rosters, loaded == Load::Loaded);
            next.rosters = BTreeMap::new();
            for roster in rosters {
                rows::told(&mut next, roster);
            }
            if loaded == Load::Loaded && next.store.settled() {
                rows::forget(&mut next, |_, _| false);
            }
            settle(state, next, &doc_of(state), Vec::new())
        }
        Event::Roster { n, roster } => {
            if n <= state.seen {
                return stay();
            }
            let mut next = state.clone();
            next.seen = n;
            rows::forget_departed(&mut next, std::slice::from_ref(&roster), false);
            rows::told(&mut next, roster);
            settle(state, next, &doc_of(state), Vec::new())
        }
        Event::Arrived {
            ask,
            team,
            pane,
            after,
        } => arrived(state, ask, team, pane, after),
        Event::Asked { ask, team, intent } => asked(state, ask, &team, intent),
        Event::Loaded { attempt, read } => {
            if state.store != (Store::Reading { attempt }) {
                return stay();
            }
            match read {
                Read::Stored(doc) => read_doc(state, doc),
                Read::Missing => read_doc(state, Doc::default()),
                Read::Unreadable => set_store(state, Store::Quarantining { attempt }),
                Read::Newer => set_store(state, Store::Newer),
                Read::Failed => set_store(state, Store::ReadFailed { attempt }),
            }
        }
        Event::RetryRead { attempt } => {
            if state.store != (Store::ReadFailed { attempt }) {
                return stay();
            }
            set_store(
                state,
                Store::Reading {
                    attempt: attempt + 1,
                },
            )
        }
        Event::Quarantined { ok } => {
            if !matches!(state.store, Store::Quarantining { .. }) {
                return stay();
            }
            if ok {
                read_doc(state, Doc::default())
            } else {
                set_store(state, Store::QuarantineFailed)
            }
        }
        Event::Saved { rev, attempt } => {
            if attempt != state.attempt || rev <= state.saved {
                return stay();
            }
            let next = State {
                saved: rev,
                write: if rev == state.rev {
                    Write::Normal
                } else {
                    state.write
                },
                ..state.clone()
            };
            release(state, next, Vec::new())
        }
        Event::SaveFailed {
            rev,
            attempt,
            fault,
        } => {
            if attempt != state.attempt || rev <= state.saved || state.write == Write::Failed(fault)
            {
                return stay();
            }
            let next = State {
                write: Write::Failed(fault),
                ..state.clone()
            };
            release(state, next, Vec::new())
        }
        Event::Retry { attempt } => {
            if attempt != state.attempt || !matches!(state.write, Write::Failed(_)) {
                return stay();
            }
            to(State {
                attempt: attempt + 1,
                write: Write::Retrying,
                ..state.clone()
            })
        }
    }
}

/// What a state needs done: the file read while it is not; moved aside
/// while it is unreadable; and, while this run writes it, the revision not
/// yet written — or, after a write failed, the pause before the next
/// attempt.
pub fn work(state: &State) -> Owed<Effect, Event> {
    let owed = Owed::nothing();
    match state.store {
        Store::Reading { attempt } => owed.run(Effect::Load { attempt }),
        Store::ReadFailed { attempt } => owed.after(STORE_RETRY, Event::RetryRead { attempt }),
        Store::Quarantining { .. } => owed.run(Effect::Quarantine),
        Store::Newer | Store::QuarantineFailed => owed,
        Store::Ready => match state.write {
            Write::Failed(_) => owed.after(
                STORE_RETRY,
                Event::Retry {
                    attempt: state.attempt,
                },
            ),
            Write::Retrying | Write::Normal if state.saved < state.rev => owed.run(Effect::Save {
                rev: state.rev,
                attempt: state.attempt,
                doc: doc_of(state),
            }),
            Write::Retrying | Write::Normal => owed,
        },
    }
}

/// `next` after `state`, with `effects`: a new revision if what goes to
/// disk differs from `kept`, and every arrival waiting told what it can be
/// told now.
fn settle(state: &State, mut next: State, kept: &Doc, effects: Vec<Effect>) -> Next<State, Effect> {
    revise(state, &mut next, kept);
    release(state, next, effects)
}

/// A new revision for `next` if what goes to disk differs from `kept`.
fn revise(state: &State, next: &mut State, kept: &Doc) {
    if doc_of(next) != *kept {
        next.rev = state.rev + 1;
    }
}

/// `next` after `state`, with `effects`, and every arrival waiting told
/// what it can be told now: why no write is to wait for, while there is
/// none; that it is written, once its revision is.
fn release(state: &State, mut next: State, mut effects: Vec<Effect>) -> Next<State, Effect> {
    let held_back = next.held_back();
    let saved = next.saved;
    next.waiting.retain(|waiter| {
        let arrival = match held_back {
            Some(unsaved) => Arrival::NotSaved { unsaved },
            None if waiter.rev <= saved => Arrival::Saved,
            None => return true,
        };
        effects.push(Effect::Arrival {
            ask: waiter.ask,
            arrival,
        });
        false
    });
    let mut moved = if next == *state { stay() } else { to(next) };
    moved.effects = effects;
    moved
}

/// The file read, keeping `doc`: what it keeps joins what was heard
/// meanwhile, each row reconciled with its team's members, and — when the
/// deck loaded whole — what the deck lacks of the file's forgotten. Written
/// once, if it differs from the file.
fn read_doc(state: &State, doc: Doc) -> Next<State, Effect> {
    let mut next = State {
        store: Store::Ready,
        saved: state.rev,
        ..state.clone()
    };
    let heard = state.arrivals.clone();
    rows::join(&mut next, &doc);
    let teams: Vec<TeamId> = next.rosters.keys().cloned().collect();
    for team in &teams {
        rows::reconcile_team(&mut next, team);
    }
    if next.deck == Some(Load::Loaded) {
        // The arrivals heard since the deck's handshake are no orphans of it.
        rows::forget(&mut next, |team, pane| {
            heard
                .get(team)
                .is_some_and(|panes| panes.contains_key(&pane))
        });
    }
    settle(state, next, &doc, Vec::new())
}

/// A store transition with no document to reconcile.
fn set_store(state: &State, store: Store) -> Next<State, Effect> {
    let next = State {
        store,
        ..state.clone()
    };
    release(state, next, Vec::new())
}

/// The fork `pane` heard landing in `team` after `after`: kept, unless it
/// is on the deck already or names no source, and answered as every
/// arrival waiting is — at once when no write is to wait for, or the
/// revision now is written; once it is, otherwise.
fn arrived(
    state: &State,
    ask: AskId,
    team: TeamId,
    pane: PaneId,
    after: Option<PaneId>,
) -> Next<State, Effect> {
    let mut next = state.clone();
    match after {
        Some(after) if !next.panes_of(&team).contains(&pane) => {
            next.arrivals.entry(team).or_default().insert(pane, after);
        }
        Some(_) | None => {}
    }
    revise(state, &mut next, &doc_of(state));
    next.waiting.push(Waiter { ask, rev: next.rev });
    release(state, next, Vec::new())
}

/// `intent` asked of `team`: taken as the team's ⋯ offers it, or refused
/// with the offer's code, nothing changed; a divider's gesture, and a tile
/// moved by its header, taken once the shapes' file is read.
fn asked(state: &State, ask: AskId, team: &TeamId, intent: Intent) -> Next<State, Effect> {
    let read = state.store.settled();
    let members = state.rosters.get(team).map_or(&[][..], Vec::as_slice);
    let panes = state.panes_of(team);
    let current = || state.shape_of(team, &panes);
    let taken = match intent {
        Intent::Undo => {
            let step = state.rows.get(team).and_then(|row| row.undo.as_ref());
            offers::undo_step(read, step).map(|step| undo(state, ask, team, step.clone()))
        }
        Intent::EvenGrid => {
            let current = current();
            offers::even_grid(read, &current)
                .map(|()| reshape(state, ask, team, current, Shape::Even, Change::EvenGrid))
        }
        Intent::LeadOthers { selected } => offers::lead_around(read, members).and_then(|default| {
            let lead = selected.unwrap_or(default);
            if !panes.contains(&lead) {
                return Err(Refusal::PairGone);
            }
            let current = current();
            // The tree keeps the order of forks after their arrival records are consumed.
            let shape = match &current {
                Shape::Custom(tree) if standard_focus(tree) == Some(lead) => current.clone(),
                _ => Shape::Custom(lead_others(lead, &panes)),
            };
            let by = Change::LeadOthers { lead };
            Ok(reshape(state, ask, team, current, shape, by))
        }),
        Intent::Resize { track, by } => {
            resized(state, ask, team, &panes, |current, chrome, cell| {
                released(current, chrome, cell?, &track, by)
            })
        }
        Intent::Equalize { track } => resized(state, ask, team, &panes, |current, chrome, _| {
            equalized(current, chrome, &track)
        }),
        Intent::ResizeCorner { corner, by } => {
            resized(state, ask, team, &panes, |current, chrome, cell| {
                corner_released(current, chrome, cell?, &corner, by)
            })
        }
        Intent::EqualizeCorner { corner } => {
            resized(state, ask, team, &panes, |current, chrome, _| {
                corner_equalized(current, chrome, &corner)
            })
        }
        Intent::GestureMinimized { panes: minimized } => offers::read_first(read)
            .map(|()| visibility::request(state, ask, team, Visibility::Hide, minimized)),
        Intent::VisibilityWritten { attempt, panes } => {
            Ok(visibility::written(state, ask, team, attempt, panes))
        }
        Intent::Move { zones, target, how } => offers::read_first(read)
            .and_then(|()| move_released(state, ask, team, &zones, target, how, &panes)),
    };
    taken.unwrap_or_else(|refusal| {
        stay().run(Effect::Answer {
            ask,
            outcome: Outcome::Refused { refusal },
        })
    })
}

/// An intent that changes nothing, answered so.
fn unchanged(ask: AskId, lead: Option<PaneId>) -> Next<State, Effect> {
    stay().run(Effect::Answer {
        ask,
        outcome: Outcome::Unchanged { lead },
    })
}

/// `team`'s shape as a divider's or a corner's gesture leaves it, once the
/// shapes' file is read: the tree `lay` lays on the shape as it stands, with
/// the chrome held and the cell, if one is — a release needs it, an
/// equalize does not — reconciled with the team's members `panes` — the
/// even grid, if it is — its step the shape before it, which Undo takes
/// back. A gesture that lays no tree, or finds no chrome held, changes
/// nothing.
fn resized(
    state: &State,
    ask: AskId,
    team: &TeamId,
    panes: &[PaneId],
    lay: impl FnOnce(&Shape, &Chrome, Option<&CellFacts>) -> Option<Tree>,
) -> Result<Next<State, Effect>, Refusal> {
    offers::read_first(state.store.settled()).map(|()| {
        let current = state.shape_of(team, panes);
        let laid = state
            .chrome
            .as_ref()
            .and_then(|chrome| lay(&current, chrome, state.cell.as_ref()));
        let Some(tree) = laid else {
            return unchanged(ask, None);
        };
        let shape = state.reconciled(team, &Shape::Custom(tree), panes);
        let by = match &current {
            Shape::Custom(tree) if standard_focus(tree).is_some() => Change::ResizedFocus {
                original: tree.places(),
            },
            _ => Change::Resized,
        };
        reshape(state, ask, team, current, shape, by)
    })
}

/// The tile `zones` names, moved by its header, released on `target`'s
/// `how`, in `team`, whose members are `panes` — laid again on the team's
/// shape as it stands, by the rule its zone was laid by: a shape changed
/// since the zones were laid is moved as it is now. A pair either of which
/// is no member of the team, or stands on no tile of its picture, is
/// refused as gone; a half left under the least size, as no room. A
/// release where the tile stands already, one whose tree the team's
/// members reconcile to the shape as it stands, or one with no chrome or
/// cell held, changes nothing; any other makes the team's shape what its
/// tree reconciles to, as a divider's gesture does, its step the shape
/// before it and the tile moved — beside, or trading places.
fn move_released(
    state: &State,
    ask: AskId,
    team: &TeamId,
    zones: &ZonesAsk,
    target: PaneId,
    how: How,
    panes: &[PaneId],
) -> Result<Next<State, Effect>, Refusal> {
    let source = zones.source;
    if !panes.contains(&source) || !panes.contains(&target) {
        return Err(Refusal::PairGone);
    }
    let (Some(chrome), Some(cell)) = (state.chrome.as_ref(), state.cell.as_ref()) else {
        return Ok(unchanged(ask, None));
    };
    let current = state.shape_of(team, panes);
    let by = match how {
        How::Swap => Change::Swapped { pane: source },
        How::Left | How::Right | How::Above | How::Below => Change::Moved { pane: source },
    };
    let settle = |tree| state.reconciled(team, &Shape::Custom(tree), panes);
    let standing = Standing {
        shape: &current,
        settle: &settle,
    };
    match moved(&standing, chrome, cell, zones, target, how) {
        Moved::Shape(shape) => Ok(reshape(state, ask, team, current, shape, by)),
        Moved::Stays => Ok(unchanged(ask, None)),
        Moved::NoRoom => Err(Refusal::NoRoom),
        Moved::PairGone => Err(Refusal::PairGone),
    }
}

/// `team`'s shape, `current`, chosen to be `shape` `by` the person: the same
/// shape changes nothing and keeps the team's step; another is the team's,
/// its step `current` and what changed it.
fn reshape(
    state: &State,
    ask: AskId,
    team: &TeamId,
    current: Shape,
    shape: Shape,
    by: Change,
) -> Next<State, Effect> {
    if shape == current {
        let lead = match by {
            Change::LeadOthers { lead } => Some(lead),
            _ => None,
        };
        return unchanged(ask, lead);
    }
    let step = Step::Shape {
        before: current,
        by,
    };
    applied(state, ask, team, shape, step)
}

/// `team`'s row made `shape`, its step `step`: answered applied with what
/// its Undo takes back, and written if what goes to disk changed.
fn applied(
    state: &State,
    ask: AskId,
    team: &TeamId,
    shape: Shape,
    step: Step,
) -> Next<State, Effect> {
    let answer = Effect::Answer {
        ask,
        outcome: Outcome::Applied {
            step: UndoKind::of(&step),
        },
    };
    let mut next = state.clone();
    next.visibility.remove(team);
    rows::put(
        &mut next,
        team,
        Row {
            shape,
            undo: Some(step),
        },
    );
    settle(state, next, &doc_of(state), vec![answer])
}

/// Undo asked of `team`, whose step is `step`: taken back — the shape
/// before it, reconciled with the members now, or the members it minimised
/// shown again.
fn undo(state: &State, ask: AskId, team: &TeamId, step: Step) -> Next<State, Effect> {
    let shape = match step {
        Step::Shape { before, .. } => state.reconciled(team, &before, &state.panes_of(team)),
        Step::Minimized(panes) => {
            return visibility::request(state, ask, team, Visibility::Show, panes)
        }
    };
    let mut next = state.clone();
    next.visibility.remove(team);
    rows::put(&mut next, team, Row { shape, undo: None });
    let answer = Effect::Answer {
        ask,
        outcome: Outcome::Undone { unhide: Vec::new() },
    };
    settle(state, next, &doc_of(state), vec![answer])
}

/// A message the page feeds the machine, each member told whether it is
/// the lead.
#[derive(Clone, Debug, PartialEq)]
pub enum Feed {
    /// The page's chrome, as its cascade holds it.
    Chrome { chrome: Chrome },
    /// The page's deck as it `loaded`: every team's members.
    Deck { loaded: Load, rosters: Vec<Roster> },
    /// A team's members now; none — the team is gone.
    Roster(Roster),
}

/// What the page hears of the machine: the number of the last message it
/// took, whether the stage can open, any storage warning, and each team's shape.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "arrangement/")]
pub struct Snapshot {
    // Publication version on the scale of Framed.rev. Older snapshots omit it.
    #[ts(as = "Option<f64>", optional)]
    pub version: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub storage: Option<StorageIssue>,
    #[ts(type = "number")]
    pub seen: u64,
    pub read: bool,
    pub teams: Vec<TeamShape>,
}

/// A team's shape as the page hears it: whether the person arranged it
/// (`custom`), and its members' places — in its tree's order when arranged,
/// in the deck's otherwise; its `lead`, if it has one; how its ⋯ offers the
/// shape's items (`offers`); and what its Undo takes back (`undo`), if
/// anything.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "arrangement/")]
pub struct TeamShape {
    pub team: TeamId,
    pub custom: bool,
    pub places: Vec<PaneId>,
    pub lead: Option<PaneId>,
    pub offers: Offers,
    pub undo: Option<UndoKind>,
}

impl Snapshot {
    /// The publication for a subscription that last saw `previous`.
    pub fn changed(state: &State, version: u64, previous: Option<&State>) -> Option<Snapshot> {
        // On the temporary grid every page feed (chrome and rosters included)
        // advances seen. Cell measurements arrive separately. No saved tree
        // is available to edit yet. A retry alone changes none of these facts.
        if state.storage_issue() == Some(StorageIssue::RetryingRead)
            && previous.is_some_and(|last| {
                last.storage_issue() == Some(StorageIssue::RetryingRead)
                    && last.seen == state.seen
                    && last.cell == state.cell
                    && last.rev == state.rev
            })
        {
            return None;
        }
        Some(Self::of(state, version))
    }

    /// What the page hears of `state`.
    pub fn of(state: &State, version: u64) -> Snapshot {
        let teams = state
            .rosters
            .iter()
            .map(|(team, members)| {
                let row = state.rows.get(team);
                let panes = state.panes_of(team);
                let (custom, places) = match row.map(|row| &row.shape) {
                    Some(Shape::Custom(tree)) => (true, tree.places()),
                    Some(Shape::Even | Shape::Unreadable(_)) | None => (false, panes.clone()),
                };
                let step = row.and_then(|row| row.undo.as_ref());
                TeamShape {
                    team: team.clone(),
                    custom,
                    places,
                    lead: lead_of(members),
                    offers: offers(
                        state.store.settled(),
                        &state.shape_of(team, &panes),
                        members,
                        step,
                    ),
                    undo: step.map(UndoKind::of),
                }
            })
            .collect();
        Snapshot {
            version,
            storage: state.storage_issue(),
            seen: state.seen,
            read: state.read(),
            teams,
        }
    }
}
