//! The lifecycle machine's handler: the only one that touches the world for
//! it. Every effect that takes time runs as blocking work under supervision —
//! its outcome, a panic included, comes back to the machine as an event of
//! its own attempt, because the framework recovers nothing.

use super::journal::DiskJournal;
use super::requester::PendingReplies;
use crate::domain::doors::{CreateError, Doors};
use crate::domain::machine::{Clean, Effect, Event, Warning};
use keepdeck_fsm_runtime::{supervised, Effects, Events};
use std::sync::Arc;
use std::time::Duration;

/// The log's line for a warning of the machine.
fn words(warning: &Warning) -> String {
    match warning {
        Warning::JournalNotWritten { op, attempt, error } => format!("{op}: the journal entry was not written ({error}) — attempt {attempt}"),
        Warning::JournalNotRemoved { op, error } => format!("{op}: the journal entry was not removed ({error}); the next launch finishes it"),
        Warning::NotSettled { rounds } => format!("the lifecycle machine did not settle in {rounds} rounds"),
        Warning::WorktreeRecovery { op, path, result } => format!("{op} worktree recovery {result:?} {}", path.as_str()),
        Warning::BranchesUnread { op, path, error } => format!("{op}: the branches of {} could not be read ({error})", path.as_str()),
        Warning::RegistrationOverdue { op } => format!("{op}: still waiting for a started session to register"),
        Warning::DeckWriteRefused { command } => format!("{}: the deck refused command {}", command.op, command.index),
        Warning::StepsFailed { op, failed } => format!("{op}: {failed} cleanup step(s) failed; left in the journal"),
        Warning::StepFailed { op, step, reason } => format!("{op}: {step:?} failed: {reason}"),
        Warning::StoresKept { op, reason } => format!("{op}: the stores kept data of gone workspaces: {reason}; the next launch tries again"),
        Warning::CreationUncertain { op, path, reason } => format!("{op}: worktree creation at {} is unresolved: {reason}", path.as_str()),
        Warning::WorktreeNotCreated { op, path, reason } => format!("{op}: the worktree of {} was not created: {reason}", path.as_str()),
        Warning::WorkspaceGone { op } => format!("{op}: its workspace is gone; nothing more is added to it"),
        Warning::SeatStrayed { command, panes } => {
            let panes: Vec<String> = panes.iter().map(ToString::to_string).collect();
            format!("{}: a seat's answer named panes it did not add, or one twice ({}); no start is owed by it", command.op, panes.join(", "))
        }
    }
}

pub struct Handler {
    doors: Arc<dyn Doors>,
    journal: DiskJournal,
    pending: PendingReplies,
}

impl Handler {
    pub fn new(doors: Arc<dyn Doors>, journal: DiskJournal, pending: PendingReplies) -> Handler {
        Handler { doors, journal, pending }
    }
}

/// How long a store's cleanup may take before its step is left owed.
const STORE_CLEAN_LIMIT: Duration = Duration::from_secs(30);

/// A cleanup step's clock. Git's steps have none, like every git command
/// that provisions — a large tree takes as long as it takes. A store's
/// forgetting waits on that store's lock behind its writers: past its limit
/// the step is left owed for the next launch, never counted as done.
fn clean_limit(how: &Clean) -> Option<Duration> {
    match how {
        Clean::Checkout { .. } | Clean::Unheld { .. } | Clean::BranchAt { .. } | Clean::TagHead { .. } => None,
        Clean::Disarm { .. } | Clean::Stores { .. } | Clean::Retain { .. } | Clean::Discard { .. } => Some(STORE_CLEAN_LIMIT),
    }
}

/// `work`, or a refusal once `limit` has passed. The work itself is not
/// cancelled: blocking work cannot be, and what it still does lands under
/// its store's lock like any write, to be found by the retry.
async fn bounded<T>(limit: Option<Duration>, work: impl std::future::Future<Output = Result<T, String>>) -> Result<T, String> {
    match limit {
        None => work.await,
        Some(limit) => tokio::time::timeout(limit, work)
            .await
            .unwrap_or_else(|_| Err(format!("not done within {} s; left owed", limit.as_secs()))),
    }
}

impl Effects<Effect, Event> for Handler {
    fn run(&mut self, effect: Effect, events: &Events<Event>) {
        match effect {
            Effect::ManageWorktree { op, request, recovering, protected } => {
                let doors = self.doors.clone();
                events.spawn(async move {
                    let result = supervised(move || Ok(doors.manage_worktree(&request.ticket, recovering, &protected)))
                        .await.unwrap_or(Ok(keepdeck_lifecycle_api::worktree::Status::Unknown));
                    Some(Event::WorktreeDone { op, result })
                });
            }
            Effect::Answer { ask, answer } => {
                // Nobody waiting is no error: the caller stopped waiting.
                self.pending.complete(ask, answer);
            }
            Effect::WriteJournal { op, attempt, entry } => {
                let journal = self.journal.clone();
                events.spawn(async move {
                    let result = supervised(move || journal.save(&entry).map_err(|e| e.to_string())).await;
                    Some(Event::JournalWritten { op, attempt, result })
                });
            }
            Effect::RemoveJournal { op, attempt, spent } => {
                let journal = self.journal.clone();
                events.spawn(async move {
                    let result = supervised(move || journal.remove(op, &spent).map_err(|e| e.to_string())).await;
                    Some(Event::JournalRemoved { op, attempt, result })
                });
            }
            Effect::InspectProject { op, check } => {
                let doors = self.doors.clone();
                events.spawn(async move {
                    let result = supervised(move || Ok(doors.inspect_project(&check))).await
                        .unwrap_or(Err(crate::domain::doors::InspectionError::Busy));
                    Some(Event::ProjectInspected { op, result })
                });
            }
            Effect::Probe { op, repo, path, branch, base } => {
                let doors = self.doors.clone();
                events.spawn(async move {
                    let probed = path.clone();
                    // A probe that fails says the place is taken: it is never
                    // handed out on a guess.
                    let result = supervised(move || Ok(doors.probe(&repo, &path, &branch, base.as_deref()))).await.unwrap_or(Err(crate::domain::doors::ProbeFailure::Unavailable));
                    Some(Event::Probed { op, path: probed, result })
                });
            }
            Effect::CreateWorktree { op, workspace, team, mut ticket, protected } => {
                let journal = self.journal.clone();
                let doors = self.doors.clone();
                events.spawn(async move {
                    let result = supervised(move || {
                        let outcome = doors.create_worktree(&ticket, &protected);
                        if let Ok(birth) = &outcome {
                            ticket.birth = Some(birth.clone());
                            journal.record(&crate::domain::journal::Receipt { op, workspace, team, ticket })
                                .map_err(|e| e.to_string())?;
                        }
                        Ok(outcome)
                    }).await
                        .unwrap_or_else(|reason| Err(CreateError::Uncertain { issue: crate::domain::journal::CreationIssue::Worker, reason }));
                    Some(Event::Created { op, result })
                });
            }
            Effect::VerifyCreated { op, ticket, protected } => {
                let doors = self.doors.clone();
                events.spawn(async move {
                    let result = supervised(move || doors.verify_created(&ticket, &protected)).await;
                    Some(Event::Verified { op, result })
                });
            }
            Effect::ReadBranches { op, repo, path } => {
                let doors = self.doors.clone();
                events.spawn(async move {
                    let read = path.clone();
                    let result = supervised(move || doors.read_branches(&repo, &path)).await;
                    Some(Event::BranchesRead { op, path: read, result })
                });
            }
            Effect::Clean { op, attempt, slot, step, how } => {
                let doors = self.doors.clone();
                events.spawn(async move {
                    let limit = clean_limit(&how);
                    let result = bounded(limit, supervised(move || Ok(doors.clean(&how)))).await
                        .unwrap_or_else(|error| Err(error.into()));
                    Some(Event::StepDone { op, attempt, slot, step, result })
                });
            }
            Effect::Stop { session } => self.doors.stop(session),
            Effect::Cancel { op, attempts } => {
                let doors = self.doors.clone();
                events.spawn(async move {
                    // A cancel that fails cannot say a process never started:
                    // every attempt is taken as started, and stopped by id.
                    let fallback = attempts.clone();
                    let started = supervised(move || Ok(doors.cancel(&attempts))).await.unwrap_or(fallback);
                    Some(Event::Cancelled { op, started })
                });
            }
            Effect::Warn { warning } => log::warn!("lifecycle: {}", words(&warning)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::dir::Dir;
    use crate::domain::ids::{OpId, WorkspaceId};
    use crate::domain::journal::Step;

    /// Each warning says in the log what the machine wrote there itself
    /// before its warnings were codes.
    #[test]
    fn each_warning_has_its_line_in_the_log() {
        let op = OpId(7);
        let path = Dir::new("/wt/kd-app-1");
        let lines = [
            (Warning::JournalNotWritten { op, attempt: 2, error: "disk full".into() }, "op-7: the journal entry was not written (disk full) — attempt 2"),
            (Warning::JournalNotRemoved { op, error: "read-only".into() }, "op-7: the journal entry was not removed (read-only); the next launch finishes it"),
            (Warning::NotSettled { rounds: 64 }, "the lifecycle machine did not settle in 64 rounds"),
            (Warning::BranchesUnread { op, path: path.clone(), error: "no reflog".into() }, "op-7: the branches of /wt/kd-app-1 could not be read (no reflog)"),
            (Warning::StepsFailed { op, failed: 2 }, "op-7: 2 cleanup step(s) failed; left in the journal"),
            (Warning::StepFailed { op, step: Step::Stores, reason: "locked".into() }, "op-7: Stores failed: locked"),
            (Warning::StoresKept { op, reason: "locked".into() }, "op-7: the stores kept data of gone workspaces: locked; the next launch tries again"),
            (Warning::WorktreeNotCreated { op, path, reason: "exists".into() }, "op-7: the worktree of /wt/kd-app-1 was not created: exists"),
            (Warning::WorkspaceGone { op }, "op-7: its workspace is gone; nothing more is added to it"),
        ];
        for (warning, line) in lines {
            assert_eq!(words(&warning), line);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_store_cleanup_past_its_limit_is_left_owed_and_a_git_step_has_no_clock() {
        let stuck = || std::future::pending::<Result<(), String>>();
        let stores = Clean::Stores { workspace: WorkspaceId("ws-a".into()) };
        let late = bounded(clean_limit(&stores), stuck()).await;
        assert!(late.unwrap_err().contains("left owed"));
        assert_eq!(bounded(clean_limit(&stores), async { Ok(()) }).await, Ok(()));
        let checkout = Clean::Unheld { target: Box::new(crate::domain::doors::UnheldTarget {
            repo: Dir::new("/repo"), common: None, path: Dir::new("/wt"), selection: "seen".into(),
            tag: None, discard: true, protected: Default::default(),
        }) };
        assert_eq!(clean_limit(&checkout), None);
        let slow_git = tokio::time::timeout(STORE_CLEAN_LIMIT * 10, bounded(None, stuck())).await;
        assert!(slow_git.is_err(), "still waited on, long past any store's limit");
    }
}
