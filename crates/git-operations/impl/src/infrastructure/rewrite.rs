//! Execute only a freshly approved plan. A running receipt has no resumable
//! marker. Only a deliberate stop grants another read of the private file.
use super::{
    conflict_action::failure,
    journal::{Journal, Pending},
};
use crate::domain::{
    rewrite::{self, Cursor, Effect, Event, Phase},
    wire::{
        GitConflictOutcome as Outcome, GitFailure as Failure, GitIntegrationPlan, GitRewritePlan,
        GitRewriteResume, GitRewriteStatus as Status,
    },
};
use keepdeck_git::{
    checkout::Checkout,
    operation::{
        plan,
        rewrite::{Point, Replay},
    },
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Checkpoint {
    id: String,
    plan: GitIntegrationPlan,
    cursor: Cursor,
    tip: String,
    proof: [u8; 32],
}

fn replay<'a>(checkout: &'a Checkout, plan: &'a GitIntegrationPlan) -> Replay<'a> {
    Replay {
        checkout,
        branch: &plan.branch,
        original: &plan.head,
    }
}

// An unstaged deletion has no worktree file stamp. Reject it both at
// confirmation and immediately before the destructive read-tree.
fn reset_safe(checkout: &Checkout, point: &Point) -> bool {
    keepdeck_git::snapshot::read_for_index(checkout).is_ok_and(|snap| {
        snap.version == point.version
            && snap.status.entries.iter().all(|e| match &e.kind {
                keepdeck_git::status::StatusKind::Unmerged(conflict) => conflict.worktree_mode != 0,
                keepdeck_git::status::StatusKind::Untracked => false,
                _ => e.unstaged == '.',
            })
    })
}

impl Checkpoint {
    fn save(&self, journal: &Journal, checkout: &Checkout) -> Result<[u8; 32], Failure> {
        let bytes = serde_json::to_vec(self).map_err(|_| Failure::IndexJournal)?;
        journal
            .save_rewrite(checkout, &bytes)
            .map_err(|_| Failure::IndexJournal)
    }

    fn load(
        journal: &Journal,
        checkout: &Checkout,
        version: &str,
    ) -> Result<Option<(Self, Point, [u8; 32])>, Failure> {
        let Some((id, digest)) = journal
            .rewrite_marker(checkout)
            .map_err(|_| Failure::IndexJournal)?
        else {
            return Ok(None);
        };
        let digest = digest.ok_or(Failure::Stale)?;
        let bytes = journal
            .load_rewrite(checkout, digest)
            .map_err(|_| Failure::IndexJournal)?;
        let saved: Self = serde_json::from_slice(&bytes).map_err(|_| Failure::IndexJournal)?;
        if saved.id != id || !saved.cursor.paused() || saved.plan.rewrite.is_none() {
            return Err(Failure::Stale);
        }
        let point = replay(checkout, &saved.plan)
            .observe(&saved.tip)
            .map_err(failure)?;
        if point.version != version {
            return Err(Failure::Stale);
        }
        Ok(Some((saved, point, digest)))
    }

    fn status(&self, checkout: &Checkout, point: &Point) -> Option<Status> {
        let plan = self.plan.rewrite.as_ref()?;
        let cursor = self.cursor;
        let group = plan.groups.get(cursor.group)?;
        Some(Status::Paused {
            id: self.id.clone(),
            branch: self.plan.branch.clone(),
            target: self.plan.target.clone(),
            group: cursor.group as u32 + 1,
            total: plan.groups.len() as u32,
            oid: group.members.get(cursor.member)?.clone(),
            message: group.message.clone(),
            conflict: cursor.phase == Phase::Conflict,
            can_abort: point.proof == self.proof && reset_safe(checkout, point),
            can_continue: point.staged_only && !point.conflict,
        })
    }
}

pub(super) fn status(journal: &Journal, checkout: &Checkout, version: &str) -> Option<Status> {
    match Checkpoint::load(journal, checkout, version) {
        Ok(None) => None,
        Ok(Some((saved, point, _))) => {
            Some(saved.status(checkout, &point).unwrap_or(Status::Unknown))
        }
        Err(_) => Some(Status::Unknown),
    }
}

pub(super) fn initial(
    checkout: &Checkout,
    version: &str,
    target: &str,
    reference: Option<&str>,
    steps: Option<Vec<crate::domain::wire::GitRewriteStep>>,
) -> Result<(plan::Plan, GitRewritePlan), Failure> {
    let (plan, messages) = plan::rewrite(checkout, version, target, reference).map_err(failure)?;
    let originals = plan
        .commits
        .iter()
        .map(|row| row.oid.as_str())
        .zip(messages.iter().map(String::as_str));
    let approved = rewrite::arrange(originals, steps)?;
    Ok((plan, approved))
}

pub(super) struct Resume {
    pub id: String,
    pub message: Option<String>,
    pub abort: bool,
}

impl Resume {
    pub(super) fn preview(
        self,
        journal: &Journal,
        checkout: &Checkout,
        version: &str,
        target: &str,
    ) -> Result<(plan::Plan, GitRewritePlan, Cursor, Point, [u8; 32]), Failure> {
        let (mut saved, point, digest) =
            Checkpoint::load(journal, checkout, version)?.ok_or(Failure::Stale)?;
        if self.id != saved.id || saved.plan.target != target {
            return Err(Failure::Stale);
        }
        let mut plan = saved.plan.rewrite.take().ok_or(Failure::Stale)?;
        saved.cursor.resume(
            &mut plan,
            self.abort,
            self.message,
            saved.proof == point.proof && (!self.abort || reset_safe(checkout, &point)),
            !point.conflict && point.staged_only,
        )?;
        let mut stamp = Sha256::new();
        stamp.update(digest);
        stamp.update(point.proof);
        plan.resume = Some(GitRewriteResume {
            id: self.id,
            group: saved.cursor.group as u32 + 1,
            abort: self.abort,
            stamp: format!("{:x}", stamp.finalize()),
        });
        Ok(((&saved.plan).into(), plan, saved.cursor, point, saved.proof))
    }
}

pub(super) fn run(
    journal: &Journal,
    checkout: &Checkout,
    id: String,
    approved: &GitIntegrationPlan,
) -> Result<Outcome, Failure> {
    let plan = approved.rewrite.as_ref().ok_or(Failure::Stale)?;
    let git = replay(checkout, approved);
    let mut saved = Checkpoint {
        id: id.clone(),
        plan: approved.clone(),
        cursor: Cursor::default(),
        tip: approved.head.clone(),
        proof: [0; 32],
    };
    // Tokens are process-local capabilities and never part of recovery.
    saved.plan.scope.clear();
    saved.plan.token.clear();
    let mut paused = None;
    let event = if let Some(resume) = &plan.resume {
        let message = if resume.abort {
            None
        } else {
            Some(
                plan.groups
                    .get(resume.group.saturating_sub(1) as usize)
                    .ok_or(Failure::Stale)?
                    .message
                    .clone(),
            )
        };
        let (now, revised, cursor, point, proof) = Resume {
            id: resume.id.clone(),
            abort: resume.abort,
            message,
        }
        .preview(journal, checkout, &approved.version, &approved.target)?;
        if now != approved.into() || &revised != plan {
            return Err(Failure::Stale);
        }
        saved.cursor = cursor;
        saved.id = resume.id.clone();
        saved.tip = point.tip.clone();
        saved.proof = proof;
        paused = Some(point);
        Event::Resume {
            abort: resume.abort,
        }
    } else {
        if journal
            .rewrite_marker(checkout)
            .map_err(|_| Failure::IndexJournal)?
            .is_some()
        {
            return Err(Failure::Busy);
        }
        let (now, checked) = initial(
            checkout,
            &approved.version,
            &approved.target,
            approved.reference.as_deref(),
            Some(plan.steps.clone()),
        )?;
        if now != approved.into() || &checked != plan {
            return Err(Failure::Stale);
        }
        let members = plan
            .groups
            .iter()
            .flat_map(|group| group.members.iter().cloned())
            .collect::<Vec<_>>();
        git.prepare(&approved.version, &approved.target, &members)
            .map_err(failure)?;
        Event::Start
    };
    let receipt = journal
        .begin_integration(checkout, id, approved)
        .map_err(|_| Failure::IndexJournal)?;
    let execute = || {
        saved.save(journal, checkout)?;
        let point = match paused {
            Some(point) => point,
            None => git
                .detach(&approved.version, &approved.target)
                .map_err(failure)?,
        };
        saved.drive(journal, receipt, &git, plan, point, event)
    };
    // From this point on the receipt is authoritative even on a lost reply.
    Ok(execute().unwrap_or(Outcome::Unknown))
}

impl Checkpoint {
    fn drive(
        mut self,
        journal: &Journal,
        receipt: Pending<'_>,
        git: &Replay<'_>,
        plan: &GitRewritePlan,
        mut point: Point,
        mut event: Event,
    ) -> Result<Outcome, Failure> {
        loop {
            let next = rewrite::update(plan, self.cursor, event);
            self.cursor = next.state.ok_or(Failure::Stale)?;
            let group = plan.groups.get(self.cursor.group).ok_or(Failure::Stale)?;
            let previous = self.proof;
            self.tip.clone_from(&point.tip);
            self.proof = point.proof;
            let digest = self.save(journal, git.checkout)?;
            event = match next.effects.first().ok_or(Failure::Stale)? {
                Effect::Apply => {
                    point = git
                        .apply(
                            &point,
                            group
                                .members
                                .get(self.cursor.member)
                                .ok_or(Failure::Stale)?,
                        )
                        .map_err(failure)?;
                    Event::Applied {
                        conflict: point.conflict,
                    }
                }
                Effect::Commit => {
                    point = git
                        .commit(
                            &point,
                            group.members.first().ok_or(Failure::Stale)?,
                            &group.message,
                        )
                        .map_err(failure)?;
                    Event::Committed
                }
                Effect::Pause => {
                    receipt
                        .stopped(Some(digest))
                        .map_err(|_| Failure::IndexJournal)?;
                    return Ok(if point.conflict {
                        Outcome::Conflict
                    } else {
                        Outcome::Paused
                    });
                }
                action => {
                    match action {
                        Effect::Publish => git.publish(&point),
                        Effect::Restore if reset_safe(git.checkout, &point) => {
                            git.restore(&point, previous)
                        }
                        Effect::Restore => return Err(Failure::Stale),
                        _ => unreachable!(),
                    }
                    .map_err(failure)?;
                    journal
                        .clear_rewrite(git.checkout)
                        .map_err(|_| Failure::IndexJournal)?;
                    receipt.finish(true).map_err(|_| Failure::IndexJournal)?;
                    return Ok(Outcome::Completed);
                }
            };
        }
    }
}
