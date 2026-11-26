//! What one board's life tells the page (§7): each state its machine
//! reaches, as the page needs it, on the tasks' one channel, until the life
//! is over — and then that it is. The stream of states keeps only the latest,
//! so the publisher may miss the ones between; it says what is new since
//! what it last sent.
//!
//! A `Board` starts the page's view of a life over: with the board whole in
//! a stage that holds one. A `Delta` carries a held view on, from the state
//! it was last sent at to this one: the page applies it only to its view of
//! the same life standing exactly at its `from`. Every message names the
//! machine's state version; the board's own revision, the one an intent's
//! answer names, travels with a held board.
//!
//! On the one channel every message of a life comes before its `Gone`, and a
//! life's `Gone` before any message of the next: the registry starts a new
//! life only once the old one is let go, after `publish` returned. So a page
//! that drops what comes for a life it has seen gone drops nothing current.
//! Lives only rise for a workspace in a run, so dropping what names a lower
//! life than the one the page holds does not even need that order.

use std::sync::Arc;

use keepdeck_fsm_runtime::At;
use serde::Serialize;
use tokio::sync::watch;
use ts_rs::TS;

use super::delta::{Changes, Shown, Snapshot};
use super::hub::Hub;
use crate::domain::board::Board;
use crate::domain::machine::{LoadFault, Notice, Saving, Stage, State, Store};
use crate::infrastructure::base::BaseFacts;

/// What the tasks publish on their one channel.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase", tag = "kind")]
#[ts(export, export_to = "tasks/")]
pub enum Published {
    /// A board's life where it stands, as of its state `version` — which
    /// rises with every state of the life: the page's view of the board
    /// starts here, or starts over.
    Board {
        ws: String,
        #[ts(type = "number")]
        life: u64,
        #[ts(type = "number")]
        version: u64,
        stage: BoardStage,
    },
    Delta(Box<Delta>),
    /// Changes withdrawn after their callers heard them taken, each told
    /// once. They are no part of the board's view, so they need no version
    /// and no view to land on: they are told whether or not the page holds
    /// the board — of a life seen only at its end too.
    Withdrawn {
        ws: String,
        #[ts(type = "number")]
        life: u64,
        notices: Vec<Notice>,
    },
    /// The board's life is over: the page lets go of its view of it.
    Gone {
        ws: String,
        #[ts(type = "number")]
        life: u64,
    },
    /// The store as its facts say: read while the boards are on — before the
    /// first turn-on the facts are no store's yet, and after a turn-off they
    /// are the last known. It says nothing of the switch.
    Store { store: Store },
}

/// Where a board's life stands, as the page shows it: whole, in a stage
/// that holds the board.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase", tag = "kind")]
#[ts(export, export_to = "tasks/")]
pub enum BoardStage {
    Loading,
    /// The board could not be read whole.
    Unreadable { fault: LoadFault },
    Ready { board: Box<Snapshot> },
    /// The boards are being turned off: what was taken is being written,
    /// and nothing new is taken.
    Retiring { board: Box<Snapshot> },
    /// The workspace was forgotten: the board is being deleted.
    Forgetting,
}

/// What changed in a held view of a board's life from its state `from` to
/// its state `to`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "tasks/")]
pub struct Delta {
    pub ws: String,
    #[ts(type = "number")]
    pub life: u64,
    #[ts(type = "number")]
    pub from: u64,
    #[ts(type = "number")]
    pub to: u64,
    /// The board's revision at `to`.
    #[ts(type = "number")]
    pub rev: u64,
    /// The boards began to be turned off: the view is retiring from here —
    /// the one move a held view makes and stays held.
    pub retiring: bool,
    #[serde(flatten)]
    #[ts(flatten)]
    pub changes: Changes,
}

/// How far a life has been shown to the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Showing {
    /// Nothing of it yet.
    Nothing,
    /// Every state of it up to `version` handed to the hub once it had the
    /// page that subscribed in `epoch`.
    Upto { epoch: u64, version: u64 },
    /// Its publisher broke: the page is shown nothing more of it.
    Broke,
}

impl Showing {
    /// Whether the page that subscribed in `epoch` has been handed the life
    /// at `version`, or will be shown nothing more of it.
    pub fn settles(self, epoch: u64, version: u64) -> bool {
        match self {
            Showing::Nothing => false,
            Showing::Upto { epoch: shown, version: up } => shown >= epoch && up >= version,
            Showing::Broke => true,
        }
    }
}

/// Publishes one board's life from its machine's `states`, until the life
/// is over — the machine at `Done`, or gone — and then that it is gone,
/// telling `showing` how far it has shown it. A page subscribing meanwhile
/// is told the life all over, its board whole. Returns once `Gone` is handed
/// to `hub`: only then may the instance be let go, so a message of the life
/// never comes after it.
pub async fn publish(mut states: watch::Receiver<At<State>>, hub: Arc<Hub>, showing: Arc<watch::Sender<Showing>>) {
    // Taken before the first word: a page that subscribes after it is told
    // over again.
    let mut epoch = hub.epoch();
    let mut page = *epoch.borrow_and_update();
    let mut sent = {
        let at = states.borrow();
        Sent::of(&at.value)
    };
    loop {
        // What is needed is taken under the borrow and worked on outside
        // it: the machine publishes its next state meanwhile.
        let (seen, over) = {
            let at = states.borrow_and_update();
            (Seen::of(&at, sent.notice), matches!(at.value.stage, Stage::Done { .. }))
        };
        let version = seen.version;
        for message in sent.next(seen) {
            hub.send(message);
        }
        // The life over shows the page no board: it is not said shown, so a
        // state met before it and never shown stays unshown.
        if over {
            break;
        }
        showing.send_replace(Showing::Upto { epoch: page, version });
        tokio::select! {
            // A page subscribed is heeded before a state: what is sent next
            // goes to it, so it is told the life over first — and what is
            // said shown is then said of it.
            biased;
            // The hub holds its sender as long as this holds the hub.
            // The view started over with the state as it is now.
            _ = epoch.changed() => {
                page = *epoch.borrow_and_update();
                sent.start_over();
            }
            changed = states.changed() => {
                if changed.is_err() {
                    break;
                }
            }
        }
    }
    hub.send(Published::Gone { ws: sent.ws, life: sent.life });
}

/// Tells the page the store as its `facts` say: at once, at each change of
/// it, and all over to a page that subscribes — the one sender of it, so
/// no older word lands after a newer. Ends with the base.
pub async fn publish_store(mut facts: watch::Receiver<BaseFacts>, hub: Arc<Hub>) {
    let mut epoch = hub.epoch();
    epoch.mark_unchanged();
    let mut told = None;
    loop {
        let store = facts.borrow_and_update().store;
        if told != Some(store) {
            hub.send(Published::Store { store });
            told = Some(store);
        }
        tokio::select! {
            changed = facts.changed() => {
                if changed.is_err() {
                    return;
                }
            }
            // The hub holds its sender as long as this holds the hub.
            _ = epoch.changed() => {
                epoch.mark_unchanged();
                told = None;
            }
        }
    }
}

/// What the publisher takes of a state under its borrow.
struct Seen {
    version: u64,
    stage: Shows,
    /// The changes withdrawn it has not told yet.
    notices: Vec<Notice>,
}

/// What a stage shows the page.
enum Shows {
    Loading,
    Unreadable(LoadFault),
    Held { board: Board, rev: u64, saving: Saving, retiring: bool },
    Forgetting,
    Over,
}

impl Seen {
    fn of(at: &At<State>, told: u64) -> Seen {
        let state = &at.value;
        let held = |held: &crate::domain::machine::Held, retiring| Shows::Held {
            board: held.data.clone(),
            rev: held.rev,
            saving: Saving::of(held, &state.facts),
            retiring,
        };
        let stage = match &state.stage {
            Stage::Loading { .. } => Shows::Loading,
            Stage::Unreadable { fault, .. } => Shows::Unreadable(fault.clone()),
            Stage::Ready(board) => held(board, false),
            Stage::Retiring { held: board, .. } => held(board, true),
            Stage::Forgetting(_) => Shows::Forgetting,
            Stage::Done { .. } => Shows::Over,
        };
        let notices = state.notices.iter().filter(|notice| notice.id > told).cloned().collect();
        Seen { version: at.version, stage, notices }
    }
}

/// The stage the page was last shown.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Kind {
    Loading,
    Unreadable(LoadFault),
    Ready,
    Retiring,
    Forgetting,
}

/// What the page was last sent of a board's life.
#[derive(Debug)]
struct Sent {
    ws: String,
    life: u64,
    /// The state version its view stands at.
    version: u64,
    stage: Option<Kind>,
    /// The held board it was shown, while one is.
    shown: Option<Shown>,
    /// The number of the last change withdrawn it was told of.
    notice: u64,
}

impl Sent {
    fn of(state: &State) -> Sent {
        Sent { ws: state.ws.clone(), life: state.life, version: 0, stage: None, shown: None, notice: 0 }
    }

    /// A new page, which holds nothing of the life: the next word starts its
    /// view over. Changes withdrawn before it came are not told again.
    fn start_over(&mut self) {
        self.stage = None;
        self.shown = None;
    }

    /// What to send of `seen`: the view started over when it shows another
    /// stage than the page's — whole, in a held one — or carried on by what
    /// changed; then the changes withdrawn since. A life over sends the
    /// changes withdrawn, and its stage no more.
    fn next(&mut self, seen: Seen) -> Vec<Published> {
        let mut messages = Vec::new();
        match seen.stage {
            Shows::Held { board, rev, saving, retiring } => {
                let next = Shown::of(board, rev, saving, self.shown.as_ref());
                let kind = if retiring { Kind::Retiring } else { Kind::Ready };
                match self.shown.as_ref().filter(|_| matches!(self.stage, Some(Kind::Ready | Kind::Retiring))) {
                    Some(shown) => {
                        let changes = shown.changes(&next);
                        let now_retiring = kind == Kind::Retiring && self.stage == Some(Kind::Ready);
                        // A revision rises only with what changes a view: an
                        // intent taken, or a team pruned.
                        if !changes.is_empty() || now_retiring {
                            let delta = Delta { ws: self.ws.clone(), life: self.life, from: self.version, to: seen.version, rev: next.rev(), retiring: now_retiring, changes };
                            messages.push(Published::Delta(Box::new(delta)));
                            self.version = seen.version;
                        }
                    }
                    None => {
                        let board = Box::new(next.snapshot());
                        let stage = if retiring { BoardStage::Retiring { board } } else { BoardStage::Ready { board } };
                        messages.push(self.board(seen.version, stage));
                    }
                }
                self.shown = Some(next);
                self.stage = Some(kind);
            }
            Shows::Loading => self.show(&mut messages, seen.version, Kind::Loading, BoardStage::Loading),
            Shows::Unreadable(fault) => {
                self.show(&mut messages, seen.version, Kind::Unreadable(fault.clone()), BoardStage::Unreadable { fault });
            }
            Shows::Forgetting => self.show(&mut messages, seen.version, Kind::Forgetting, BoardStage::Forgetting),
            Shows::Over => self.shown = None,
        }
        if let Some(last) = seen.notices.last() {
            self.notice = last.id;
            messages.push(Published::Withdrawn { ws: self.ws.clone(), life: self.life, notices: seen.notices });
        }
        messages
    }

    /// The view started over at a stage that holds no board, unless the page
    /// is shown it already.
    fn show(&mut self, messages: &mut Vec<Published>, version: u64, kind: Kind, stage: BoardStage) {
        self.shown = None;
        if self.stage.as_ref() != Some(&kind) {
            messages.push(self.board(version, stage));
            self.stage = Some(kind);
        }
    }

    fn board(&mut self, version: u64, stage: BoardStage) -> Published {
        self.version = version;
        Published::Board { ws: self.ws.clone(), life: self.life, version, stage }
    }
}

#[cfg(test)]
mod tests;
