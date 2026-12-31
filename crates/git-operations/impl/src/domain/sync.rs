//! An offered intent admits one sequence of contacts. Intermediate approvals
//! stay in the planner and never become grants for the review commands.
pub(crate) mod publication;

use super::wire::*;
use super::{Approval, Effect, Observed, OperationWrite, Reply, Selection};
use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;
use GitConflictOutcome as Outcome;
use GitFailure::{Busy, RemoteCancelled, Stale};
use GitSyncReason::{ChooseAccess, ChooseRemote};

mod pull;
mod push;
use pull::Pull;

pub(crate) struct Branch {
    pub name: String,
    pub head: String,
    pub push_remote: Option<String>,
    pub upstream: Option<Upstream>,
}

pub(crate) struct Upstream {
    pub remote: String,
    pub reference: String,
    pub tracking: String,
    pub present: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Inspection {
    Review,
    Direct(Direct),
    Integrate { kind: GitIntegrationKind },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Direct {
    Fetch { more: bool },
    Push { publish: bool },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Options {
    pub attempt: u64,
    pub offers: Option<Arc<Offers>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Offers {
    pub(crate) options: GitSyncOptions,
    steps: BTreeMap<String, Step>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Step {
    contact: Arc<GitContact>,
    receipt: String,
    action: Action,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Action {
    Fetch,
    Push { publish: bool },
    Pull(Box<Pull>),
}

impl GitSyncPreferences {
    pub(crate) fn valid(&self) -> bool {
        self.access.len() <= 64
            && self.remote.as_ref().is_none_or(|s| s.len() <= 255)
            && self.access.iter().enumerate().all(|(i, a)| {
                a.remote.len() <= 255
                    && a.address.len() <= 2048
                    && !self.access[..i].iter().any(|b| {
                        b.remote == a.remote && b.address == a.address && b.direction == a.direction
                    })
            })
    }

    fn preferred(&self, contact: &GitContact) -> bool {
        self.access
            .iter()
            .find(|p| {
                p.remote == contact.name
                    && p.direction == contact.direction
                    && p.address == contact.address
            })
            .map_or(contact.access == GitAccess::Anonymous, |p| {
                p.access == contact.access
            })
    }
}

impl Offers {
    pub(crate) fn fetch(
        scope: String,
        version: String,
        preferences: &GitSyncPreferences,
        upstream: Option<&str>,
        remotes: usize,
        contacts: impl Iterator<Item = (GitContact, String)>,
        all: String,
    ) -> Self {
        let mut options = GitSyncOptions {
            scope,
            version,
            fetch: vec![],
            pull: vec![],
            push: vec![],
            fetch_all: None,
        };
        let mut steps = BTreeMap::new();
        let chosen = preferences.remote.as_deref().or(upstream);
        for (contact, receipt) in contacts {
            let reason = if !preferences.preferred(&contact) {
                Some(ChooseAccess)
            } else if chosen.map_or(remotes != 1, |name| name != contact.name) {
                Some(ChooseRemote)
            } else {
                None
            };
            let intent_id = contact.token.clone();
            options.fetch.push(GitSyncOption {
                intent_id: intent_id.clone(),
                remote: contact.name.clone(),
                address: contact.address.clone(),
                access: contact.access,
                reference: None,
                primary: reason.is_none(),
                reason,
            });
            steps.insert(
                intent_id,
                Step {
                    contact: Arc::new(contact),
                    receipt,
                    action: Action::Fetch,
                },
            );
        }
        if remotes > 1
            && options
                .fetch
                .iter()
                .filter(|o| o.reason != Some(ChooseAccess))
                .count()
                == remotes
        {
            options.fetch_all = Some(all);
        }
        Self { options, steps }
    }

    fn has(&self, id: &str) -> bool {
        self.steps.contains_key(id) || self.options.fetch_all.as_deref() == Some(id)
    }

    fn claim(&self, id: String, receipt: String) -> Option<Run> {
        let mut steps: VecDeque<_> = if self.options.fetch_all.as_ref() == Some(&id) {
            self.options
                .fetch
                .iter()
                .filter(|o| o.reason != Some(ChooseAccess))
                .map(|o| self.steps.get(&o.intent_id).cloned())
                .collect::<Option<_>>()?
        } else {
            VecDeque::from([self.steps.get(&id)?.clone()])
        };
        // Multi-write commands keep the individual write IDs from the offer.
        // A command ID alone cannot prove that the last step finished.
        let first = steps.front()?;
        let sync = match first.action {
            Action::Pull(_) => Some(GitSyncReceipt::Pull { id: receipt }),
            Action::Fetch if steps.len() > 1 => Some(GitSyncReceipt::FetchAll {
                id: receipt,
                last: false,
            }),
            _ => {
                steps.front_mut()?.receipt = receipt;
                None
            }
        };
        Some(Run {
            id,
            sync,
            steps,
            result: GitSyncResult {
                outcome: Outcome::Empty,
                fetched: vec![],
                updated: 0,
                failure: None,
            },
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Run {
    id: String,
    sync: Option<GitSyncReceipt>,
    steps: VecDeque<Step>,
    result: GitSyncResult,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Writing {
    run: Run,
    change: Change,
    stopped: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Change {
    Tracking(u32),
    Push,
    Integrate,
    Current,
}

impl Run {
    pub(super) fn continuing(&self) -> bool {
        !self.result.fetched.is_empty()
    }

    pub(super) fn error(mut self, cause: GitFailure) -> Reply {
        if self.result.fetched.is_empty() {
            return Err(cause);
        }
        self.result.failure = Some(cause);
        self.result.outcome = Outcome::Partial;
        Ok(Observed::Synced(self.result))
    }

    fn advance(self, selected: &mut Selection, ask: u64, effects: &mut Vec<Effect>) {
        let Some(step) = self.steps.front() else {
            effects.push(Effect::Answer(ask, Ok(Observed::Synced(self.result))));
            return;
        };
        effects.push(Effect::InspectContact {
            ask,
            key: selected.key.clone(),
            target: selected.target.clone(),
            generation: selected.generation,
            plan: step.contact.clone(),
            inspection: match &step.action {
                Action::Pull(pull) => pull.inspection(),
                Action::Fetch => Inspection::Direct(Direct::Fetch {
                    more: self.steps.len() > 1,
                }),
                Action::Push { publish } => Inspection::Direct(Direct::Push { publish: *publish }),
            },
        });
        selected.planner.pending = Some(ask);
        selected.planner.direct = Some(self);
    }

    fn fetched(&mut self, count: u32) {
        let step = self.steps.front_mut().expect("active contact");
        self.result.fetched.push(step.contact.name.clone());
        self.result.updated += count;
        if let Action::Pull(pull) = &mut step.action {
            step.receipt = std::mem::take(&mut pull.receipt);
        } else {
            self.steps.pop_front();
        }
        if count > 0 {
            self.result.outcome = Outcome::Completed;
        }
    }

    fn validate(&mut self, result: Reply) -> Result<(Approval, Change), GitFailure> {
        let continuing = self.continuing();
        let step = self.steps.front_mut().ok_or(Stale)?;
        let current = &step.contact;
        let Observed::Approved(approval) = result? else {
            return Err(Stale);
        };
        let change = match &approval {
            Approval::Integration(plan) => {
                let Action::Pull(pull) = &step.action else {
                    return Err(Stale);
                };
                pull.check(plan, &current.scope)?
            }
            Approval::Push(plan) => {
                step.check_push(plan)?;
                Change::Push
            }
            Approval::Fetch(p)
                if p.contact == current.token
                    && p.scope == current.scope
                    && p.name == current.name
                    && (continuing || p.version == current.version)
                    && !p.prune
                    && p.changes.iter().all(|c| {
                        c.new.is_some()
                            && c.reference
                                .strip_prefix("refs/remotes/")
                                .and_then(|r| r.strip_prefix(&current.name))
                                .is_some_and(|r| r.starts_with('/'))
                    }) =>
            {
                match &mut step.action {
                    Action::Pull(pull) if !continuing => {
                        pull.tip = Some(p.tip.clone().ok_or(GitFailure::RemoteMissing)?);
                    }
                    Action::Fetch => (),
                    _ => return Err(Stale),
                }
                Change::Tracking(p.changes.len() as u32)
            }
            _ => return Err(Stale),
        };
        Ok((approval, change))
    }
}

impl Selection {
    pub(super) fn offer_sync(
        &mut self,
        version: &str,
        attempt: u64,
        preferences: &GitSyncPreferences,
    ) -> Result<(), GitFailure> {
        if self.planner.direct.is_some() || self.index.writing() {
            return Err(Busy);
        }
        if !self.comparison.matches(version) || attempt <= self.sync.attempt || !preferences.valid()
        {
            return Err(Stale);
        }
        self.sync.attempt = attempt;
        self.sync.offers = None;
        Ok(())
    }

    pub(super) fn start_sync(
        &mut self,
        ask: u64,
        version: String,
        id: String,
        receipt: String,
        effects: &mut Vec<Effect>,
    ) {
        let Some(offers) = self
            .sync
            .offers
            .take_if(|o| o.options.version == version && o.has(&id))
        else {
            effects.push(Effect::Answer(ask, Err(Stale)));
            return;
        };
        if self.planner.pending.is_some() || self.index.busy() {
            effects.push(Effect::Answer(ask, Err(Busy)));
        } else if let Some(run) = offers
            .claim(id, receipt)
            .filter(|_| self.comparison.matches(&version))
        {
            // Closing a preview can leave its grant behind. Only a valid
            // click supersedes it and releases any prepared transfer.
            self.planner.stop(Stale, effects);
            run.advance(self, ask, effects);
        } else {
            effects.push(Effect::Answer(ask, Err(Stale)));
        }
    }

    pub(super) fn cancel_sync(&mut self, id: &str, effects: &mut Vec<Effect>) {
        self.sync.offers.take_if(|o| o.has(id));
        if self.planner.direct.as_ref().is_some_and(|run| run.id == id) {
            self.planner.stop(RemoteCancelled, effects);
        }
    }

    pub(super) fn inspected(
        &mut self,
        ask: u64,
        result: Reply,
        effects: &mut Vec<Effect>,
    ) -> Option<Writing> {
        let mut run = self.planner.direct.take()?;
        self.planner.pending = None;
        let (plan, change) = match run.validate(result) {
            Ok((_, Change::Current)) => {
                effects.push(Effect::StopPlan);
                run.result.outcome = Outcome::Empty;
                effects.push(Effect::Answer(ask, Ok(Observed::Synced(run.result))));
                return None;
            }
            Err(GitFailure::RemoteAlreadyCurrent)
                if run
                    .steps
                    .front()
                    .is_some_and(|s| s.contact.direction == GitDirection::Push) =>
            {
                effects.push(Effect::StopPlan);
                effects.push(Effect::Answer(ask, Ok(Observed::Synced(run.result))));
                return None;
            }
            Ok((_, Change::Tracking(0))) => {
                effects.push(Effect::StopPlan);
                run.fetched(0);
                run.advance(self, ask, effects);
                return None;
            }
            Ok(pair) if self.index.begin_write(ask) => pair,
            other => {
                effects.push(Effect::StopPlan);
                effects.push(Effect::Answer(ask, run.error(other.err().unwrap_or(Busy))));
                return None;
            }
        };
        let id = run.steps.front()?.receipt.clone();
        let mut sync = run.sync.clone();
        if let Some(GitSyncReceipt::FetchAll { last, .. }) = &mut sync {
            *last = run.steps.len() == 1;
        }
        if change == Change::Integrate {
            effects.push(Effect::StopPlan);
        }
        effects.push(Effect::RunOperation {
            ask,
            key: self.key.clone(),
            target: self.target.clone(),
            generation: self.generation,
            request: OperationWrite::Start { id, plan, sync },
        });
        Some(Writing {
            run,
            change,
            stopped: false,
        })
    }
}

impl Writing {
    pub(super) fn cancel(&mut self, key: &str, id: &str) {
        if self.run.id == id
            && self
                .run
                .steps
                .front()
                .is_some_and(|s| s.contact.scope == key)
        {
            self.stopped = true;
        }
    }

    pub(super) fn finish(
        self,
        selected: Option<&mut Selection>,
        ask: u64,
        result: Result<Outcome, GitFailure>,
        effects: &mut Vec<Effect>,
    ) {
        let mut run = self.run;
        let reply = match (self.change, result) {
            (Change::Tracking(count), Ok(Outcome::Completed)) => {
                run.fetched(count);
                if run.steps.is_empty() {
                    Ok(Observed::Synced(run.result))
                } else if self.stopped {
                    run.error(RemoteCancelled)
                } else if let Some(selected) = selected {
                    run.advance(selected, ask, effects);
                    return;
                } else {
                    run.error(GitFailure::Revoked)
                }
            }
            (_, Ok(other)) => {
                run.result.outcome = other;
                Ok(Observed::Synced(run.result))
            }
            (_, Err(error)) => run.error(error),
        };
        effects.push(Effect::Answer(ask, reply));
    }
}
