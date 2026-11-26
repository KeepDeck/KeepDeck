//! What one board's life tells the page (§7): each state its machine
//! reaches, as the page needs it, on the tasks' one channel, until the life
//! is over — and then that it is. The stream of states keeps only the latest,
//! so the publisher may miss the ones between; it says what is new since
//! what it last sent.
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

use crate::domain::machine::{LoadFault, Notice, Stage, State};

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
}

/// Where a board's life stands, as the page shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase", tag = "kind")]
#[ts(export, export_to = "tasks/")]
pub enum BoardStage {
    Loading,
    /// The board could not be read whole.
    Unreadable { fault: LoadFault },
    Ready,
    /// The boards are being turned off: what was taken is being written,
    /// and nothing new is taken.
    Retiring,
    /// The workspace was forgotten: the board is being deleted.
    Forgetting,
}

impl BoardStage {
    /// How the page shows `stage`; a life over is shown no more.
    fn of(stage: &Stage) -> Option<BoardStage> {
        match stage {
            Stage::Loading { .. } => Some(BoardStage::Loading),
            Stage::Unreadable { fault, .. } => Some(BoardStage::Unreadable { fault: fault.clone() }),
            Stage::Ready(_) => Some(BoardStage::Ready),
            Stage::Retiring { .. } => Some(BoardStage::Retiring),
            Stage::Forgetting(_) => Some(BoardStage::Forgetting),
            Stage::Done { .. } => None,
        }
    }
}

/// Where the tasks' messages go: to the page, while one listens. Sending
/// neither waits nor fails — with nobody listening a message is dropped — so
/// a board's life ends whether or not a page hears it. Messages reach the
/// page in the order their sends returned, whichever task made them: one
/// life's last comes before the next life's first.
pub trait Sink: Send + Sync {
    fn send(&self, message: Published);
}

/// Publishes one board's life from its machine's `states`, until the life
/// is over — the machine at `Done`, or gone — and then that it is gone.
/// Returns once `Gone` is handed to `sink`: only then may the instance be
/// let go, so a message of the life never comes after it.
pub async fn publish(mut states: watch::Receiver<At<State>>, sink: Arc<dyn Sink>) {
    let (ws, life) = {
        let at = states.borrow();
        (at.value.ws.clone(), at.value.life)
    };
    let mut sent = Sent::default();
    loop {
        let (messages, over) = {
            let at = states.borrow_and_update();
            (sent.next(&at), matches!(at.value.stage, Stage::Done { .. }))
        };
        for message in messages {
            sink.send(message);
        }
        if over || states.changed().await.is_err() {
            break;
        }
    }
    sink.send(Published::Gone { ws, life });
}

/// What the page was last sent of a board's life.
#[derive(Debug, Default)]
struct Sent {
    stage: Option<BoardStage>,
    /// The number of the last change withdrawn it was told of.
    notice: u64,
}

impl Sent {
    /// What to send of the state `at`: the stage if it is not the one the
    /// page shows, then the changes withdrawn since. A life over sends the
    /// changes withdrawn, and its stage no more.
    fn next(&mut self, at: &At<State>) -> Vec<Published> {
        let state = &at.value;
        let mut messages = Vec::new();
        if let Some(stage) = BoardStage::of(&state.stage).filter(|stage| self.stage.as_ref() != Some(stage)) {
            messages.push(Published::Board { ws: state.ws.clone(), life: state.life, version: at.version, stage: stage.clone() });
            self.stage = Some(stage);
        }
        let notices: Vec<Notice> = state.notices.iter().filter(|notice| notice.id > self.notice).cloned().collect();
        if let Some(last) = notices.last() {
            self.notice = last.id;
            messages.push(Published::Withdrawn { ws: state.ws.clone(), life: state.life, notices });
        }
        messages
    }
}

#[cfg(test)]
mod tests;
