//! Discard uses the same durable storage budget as Reset. An opaque point
//! binds the operation and digest even after the receipt leaves the ledger.
use super::{
    content, index::failure, journal::{valid_id, Journal}, reset::Directory,
    GitOperations, Pin, Reply,
};
use crate::domain::{
    wire::{
        GitConflictOutcome as Outcome, GitDiscardAction, GitDiscardFile, GitDiscardImage,
        GitDiscardKind, GitDiscardPlan, GitDiscardPoint, GitDiscardRequest, GitFailure,
        GitRecoveryExport, GitRecoveryKind,
    },
    Approval, Catalog, Event, Observed, Preview,
};
use keepdeck_git::{
    checkout::Checkout,
    index::{discard, reset, Error},
    snapshot,
};
use std::path::PathBuf;
use std::sync::{atomic::{AtomicBool, Ordering}, Arc};
use uuid::Uuid;
use GitFailure::{IndexJournal, Revoked, Stale};

impl GitOperations {
    pub async fn discard_points(
        &self,
        owner: String,
        key: String,
        version: String,
    ) -> Result<Vec<GitDiscardPoint>, GitFailure> {
        match self.request(|ask| Event::Catalog {
            catalog: Catalog::DiscardPoints { version },
            ask, owner, key, roots: (self.latest)(),
        }).await? {
            Observed::DiscardPoints(entries) => Ok(entries),
            _ => Err(GitFailure::Unavailable),
        }
    }

    pub async fn plan_discard(
        &self,
        owner: String,
        key: String,
        request: GitDiscardRequest,
    ) -> Result<Arc<GitDiscardPlan>, GitFailure> {
        match self.request(|ask| Event::Preview {
            ask, owner, key, request: Preview::Discard(request), roots: (self.latest)(),
        }).await? {
            Observed::Approved(Approval::Discard(plan)) => Ok(plan),
            _ => Err(GitFailure::Unavailable),
        }
    }

    // Only the native picker supplies parent. Borrow the existing pinned
    // selection after the dialog, then check it again after unpacking.
    pub async fn export_recovery(
        &self,
        owner: String,
        key: String,
        request: GitRecoveryExport,
        parent: PathBuf,
    ) -> Result<String, GitFailure> {
        let access = self.review_access(owner, key).await?;
        let journal = self.journal.clone();
        let latest = self.latest.clone();
        keepdeck_fsm_runtime::supervised(move || {
            Ok((|| {
                let c = access.checkout().ok_or(Revoked)?;
                let dir = Directory::new(&c, &journal)?;
                dir.check(&journal)?;
                current(&c, &request.version)?;
                let copies = match request.kind {
                    GitRecoveryKind::Reset => reset::copies(&c, &dir.file(&request.id)?),
                    GitRecoveryKind::Discard => {
                        let (path, digest) = point(&dir, &request.id)?;
                        discard::copies(&c, &path, digest)
                    }
                }.map_err(failure)?;
                current(&c, &request.version)?;
                // Unpacking takes time, and a picked registration can go meanwhile.
                access.checkout().ok_or(Revoked)?;
                access.hold(&latest().live).ok_or(Revoked)?;
                copies.save(&parent).map_err(|e| match e {
                    Error::Uncertain => GitFailure::RecoveryIncomplete,
                    _ => GitFailure::RecoveryDestination,
                })
            })())
        }).await.map_err(|_| GitFailure::Unavailable)?
    }
}

fn current(c: &Checkout, version: &str) -> Result<(), GitFailure> {
    if snapshot::read_for_index(c).map_err(|_| Stale)?.version != version {
        return Err(Stale);
    }
    Ok(())
}

fn hex(hash: [u8; 32]) -> String {
    format!("{:x}", sha2::digest::Output::<sha2::Sha256>::from(hash))
}

fn point(dir: &Directory, id: &str) -> Result<(PathBuf, [u8; 32]), GitFailure> {
    let (key, hash) = id.rsplit_once('-').ok_or(Stale)?;
    if !valid_id(key) || hash.len() != 64 || !hash.is_ascii() {
        return Err(Stale);
    }
    let mut digest = [0; 32];
    for (i, byte) in digest.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hash[i * 2..i * 2 + 2], 16).map_err(|_| Stale)?;
    }
    if hex(digest) != hash {
        return Err(Stale);
    }
    Ok((dir.path.join(format!("{}discard-{id}", dir.prefix)), digest))
}

pub(super) fn read(pin: &Pin, version: &str, journal: &Journal, cancelled: &AtomicBool) -> Reply {
    let c = pin.checkout.get().ok_or(Revoked)?;
    content::checked(c, cancelled, || {
        current(c, version)?;
        let dir = Directory::new(c, journal)?;
        let mut points = Vec::new();
        if !dir.path.try_exists().map_err(|_| IndexJournal)? {
            return Ok(Observed::DiscardPoints(points));
        }
        dir.check(journal)?;
        let prefix = format!("{}discard-", dir.prefix);
        for entry in dir.entries()? {
            if cancelled.load(Ordering::Acquire) {
                return Err(Stale);
            }
            let entry = entry.map_err(|_| IndexJournal)?;
            let name = entry.file_name();
            let Some(id) = name.to_str().and_then(|s| s.strip_prefix(&prefix)) else {
                continue;
            };
            let Ok((path, digest)) = point(&dir, id) else { continue };
            let Ok(count) = discard::file_count(c, &path, digest) else { continue };
            let timestamp = entry.metadata().and_then(|m| m.modified())
                .map_err(|_| IndexJournal)?
                .duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs() as i64;
            points.push(GitDiscardPoint { id: id.into(), timestamp, count });
        }
        points.sort_by(|a, b| b.timestamp.cmp(&a.timestamp).then_with(|| b.id.cmp(&a.id)));
        Ok(Observed::DiscardPoints(points))
    })
}

fn image(state: &discard::FileState) -> GitDiscardImage {
    GitDiscardImage { mode: state.mode, bytes: state.bytes, digest: hex(state.digest) }
}

fn changes(candidate: &discard::Candidate) -> Vec<GitDiscardFile> {
    candidate.changes().iter().map(|change| GitDiscardFile {
        path: change.path.clone().into(),
        before: change.before.as_ref().map(image),
        after: change.after.as_ref().map(image),
    }).collect()
}

fn restore(
    c: &Checkout,
    version: &str,
    dir: &Directory,
    id: &str,
) -> Result<discard::Candidate, GitFailure> {
    let (path, digest) = point(dir, id)?;
    discard::restore(c, version, &path, digest).map_err(failure)
}

pub(super) fn preview(
    pin: &Pin,
    scope: String,
    request: GitDiscardRequest,
    journal: &Journal,
    cancelled: &AtomicBool,
) -> Reply {
    let c = pin.checkout.get().ok_or(Revoked)?;
    content::checked(c, cancelled, || {
        let dir = Directory::new(c, journal)?;
        dir.check(journal)?;
        let version = request.version;
        let (candidate, operation, source) = match request.action {
            GitDiscardAction::Discard { paths } => {
                let paths = paths.iter().map(|p| p.bytes().to_vec()).collect::<Vec<_>>();
                let candidate = discard::prepare(c, &version, &paths).map_err(failure)?;
                (candidate, GitDiscardKind::Discard, None)
            }
            GitDiscardAction::Restore { id } => (
                restore(c, &version, &dir, &id)?,
                GitDiscardKind::RestoreDiscard,
                Some(id),
            ),
        };
        Ok(Observed::Approved(Approval::Discard(Arc::new(GitDiscardPlan {
            scope,
            token: Uuid::new_v4().to_string(),
            version,
            operation,
            files: changes(&candidate),
            source,
            digest: candidate.archive_info().0,
            index: candidate.evidence().index,
        }))))
    })
}

pub(super) fn run(
    c: &Checkout,
    plan: &GitDiscardPlan,
    id: &str,
    journal: &Journal,
) -> Result<Outcome, GitFailure> {
    let _guard = journal.reset_writer.try_lock().map_err(|_| GitFailure::Busy)?;
    let dir = Directory::new(c, journal)?;
    dir.check(journal)?;
    let (candidate, key) = if let Some(key) = &plan.source {
        (restore(c, &plan.version, &dir, key)?, key.clone())
    } else {
        let paths = plan.files.iter().map(|f| f.path.bytes().to_vec()).collect::<Vec<_>>();
        let candidate = discard::prepare(c, &plan.version, &paths).map_err(failure)?;
        (candidate, format!("{id}-{}", hex(plan.digest)))
    };
    let (digest, size) = candidate.archive_info();
    if digest != plan.digest || candidate.evidence().index != plan.index || changes(&candidate) != plan.files {
        return Err(Stale);
    }
    let (path, expected) = point(&dir, &key)?;
    if expected != digest {
        return Err(Stale);
    }
    if plan.source.is_none() && size > dir.prepare(journal)? {
        return Err(GitFailure::ResetStorageFull);
    }
    let evidence = candidate.evidence().clone();
    let mut pending = None;
    let result = candidate.apply_recorded(c, &path, |actual| {
        if actual != expected || dir.check(journal).is_err() {
            return Err(std::io::ErrorKind::InvalidData.into());
        }
        pending = Some(journal.begin_discard(c, id.into(), evidence, plan.operation, key)?);
        Ok(())
    });
    if result == Err(Error::Uncertain) {
        return Ok(Outcome::Unknown);
    }
    if let Some(receipt) = pending {
        if receipt.finish(result.is_ok()).is_err() {
            return Ok(Outcome::Unknown);
        }
    }
    result.map(|()| Outcome::Completed).map_err(failure)
}
