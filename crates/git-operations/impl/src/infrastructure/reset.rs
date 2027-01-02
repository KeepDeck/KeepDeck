//! Reset archives are independent of journal compaction. Only the original
//! operation id crosses IPC. Resolve its path under the current checkout key.
use super::{
    content,
    index::failure,
    journal::{identity, valid_id, Journal},
    GitOperations, Pin, Reply,
};
use crate::domain::{
    reset::capacity,
    wire::{
        GitFailure, GitResetAction, GitResetFile, GitResetKind, GitResetMode, GitResetPlan,
        GitResetPoint, GitResetRequest,
    },
    Approval, Catalog, Event, Observed, Preview,
};
use keepdeck_fs::beneath::open_dir;
use keepdeck_git::{
    checkout::Checkout,
    index::{reset, Error},
    layout::Layout,
    operation::control::Outcome,
    snapshot,
};
use sha2::{Digest, Sha256};
use std::{
    fs, io,
    os::unix::fs::{DirBuilderExt, MetadataExt},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};
use uuid::Uuid;
use GitFailure::{IndexJournal, Stale};

impl GitOperations {
    pub async fn reset_points(
        &self,
        owner: String,
        key: String,
        version: String,
    ) -> Result<Vec<GitResetPoint>, GitFailure> {
        match self
            .request(|ask| Event::Catalog {
                catalog: Catalog::ResetPoints { version },
                ask,
                owner,
                key,
                roots: (self.latest)(),
            })
            .await?
        {
            Observed::ResetPoints(entries) => Ok(entries),
            _ => Err(GitFailure::Unavailable),
        }
    }

    pub async fn plan_reset(
        &self,
        owner: String,
        key: String,
        request: GitResetRequest,
    ) -> Result<Arc<GitResetPlan>, GitFailure> {
        match self
            .request(|ask| Event::Preview {
                ask,
                owner,
                key,
                request: Preview::Reset(request),
                roots: (self.latest)(),
            })
            .await?
        {
            Observed::Approved(Approval::Reset(plan)) => Ok(plan),
            _ => Err(GitFailure::Unavailable),
        }
    }
}

impl From<GitResetMode> for reset::Mode {
    fn from(mode: GitResetMode) -> Self {
        match mode {
            GitResetMode::Soft => Self::Soft,
            GitResetMode::Mixed => Self::Mixed,
            GitResetMode::Hard => Self::Hard,
        }
    }
}
impl From<reset::Mode> for GitResetMode {
    fn from(mode: reset::Mode) -> Self {
        match mode {
            reset::Mode::Soft => Self::Soft,
            reset::Mode::Mixed => Self::Mixed,
            reset::Mode::Hard => Self::Hard,
        }
    }
}

pub(super) struct Directory<'a> {
    layout: &'a Layout,
    pub path: PathBuf,
    pub prefix: String,
}

impl<'a> Directory<'a> {
    pub(super) fn new(c: &'a Checkout, journal: &Journal) -> Result<Self, GitFailure> {
        let path = journal.reset_dir();
        let key = identity(c).map_err(|_| IndexJournal)?;
        Ok(Self {
            layout: c.layout(),
            path,
            prefix: format!("{:x}-", Sha256::digest(key)),
        })
    }

    pub(super) fn file(&self, id: &str) -> Result<PathBuf, GitFailure> {
        if !valid_id(id) {
            return Err(Stale);
        }
        Ok(self.path.join(format!("{}{id}", self.prefix)))
    }

    pub(super) fn check(&self, journal: &Journal) -> Result<(), GitFailure> {
        match fs::symlink_metadata(&self.path) {
            Ok(m) if m.is_dir() && m.mode() & 0o077 == 0 => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            _ => return Err(IndexJournal),
        }
        // A first journal write can create its parent. Resolve the existing
        // prefix before letting it create anything in another checkout.
        let mut parent = self.path.parent().ok_or(IndexJournal)?;
        while matches!(fs::symlink_metadata(parent), Err(e) if e.kind() == io::ErrorKind::NotFound)
        {
            parent = parent.parent().ok_or(IndexJournal)?;
        }
        let suffix = self.path.strip_prefix(parent).map_err(|_| IndexJournal)?;
        if suffix
            .components()
            .any(|c| !matches!(c, std::path::Component::Normal(_)))
        {
            return Err(IndexJournal);
        }
        let location = parent.canonicalize().map_err(|_| IndexJournal)?.join(suffix);
        // A separate git-dir need not have a .git marker in any ancestor.
        // Reject it before the first receipt can create the journal parent.
        for dir in [&self.layout.common, &self.layout.private] {
            if location.starts_with(dir) || dir.starts_with(&location) {
                return Err(IndexJournal);
            }
        }
        // Includes unregistered and linked worktrees reached through a symlink.
        for ancestor in location.ancestors() {
            let marker = fs::symlink_metadata(ancestor.join(".git"));
            if !matches!(marker, Err(e) if e.kind() == io::ErrorKind::NotFound) {
                return Err(IndexJournal);
            }
        }
        let roots = (journal.latest)();
        for project in roots.live.0.values() {
            for root in project.folders.values().chain(project.teams.values()) {
                let dir = Path::new(&root.cwd);
                if location.starts_with(dir)
                    || dir.starts_with(&location)
                    || dir
                        .canonicalize()
                        .is_ok_and(|d| location.starts_with(&d) || d.starts_with(&location))
                {
                    return Err(IndexJournal);
                }
            }
        }
        Ok(())
    }

    pub(super) fn entries(&self) -> Result<fs::ReadDir, GitFailure> {
        fs::read_dir(&self.path).map_err(|_| IndexJournal)
    }

    pub(super) fn prepare(&self, journal: &Journal) -> Result<u64, GitFailure> {
        self.check(journal)?;
        if !self.path.try_exists().map_err(|_| IndexJournal)? {
            fs::DirBuilder::new()
                .mode(0o700)
                .create(&self.path)
                .map_err(|_| IndexJournal)?;
            open_dir(self.path.parent().ok_or(IndexJournal)?)
                .and_then(|d| d.sync_all())
                .map_err(|_| IndexJournal)?;
        }
        self.check(journal)?;
        let (mut count, mut total, mut local) = (0, 0u64, 0u64);
        for entry in self.entries()? {
            let entry = entry.map_err(|_| IndexJournal)?;
            let meta = fs::symlink_metadata(entry.path()).map_err(|_| IndexJournal)?;
            if !meta.is_file() {
                return Err(IndexJournal);
            }
            count += 1;
            total = total.saturating_add(meta.len());
            if entry
                .file_name()
                .as_encoded_bytes()
                .starts_with(self.prefix.as_bytes())
            {
                local = local.saturating_add(meta.len());
            }
            capacity(count, total, local)?;
        }
        capacity(count, total, local)
    }
}

pub(super) fn read(pin: &Pin, version: &str, journal: &Journal, cancelled: &AtomicBool) -> Reply {
    let c = pin.checkout.get().ok_or(GitFailure::Revoked)?;
    content::checked(c, cancelled, || {
        if snapshot::read_for_index(c).map_err(|_| Stale)?.version != version {
            return Err(Stale);
        }
        let dir = Directory::new(c, journal)?;
        let mut points = Vec::new();
        if !dir.path.try_exists().map_err(|_| IndexJournal)? {
            return Ok(Observed::ResetPoints(points));
        }
        dir.check(journal)?;
        for entry in dir.entries()? {
            if cancelled.load(Ordering::Acquire) {
                return Err(Stale);
            }
            let entry = entry.map_err(|_| IndexJournal)?;
            let name = entry.file_name();
            let Some(id) = name
                .to_str()
                .and_then(|s| s.strip_prefix(&dir.prefix))
                .filter(|id| valid_id(id))
            else {
                continue;
            };
            // An incomplete or damaged point must not hide an older intact one.
            let Ok(p) = reset::point(c, &entry.path()) else {
                continue;
            };
            points.push(GitResetPoint {
                id: id.into(),
                timestamp: p.timestamp,
                mode: p.mode.into(),
                branch: p.branch.map(|b| b.into_vec().into()),
                before: p.before,
                after: p.after,
            });
        }
        points.sort_by(|a, b| b.timestamp.cmp(&a.timestamp).then_with(|| b.id.cmp(&a.id)));
        Ok(Observed::ResetPoints(points))
    })
}

pub(super) fn preview(
    pin: &Pin,
    scope: String,
    request: GitResetRequest,
    journal: &Journal,
    cancelled: &AtomicBool,
) -> Reply {
    let c = pin.checkout.get().ok_or(GitFailure::Revoked)?;
    let (plan, operation, source) = content::checked(c, cancelled, || match request.action {
        GitResetAction::Reset { oid, mode } => Ok((
            reset::preview(c, &request.version, &oid, mode.into()).map_err(failure)?,
            GitResetKind::Reset,
            None,
        )),
        GitResetAction::Restore { id } => {
            let dir = Directory::new(c, journal)?;
            dir.check(journal)?;
            Ok((
                reset::preview_restore(c, &request.version, &dir.file(&id)?).map_err(failure)?,
                GitResetKind::RestoreReset,
                Some(id),
            ))
        }
    })?;
    let files = plan
        .files
        .into_iter()
        .map(|f| GitResetFile {
            path: f.path.into(),
            head: f.head.map(Into::into),
            index: f.index.map(Into::into),
            working: f.working.map(Into::into),
            next_head: f.next_head.map(Into::into),
            next_index: f.next_index.map(Into::into),
            next_working: f.next_working.map(Into::into),
        })
        .collect::<Vec<_>>();
    Ok(Observed::Approved(Approval::Reset(Arc::new(
        GitResetPlan {
            scope,
            token: Uuid::new_v4().to_string(),
            version: request.version,
            operation,
            mode: plan.mode.into(),
            changes: GitResetPlan::changes(&plan.before, &plan.after, &files),
            branch: plan.branch.map(|b| b.into_vec().into()),
            before: plan.before,
            after: plan.after,
            files,
            source,
            evidence: plan.evidence,
        },
    ))))
}

pub(super) fn check_storage(c: &Checkout, journal: &Journal) -> Result<(), GitFailure> {
    Directory::new(c, journal)?.check(journal)
}

pub(super) fn run(
    c: &Checkout,
    plan: &GitResetPlan,
    id: &str,
    journal: &Journal,
) -> Result<Outcome, GitFailure> {
    let dir = Directory::new(c, journal)?;
    let path = dir.file(plan.point(id))?;
    let result = match plan.operation {
        GitResetKind::Reset => {
            // Serialize admission through archive publication across checkouts.
            let _guard = journal
                .reset_writer
                .try_lock()
                .map_err(|_| GitFailure::Busy)?;
            let budget = dir.prepare(journal)?;
            reset::run(
                c,
                &plan.version,
                &plan.after,
                plan.mode.into(),
                &plan.evidence,
                &path,
                budget,
            )
        }
        GitResetKind::RestoreReset => {
            dir.check(journal)?;
            reset::restore(c, &plan.version, &path, &plan.evidence)
        }
    };
    match result {
        Ok(()) => Ok(Outcome::Completed),
        Err(Error::Uncertain) => Ok(Outcome::Unknown),
        Err(Error::TooLarge) if plan.operation == GitResetKind::Reset => {
            Err(GitFailure::ResetStorageFull)
        }
        Err(err) => Err(failure(err)),
    }
}
