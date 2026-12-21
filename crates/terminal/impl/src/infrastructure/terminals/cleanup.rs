//! A cleanup of the history of every terminal of the instance, as the person
//! asks it: each open terminal is asked once, by its feeder, whatever views
//! show it, and once every one has answered the history's worker tries once
//! more to remove what was left behind, and what remains is read from what it
//! publishes. The rules of what goes are the feeders' and the worker's; this
//! only gathers their answers.

use std::sync::{Arc, Mutex};

use keepdeck_lifecycle_api::SessionId;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::feeder::{ClearAnswer, Inbound, RetryAnswer};
use super::{Cleared, Retried, Terminals};
use crate::infrastructure::packer::{HistoryUsage, Packer};
use crate::infrastructure::render_loop::lock;

/// What a cleanup of every terminal does: always said, never assumed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "terminal/")]
pub enum Cleanup {
    /// Each terminal drops its oldest history whose records are on the disk,
    /// and the stuck files are tried again.
    Clear,
    /// The files whose removal failed are tried again, and nothing more: no
    /// line goes, however much was written since.
    Retry,
}

/// What one terminal answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "terminal/")]
pub enum Answered {
    Cleared { cleared: Cleared },
    Retried { retried: Retried },
}

/// One terminal open when the cleanup asked, and its answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "terminal/")]
pub struct SessionAnswer {
    pub session: SessionId,
    pub answer: Answered,
}

/// What a cleanup of every terminal came to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "terminal/")]
pub struct CleanupReport {
    /// Each terminal open when it was asked, with its answer.
    pub answers: Vec<SessionAnswer>,
    /// For a [`Cleanup::Clear`], whether at least one terminal left whole
    /// records on the disk older than its protected tail, behind history in
    /// memory alone: a cleanup partial for that reason of its own. None for
    /// a [`Cleanup::Retry`], which asks nothing of it.
    pub kept: Option<bool>,
    /// What the history files take after the worker's try, as it published
    /// it: what remains, with what waits for a read, what failed and what is
    /// retained. None when the worker takes no more work: nothing was tried
    /// there, and no remainder is known.
    pub usage: Option<HistoryUsage>,
}

/// The answers still to come, and who hears the report.
struct Gathering {
    left: usize,
    answers: Vec<SessionAnswer>,
    done: Option<Box<dyn FnOnce(CleanupReport) + Send>>,
}

impl Terminals {
    /// Cleans the history of every terminal of the instance up as `cleanup`
    /// says. The terminals open now are asked, each once; one opened later
    /// is not. Once each has answered, or closed, the worker tries once more
    /// to remove what is left behind, and `done` hears the report once, on
    /// whichever thread answered last or the worker's. A terminal's answer
    /// means it asked for its files to go, not that they went: what remains
    /// is what the worker published after its try. No lock is held while
    /// anyone is told.
    pub fn clean_history(
        &self,
        cleanup: Cleanup,
        done: impl FnOnce(CleanupReport) + Send + 'static,
    ) {
        let open: Vec<_> = lock(&self.table)
            .feeders
            .iter()
            .map(|(session, entry)| (*session, entry.inbox.clone()))
            .collect();
        let packer = Arc::clone(&self.common.packer);
        if open.is_empty() {
            finish(packer, cleanup, Vec::new(), Box::new(done));
            return;
        }
        let gathering = Arc::new(Mutex::new(Gathering {
            left: open.len(),
            answers: Vec::with_capacity(open.len()),
            done: Some(Box::new(done)),
        }));
        for (session, inbox) in open {
            let gathering = Arc::clone(&gathering);
            let packer = Arc::clone(&packer);
            let tell = move |answer: Answered| {
                heard(&gathering, packer, cleanup, SessionAnswer { session, answer })
            };
            // A feeder gone since drops the ask, which answers closed.
            let _ = match cleanup {
                Cleanup::Clear => inbox.send(Inbound::Clear(ClearAnswer::new(
                    move |cleared| tell(Answered::Cleared { cleared }),
                    Cleared::Closed,
                ))),
                Cleanup::Retry => inbox.send(Inbound::RetryRemovals(RetryAnswer::new(
                    move |retried| tell(Answered::Retried { retried }),
                    Retried::Closed,
                ))),
            };
        }
    }
}

/// One terminal's answer gathered; the last one has the worker try.
fn heard(
    gathering: &Mutex<Gathering>,
    packer: Arc<Packer>,
    cleanup: Cleanup,
    answer: SessionAnswer,
) {
    let last = {
        let mut gathering = lock(gathering);
        gathering.answers.push(answer);
        gathering.left = gathering.left.saturating_sub(1);
        if gathering.left > 0 {
            return;
        }
        gathering
            .done
            .take()
            .map(|done| (std::mem::take(&mut gathering.answers), done))
    };
    if let Some((answers, done)) = last {
        finish(packer, cleanup, answers, done);
    }
}

/// The worker tries once more to remove what is left behind, then `done`
/// hears the answers with what it published; at once, with no remainder, if
/// it takes no more work.
fn finish(
    packer: Arc<Packer>,
    cleanup: Cleanup,
    answers: Vec<SessionAnswer>,
    done: Box<dyn FnOnce(CleanupReport) + Send>,
) {
    let kept = (cleanup == Cleanup::Clear).then(|| {
        answers.iter().any(|answered| {
            matches!(
                answered.answer,
                Answered::Cleared {
                    cleared: Cleared::Applied { kept: true } | Cleared::Nothing { kept: true }
                }
            )
        })
    });
    // Shared by the job and the refusal: whichever runs takes it.
    let pending = Arc::new(Mutex::new(Some((answers, done))));
    let job = Arc::clone(&pending);
    let reader = Arc::clone(&packer);
    let queued = packer.retry_cleanup(move || {
        let taken = lock(&job).take();
        if let Some((answers, done)) = taken {
            done(CleanupReport {
                answers,
                kept,
                usage: Some(reader.history_usage()),
            });
        }
    });
    if !queued {
        let taken = lock(&pending).take();
        if let Some((answers, done)) = taken {
            done(CleanupReport {
                answers,
                kept,
                usage: None,
            });
        }
    }
}
