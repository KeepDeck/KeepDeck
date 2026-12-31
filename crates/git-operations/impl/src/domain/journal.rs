//! Durable facts about index and ref publication. Observation after a
//! restart cannot identify the writer and never starts another write.
use super::wire::{
    GitCommitIndexStatus, GitIndexAction, GitIndexRecovery, GitIndexStatus, GitSyncReceipt,
};
use keepdeck_fsm::{stay, to, Next};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub(crate) type Digest = [u8; 32];
const LIMIT: usize = 128;
pub(crate) const PUSH_REF_BYTES: usize = 4096;
// Milliseconds since the epoch, up to the last representable JS Date.
const LAST_DATE: u64 = 8_640_000_000_000_000;

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub(crate) struct Ledger(Vec<Record>);

#[derive(Clone, Debug, Deserialize, Serialize)]
pub(crate) struct Record {
    pub(crate) id: String,
    pub(crate) at: u64,
    // Keep the original field names and order for version 1 checksums.
    #[serde(flatten)]
    pub(crate) operation: Operation,
    checkout: Digest,
    context: Digest,
    original: Option<Digest>,
    phase: Phase,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    previous_head: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(untagged, deny_unknown_fields)]
pub(crate) enum Operation {
    Index {
        action: GitIndexAction,
        count: u32,
        lines: bool,
    },
    Push {
        push: String,
        destination: String,
        reference: Box<str>,
        before: Option<String>,
        after: Option<String>,
    },
    Fetch {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sync: Option<Box<GitSyncReceipt>>,
        fetch: String,
        destination: String,
        after: Digest,
    },
    Submodule {
        submodule: bool,
        oid: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        path: Option<String>,
    },
    Discard {
        discard: super::wire::GitDiscardKind,
        point: String,
    },
    Reset {
        reset: super::wire::GitResetKind,
        mode: super::wire::GitResetMode,
        before: String,
        after: String,
        point: String,
    },
    Stash {
        stash: super::wire::GitStashKind,
        oid: String,
    },
    Tag {
        delete_tag: bool,
    },
    Remote {
        remote: super::wire::GitRemoteKind,
    },
    Branch {
        branch: super::wire::GitBranchKind,
        head: Option<String>,
        target: String,
    },
    Integration {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sync: Option<Box<GitSyncReceipt>>,
        integration: super::wire::GitIntegrationKind,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rewrite: Option<String>,
        head: String,
        target: String,
    },
    Conflict {
        conflict: super::wire::GitConflictAction,
    },
    Commit {
        oid: String,
        tree: String,
        after: Digest,
    },
}

impl Operation {
    fn supersedes(&self, earlier: &Self) -> bool {
        match (self, earlier) {
            (
                Self::Push { .. }
                | Self::Fetch { .. }
                | Self::Discard { .. }
                | Self::Reset { .. }
                | Self::Stash { .. }
                | Self::Submodule { .. }
                | Self::Tag { .. }
                | Self::Remote { .. }
                | Self::Integration { .. }
                | Self::Branch { .. },
                _,
            ) => false,
            // The same action can refer to another file or a later stop.
            (Self::Conflict { .. }, _) => false,
            _ => std::mem::discriminant(self) == std::mem::discriminant(earlier),
        }
    }

    fn valid(&self) -> bool {
        match self {
            Self::Branch { head, target, .. } => {
                matches!(target.len(), 40 | 64)
                    && target.bytes().all(|b| b.is_ascii_hexdigit())
                    && head.as_ref().is_none_or(|oid| {
                        oid.len() == target.len() && oid.bytes().all(|b| b.is_ascii_hexdigit())
                    })
            }
            Self::Push {
                push,
                destination,
                reference,
                before,
                after,
            } => {
                [push, destination]
                    .iter()
                    .all(|d| d.len() == 64 && d.bytes().all(|b| b.is_ascii_hexdigit()))
                    && reference.len() <= PUSH_REF_BYTES
                    && !reference.chars().any(char::is_control)
                    && before != after
                    && match (before, after) {
                        (Some(a), Some(b)) => {
                            reference.starts_with("refs/heads/") && a.len() == b.len()
                        }
                        _ => {
                            reference.starts_with("refs/tags/")
                                || reference.starts_with("refs/heads/")
                        }
                    }
                    && before.iter().chain(after).all(|oid| {
                        matches!(oid.len(), 40 | 64) && oid.bytes().all(|b| b.is_ascii_hexdigit())
                    })
            }
            Self::Fetch {
                fetch, destination, ..
            } => [fetch, destination]
                .iter()
                .all(|hash| hash.len() == 64 && hash.bytes().all(|c| c.is_ascii_hexdigit())),
            Self::Submodule { oid, .. } | Self::Stash { oid, .. } => {
                matches!(oid.len(), 40 | 64) && oid.bytes().all(|b| b.is_ascii_hexdigit())
            }
            Self::Tag { .. } | Self::Remote { .. } | Self::Conflict { .. } => true,
            Self::Index { count, .. } => *count > 0,
            Self::Discard { point, .. } => point.len() == 101 && point.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-'),
            Self::Reset {
                before: oid,
                after: tree,
                ..
            }
            | Self::Commit { oid, tree, .. }
            | Self::Integration {
                head: oid,
                target: tree,
                ..
            } => {
                matches!(oid.len(), 40 | 64)
                    && oid.len() == tree.len()
                    && oid
                        .bytes()
                        .chain(tree.bytes())
                        .all(|b| b.is_ascii_hexdigit())
            }
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
enum Phase {
    Started,
    Prepared(Digest),
    Finished(bool),
    // Local evidence at recovery time does not identify the writer.
    // Keep these shorter than Started to preserve active writers' space.
    #[serde(rename = "Before")]
    FetchBefore,
    #[serde(rename = "After")]
    FetchAfter,
    Empty,
    Stopped(Option<Digest>),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Comparison {
    Before,
    After,
    Diverged,
}

impl Record {
    pub(crate) fn observe_push(
        &self,
        advertised: Option<&str>,
    ) -> Option<super::wire::GitPushObservation> {
        use super::wire::GitPushObservation::*;
        let Operation::Push { before, after, .. } = &self.operation else {
            return None;
        };
        Some(match advertised {
            None => Unadvertised,
            Some(oid) if Some(oid) == after.as_deref() => After,
            Some(oid) if Some(oid) == before.as_deref() => Before,
            Some(_) => Diverged,
        })
    }

    fn reclaimable(&self) -> bool {
        let paused = matches!(
            self.operation,
            Operation::Integration {
                rewrite: Some(_),
                ..
            }
        ) && matches!(self.phase, Phase::Stopped(_));
        !paused && !self.pending()
    }

    pub(crate) fn pending(&self) -> bool {
        matches!(self.phase, Phase::Started | Phase::Prepared(_))
    }

    fn observed_fetch(&self, tracking: Digest) -> Option<Phase> {
        if !matches!(self.operation, Operation::Fetch { .. }) || !matches!(self.phase, Phase::Started) {
            return None;
        }
        match self.compare(tracking, None) {
            Comparison::Before => Some(Phase::FetchBefore),
            Comparison::After => Some(Phase::FetchAfter),
            Comparison::Diverged => None,
        }
    }

    pub(crate) fn outcome(&self) -> Option<bool> {
        match self.phase {
            Phase::Finished(applied) => Some(applied),
            Phase::Stopped(_) | Phase::Empty => Some(true),
            _ => None,
        }
    }

    pub(crate) fn compare(&self, context: Digest, index: Option<Digest>) -> Comparison {
        if let Operation::Commit { after, .. } | Operation::Fetch { after, .. } = &self.operation {
            return if self.context == context {
                Comparison::Before
            } else if *after == context {
                Comparison::After
            } else {
                Comparison::Diverged
            };
        }
        if self.context != context {
            return Comparison::Diverged;
        }
        if self.original == index {
            return Comparison::Before;
        }
        match self.phase {
            Phase::Prepared(expected) if Some(expected) == index => Comparison::After,
            _ => Comparison::Diverged,
        }
    }

    pub(crate) fn recovery(
        self,
        observed: Option<(Digest, Option<Digest>)>,
        current: Option<&str>,
    ) -> GitIndexRecovery {
        use super::wire::GitIntegrationHead;
        let index_status = match observed {
            None => GitCommitIndexStatus::Unknown,
            Some((_, index)) if index == self.original => GitCommitIndexStatus::Same,
            Some(_) => GitCommitIndexStatus::Changed,
        };
        let empty = matches!(self.phase, Phase::Empty).then_some(true);
        use GitIndexStatus::*;
        let status = match (self.outcome(), observed) {
            _ if matches!(self.phase, Phase::FetchBefore) => Before,
            _ if matches!(self.phase, Phase::FetchAfter) => After,
            (Some(true), _) => Applied,
            (Some(false), _) => Failed,
            // An unchanged index and HEAD say nothing about another branch.
            (None, _)
                if matches!(
                    self.operation,
                    Operation::Branch { .. }
                        | Operation::Remote { .. }
                        | Operation::Discard { .. }
                        | Operation::Reset { .. }
                        | Operation::Stash { .. }
                        | Operation::Submodule { .. }
                        | Operation::Tag { .. }
                        | Operation::Push { .. }
                ) =>
            {
                Unknown
            }
            (None, None) => Unknown,
            (None, Some((context, index))) => match self.compare(context, index) {
                Comparison::Before => Before,
                Comparison::After => After,
                Comparison::Diverged => Diverged,
            },
        };
        match self.operation {
            Operation::Push {
                after, reference, ..
            } => GitIndexRecovery::Push {
                operation: if reference.starts_with("refs/heads/") {
                    if after.is_some() {
                        super::wire::GitPushKind::PublishBranch
                    } else {
                        super::wire::GitPushKind::DeleteRemoteBranch
                    }
                } else if after.is_none() {
                    super::wire::GitPushKind::DeleteRemoteTag
                } else {
                    super::wire::GitPushKind::PublishTag
                },
                id: self.id,
                at: self.at,
                status,
            },
            Operation::Fetch { sync, .. } => GitIndexRecovery::Fetch {
                sync,
                id: self.id,
                at: self.at,
                status,
            },
            Operation::Submodule { submodule, oid, path } => GitIndexRecovery::Submodule {
                id: self.id,
                at: self.at,
                init: submodule,
                oid,
                path,
                status,
            },
            Operation::Discard { discard, point } => GitIndexRecovery::Discard {
                id: self.id,
                at: self.at,
                operation: discard,
                point,
                status,
            },
            Operation::Reset {
                reset,
                mode,
                before,
                after,
                point,
            } => GitIndexRecovery::Reset {
                id: self.id,
                at: self.at,
                operation: reset,
                mode,
                before,
                after,
                point,
                status,
            },
            Operation::Stash { stash, oid } => GitIndexRecovery::Stash {
                id: self.id,
                at: self.at,
                operation: stash,
                oid,
                status,
            },
            Operation::Tag { delete_tag } => GitIndexRecovery::Tag {
                id: self.id,
                at: self.at,
                deleting: delete_tag,
                status,
            },
            Operation::Remote { remote } => GitIndexRecovery::Remote {
                id: self.id,
                at: self.at,
                operation: remote,
                status,
            },
            Operation::Branch {
                branch,
                head,
                target,
            } => GitIndexRecovery::Branch {
                id: self.id,
                at: self.at,
                operation: branch,
                head,
                target,
                status,
            },
            Operation::Integration {
                integration,
                head,
                target,
                rewrite,
                sync,
            } => GitIndexRecovery::Integration {
                sync,
                rewrite,
                empty,
                observed: match current {
                    Some(oid) if oid == head => GitIntegrationHead::Original,
                    Some(oid) if oid == target => GitIntegrationHead::Target,
                    Some(_) => GitIntegrationHead::Other,
                    None => GitIntegrationHead::Unknown,
                },
                index: index_status,
                stopped: matches!(self.phase, Phase::Stopped(_)),
                id: self.id,
                at: self.at,
                operation: integration,
                head,
                target,
                status,
            },
            Operation::Conflict { conflict } => GitIndexRecovery::Conflict {
                head: self.previous_head,
                empty,
                stopped: matches!(self.phase, Phase::Stopped(_)),
                id: self.id,
                at: self.at,
                action: conflict,
                status,
            },
            Operation::Index {
                action,
                count,
                lines,
            } => GitIndexRecovery::Receipt {
                id: self.id,
                at: self.at,
                action,
                count,
                lines,
                status,
            },
            Operation::Commit { oid, .. } => GitIndexRecovery::Commit {
                id: self.id,
                at: self.at,
                oid,
                status,
                index: index_status,
            },
        }
    }
}

impl Ledger {
    pub(crate) fn valid(&self, valid_id: impl Fn(&str) -> bool) -> bool {
        let mut ids = BTreeSet::new();
        self.0.len() <= LIMIT
            && self.0.iter().all(|r| {
                valid_id(&r.id)
                    && match &r.operation {
                        Operation::Fetch {
                            sync: Some(command),
                            ..
                        }
                        | Operation::Integration {
                            sync: Some(command),
                            ..
                        } => match command.as_ref() {
                            GitSyncReceipt::Pull { id } => valid_id(id),
                            GitSyncReceipt::FetchAll { id, .. } => {
                                matches!(r.operation, Operation::Fetch { .. }) && valid_id(id)
                            }
                        },
                        _ => true,
                    }
                    && !matches!(&r.operation,Operation::Reset {point,..} if !valid_id(point))
                    && ids.insert(&r.id)
                    && r.operation.valid()
                    && r.previous_head.as_ref().is_none_or(|head| {
                        matches!(r.operation, Operation::Conflict { .. })
                            && matches!(head.len(), 40 | 64)
                            && head.bytes().all(|b| b.is_ascii_hexdigit())
                    })
                    && (!matches!(r.phase, Phase::FetchBefore | Phase::FetchAfter)
                        || matches!(r.operation, Operation::Fetch { .. }))
                    && r.at <= LAST_DATE
            })
    }

    // Only the most recent receipt can authorize a matching checkpoint.
    fn last_rewrite(&self, checkout: Digest) -> Option<(&Record, &str)> {
        self.0.iter().rev().find_map(|r| match &r.operation {
            Operation::Integration {
                rewrite: Some(id), ..
            } if r.checkout == checkout => Some((r, id.as_str())),
            _ => None,
        })
    }

    pub(crate) fn rewrite(&self, checkout: Digest) -> Option<(&str, Option<Digest>)> {
        let (record, id) = self.last_rewrite(checkout)?;
        match record.phase {
            Phase::Finished(_) | Phase::Empty => None,
            Phase::Stopped(marker) => Some((id, marker)),
            _ => Some((id, None)),
        }
    }

    // A resume has a new receipt but shares the logical replay ID. Only
    // the exact interrupted attempt may be acknowledged, never a stop.
    pub(crate) fn interrupted(&self, checkout: Digest) -> Option<(&str, &str)> {
        let (record, replay) = self.last_rewrite(checkout)?;
        match (&record.operation, &record.phase) {
            (
                Operation::Integration {
                    integration: super::wire::GitIntegrationKind::Rebase,
                    ..
                },
                Phase::Started,
            ) => Some((&record.id, replay)),
            _ => None,
        }
    }

    pub(crate) fn matching_stop(
        &self,
        checkout: Digest,
        marker: Digest,
    ) -> Option<super::wire::GitStopMatch> {
        use super::wire::GitStopMatch;
        Some(match self.stop_record(checkout, marker)?.operation {
            Operation::Integration { .. } => GitStopMatch::Start,
            _ => GitStopMatch::Step,
        })
    }

    fn stop_record(&self, checkout: Digest, marker: Digest) -> Option<&Record> {
        let record = self
            .0
            .iter()
            .rev()
            .find(|r| r.checkout == checkout && matches!(r.phase, Phase::Stopped(_)))?;
        match record.phase {
            Phase::Stopped(Some(saved)) if saved == marker => Some(record),
            _ => None,
        }
    }

    pub(crate) fn pending_pushes(&self, checkout: Digest) -> impl Iterator<Item = &Record> {
        self.0.iter().rev().filter(move |r| {
            r.checkout == checkout
                && r.outcome().is_none()
                && matches!(r.operation, Operation::Push { .. })
        })
    }

    // Insertion order survives equal timestamps and wall-clock adjustments.
    pub(crate) fn latest(&self, checkout: Digest) -> Option<&Record> {
        self.0.iter().rev().find(|r| r.checkout == checkout)
    }

    // A reclaimable slot may still be too small for a new receipt.
    // Probe at most one extra local namespace per opening.
    pub(crate) fn pressure_fetches(
        &self,
        checkout: Digest,
        cursor: usize,
        byte_pressure: bool,
    ) -> Vec<Record> {
        if !byte_pressure && (self.0.len() < LIMIT || self.0.iter().any(Record::reclaimable)) {
            return Vec::new();
        }
        let mut groups = std::collections::BTreeMap::new();
        for r in &self.0 {
            if r.checkout == checkout && r.pending() {
                if let Operation::Fetch { fetch, destination, .. } = &r.operation {
                    groups.entry((fetch, destination)).or_insert_with(Vec::new).push(r);
                }
            }
        }
        if groups.is_empty() {
            return Vec::new();
        }
        let index = cursor % groups.len();
        groups.into_values().nth(index).unwrap().into_iter().cloned().collect()
    }

    // A later result cannot settle an unrelated interrupted publication.
    pub(crate) fn earlier_interruption(&self, checkout: Digest) -> Option<&Record> {
        self.0
            .iter()
            .rev()
            .filter(|r| r.checkout == checkout)
            .skip(1)
            .find(|r| r.pending())
    }
}

pub(crate) enum Event<'a> {
    // The prospective Begin fits the record count but not the disk budget.
    Reclaim,
    Begin {
        id: String,
        at: u64,
        checkout: Digest,
        operation: Operation,
        stop: Option<Digest>,
        context: Digest,
        original: Option<Digest>,
    },
    Prepared(&'a str, Digest),
    ObserveFetch {
        checkout: Digest,
        id: &'a str,
        tracking: Digest,
    },
    Finished(&'a str, bool),
    Empty(&'a str),
    Stopped(&'a str, Option<Digest>),
    AcknowledgeRewrite {
        id: &'a str,
        checkout: Digest,
    },
    AcknowledgePush {
        id: &'a str,
        checkout: Digest,
    },
}

/// Only an accepted transition may be persisted. The caller must wait for
/// durable storage before allowing the corresponding operation to proceed.
pub(crate) fn update(ledger: &Ledger, event: Event<'_>) -> Next<Ledger, ()> {
    let mut next = ledger.clone();
    let records = &mut next.0;
    let reclaim = |records: &mut Vec<Record>| {
        let oldest = records.iter().position(Record::reclaimable)?;
        records.remove(oldest);
        Some(())
    };
    match event {
        Event::Reclaim => {
            if reclaim(records).is_none() {
                return stay();
            }
        }
        Event::Begin {
            id,
            at,
            checkout,
            operation,
            stop,
            context,
            original,
        } => {
            if !operation.valid() || at > LAST_DATE || records.iter().any(|r| r.id == id) {
                return stay();
            }
            if let Operation::Integration {
                rewrite: Some(active),
                ..
            } = &operation
            {
                for r in records.iter_mut().filter(|r| r.checkout == checkout) {
                    if matches!(&r.operation,Operation::Integration {rewrite:Some(previous),..} if previous==active)
                        && matches!(r.phase, Phase::Stopped(_))
                    {
                        r.phase = Phase::Finished(true);
                    }
                }
            }
            // Copy the original tip before reclaim can remove its receipt.
            // A step can itself stop again, even after HEAD has moved.
            use super::wire::GitConflictAction::{Continue, Skip};
            let previous_head = match (&operation, stop) {
                (Operation::Conflict { conflict: Continue | Skip }, Some(marker)) => {
                    ledger.stop_record(checkout, marker).and_then(|r| match &r.operation {
                        Operation::Integration { head, rewrite: None, .. } => Some(head.clone()),
                        Operation::Conflict { .. } => r.previous_head.clone(),
                        _ => None,
                    })
                }
                _ => None,
            };
            if records.len() >= LIMIT && reclaim(records).is_none() {
                return stay();
            }
            records.push(Record {
                id,
                at,
                checkout,
                operation,
                context,
                original,
                phase: Phase::Started,
                previous_head,
            });
        }
        Event::Prepared(id, digest) => {
            let Some(r) = records.iter_mut().find(|r| r.id == id) else {
                return stay();
            };
            if !matches!(r.phase, Phase::Started) || !matches!(r.operation, Operation::Index { .. })
            {
                return stay();
            }
            r.phase = Phase::Prepared(digest);
        }
        Event::AcknowledgeRewrite { id, checkout } => {
            let Some((receipt, replay)) = ledger.interrupted(checkout) else {
                return stay();
            };
            if receipt != id {
                return stay();
            }
            // Older pauses of this replay must not reappear as successful
            // integrations. Clearing the reminder makes no outcome claim.
            records.retain(|r| {
                r.checkout != checkout
                    || !matches!(&r.operation, Operation::Integration {
                        rewrite: Some(previous), ..
                    } if previous == replay)
            });
        }
        Event::AcknowledgePush { id, checkout } => {
            let Some(position) = records.iter().position(|r| {
                r.id == id
                    && r.checkout == checkout
                    && matches!(r.phase, Phase::Started)
                    && matches!(r.operation, Operation::Push { .. })
            }) else {
                return stay();
            };
            // User dismissed this reminder. Never record success or rejection on their behalf.
            records.remove(position);
        }
        Event::Stopped(id, marker) => {
            use super::wire::GitConflictAction::{Continue, Skip};
            let Some(r) = records.iter_mut().find(|r| r.id == id) else {
                return stay();
            };
            if !matches!(r.phase, Phase::Started)
                || !matches!(
                    r.operation,
                    Operation::Integration { .. }
                        | Operation::Conflict {
                            conflict: Continue | Skip
                        }
                )
            {
                return stay();
            }
            r.phase = Phase::Stopped(marker);
        }
        Event::Empty(id) => {
            use super::wire::GitIntegrationKind::{CherryPick, Revert};
            let Some(r) = records.iter_mut().find(|r| r.id == id) else {
                return stay();
            };
            if !matches!(r.phase, Phase::Started)
                || !matches!(
                    r.operation,
                    Operation::Integration {
                        integration: CherryPick | Revert,
                        rewrite: None,
                        ..
                    } | Operation::Conflict {
                        conflict: super::wire::GitConflictAction::Continue
                    }
                )
            {
                return stay();
            }
            // No ref was published. Do not settle any older unknown write.
            r.phase = Phase::Empty;
        }
        Event::ObserveFetch { checkout, id, tracking } => {
            let Some(r) = records.iter_mut().find(|r| r.id == id && r.checkout == checkout) else {
                return stay();
            };
            let Some(phase) = r.observed_fetch(tracking) else { return stay() };
            r.phase = phase;
        }
        Event::Finished(id, applied) => {
            let Some(r) = records.iter_mut().find(|r| r.id == id) else {
                return stay();
            };
            let index = matches!(r.operation, Operation::Index { .. });
            if !r.pending() || (applied && index && !matches!(r.phase, Phase::Prepared(_)))
            {
                return stay();
            }
            r.phase = Phase::Finished(applied);
            if applied {
                // An index write cannot settle an interrupted ref update
                // or vice versa, even in the same checkout.
                let checkout = r.checkout;
                let published = r.operation.clone();
                records.retain(|r| {
                    r.checkout != checkout
                        || r.outcome().is_some()
                        || !published.supersedes(&r.operation)
                });
            }
        }
    }
    to(next)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn begin(id: usize, checkout: u8) -> Event<'static> {
        Event::Begin {
            id: id.to_string(),
            at: 1,
            checkout: [checkout; 32],
            stop: None,
            operation: Operation::Index {
                action: GitIndexAction::Stage,
                count: 1,
                lines: false,
            },
            context: [3; 32],
            original: None,
        }
    }

    fn step(ledger: &Ledger, event: Event<'_>) -> Ledger {
        update(ledger, event).state.unwrap()
    }

    #[test]
    fn only_a_confirmed_publication_supersedes_an_interruption_in_the_same_checkout() {
        let ledger = step(&Ledger::default(), begin(1, 1));
        assert!(update(&ledger, begin(1, 2)).state.is_none());
        assert!(update(&ledger, Event::Finished("1", true)).state.is_none());
        let ledger = step(&ledger, Event::Prepared("1", [4; 32]));
        assert!(update(&ledger, Event::Prepared("1", [5; 32]))
            .state
            .is_none());
        let ledger = step(&step(&ledger, begin(2, 1)), Event::Finished("2", false));
        assert_eq!(ledger.latest([1; 32]).unwrap().id, "2");
        let unknown = ledger.earlier_interruption([1; 32]).unwrap();
        assert_eq!(unknown.id, "1");
        assert_eq!(unknown.outcome(), None);
        assert_eq!(unknown.compare([3; 32], None), Comparison::Before);
        assert_eq!(unknown.compare([3; 32], Some([4; 32])), Comparison::After);
        assert_eq!(
            unknown.compare([9; 32], Some([4; 32])),
            Comparison::Diverged
        );
        assert_eq!(
            unknown.compare([3; 32], Some([5; 32])),
            Comparison::Diverged
        );

        let ledger = step(&ledger, begin(3, 2));
        let ledger = step(&step(&ledger, begin(4, 1)), Event::Prepared("4", [6; 32]));
        let ledger = step(&ledger, Event::Finished("4", true));
        assert_eq!(ledger.latest([1; 32]).unwrap().outcome(), Some(true));
        assert_eq!(ledger.latest([2; 32]).unwrap().id, "3");
        assert!(update(&ledger, Event::Finished("4", false)).state.is_none());
        assert!(!ledger.0.iter().any(|r| r.id == "1"));
    }

    #[test]
    fn a_confirmed_continue_does_not_settle_a_lost_reply_for_another_step() {
        let start = |id| {
            let mut event = begin(id, 1);
            if let Event::Begin { operation, .. } = &mut event {
                *operation = Operation::Conflict {
                    conflict: super::super::wire::GitConflictAction::Continue,
                };
            }
            event
        };
        let ledger = step(&Ledger::default(), start(1));
        let ledger = step(&step(&ledger, start(2)), Event::Finished("2", true));
        assert_eq!(ledger.latest([1; 32]).unwrap().id, "2");
        assert_eq!(ledger.earlier_interruption([1; 32]).unwrap().id, "1");
    }

    #[test]
    fn finishing_a_commit_does_not_confirm_an_interrupted_rebase() {
        let mut stop = begin(1, 1);
        if let Event::Begin { operation, .. } = &mut stop {
            *operation = Operation::Conflict {
                conflict: super::super::wire::GitConflictAction::Continue,
            };
        }
        let ledger = step(&Ledger::default(), stop);
        let mut resolve = begin(3, 1);
        if let Event::Begin { operation, .. } = &mut resolve {
            *operation = Operation::Conflict {
                conflict: super::super::wire::GitConflictAction::Resolve {
                    index: 0,
                    choice: super::super::wire::GitConflictChoice::Working,
                },
            };
        }
        let ledger = step(&step(&ledger, resolve), Event::Finished("3", true));
        assert_eq!(ledger.earlier_interruption([1; 32]).unwrap().id, "1");
        let mut commit = begin(2, 1);
        if let Event::Begin { operation, .. } = &mut commit {
            *operation = Operation::Commit {
                oid: "a".repeat(40),
                tree: "b".repeat(40),
                after: [9; 32],
            };
        }
        let ledger = step(&step(&ledger, commit), Event::Finished("2", true));
        assert_eq!(ledger.earlier_interruption([1; 32]).unwrap().id, "1");
    }

    #[test]
    fn a_completed_index_edit_keeps_an_unconfirmed_commit_visible() {
        let mut event = begin(1, 1);
        if let Event::Begin { operation, .. } = &mut event {
            *operation = Operation::Commit {
                oid: "a".repeat(40),
                tree: "b".repeat(40),
                after: [9; 32],
            };
        }
        let ledger = step(&Ledger::default(), event);
        assert!(update(&ledger, Event::Prepared("1", [4; 32]))
            .state
            .is_none());
        let ledger = step(&step(&ledger, begin(2, 1)), Event::Prepared("2", [5; 32]));
        let ledger = step(&ledger, Event::Finished("2", true));
        assert_eq!(ledger.latest([1; 32]).unwrap().id, "2");
        let commit = ledger.earlier_interruption([1; 32]).unwrap();
        assert_eq!(commit.id, "1");
        assert!(matches!(
            commit.clone().recovery(None, None),
            GitIndexRecovery::Commit {
                status: GitIndexStatus::Unknown,
                index: GitCommitIndexStatus::Unknown,
                ..
            }
        ));
    }

    #[test]
    fn an_interrupted_fetch_compares_tracking_state_without_using_index_or_retrying() {
        let mut event = begin(1, 1);
        if let Event::Begin { operation, .. } = &mut event {
            *operation = Operation::Fetch {
                sync: None,
                fetch: "a".repeat(64),
                destination: "b".repeat(64),
                after: [9; 32],
            };
        }
        let ledger = step(&Ledger::default(), event);
        let persisted = serde_json::to_vec(&ledger).unwrap();
        let reopened: Ledger = serde_json::from_slice(&persisted).unwrap();
        let record = reopened.latest([1; 32]).unwrap();
        for (now, expected) in [
            (Some(3), GitIndexStatus::Before),
            (Some(9), GitIndexStatus::After),
            (Some(4), GitIndexStatus::Diverged),
            (None, GitIndexStatus::Unknown),
        ] {
            let item = record
                .clone()
                .recovery(now.map(|byte| ([byte; 32], None)), None);
            assert!(matches!(item,GitIndexRecovery::Fetch {status,..} if status == expected));
        }
        let observe = |byte| Event::ObserveFetch {
            id: "1", checkout: [1; 32], tracking: [byte; 32],
        };
        assert!(update(&reopened, observe(4)).state.is_none());
        let mut full = reopened;
        for n in 2..=LIMIT {
            full = step(&full, begin(n, 1));
        }
        assert!(update(&full, begin(LIMIT + 1, 1)).state.is_none());
        for byte in [3, 9] {
            let recovered = step(&ledger, observe(byte));
            let next = step(&recovered, begin(2, 1));
            assert!(next.earlier_interruption([1; 32]).is_none());
            let observed = step(&full, observe(byte));
            assert!(observed.0[0].reclaimable());
            assert!(update(&observed, Event::Finished("1", true)).state.is_none());
            let admitted = step(&observed, begin(LIMIT + 1, 1));
            assert_eq!(admitted.0.len(), LIMIT);
            assert_eq!(admitted.0[0].id, "2");
        }
    }

    #[test]
    fn a_local_tracking_match_cannot_settle_an_interrupted_remote_edit() {
        let mut event = begin(1, 1);
        if let Event::Begin { operation, .. } = &mut event {
            *operation = Operation::Remote { remote: super::super::wire::GitRemoteKind::SetUrl };
        }
        let ledger = step(&Ledger::default(), event);
        assert!(update(&ledger, Event::ObserveFetch {
            checkout: [1; 32], id: "1", tracking: [3; 32],
        }).state.is_none());
        let ledger = step(&ledger, begin(2, 1));
        let earlier = ledger.earlier_interruption([1; 32]).unwrap().clone();
        assert!(matches!(earlier.recovery(Some(([3; 32], None)), None),
            GitIndexRecovery::Remote { status: GitIndexStatus::Unknown, .. }));
    }

    #[test]
    fn at_capacity_only_completed_entries_can_be_reclaimed() {
        let mut ledger = Ledger::default();
        for n in 0..LIMIT {
            ledger = step(&ledger, begin(n, n as u8));
        }
        assert!(update(&ledger, begin(LIMIT, 0)).state.is_none());
        let ledger = step(&ledger, Event::Finished("1", false));
        let ledger = step(&ledger, begin(LIMIT, 0));
        assert_eq!(ledger.0.len(), LIMIT);
        assert_eq!(ledger.0[0].id, "0");
        assert!(ledger.latest([1; 32]).is_none());
        let mut invalid = ledger;
        invalid.0[0].at = LAST_DATE + 1;
        assert!(!invalid.valid(|_| true));
    }
}
