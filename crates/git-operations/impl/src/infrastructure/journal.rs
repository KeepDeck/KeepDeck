//! One journal per exclusively owned home. Workers share the same Journal.
//! Serialize the short disk transitions, never the Git operations themselves.
mod publication;

use crate::domain::{
    journal::{update, Digest, Event, Ledger, Operation, Record},
    wire::{GitFailure, GitIndexAction, GitIndexRecovery, GitSyncReceipt},
};
use keepdeck_fs::beneath::{open_beneath, open_dir, stat_beneath, stat_of, Kind, Stat};
use keepdeck_git::{
    checkout::Checkout,
    commit::Prepared,
    index::{self, Evidence},
    operation::remote::connection::{fetch, push},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use std::collections::BTreeSet;
use std::fs;
use std::io::{self, ErrorKind, Read};
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

const VERSION: u8 = 1;
const REWRITE_BYTES: usize = 8 * 1024 * 1024;
const MAX_BYTES: u64 = 128 * 1024;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Disk {
    version: u8,
    records: Ledger,
    checksum: Digest,
}

fn invalid() -> io::Error {
    ErrorKind::InvalidData.into()
}

pub(super) fn valid_id(id: &str) -> bool {
    Uuid::parse_str(id).is_ok_and(|uuid| uuid.to_string() == id)
}

fn checksum(records: &Ledger) -> io::Result<Digest> {
    let bytes = serde_json::to_vec(records).map_err(|_| invalid())?;
    Ok(Sha256::digest(bytes).into())
}

// The caller has verified the checkout under the lifecycle permit or as
// part of an authorized snapshot. Include both names and directory identity.
pub(super) fn identity(checkout: &Checkout) -> io::Result<Digest> {
    let layout = checkout.layout();
    if checkout.selected() != layout.root {
        return Err(ErrorKind::PermissionDenied.into());
    }
    fingerprint(&[&layout.root, &layout.private, &layout.common])
}

pub(super) fn fingerprint(dirs: &[&Path]) -> io::Result<Digest> {
    let mut hash = Sha256::new();
    for dir in dirs {
        let metadata = fs::symlink_metadata(dir)?;
        if !metadata.is_dir() {
            return Err(invalid());
        }
        let bytes = dir.as_os_str().as_encoded_bytes();
        hash.update((bytes.len() as u64).to_le_bytes());
        hash.update(bytes);
        hash.update(metadata.dev().to_le_bytes());
        hash.update(metadata.ino().to_le_bytes());
    }
    Ok(hash.finalize().into())
}

pub(super) struct Journal {
    path: PathBuf,
    store: Mutex<Store>,
    pub(super) reset_writer: Mutex<()>,
    pub(super) latest: super::Source,
}

#[derive(Default)]
struct Store {
    active: BTreeSet<Digest>,
    fetch_cursor: std::collections::BTreeMap<Digest, usize>,
    stamp: Option<Stat>,
    records: Ledger,
}

impl Store {
    fn refresh(&mut self, path: &Path) -> io::Result<()> {
        let parent = path.parent().ok_or_else(invalid)?;
        let name = Path::new(path.file_name().ok_or_else(invalid)?);
        let (dir, stamp) = match open_dir(parent).and_then(|dir| {
            let stamp = stat_beneath(&dir, name)?;
            Ok((dir, stamp))
        }) {
            Err(e) if e.kind() == ErrorKind::NotFound && self.stamp.is_none() => return Ok(()),
            result => result?,
        };
        if self.stamp == Some(stamp) {
            return Ok(());
        }
        if stamp.kind != Kind::File || stamp.len > MAX_BYTES {
            return Err(invalid());
        }
        let mut bytes = Vec::new();
        let file = open_beneath(&dir, name)?;
        (&file).take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 != stamp.len
            || stat_of(&file)? != stamp
            || stat_beneath(&dir, name)? != stamp
        {
            return Err(invalid());
        }
        let disk: Disk = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
        if disk.version != VERSION
            || !disk.records.valid(valid_id)
            || checksum(&disk.records)? != disk.checksum
        {
            return Err(invalid());
        }
        self.records = disk.records;
        self.stamp = Some(stamp);
        Ok(())
    }

    // A checksum byte can grow from one decimal digit to three. Each
    // active phase can become a tagged 32-byte digest plus its wrapper.
    fn begin_reserve(&self) -> u64 {
        64 + 144 * (self.active.len() as u64 + 1)
    }

    fn byte_pressure(&self) -> bool {
        // A valid Push ref can double under JSON escaping. Allow another
        // KiB for the receipt fields. This is only an observation trigger,
        // never an admission decision, and survives reopening the journal.
        const PUSH_BYTES: u64 = 2 * crate::domain::journal::PUSH_REF_BYTES as u64 + 1024;
        self.stamp
            .is_some_and(|s| s.len + self.begin_reserve() + PUSH_BYTES > MAX_BYTES)
    }

    fn persist(&mut self, path: &Path, event: Event<'_>) -> io::Result<()> {
        self.refresh(path)?;
        let begin = matches!(event, Event::Begin { .. });
        let reserve = if begin { self.begin_reserve() } else { 0 };
        let mut records = update(&self.records, event).state.ok_or_else(invalid)?;
        loop {
            let disk = Disk {
                version: VERSION,
                checksum: checksum(&records)?,
                records,
            };
            let bytes = serde_json::to_vec(&disk).map_err(|_| invalid())?;
            if bytes.len() as u64 + reserve <= MAX_BYTES {
                self.stamp = Some(persist_bytes(path, &bytes)?);
                self.records = disk.records;
                if begin {
                    self.fetch_cursor.clear();
                }
                break;
            }
            if !begin {
                return Err(invalid());
            }
            // Reclaim in memory only. If every remaining record is protected,
            // leave the previous durable ledger completely untouched.
            records = update(&disk.records, Event::Reclaim)
                .state
                .ok_or_else(invalid)?;
        }
        Ok(())
    }
}

fn persist_bytes(path: &Path, bytes: &[u8]) -> io::Result<Stat> {
    let parent = path.parent().ok_or_else(invalid)?;
    if !parent.try_exists()? {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(parent)?;
        open_dir(parent.parent().ok_or_else(invalid)?)?.sync_all()?;
    }
    let dir = open_dir(parent)?;
    let name = path.file_name().ok_or_else(invalid)?;
    // A crash can leave a regular scratch file. Never truncate a link
    // or a device in its place.
    let mut tmp = name.to_owned();
    tmp.push(".tmp");
    match fs::symlink_metadata(parent.join(tmp)) {
        Ok(m) if m.is_file() && m.nlink() == 1 => {}
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        _ => return Err(invalid()),
    }
    keepdeck_fs::write_atomic_mode(path, bytes, Some(0o600))?;
    dir.sync_all()?;
    stat_beneath(&dir, Path::new(name))
}

/// Latest record, earlier interruption and fetch candidates for this checkout.
type RecoveryRecords = (Record, Option<Record>, Vec<Record>);

impl Journal {
    #[cfg(test)]
    fn new(path: PathBuf) -> Self {
        Self::with_roots(path, std::sync::Arc::new(Default::default))
    }

    pub(super) fn with_roots(path: PathBuf, latest: super::Source) -> Self {
        Self {
            latest,
            path,
            store: Mutex::default(),
            reset_writer: Mutex::default(),
        }
    }

    fn lock(&self) -> io::Result<MutexGuard<'_, Store>> {
        self.store.lock().map_err(|_| invalid())
    }

    pub(super) fn begin(
        &self,
        checkout: &Checkout,
        evidence: Evidence,
        id: String,
        action: GitIndexAction,
        count: u32,
        lines: bool,
    ) -> io::Result<Pending<'_>> {
        self.start(
            checkout,
            evidence,
            id,
            Operation::Index {
                action,
                count,
                lines,
            },
        )
    }

    pub(super) fn begin_commit(
        &self,
        checkout: &Checkout,
        id: String,
        prepared: Prepared,
    ) -> io::Result<Pending<'_>> {
        // A ref-only publication has one expected index on both sides.
        if prepared.before.index != prepared.after.index {
            return Err(invalid());
        }
        self.start(
            checkout,
            prepared.before,
            id,
            Operation::Commit {
                oid: prepared.oid,
                tree: prepared.tree,
                after: prepared.after.context,
            },
        )
    }

    pub(super) fn begin_push(
        &self,
        checkout: &Checkout,
        id: String,
        name: &str,
        receipt: push::Receipt,
        refs: &[keepdeck_git::refs::Reference],
    ) -> io::Result<PendingPush<'_>> {
        let tip = receipt
            .after
            .clone()
            .filter(|_| receipt.reference.starts_with("refs/heads/"));
        let pending = self.start(
            checkout,
            Evidence {
                context: Sha256::digest(receipt.reference.as_bytes()).into(),
                index: None,
            },
            id,
            Operation::Push {
                push: remote_hash(name),
                destination: receipt.destination,
                reference: receipt.reference.into_boxed_str(),
                before: receipt.before,
                after: receipt.after,
            },
        )?;
        if let Some(tip) = tip.as_deref() {
            // Persist the history before dispatch. A lost reply retains the
            // evidence, an explicit rejection removes only this attempt.
            if let Err(error) = self.stage_push(checkout, &pending.id, tip, refs) {
                pending.finish(false)?;
                return Err(error);
            }
        }
        Ok(PendingPush {
            pending,
            branch: tip.is_some(),
        })
    }

    pub(super) fn begin_fetch(
        &self,
        checkout: &Checkout,
        id: String,
        receipt: fetch::Receipt,
        sync: Option<GitSyncReceipt>,
    ) -> io::Result<Pending<'_>> {
        self.start(
            checkout,
            Evidence {
                context: receipt.before,
                index: None,
            },
            id,
            Operation::Fetch {
                sync: sync.map(Box::new),
                fetch: receipt.remote,
                destination: receipt.destination,
                after: receipt.after,
            },
        )
    }

    pub(super) fn begin_submodule(
        &self,
        checkout: &Checkout,
        id: String,
        plan: &crate::domain::wire::GitSubmodulePlan,
    ) -> io::Result<Pending<'_>> {
        let evidence = index::evidence(checkout).map_err(|_| invalid())?;
        let operation = Operation::Submodule {
            submodule: plan.current.is_none(),
            oid: plan.index.clone(),
            path: Some(plan.path.clone()),
        };
        self.start(checkout, evidence, id, operation)
    }

    pub(super) fn reset_dir(&self) -> PathBuf {
        self.path.with_extension("reset")
    }

    pub(super) fn begin_discard(
        &self,
        checkout: &Checkout,
        id: String,
        evidence: Evidence,
        discard: crate::domain::wire::GitDiscardKind,
        point: String,
    ) -> io::Result<Pending<'_>> {
        self.start(checkout, evidence, id, Operation::Discard { discard, point })
    }

    pub(super) fn begin_reset(
        &self,
        checkout: &Checkout,
        id: String,
        plan: &crate::domain::wire::GitResetPlan,
    ) -> io::Result<Pending<'_>> {
        let evidence = index::evidence(checkout).map_err(|_| invalid())?;
        let operation = Operation::Reset {
            reset: plan.operation,
            mode: plan.mode,
            before: plan.before.clone(),
            after: plan.after.clone(),
            point: plan.point(&id).to_owned(),
        };
        self.start(checkout, evidence, id, operation)
    }

    pub(super) fn begin_stash(
        &self,
        checkout: &Checkout,
        id: String,
        plan: &crate::domain::wire::GitStashPlan,
    ) -> io::Result<Pending<'_>> {
        let evidence = index::evidence(checkout).map_err(|_| invalid())?;
        let operation = Operation::Stash {
            stash: plan.operation,
            oid: plan.oid.clone(),
        };
        self.start(checkout, evidence, id, operation)
    }

    pub(super) fn begin_tag(
        &self,
        checkout: &Checkout,
        id: String,
        delete_tag: bool,
    ) -> io::Result<Pending<'_>> {
        let evidence = index::evidence(checkout).map_err(|_| invalid())?;
        self.start(checkout, evidence, id, Operation::Tag { delete_tag })
    }

    pub(super) fn begin_remote(
        &self,
        checkout: &Checkout,
        id: String,
        remote: crate::domain::wire::GitRemoteKind,
    ) -> io::Result<Pending<'_>> {
        let evidence = index::evidence(checkout).map_err(|_| invalid())?;
        self.start(checkout, evidence, id, Operation::Remote { remote })
    }

    pub(super) fn begin_branch(
        &self,
        checkout: &Checkout,
        id: String,
        plan: &crate::domain::wire::GitBranchPlan,
    ) -> io::Result<Pending<'_>> {
        let evidence = index::evidence(checkout).map_err(|_| invalid())?;
        self.start(
            checkout,
            evidence,
            id,
            Operation::Branch {
                branch: plan.operation(),
                head: plan.head.clone(),
                target: plan.target.clone(),
            },
        )
    }

    pub(super) fn begin_integration(
        &self,
        checkout: &Checkout,
        id: String,
        plan: &crate::domain::wire::GitIntegrationPlan,
        sync: Option<GitSyncReceipt>,
    ) -> io::Result<Pending<'_>> {
        let rewrite = plan.rewrite.as_ref().map(|plan| {
            plan.resume
                .as_ref()
                .map_or_else(|| id.clone(), |r| r.id.clone())
        });
        let evidence = index::evidence(checkout).map_err(|_| invalid())?;
        self.start(
            checkout,
            evidence,
            id,
            Operation::Integration {
                sync: sync.map(Box::new),
                integration: plan.kind,
                rewrite,
                head: plan.head.clone(),
                target: plan.target.clone(),
            },
        )
    }

    pub(super) fn begin_conflict(
        &self,
        checkout: &Checkout,
        id: String,
        action: crate::domain::wire::GitConflictAction,
        stop: Option<Digest>,
    ) -> io::Result<Pending<'_>> {
        let evidence = index::evidence(checkout).map_err(|_| invalid())?;
        self.start_at(checkout, evidence, id, Operation::Conflict { conflict: action }, stop)
    }

    fn start(
        &self,
        checkout: &Checkout,
        evidence: Evidence,
        id: String,
        operation: Operation,
    ) -> io::Result<Pending<'_>> {
        self.start_at(checkout, evidence, id, operation, None)
    }

    fn start_at(
        &self,
        checkout: &Checkout,
        evidence: Evidence,
        id: String,
        operation: Operation,
        stop: Option<Digest>,
    ) -> io::Result<Pending<'_>> {
        if !valid_id(&id) {
            return Err(invalid());
        }
        let key = identity(checkout)?;
        checkout.verify().map_err(|_| invalid())?;
        let at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| invalid())?
            .as_millis()
            .try_into()
            .map_err(|_| invalid())?;
        let mut store = self.lock()?;
        if store.active.contains(&key) {
            return Err(ErrorKind::WouldBlock.into());
        }
        store.persist(
            &self.path,
            Event::Begin {
                id: id.clone(),
                at,
                checkout: key,
                stop,
                operation,
                context: evidence.context,
                original: evidence.index,
            },
        )?;
        store.active.insert(key);
        Ok(Pending {
            journal: self,
            checkout: key,
            id,
        })
    }

    fn pending(&self, checkout: &Checkout) -> io::Result<Vec<Record>> {
        let key = identity(checkout)?;
        let mut store = self.lock()?;
        if store.active.contains(&key) {
            return Ok(Vec::new());
        }
        store.refresh(&self.path)?;
        Ok(store.records.pending_pushes(key).cloned().collect())
    }

    pub(super) fn push_for(
        &self,
        checkout: &Checkout,
        id: &str,
        name: &str,
        evidence: &str,
    ) -> io::Result<Record> {
        let digest = remote_hash(name);
        self.pending(checkout)?
            .into_iter()
            .find(|r| {
                r.id == id
                    && matches!(&r.operation, Operation::Push {
            push, destination, ..
        } if *push == digest && destination == evidence)
            })
            .ok_or_else(invalid)
    }

    pub(super) fn acknowledge_push(&self, checkout: &Checkout, id: &str) -> io::Result<()> {
        let key = identity(checkout)?;
        checkout.verify().map_err(|_| invalid())?;
        let mut store = self.lock()?;
        if store.active.contains(&key) {
            return Err(ErrorKind::WouldBlock.into());
        }
        store.persist(&self.path, Event::AcknowledgePush { id, checkout: key })
    }

    pub(super) fn rewrite_marker(
        &self,
        checkout: &Checkout,
    ) -> io::Result<Option<(String, Option<Digest>)>> {
        let key = identity(checkout)?;
        let mut store = self.lock()?;
        store.refresh(&self.path)?;
        Ok(store
            .records
            .rewrite(key)
            .map(|(id, marker)| (id.to_owned(), marker)))
    }

    pub(super) fn interrupted(&self, checkout: &Checkout) -> io::Result<Option<String>> {
        let key = identity(checkout)?;
        let mut store = self.lock()?;
        if store.active.contains(&key) {
            return Ok(None);
        }
        store.refresh(&self.path)?;
        Ok(store.records.interrupted(key).map(|(id, _)| id.to_owned()))
    }

    pub(super) fn acknowledge_rewrite(&self, checkout: &Checkout, id: &str) -> io::Result<()> {
        let key = identity(checkout)?;
        checkout.verify().map_err(|_| invalid())?;
        let mut store = self.lock()?;
        if store.active.contains(&key) {
            return Err(ErrorKind::WouldBlock.into());
        }
        store.refresh(&self.path)?;
        if store.records.interrupted(key).map(|(receipt, _)| receipt) != Some(id) {
            return Err(invalid());
        }
        // A crash before the first checkpoint or after publication leaves
        // no file. An interrupted attempt never trusts its contents.
        match self.clear_rewrite(checkout) {
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            result => result?,
        }
        store.persist(&self.path, Event::AcknowledgeRewrite { id, checkout: key })
    }

    fn rewrite_path(&self, checkout: &Checkout) -> io::Result<PathBuf> {
        let key = identity(checkout)?;
        let mut name = self.path.file_name().ok_or_else(invalid)?.to_owned();
        name.push(format!(".rewrite-{:x}", Sha256::digest(key)));
        Ok(self.path.with_file_name(name))
    }

    pub(super) fn save_rewrite(&self, checkout: &Checkout, data: &[u8]) -> io::Result<Digest> {
        if data.len() > REWRITE_BYTES {
            return Err(invalid());
        }
        persist_bytes(&self.rewrite_path(checkout)?, data)?;
        Ok(Sha256::digest(data).into())
    }

    pub(super) fn load_rewrite(
        &self,
        checkout: &Checkout,
        expected: Digest,
    ) -> io::Result<Vec<u8>> {
        let path = self.rewrite_path(checkout)?;
        let dir = open_dir(path.parent().ok_or_else(invalid)?)?;
        let name = Path::new(path.file_name().ok_or_else(invalid)?);
        if stat_beneath(&dir, name)?.kind != Kind::File {
            return Err(invalid());
        }
        let mut bytes = Vec::new();
        open_beneath(&dir, name)?
            .take(REWRITE_BYTES as u64 + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() > REWRITE_BYTES || Digest::from(Sha256::digest(&bytes)) != expected {
            return Err(invalid());
        }
        Ok(bytes)
    }

    pub(super) fn clear_rewrite(&self, checkout: &Checkout) -> io::Result<()> {
        let path = self.rewrite_path(checkout)?;
        fs::remove_file(&path)?;
        open_dir(path.parent().ok_or_else(invalid)?)?.sync_all()
    }

    pub(super) fn matching_stop(
        &self,
        checkout: &Checkout,
        marker: Digest,
    ) -> Option<crate::domain::wire::GitStopMatch> {
        let key = identity(checkout).ok()?;
        let mut store = self.lock().ok()?;
        if store.active.contains(&key) {
            return None;
        }
        store.refresh(&self.path).ok()?;
        store.records.matching_stop(key, marker)
    }

    fn observe_fetch(&self, checkout: &Checkout, id: &str, tracking: Digest) -> io::Result<()> {
        checkout.verify().map_err(|_| invalid())?;
        let key = identity(checkout)?;
        let mut store = self.lock()?;
        if store.active.contains(&key) {
            return Err(ErrorKind::WouldBlock.into());
        }
        store.persist(&self.path, Event::ObserveFetch { checkout: key, id, tracking })
    }

    fn latest(&self, checkout: &Checkout) -> io::Result<Option<RecoveryRecords>> {
        let checkout = identity(checkout)?;
        let mut store = self.lock()?;
        if store.active.contains(&checkout) {
            return Ok(None);
        }
        store.refresh(&self.path)?;
        let Some(latest) = store.records.latest(checkout).cloned() else {
            return Ok(None);
        };
        let earlier = store.records.earlier_interruption(checkout).cloned();
        let cursor = store.fetch_cursor.get(&checkout).copied().unwrap_or_default();
        let candidates = store
            .records
            .pressure_fetches(checkout, cursor, store.byte_pressure());
        if !candidates.is_empty() {
            store.fetch_cursor.insert(checkout, cursor.wrapping_add(1));
        }
        Ok(Some((latest, earlier, candidates)))
    }
}

fn remote_hash(name: &str) -> String {
    format!("{:x}", Sha256::digest(name.as_bytes()))
}

pub(super) fn pending_pushes(
    checkout: &Checkout,
    journal: &Journal,
) -> io::Result<Option<Vec<crate::domain::wire::GitPendingPush>>> {
    let pending = journal.pending(checkout)?;
    if pending.is_empty() {
        return Ok(None);
    }
    let names = keepdeck_git::operation::remote::list(checkout)
        .unwrap_or_default()
        .into_iter()
        .map(|r| (remote_hash(&r.name), r.name))
        .collect::<std::collections::BTreeMap<_, _>>();
    Ok(Some(
        pending
            .into_iter()
            .filter_map(|record| {
                let Operation::Push {
                    push,
                    reference,
                    before,
                    after,
                    ..
                } = record.operation
                else {
                    return None;
                };
                Some(crate::domain::wire::GitPendingPush {
                    id: record.id,
                    at: record.at,
                    reference: reference.into_string(),
                    before,
                    after,
                    remote: names.get(&push).cloned(),
                })
            })
            .collect(),
    ))
}

/// Observe only when opening a full checkout. A broken journal must not
/// take away the user's read-only view, and discovery never replays a write.
pub(super) fn recover(
    checkout: &Checkout,
    journal: &Journal,
    branch: Option<&[u8]>,
    current: Option<&str>,
) -> Result<(Option<GitIndexRecovery>, Option<GitIndexRecovery>), GitFailure> {
    let (latest, earlier, candidates) = match journal.latest(checkout) {
        Ok(Some(pair)) => pair,
        Ok(None) => return Ok((None, None)),
        Err(_) => return Ok((Some(GitIndexRecovery::Unavailable), None)),
    };
    let needs_index = std::iter::once(&latest).chain(earlier.as_ref()).any(|r| {
        r.pending()
            && !matches!(r.operation, Operation::Push { .. } | Operation::Fetch { .. })
    });
    let local = if needs_index {
        match index::evidence_at(checkout, branch, current) {
            Ok(now) => Some((now.context, now.index)),
            Err(index::Error::Changed) => return Err(GitFailure::Changed),
            Err(_) => None,
        }
    } else {
        None
    };
    let mut tracking = fetch::Observations::new(checkout);
    // No repository or journal lock spans the ref scan. Settle at most
    // one extra receipt, and only through the usual checked transition.
    for record in candidates {
        if record.id == latest.id || earlier.as_ref().is_some_and(|r| r.id == record.id) {
            continue;
        }
        if let Operation::Fetch { fetch, destination, .. } = &record.operation {
            let Ok(now) = tracking.observe(fetch, destination) else { break };
            if record.compare(now, None) != crate::domain::journal::Comparison::Diverged {
                let _ = journal.observe_fetch(checkout, &record.id, now);
                break;
            }
        }
    }
    Ok((
        Some(observe(checkout, journal, latest, current, local, &mut tracking)),
        earlier.map(|r| observe(checkout, journal, r, current, local, &mut tracking)),
    ))
}

pub(super) fn index_locked(checkout: &Checkout) -> Option<bool> {
    let dir = open_dir(&checkout.layout().private).ok()?;
    match stat_beneath(&dir, Path::new("index.lock")) {
        Ok(_) => Some(true),
        Err(e) if e.kind() == ErrorKind::NotFound => Some(false),
        Err(_) => None,
    }
}

fn observe(
    checkout: &Checkout,
    journal: &Journal,
    record: Record,
    current: Option<&str>,
    local: Option<(Digest, Option<Digest>)>,
    tracking: &mut fetch::Observations<'_>,
) -> GitIndexRecovery {
    // Opening the dock cannot authorize a remote inspection. Local state
    // provides no evidence of whether a server accepted the update.
    if matches!(record.operation, Operation::Push { .. }) {
        return record.recovery(None, None);
    }
    let observed = if record.pending() {
        if let Operation::Fetch {
            fetch: remote,
            destination,
            ..
        } = &record.operation
        {
            tracking.observe(remote, destination).ok().map(|now| {
                // A failed save keeps the old interruption protected.
                // Still report what we could observe in this checkout.
                let _ = journal.observe_fetch(checkout, &record.id, now);
                (now, None)
            })
        } else {
            local
        }
    } else {
        None
    };
    record.recovery(observed, current)
}

pub(super) struct PendingPush<'a> {
    pending: Pending<'a>,
    branch: bool,
}

pub(super) struct Pending<'a> {
    journal: &'a Journal,
    checkout: Digest,
    id: String,
}

impl Pending<'_> {
    pub(super) fn prepared(&mut self, digest: Digest) -> io::Result<()> {
        self.journal
            .lock()?
            .persist(&self.journal.path, Event::Prepared(&self.id, digest))
    }

    pub(super) fn stopped(self, marker: Option<Digest>) -> io::Result<()> {
        self.journal
            .lock()?
            .persist(&self.journal.path, Event::Stopped(&self.id, marker))
    }

    pub(super) fn empty(self) -> io::Result<()> {
        self.journal
            .lock()?
            .persist(&self.journal.path, Event::Empty(&self.id))
    }

    pub(super) fn finish(self, applied: bool) -> io::Result<()> {
        let mut store = self.journal.lock()?;
        store.persist(&self.journal.path, Event::Finished(&self.id, applied))
    }
}

impl Drop for Pending<'_> {
    fn drop(&mut self) {
        // Loss of the worker is not evidence that publication failed.
        if let Ok(mut store) = self.journal.lock() {
            store.active.remove(&self.checkout);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::journal::Comparison;
    use crate::domain::wire::{GitIndexRecovery, GitIndexStatus};
    use crate::infrastructure::tests::git;
    use keepdeck_git::index::{self, Action};
    use std::os::unix::fs::{symlink, PermissionsExt};

    fn recover(checkout: &Checkout, journal: &Journal) -> Option<GitIndexRecovery> {
        let current = keepdeck_git::repo::head_commit(checkout.selected())
            .ok()
            .flatten();
        let branch = keepdeck_git::repo::current_branch_bytes(checkout.selected()).unwrap();
        super::recover(checkout, journal, branch.as_deref(), current.as_deref())
            .unwrap()
            .0
    }

    pub(super) fn fixture() -> (tempfile::TempDir, Checkout, PathBuf) {
        let home = tempfile::tempdir().unwrap();
        let root = home.path().join("private-repo");
        fs::create_dir(&root).unwrap();
        git(&root, &["init", "-q", "-b", "main"], b"");
        let checkout = Checkout::open(&root).unwrap();
        let path = home.path().join("operations/index.json");
        (home, checkout, path)
    }

    fn begin<'a>(journal: &'a Journal, checkout: &Checkout) -> io::Result<Pending<'a>> {
        journal.begin(
            checkout,
            Evidence {
                context: [1; 32],
                index: None,
            },
            Uuid::new_v4().to_string(),
            GitIndexAction::Unstage,
            3,
            true,
        )
    }

    #[test]
    fn recovery_rejects_a_tip_moved_on_the_same_branch_during_discovery() {
        let (_home, checkout, path) = fixture();
        let dir = checkout.selected();
        git(dir, &["commit", "--allow-empty", "-qm", "base"], b"");
        let before = git(dir, &["rev-parse", "HEAD"], b"");
        let tree = git(dir, &["rev-parse", "HEAD^{tree}"], b"");
        let after = git(dir, &["commit-tree", &tree, "-p", &before], b"next");
        let journal = Journal::new(path);
        drop(begin(&journal, &checkout).unwrap());
        git(dir, &["update-ref", "HEAD", &after, &before], b"");
        assert!(matches!(
            super::recover(&checkout, &journal, Some(b"main"), Some(&before)),
            Err(GitFailure::Changed)
        ));
        assert!(recover(&checkout, &journal).is_some());
    }

    #[test]
    fn a_full_journal_of_sha256_commits_fits_the_existing_byte_limit() {
        let mut records = Ledger::default();
        for n in 1..=128 {
            let id = Uuid::from_u128(n).to_string();
            let event = Event::Begin {
                id: id.clone(),
                at: 8_640_000_000_000_000,
                stop: None,
                checkout: [255; 32],
                operation: Operation::Commit {
                    oid: "c".repeat(64),
                    tree: "a".repeat(64),
                    after: [254; 32],
                },
                context: [255; 32],
                original: Some([255; 32]),
            };
            records = update(&records, event).state.unwrap();
            records = update(&records, Event::Finished(&id, false)).state.unwrap();
        }
        let disk = Disk {
            version: VERSION,
            checksum: checksum(&records).unwrap(),
            records,
        };
        assert!(serde_json::to_vec(&disk).unwrap().len() as u64 <= MAX_BYTES);
    }

    #[test]
    fn long_push_refs_reclaim_completed_receipts_and_preserve_pending_ones() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("journal.json");
        let mut store = Store::default();
        let push = |n: u128| Event::Begin {
            id: Uuid::from_u128(n).to_string(),
            at: n as u64,
            stop: None,
            checkout: [1; 32],
            operation: Operation::Push {
                push: "a".repeat(64),
                destination: "b".repeat(64),
                reference: format!("refs/tags/{}{n}", ("x".repeat(120) + "/").repeat(33)).into(),
                before: None,
                after: Some("c".repeat(40)),
            },
            context: [255; 32],
            original: None,
        };
        // One unresolved push predates all completed receipts. The byte
        // limit is reached long before the count reaches 128.
        for n in 1..=34 {
            store.persist(&path, push(n)).unwrap();
            if n > 1 {
                let id = Uuid::from_u128(n).to_string();
                store.persist(&path, Event::Finished(&id, true)).unwrap();
            }
        }
        let id = Uuid::new_v4().to_string();
        store
            .persist(
                &path,
                Event::Begin {
                    id: id.clone(),
                    at: 35,
                    stop: None,
                    checkout: [1; 32],
                    operation: Operation::Index {
                        action: GitIndexAction::Stage,
                        count: 1,
                        lines: false,
                    },
                    context: [255; 32],
                    original: None,
                },
            )
            .unwrap();
        store.persist(&path, Event::Prepared(&id, [255; 32])).unwrap();
        store.persist(&path, Event::Finished(&id, true)).unwrap();
        let mut reopened = Store::default();
        reopened.refresh(&path).unwrap();
        assert_eq!(reopened.records.latest([1; 32]).unwrap().id, id);
        let pending = reopened.records.earlier_interruption([1; 32]).unwrap();
        assert_eq!(pending.id, Uuid::from_u128(1).to_string());
        assert_eq!(reopened.records.pending_pushes([1; 32]).count(), 1);
        assert!(fs::metadata(&path).unwrap().len() <= MAX_BYTES);

        // Once only unresolved pushes remain, a refused Begin must not
        // persist even a partial eviction or change the prior checksum.
        for n in 36..=70 {
            let before = fs::read(&path).unwrap();
            if reopened.persist(&path, push(n)).is_err() {
                assert_eq!(fs::read(&path).unwrap(), before);
                assert_eq!(
                    reopened.records.pending_pushes([1; 32]).count(),
                    (n - 35) as usize
                );
                return;
            }
        }
        panic!("overfull pending push ledger was accepted");
    }

    #[test]
    fn reopening_a_push_never_infers_server_state_from_local_refs() {
        let (_home, checkout, path) = fixture();
        let dir = checkout.selected();
        use crate::domain::wire::GitPushObservation::*;
        use keepdeck_git::operation::remote::connection::{Access, Contact, Direction};
        let remote = "private-server";
        let url = "https://example.invalid/secret-project";
        git(dir, &["remote", "add", remote, url], b"");
        git(dir, &["commit", "-qm", "root", "--allow-empty"], b"");
        git(dir, &["tag", "release"], b"");
        let id = Uuid::new_v4().to_string();
        let journal = Journal::new(path.clone());
        let receipt = push::Receipt {
            destination: Contact::plan(&checkout, remote, Direction::Push, Access::Anonymous)
                .unwrap()
                .evidence(),
            reference: "refs/tags/release".into(),
            before: Some("a".repeat(40)),
            after: None,
        };
        let pending = journal
            .begin_push(&checkout, id.clone(), remote, receipt, &[])
            .unwrap();
        assert_eq!(recover(&checkout, &journal), None);
        assert!(journal.acknowledge_push(&checkout, &id).is_err());
        assert!(pending_pushes(&checkout, &journal).unwrap().is_none());
        drop(pending);
        let disk = fs::read_to_string(&path).unwrap();
        assert!(!disk.contains(remote) && !disk.contains("secret-project"));
        for remove in [false, true] {
            if remove {
                git(dir, &["tag", "-d", "release"], b"");
            }
            assert!(matches!(recover(&checkout, &Journal::new(path.clone())),
                Some(GitIndexRecovery::Push { id: seen, operation: crate::domain::wire::GitPushKind::DeleteRemoteTag, status: GitIndexStatus::Unknown, .. }) if seen == id));
            assert_eq!(fs::read_to_string(&path).unwrap(), disk);
        }
        let reopened = Journal::new(path.clone());
        let approved = Contact::plan(&checkout, remote, Direction::Push, Access::Anonymous)
            .unwrap()
            .evidence();
        let first = reopened
            .push_for(&checkout, &id, remote, &approved)
            .unwrap();
        assert_eq!(first.observe_push(None), Some(Unadvertised));
        assert_eq!(first.observe_push(Some(&"a".repeat(40))), Some(Before));
        assert_eq!(first.observe_push(Some(&"b".repeat(40))), Some(Diverged));
        let other = Uuid::new_v4().to_string();
        drop(
            reopened
                .begin_push(
                    &checkout,
                    other.clone(),
                    remote,
                    push::Receipt {
                        destination: approved.clone(),
                        reference: "refs/tags/next".into(),
                        before: None,
                        after: Some("c".repeat(40)),
                    },
                    &[],
                )
                .unwrap(),
        );
        let latest = reopened
            .push_for(&checkout, &other, remote, &approved)
            .unwrap();
        assert_eq!(latest.observe_push(Some(&"c".repeat(40))), Some(After));
        assert_eq!(
            pending_pushes(&checkout, &reopened).unwrap().unwrap().len(),
            2
        );
        git(
            dir,
            &[
                "remote",
                "set-url",
                "--push",
                remote,
                "https://example.invalid/another",
            ],
            b"",
        );
        let changed = Contact::plan(&checkout, remote, Direction::Push, Access::Anonymous)
            .unwrap()
            .evidence();
        assert!(reopened.push_for(&checkout, &id, remote, &changed).is_err());
        assert!(reopened
            .push_for(&checkout, &id, "different", &approved)
            .is_err());
        git(dir, &["remote", "remove", remote], b"");
        reopened.acknowledge_push(&checkout, &other).unwrap();
        assert!(reopened.acknowledge_push(&checkout, &other).is_err());
        let reopened = Journal::new(path);
        let reminders = pending_pushes(&checkout, &reopened).unwrap().unwrap();
        assert_eq!(reminders.len(), 1);
        assert_eq!(reminders[0].id, id);
        assert!(reminders[0].remote.is_none());
        reopened.acknowledge_push(&checkout, &id).unwrap();
        assert!(pending_pushes(&checkout, &reopened).unwrap().is_none());
    }

    #[test]
    fn a_branch_update_preserves_both_tips_for_explicit_inspection_after_restart() {
        use crate::domain::wire::{GitPushKind, GitPushObservation};
        let (_home, checkout, path) = fixture();
        let id = Uuid::new_v4().to_string();
        let receipt = push::Receipt {
            destination: "d".repeat(64),
            reference: "refs/heads/main".into(),
            before: Some("a".repeat(40)),
            after: Some("b".repeat(40)),
        };
        drop(
            Journal::new(path.clone())
                .begin_push(&checkout, id.clone(), "origin", receipt, &[])
                .unwrap(),
        );
        let reopened = Journal::new(path);
        assert!(matches!(
            recover(&checkout, &reopened),
            Some(GitIndexRecovery::Push {
                operation: GitPushKind::PublishBranch,
                status: GitIndexStatus::Unknown,
                ..
            })
        ));
        let record = reopened
            .push_for(&checkout, &id, "origin", &"d".repeat(64))
            .unwrap();
        for (oid, expected) in [
            ("a", GitPushObservation::Before),
            ("b", GitPushObservation::After),
            ("c", GitPushObservation::Diverged),
        ] {
            assert_eq!(record.observe_push(Some(&oid.repeat(40))), Some(expected));
        }
    }

    #[test]
    fn interrupted_rewrite_cannot_resume_from_the_previous_pause_before_publication() {
        use crate::domain::wire::{GitIntegrationKind, GitRewriteStatus};
        let (_home, checkout, path) = fixture();
        let root = checkout.selected();
        git(root, &["commit", "-qm", "root", "--allow-empty"], b"");
        let head = git(root, &["rev-parse", "HEAD"], b"");
        let journal = Journal::new(path.clone());
        let id = Uuid::new_v4().to_string();
        let receipt = |key| {
            journal
                .start(
                    &checkout,
                    index::evidence(&checkout).unwrap(),
                    key,
                    Operation::Integration {
                        sync: None,
                        integration: GitIntegrationKind::Rebase,
                        rewrite: Some(id.clone()),
                        head: head.clone(),
                        target: "c".repeat(40),
                    },
                )
                .unwrap()
        };
        receipt(id.clone()).stopped(Some([1; 32])).unwrap();
        assert_eq!(journal.interrupted(&checkout).unwrap(), None);
        assert!(journal.acknowledge_rewrite(&checkout, &id).is_err());
        let next = Uuid::new_v4().to_string();
        let pending = receipt(next.clone());
        assert_eq!(journal.interrupted(&checkout).unwrap(), None);
        assert!(journal.acknowledge_rewrite(&checkout, &next).is_err());
        drop(pending);
        let reopened = Journal::new(path.clone());
        assert_eq!(
            reopened.rewrite_marker(&checkout).unwrap(),
            Some((id.clone(), None))
        );
        assert_eq!(
            crate::infrastructure::rewrite::status(&reopened, &checkout, ""),
            Some(GitRewriteStatus::Unknown)
        );
        assert_eq!(reopened.interrupted(&checkout).unwrap(), Some(next.clone()));
        assert!(reopened.acknowledge_rewrite(&checkout, &id).is_err());
        reopened.acknowledge_rewrite(&checkout, &next).unwrap();
        assert!(reopened.acknowledge_rewrite(&checkout, &next).is_err());
        let cleared = Journal::new(path);
        assert_eq!(cleared.rewrite_marker(&checkout).unwrap(), None);
        assert!(cleared.latest(&checkout).unwrap().is_none());
        assert_eq!(git(root, &["rev-parse", "main"], b""), head);
    }

    #[test]
    fn reopening_reports_only_the_latest_recorded_conflict_step() {
        use crate::domain::wire::{GitConflictAction, GitStopMatch};
        let (_home, checkout, path) = fixture();
        git(
            checkout.selected(),
            &["commit", "-qm", "root", "--allow-empty"],
            b"",
        );
        Journal::new(path.clone())
            .start(
                &checkout,
                index::evidence(&checkout).unwrap(),
                Uuid::new_v4().to_string(),
                Operation::Integration {
                    sync: None,
                    integration: crate::domain::wire::GitIntegrationKind::Rebase,
                    rewrite: None,
                    head: git(checkout.selected(), &["rev-parse", "HEAD"], b""),
                    target: "c".repeat(40),
                },
            )
            .unwrap()
            .stopped(Some([0; 32]))
            .unwrap();
        assert_eq!(
            Journal::new(path.clone()).matching_stop(&checkout, [0; 32]),
            Some(GitStopMatch::Start)
        );
        let original = git(checkout.selected(), &["rev-parse", "HEAD"], b"");
        for (action, previous, marker) in [
            (GitConflictAction::Continue, [0; 32], [1; 32]),
            (GitConflictAction::Skip, [1; 32], [2; 32]),
        ] {
            Journal::new(path.clone())
                .begin_conflict(&checkout, Uuid::new_v4().to_string(), action, Some(previous))
                .unwrap()
                .stopped(Some(marker))
                .unwrap();
            let reopened = Journal::new(path.clone());
            assert_eq!(
                reopened.matching_stop(&checkout, marker),
                Some(GitStopMatch::Step)
            );
            assert!(matches!(
                recover(&checkout, &reopened),
                Some(GitIndexRecovery::Conflict { stopped: true, head: Some(oid), .. }) if oid == original
            ));
        }
        let reopened = Journal::new(path);
        assert_eq!(reopened.matching_stop(&checkout, [1; 32]), None);
        reopened.begin_conflict(&checkout, Uuid::new_v4().to_string(),
            GitConflictAction::Continue, Some([1; 32])).unwrap().finish(true).unwrap();
        assert!(matches!(recover(&checkout, &reopened), Some(GitIndexRecovery::Conflict { head: None, .. })));
    }

    #[test]
    fn interrupted_integration_reports_head_and_index_separately_without_repairing_either() {
        use crate::domain::wire::{
            GitCommitIndexStatus::{Changed, Same, Unknown},
            GitIntegrationHead::{Original, Target},
            GitIntegrationKind,
        };
        let (_home, checkout, path) = fixture();
        let dir = checkout.selected();
        let file = dir.join("tracked");
        fs::write(&file, "before").unwrap();
        git(dir, &["add", "tracked"], b"");
        git(dir, &["commit", "-qm", "root"], b"");
        let head = git(dir, &["rev-parse", "HEAD"], b"");
        fs::write(&file, "after").unwrap();
        git(dir, &["commit", "-qam", "next"], b"");
        let target = git(dir, &["rev-parse", "HEAD"], b"");
        git(dir, &["reset", "--hard", &head], b"");
        let journal = Journal::new(path.clone());
        drop(
            journal
                .start(
                    &checkout,
                    index::evidence(&checkout).unwrap(),
                    Uuid::new_v4().to_string(),
                    Operation::Integration {
                        sync: None,
                        integration: GitIntegrationKind::Merge,
                        rewrite: None,
                        head: head.clone(),
                        target: target.clone(),
                    },
                )
                .unwrap(),
        );
        drop(journal);
        let index = checkout.layout().private.join("index");
        let check = |expected_head, expected_index| {
            let reopened = Checkout::open(dir).unwrap();
            let bytes = fs::read(&index).ok();
            let reference = git(dir, &["rev-parse", "HEAD"], b"");
            let result = recover(&reopened, &Journal::new(path.clone())).unwrap();
            let GitIndexRecovery::Integration {
                observed,
                index: actual,
                status,
                ..
            } = result
            else {
                panic!("unexpected receipt {result:?}");
            };
            assert_eq!((observed, actual), (expected_head, expected_index));
            assert!(!matches!(
                status,
                GitIndexStatus::Applied | GitIndexStatus::Failed
            ));
            assert_eq!(git(dir, &["rev-parse", "HEAD"], b""), reference);
            assert_eq!(fs::read(&index).ok(), bytes);
            assert_eq!(fs::read(&file).unwrap(), b"before");
        };
        check(Original, Same);
        git(dir, &["update-ref", "HEAD", &target], b"");
        check(Target, Same);
        git(dir, &["read-tree", &target], b"");
        check(Target, Changed);
        git(dir, &["update-ref", "HEAD", &head], b"");
        check(Original, Changed);
        fs::remove_file(&index).unwrap();
        fs::create_dir(&index).unwrap();
        check(Original, Unknown);
    }

    #[test]
    fn a_full_journal_can_observe_a_fetch_behind_two_unrelated_interruptions() {
        use keepdeck_git::operation::remote::connection::{Access, Contact, Direction};
        let (_home, checkout, path) = fixture();
        let dir = checkout.selected();
        git(dir, &["remote", "add", "origin", "https://example.invalid/repo"], b"");
        git(dir, &["commit", "-qm", "root", "--allow-empty"], b"");
        let remote = remote_hash("origin");
        let destination = Contact::plan(&checkout, "origin", Direction::Fetch, Access::Anonymous)
            .unwrap().evidence();
        let tracking = fetch::observe(&checkout, &remote, &destination).unwrap();
        let key = identity(&checkout).unwrap();
        let mut records = Ledger::default();
        for n in 1..=128 {
            let operation = if n <= 2 {
                Operation::Fetch {
                    sync: None,
                    fetch: remote.clone(), destination: destination.clone(), after: [2; 32],
                }
            } else {
                Operation::Index { action: GitIndexAction::Stage, count: 1, lines: false }
            };
            let event = Event::Begin {
                id: Uuid::from_u128(n).to_string(),
                at: 1,
                checkout: key,
                stop: None,
                operation,
                context: if n == 2 { tracking } else { [3; 32] },
                original: None,
            };
            records = update(&records, event).state.unwrap();
        }
        let disk = Disk { version: VERSION, checksum: checksum(&records).unwrap(), records };
        persist_bytes(&path, &serde_json::to_vec(&disk).unwrap()).unwrap();
        let journal = Journal::new(path.clone());
        assert!(begin(&journal, &checkout).is_err());
        let current = git(dir, &["rev-parse", "HEAD"], b"");
        let (last, earlier) = super::recover(&checkout, &journal, Some(b"main"), Some(&current)).unwrap();
        assert!(matches!(last, Some(GitIndexRecovery::Receipt { id, .. }) if id == Uuid::from_u128(128).to_string()));
        assert!(matches!(earlier, Some(GitIndexRecovery::Receipt { id, .. }) if id == Uuid::from_u128(127).to_string()));
        let reopened = Journal::new(path);
        begin(&reopened, &checkout).unwrap().finish(false).unwrap();
        assert!(begin(&reopened, &checkout).is_ok());
    }

    #[test]
    fn byte_pressure_observes_an_old_fetch_before_the_record_limit() {
        use keepdeck_git::operation::remote::connection::{Access, Contact, Direction};
        let (_home, checkout, path) = fixture();
        let dir = checkout.selected();
        git(dir, &["remote", "add", "origin", "https://example.invalid/repo"], b"");
        git(dir, &["commit", "-qm", "root", "--allow-empty"], b"");
        let remote = remote_hash("origin");
        let destination = Contact::plan(&checkout, "origin", Direction::Fetch, Access::Anonymous)
            .unwrap()
            .evidence();
        let tracking = fetch::observe(&checkout, &remote, &destination).unwrap();
        let key = identity(&checkout).unwrap();
        let mut store = Store::default();
        for n in 1..=128 {
            let operation = match n {
                1 => Operation::Fetch {
                    sync: None,
                    fetch: remote.clone(),
                    destination: destination.clone(),
                    after: [2; 32],
                },
                2..=27 => Operation::Push {
                    push: "a".repeat(64),
                    destination: "b".repeat(64),
                    reference: format!("refs/tags/{}{n}", ("x".repeat(120) + "/").repeat(33)).into(),
                    before: None,
                    after: Some("c".repeat(40)),
                },
                _ => Operation::Index {
                    action: GitIndexAction::Unstage,
                    count: 3,
                    lines: true,
                },
            };
            let event = Event::Begin {
                id: Uuid::from_u128(n).to_string(),
                at: 1,
                checkout: key,
                stop: None,
                operation,
                context: if n == 1 { tracking } else { [1; 32] },
                original: None,
            };
            if store.persist(&path, event).is_err() {
                assert!(n > 29 && n < 128);
                let reopened = Journal::new(path.clone());
                assert!(recover(&checkout, &reopened).is_some());
                let recovered = Journal::new(path);
                begin(&recovered, &checkout).unwrap().finish(false).unwrap();
                assert_eq!(recovered.pending(&checkout).unwrap().len(), 26);
                return;
            }
        }
        panic!("expected byte pressure before the record limit");
    }

    #[test]
    fn reopening_an_interrupted_fetch_observes_refs_without_credentials_or_replaying() {
        use keepdeck_git::operation::remote::connection::{Access, Contact, Direction};
        let (_home, checkout, path) = fixture();
        let dir = checkout.selected();
        let name = "private-server";
        let url = "https://example.invalid/secret-project";
        git(dir, &["remote", "add", name, url], b"");
        git(dir, &["commit", "-qm", "root", "--allow-empty"], b"");
        let reference = "refs/remotes/private-server/main";
        let remote = format!("{:x}", Sha256::digest(name.as_bytes()));
        let destination = Contact::plan(&checkout, name, Direction::Fetch, Access::Anonymous)
            .unwrap()
            .evidence();
        let before = fetch::observe(&checkout, &remote, &destination).unwrap();
        git(dir, &["update-ref", reference, "HEAD"], b"");
        let after = fetch::observe(&checkout, &remote, &destination).unwrap();
        git(dir, &["update-ref", "-d", reference], b"");
        let journal = Journal::new(path.clone());
        let command = GitSyncReceipt::FetchAll {
            id: Uuid::new_v4().to_string(),
            last: false,
        };
        drop(
            journal
                .begin_fetch(
                    &checkout,
                    Uuid::new_v4().to_string(),
                    fetch::Receipt {
                        remote,
                        destination,
                        before,
                        after,
                    },
                    Some(command.clone()),
                )
                .unwrap(),
        );
        drop(journal);
        let receipt = fs::read_to_string(&path).unwrap();
        assert!(!receipt.contains(name) && !receipt.contains(url));
        let status = || match recover(&Checkout::open(dir).unwrap(), &Journal::new(path.clone())) {
            Some(GitIndexRecovery::Fetch {
                status,
                sync: Some(sync),
                ..
            }) if *sync == command => status,
            other => panic!("expected a tracking receipt, got {other:?}"),
        };
        assert_eq!(status(), GitIndexStatus::Before);
        assert_ne!(fs::read_to_string(&path).unwrap(), receipt);
        git(dir, &["update-ref", reference, "HEAD"], b"");
        assert_eq!(status(), GitIndexStatus::Before);
        // Recreate the same crash with publication on the other side.
        fs::write(&path, &receipt).unwrap();
        fs::write(dir.join("file"), b"dirty").unwrap();
        git(dir, &["add", "file"], b"");
        assert_eq!(status(), GitIndexStatus::After);
        git(
            dir,
            &["update-ref", "refs/remotes/private-server/other", "HEAD"],
            b"",
        );
        assert_eq!(status(), GitIndexStatus::After);
        fs::write(&path, &receipt).unwrap();
        assert_eq!(status(), GitIndexStatus::Diverged);
        git(
            dir,
            &[
                "remote",
                "set-url",
                name,
                "https://example.invalid/replaced",
            ],
            b"",
        );
        assert_eq!(status(), GitIndexStatus::Unknown);
        assert_eq!(fs::read_to_string(path).unwrap(), receipt);
    }

    fn recover_version_one(operation: &str) -> Option<GitIndexRecovery> {
        let (_home, checkout, path) = fixture();
        let key = serde_json::to_string(&identity(&checkout).unwrap()).unwrap();
        let context = serde_json::to_string(&[3u8; 32]).unwrap();
        // Encode the previous field order independently of the current Record.
        let records = format!(
            r#"[{{"id":"ed0ce223-62ec-4eb6-831b-d65e52a5ed64","at":1,{operation},"checkout":{key},"context":{context},"original":null,"phase":{{"Finished":true}}}}]"#
        );
        let digest: Digest = Sha256::digest(records.as_bytes()).into();
        let checksum = serde_json::to_string(&digest).unwrap();
        fs::create_dir(path.parent().unwrap()).unwrap();
        fs::write(
            &path,
            format!(r#"{{"version":1,"records":{records},"checksum":{checksum}}}"#),
        )
        .unwrap();
        recover(&checkout, &Journal::new(path))
    }

    #[test]
    fn a_legacy_continuation_keeps_its_checksum_without_inventing_a_head() {
        assert!(matches!(
            recover_version_one(r#""conflict":{"kind":"continue"}"#),
            Some(GitIndexRecovery::Conflict { head: None, status: GitIndexStatus::Applied, .. })
        ));
    }

    #[test]
    fn version_one_index_records_keep_their_original_checksum() {
        assert!(matches!(
            recover_version_one(r#""action":"stage","count":2,"lines":false"#),
            Some(GitIndexRecovery::Receipt {
                action: GitIndexAction::Stage,
                count: 2,
                status: GitIndexStatus::Applied,
                ..
            })
        ));
    }

    #[test]
    fn a_submodule_record_without_a_path_keeps_its_checksum_and_target() {
        let target = "a".repeat(40);
        assert!(matches!(
            recover_version_one(&format!(r#""submodule":true,"oid":"{target}""#)),
            Some(GitIndexRecovery::Submodule {
                path: None, oid, init: true, status: GitIndexStatus::Applied, ..
            }) if oid == target
        ));
    }

    #[test]
    fn interrupted_commit_observes_head_and_index_independently_on_restart() {
        use crate::domain::wire::GitCommitIndexStatus::{Changed, Same};
        use keepdeck_git::{commit, snapshot};

        for publish in [false, true] {
            let (_home, checkout, path) = fixture();
            let root = checkout.selected();
            git(root, &["config", "user.name", "Local"], b"");
            git(
                root,
                &["config", "user.email", "local@example.invalid"],
                b"",
            );
            fs::write(root.join("private-filename"), "secret material").unwrap();
            git(root, &["add", "private-filename"], b"");
            let version = snapshot::read_for_index(&checkout).unwrap().version;
            let candidate = commit::prepare(&checkout, &version, "private message").unwrap();
            let id = Uuid::new_v4().to_string();
            let mut oid = String::new();
            let mut tree = String::new();
            {
                let journal = Journal::new(path.clone());
                let mut pending = None;
                let result = candidate.apply(&checkout, |facts| {
                    oid = facts.oid.clone();
                    tree = facts.tree.clone();
                    pending = Some(journal.begin_commit(&checkout, id.clone(), facts)?);
                    assert!(journal.latest(&checkout)?.is_none());
                    if publish {
                        Ok(())
                    } else {
                        Err(io::Error::other("stop before publication"))
                    }
                });
                if publish {
                    assert_eq!(result, Ok(oid.clone()));
                } else {
                    assert_eq!(result, Err(commit::Error::Recording));
                }
                // Simulate process loss before the worker records its result.
            }
            let saved = fs::read_to_string(&path).unwrap();
            assert!(saved.contains(&tree));
            for private in [
                "private-repo",
                "private-filename",
                "secret material",
                "private message",
            ] {
                assert!(!saved.contains(private));
            }
            let check = |expected_head, expected_index| {
                let reopened = Checkout::open(root).unwrap();
                let result = recover(&reopened, &Journal::new(path.clone()));
                assert!(
                    matches!(result, Some(GitIndexRecovery::Commit {
                    id: seen, oid: target, status, index, ..
                }) if seen == id && target == oid && status == expected_head && index == expected_index),
                    "{expected_head:?}, {expected_index:?}"
                );
                assert_eq!(fs::read_to_string(&path).unwrap(), saved);
            };
            let expected = if publish {
                GitIndexStatus::After
            } else {
                GitIndexStatus::Before
            };
            let lock = checkout.layout().private.join("index.lock");
            assert_eq!(super::index_locked(&checkout), Some(false));
            fs::write(&lock, "another writer").unwrap();
            assert_eq!(super::index_locked(&checkout), Some(true));
            check(expected, Same);
            assert_eq!(fs::read(&lock).unwrap(), b"another writer");
            fs::remove_file(lock).unwrap();
            fs::write(root.join("other"), "second").unwrap();
            git(root, &["add", "other"], b"");
            check(expected, Changed);
            if publish {
                git(root, &["branch", "other-branch"], b"");
            }
            git(
                root,
                &["symbolic-ref", "HEAD", "refs/heads/other-branch"],
                b"",
            );
            check(GitIndexStatus::Diverged, Changed);
        }
    }

    #[test]
    fn restart_on_either_side_of_rename_reports_an_observation_without_replaying() {
        for publish in [false, true] {
            let (_home, checkout, path) = fixture();
            let root = checkout.selected();
            fs::write(root.join("private-filename"), "secret material").unwrap();
            let paths = [b"private-filename".to_vec()];
            let mut candidate = index::prepare(&checkout, Action::Stage, &paths).unwrap();
            let id = Uuid::new_v4().to_string();
            {
                let journal = Journal::new(path.clone());
                let mut pending = journal
                    .begin(
                        &checkout,
                        candidate.evidence().unwrap(),
                        id.clone(),
                        GitIndexAction::Stage,
                        1,
                        false,
                    )
                    .unwrap();
                assert!(journal.latest(&checkout).unwrap().is_none());
                assert!(begin(&journal, &checkout).is_err());
                let result = candidate.apply_recorded(&checkout, |digest| {
                    pending.prepared(digest)?;
                    assert!(journal.latest(&checkout).unwrap().is_none());
                    if publish {
                        Ok(())
                    } else {
                        Err(io::Error::other("interrupted before rename"))
                    }
                });
                assert_eq!(
                    result,
                    if publish {
                        Ok(())
                    } else {
                        Err(index::Error::Recording)
                    }
                );
                // No finish, as if the worker disappeared before acknowledging.
            }
            let lock = root.join(".git/index.lock");
            fs::write(&lock, "another writer").unwrap();
            let reopened = Checkout::open(root).unwrap();
            let journal = Journal::new(path.clone());
            let Some(GitIndexRecovery::Receipt {
                id: recovered,
                status,
                ..
            }) = recover(&reopened, &journal)
            else {
                panic!("expected an interrupted receipt");
            };
            assert_eq!(recovered, id);
            assert_eq!(
                status,
                if publish {
                    GitIndexStatus::After
                } else {
                    GitIndexStatus::Before
                }
            );
            assert_eq!(root.join(".git/index").exists(), publish);
            assert_eq!(fs::read_to_string(lock).unwrap(), "another writer");
            let bytes = fs::read_to_string(&path).unwrap();
            for private in ["private-repo", "private-filename", "secret material"] {
                assert!(!bytes.contains(private));
            }
            assert_eq!(
                fs::metadata(path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
    }

    #[test]
    fn recovery_detects_external_merge_and_rebase_changes_with_identical_index_bytes() {
        let (home, checkout, path) = fixture();
        let root = checkout.selected();
        let private = &checkout.layout().private;
        fs::write(root.join("file"), "base").unwrap();
        git(root, &["add", "file"], b"");
        git(root, &["commit", "-qm", "base"], b"");
        let other = git(
            root,
            &["commit-tree", "HEAD^{tree}", "-p", "HEAD"],
            b"other",
        );
        let original = fs::read(private.join("index")).unwrap();
        fs::write(root.join("file"), "external edit").unwrap();
        fs::write(private.join("index.lock"), "foreign").unwrap();

        // Interrupt before publication, then change only the operation markers.
        let interrupt = || {
            let journal = Journal::new(path.clone());
            let id = Uuid::new_v4().to_string();
            let evidence = index::evidence(&checkout).unwrap();
            let _pending = journal
                .begin(
                    &checkout,
                    evidence,
                    id.clone(),
                    GitIndexAction::Stage,
                    1,
                    false,
                )
                .unwrap();
            id
        };
        let check = |id: String| {
            let saved = fs::read(&path).unwrap();
            let reopened = Checkout::open(root).unwrap();
            assert!(matches!(
                recover(&reopened, &Journal::new(path.clone())),
                Some(GitIndexRecovery::Receipt { id: found, status: GitIndexStatus::Diverged, .. })
                    if found == id
            ));
            assert_eq!(fs::read(&path).unwrap(), saved);
            assert_eq!(fs::read(private.join("index")).unwrap(), original);
            assert_eq!(fs::read(private.join("index.lock")).unwrap(), b"foreign");
            assert_eq!(fs::read(root.join("file")).unwrap(), b"external edit");
        };

        for (marker, files) in [
            ("MERGE_HEAD", vec![("MERGE_HEAD", other.as_str())]),
            (
                "rebase-merge",
                vec![("rebase-merge/msgnum", "1"), ("rebase-merge/end", "2")],
            ),
            (
                "rebase-apply",
                vec![
                    ("rebase-apply/next", "1"),
                    ("rebase-apply/last", "2"),
                    ("rebase-apply/rebasing", ""),
                ],
            ),
        ] {
            let before = interrupt();
            for (file, value) in &files {
                let file = private.join(file);
                fs::create_dir_all(file.parent().unwrap()).unwrap();
                fs::write(file, value).unwrap();
            }
            check(before);
            for (file, value) in files {
                assert_eq!(fs::read_to_string(private.join(file)).unwrap(), value);
            }
            let during = interrupt();
            fs::rename(private.join(marker), home.path().join(marker)).unwrap();
            check(during);
            assert!(!private.join(marker).exists());
        }
    }

    #[test]
    fn receipts_follow_neither_linked_checkouts_nor_a_replacement_at_the_same_name() {
        let (home, checkout, path) = fixture();
        let root = checkout.selected();
        git(root, &["commit", "--allow-empty", "-qm", "root"], b"");
        let linked = home.path().join("linked");
        git(
            root,
            &[
                "worktree",
                "add",
                "-q",
                "--detach",
                linked.to_str().unwrap(),
            ],
            b"",
        );
        let other = Checkout::open(&linked).unwrap();
        let journal = Journal::new(path.clone());
        let mut pending = begin(&journal, &checkout).unwrap();
        pending.prepared([2; 32]).unwrap();
        assert!(journal.latest(&other).unwrap().is_none());
        begin(&journal, &other).unwrap().finish(false).unwrap();
        pending.finish(true).unwrap();
        let journal = Journal::new(path);
        assert_eq!(
            journal.latest(&other).unwrap().unwrap().0.outcome(),
            Some(false)
        );
        let (receipt, ..) = journal.latest(&checkout).unwrap().unwrap();
        assert_eq!(receipt.outcome(), Some(true));
        assert!(matches!(
            receipt.operation,
            Operation::Index {
                action: GitIndexAction::Unstage,
                count: 3,
                lines: true,
            }
        ));
        assert!(receipt.at > 0);
        fs::rename(root, home.path().join("old")).unwrap();
        fs::create_dir(root).unwrap();
        git(root, &["init", "-q", "-b", "main"], b"");
        let replacement = Checkout::open(root).unwrap();
        assert!(begin(&journal, &checkout).is_err());
        assert!(journal.latest(&replacement).unwrap().is_none());
    }

    #[test]
    fn failed_writes_preserve_the_last_durable_step_and_corruption_blocks_new_plans() {
        let (home, checkout, path) = fixture();
        let journal = Journal::new(path.clone());
        fs::create_dir(path.parent().unwrap()).unwrap();
        let tmp = path.with_extension("json.tmp");
        let target = home.path().join("foreign");
        fs::write(&target, b"keep").unwrap();
        symlink(&target, &tmp).unwrap();
        assert!(begin(&journal, &checkout).is_err());
        assert_eq!(fs::read(&target).unwrap(), b"keep");
        fs::remove_file(&tmp).unwrap();
        let mut pending = begin(&journal, &checkout).unwrap();
        fs::create_dir(&tmp).unwrap();
        assert!(pending.prepared([2; 32]).is_err());
        drop(pending);
        let (receipt, ..) = journal.latest(&checkout).unwrap().unwrap();
        assert_eq!(
            receipt.compare([1; 32], Some([2; 32])),
            Comparison::Diverged
        );
        fs::remove_dir(&tmp).unwrap();
        let mut pending = begin(&journal, &checkout).unwrap();
        pending.prepared([2; 32]).unwrap();
        fs::create_dir(&tmp).unwrap();
        assert!(pending.finish(true).is_err());
        fs::remove_dir(&tmp).unwrap();
        let journal = Journal::new(path.clone());
        let (receipt, ..) = journal.latest(&checkout).unwrap().unwrap();
        assert_eq!(receipt.outcome(), None);
        assert_eq!(receipt.compare([1; 32], Some([2; 32])), Comparison::After);

        let clean = fs::read_to_string(&path).unwrap();
        let changed = clean.replace("unstage", "stage");
        assert_ne!(clean, changed);
        for damaged in [
            changed.into_bytes(),
            b"{".to_vec(),
            vec![b' '; MAX_BYTES as usize + 1],
        ] {
            fs::write(&path, &damaged).unwrap();
            assert!(journal.latest(&checkout).is_err());
            assert!(begin(&journal, &checkout).is_err());
            assert_eq!(fs::read(&path).unwrap(), damaged);
        }
    }
}
