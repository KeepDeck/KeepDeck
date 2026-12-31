//! Guarded primitives for replay on detached HEAD. No sequencer, todo file,
//! editor or continuation of a Git-managed operation. The caller holds the
//! repository write lock and records intent before dispatching each effect.
use super::{
    branch,
    control::{self, Error},
    git, oid, plan, start, Operation,
};
use crate::{
    checkout::Checkout, cmd, commit, compare, guard, index, snapshot, status::StatusKind, GitError,
};
use keepdeck_fs::beneath::open_dir;
use sha2::{Digest, Sha256};
use std::{ffi::OsStr, os::unix::ffi::OsStrExt, path::Path, process::Command};
use Error::{Busy, Changed, Dirty, Unavailable, Unsupported};

pub struct Replay<'a> {
    pub checkout: &'a Checkout,
    pub branch: &'a str,
    pub original: &'a str,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Point {
    pub tip: String,
    pub proof: [u8; 32],
    pub version: String,
    pub conflict: bool,
    pub reset_safe: bool,
    pub clean: bool,
}

impl Point {
    pub fn staged_only(&self) -> bool {
        self.reset_safe && !self.conflict
    }
}

fn run((command, shown): (Command, Vec<String>), input: &[u8]) -> Result<Vec<u8>, GitError> {
    let stdin = commit::input(input).map_err(|_| GitError::InvalidInput("stdin".into()))?;
    let out = cmd::run_interruptible(
        command,
        stdin,
        shown,
        Some(4096),
        Some(cmd::GIT_TIMEOUT),
        None,
    )?;
    if out.truncated {
        return Err(GitError::InvalidInput("output".into()));
    }
    Ok(out.bytes)
}

fn author(root: &Path, id: &str) -> Result<commit::Person, Error> {
    let raw = guard::read(root, &["cat-file", "commit", id], compare::MAX_BYTES)?;
    if raw.truncated {
        return Err(Unsupported);
    }
    let line = raw
        .bytes
        .split(|b| *b == b'\n')
        .take_while(|line| !line.is_empty())
        .find_map(|line| line.strip_prefix(b"author "))
        .ok_or(Unsupported)?;
    commit::Person::parse(line).map_err(|_| Unsupported)
}

enum Intent {
    Inspect,
    Replay,
}

impl Replay<'_> {
    fn reference(&self) -> String {
        format!("refs/heads/{}", self.branch)
    }

    fn validate(&self, id: &str) -> Result<(), Error> {
        oid(id.as_bytes(), self.original.len()).ok_or(Unsupported)?;
        Ok(())
    }

    fn check(
        &self,
        tip: &str,
        attached: bool,
        intent: Intent,
    ) -> Result<snapshot::Snapshot, Error> {
        let c = self.checkout;
        let root = c.selected();
        self.validate(tip)?;
        self.validate(self.original)?;
        c.verify().map_err(|_| Changed)?;
        start::ready(&open_dir(&c.layout().private).map_err(|_| Changed)?, root)?;
        plan::check_history(c)?;
        match intent {
            Intent::Inspect => control::check_config(c)?,
            Intent::Replay => self.check_replay()?,
        }
        branch::check_name(root, self.branch).map_err(|_| Unsupported)?;
        let name = self.reference();
        branch::worktrees::check(c, &[&name]).map_err(|_| Busy)?;
        control::check_symbolic_users(c, &name)?;
        let snap = snapshot::read_for_index(c).map_err(|_| Changed)?;
        if snap.operation != Some(Operation::None)
            || snap.status.submodules_unchecked
            || snap.status.oid.as_deref() != Some(tip)
            || snap.status.detached == attached
        {
            return Err(Changed);
        }
        if attached
            && git(root, &["symbolic-ref", "--no-recurse", "HEAD"])?
                != format!("{name}\n").as_bytes()
        {
            return Err(Changed);
        }
        plan::direct(
            snap.refs.as_deref().ok_or(Unsupported)?,
            &name,
            if attached { tip } else { self.original },
        )?;
        Ok(snap)
    }

    /// The snapshot version is process-local. Bind destructive restoration
    /// separately to the published index and worktree stamps across restarts.
    pub fn observe(&self, tip: &str) -> Result<Point, Error> {
        self.observe_for(tip, Intent::Inspect)
    }

    fn observe_for(&self, tip: &str, intent: Intent) -> Result<Point, Error> {
        let snap = self.check(tip, false, intent)?;
        let evidence = index::evidence(self.checkout).map_err(|_| Changed)?;
        let mut hash = Sha256::new();
        hash.update(evidence.context);
        hash.update(evidence.index.ok_or(Changed)?);
        for file in &snap.worktree {
            let stat = file.stat;
            let path = &snap.status.entries[file.index].path;
            hash.update(path.len().to_be_bytes());
            hash.update(path);
            hash.update(stat.dev.to_be_bytes());
            hash.update(stat.ino.to_be_bytes());
            hash.update(stat.len.to_be_bytes());
            hash.update(stat.changed.0.to_be_bytes());
            hash.update(stat.changed.1.to_be_bytes());
        }
        control::current(self.checkout, &snap.version)?;
        // A deletion has no worktree stamp to include in the proof. Untracked
        // entries also report '.' in the unstaged column.
        let reset_safe = snap.status.entries.iter().all(|e| match &e.kind {
            StatusKind::Unmerged(conflict) => conflict.worktree_mode != 0,
            StatusKind::Untracked => false,
            _ => e.unstaged == '.',
        });
        let conflict = control::unmerged(&snap);
        Ok(Point {
            tip: tip.to_owned(),
            proof: hash.finalize().into(),
            conflict,
            reset_safe,
            clean: snap.status.entries.is_empty(),
            version: snap.version,
        })
    }

    /// Replay skips Git's sequencer. Refuse configured rebase hooks
    /// before making progress, but keep a verified restoration available.
    pub fn check_replay(&self) -> Result<(), Error> {
        control::check_integration(self.checkout, plan::Kind::Rebase)
    }

    pub fn prepare(&self, version: &str, base: &str, commits: &[String]) -> Result<(), Error> {
        let root = self.checkout.selected();
        self.validate(base)?;
        let snap = self.check(self.original, true, Intent::Replay)?;
        if snap.version != version || !snap.status.entries.is_empty() {
            return Err(Changed);
        }
        commit::Person::read(root, "GIT_COMMITTER_IDENT").map_err(|_| Unsupported)?;
        for id in commits {
            self.validate(id)?;
            author(root, id)?;
            branch::check_tree(root, id).map_err(|_| Unsupported)?;
        }
        branch::check_tree(root, base).map_err(|_| Unsupported)?;
        control::protect_untracked(root, Some(base), commits)?;
        Ok(())
    }

    pub fn detach(&self, version: &str, base: &str) -> Result<Point, Error> {
        self.validate(base)?;
        let root = self.checkout.selected();
        control::protect_untracked(root, Some(base), &[])?;
        if self.check(self.original, true, Intent::Replay)?.version != version {
            return Err(Changed);
        }
        run(
            control::command(
                root,
                &[
                    "switch",
                    "--detach",
                    "--no-overwrite-ignore",
                    "--no-recurse-submodules",
                    "--",
                    base,
                ],
            )?,
            b"",
        )?;
        let point = self.observe(base)?;
        if !point.clean {
            return Err(Dirty);
        }
        Ok(point)
    }

    fn verify(&self, point: &Point, intent: Intent) -> Result<(), Error> {
        if &self.observe_for(&point.tip, intent)? != point {
            return Err(Changed);
        }
        Ok(())
    }

    /// None means Git refused the patch without changing the verified
    /// checkpoint. Only this case permits an abort-only pause.
    pub fn apply(&self, before: &Point, id: &str) -> Result<Option<Point>, Error> {
        self.validate(id)?;
        if !before.staged_only() {
            return Err(Dirty);
        }
        let root = self.checkout.selected();
        let delta = guard::read(
            root,
            &[
                "diff-tree",
                "--no-commit-id",
                "--no-ext-diff",
                "--no-textconv",
                "--no-color",
                "--binary",
                "--full-index",
                "--no-renames",
                "--src-prefix=a/",
                "--dst-prefix=b/",
                "-p",
                &format!("{id}^"),
                id,
                "--",
            ],
            compare::MAX_BYTES,
        )?;
        if delta.truncated {
            return Err(Unsupported);
        }
        control::protect_untracked(root, None, &[id.to_owned()])?;
        self.verify(before, Intent::Replay)?;
        if delta.bytes.is_empty() {
            return Ok(Some(before.clone()));
        }
        let failed = match run(
            control::command(
                root,
                &["apply", "--3way", "--index", "--whitespace=nowarn", "-"],
            )?,
            &delta.bytes,
        ) {
            Ok(_) => false,
            Err(GitError::Command {
                status: Some(1), ..
            }) => true,
            Err(_) => return Err(Unavailable),
        };
        let after = self.observe(&before.tip)?;
        if failed && &after == before {
            return Ok(None);
        }
        if after.conflict != failed || (!failed && !after.staged_only()) {
            return Err(Changed);
        }
        Ok(Some(after))
    }

    pub fn commit(&self, before: &Point, first: &str, message: &str) -> Result<Point, Error> {
        self.validate(first)?;
        if !before.staged_only() {
            return Err(Dirty);
        }
        let root = self.checkout.selected();
        self.verify(before, Intent::Replay)?;
        let tree = run(control::command(root, &["write-tree"])?, b"")?;
        let tree = oid(
            tree.strip_suffix(b"\n").ok_or(Changed)?,
            self.original.len(),
        )
        .ok_or(Changed)?;
        branch::check_tree(root, &tree).map_err(|_| Unsupported)?;
        let person = author(root, first)?;
        let (mut git, shown) = control::command(
            root,
            &[
                "commit-tree",
                &tree,
                "--no-gpg-sign",
                "-p",
                &before.tip,
                "-F",
                "-",
            ],
        )?;
        git.env("GIT_AUTHOR_NAME", OsStr::from_bytes(&person.name))
            .env("GIT_AUTHOR_EMAIL", OsStr::from_bytes(&person.email))
            .env("GIT_AUTHOR_DATE", format!("@{}", person.date));
        let id = run((git, shown), message.as_bytes())?;
        let tip =
            oid(id.strip_suffix(b"\n").ok_or(Changed)?, self.original.len()).ok_or(Changed)?;
        let now = self.observe(&before.tip)?;
        // write-tree can refresh the index's cache-tree extension.
        if now.version != before.version {
            return Err(Changed);
        }
        if !control::transaction(root, &format!("update HEAD {tip} {}\n", before.tip))? {
            return Err(Changed);
        }
        let after = self.observe(&tip)?;
        if !after.clean {
            return Err(Changed);
        }
        Ok(after)
    }

    pub fn publish(&self, point: &Point) -> Result<(), Error> {
        if !point.clean {
            return Err(Dirty);
        }
        self.verify(point, Intent::Replay)?;
        self.attach(&point.tip)
    }

    /// Ignored files can collide with restored paths without changing status.
    /// Check them before issuing an abort plan and again before read-tree.
    pub fn check_restore(&self, point: &Point, recorded: [u8; 32]) -> Result<(), Error> {
        if !point.reset_safe || point.proof != recorded {
            return Err(Changed);
        }
        control::protect_untracked(self.checkout.selected(), Some(self.original), &[])
    }

    /// Caller supplies the exact recorded pause proof, never the refreshed
    /// one. An intervening edit must survive an attempted abort.
    pub fn restore(&self, point: &Point, recorded: [u8; 32]) -> Result<(), Error> {
        let root = self.checkout.selected();
        self.check_restore(point, recorded)?;
        self.verify(point, Intent::Inspect)?;
        run(
            control::command(root, &["read-tree", "--reset", "-u", self.original])?,
            b"",
        )?;
        self.check(&point.tip, false, Intent::Inspect)?;
        // Moving detached HEAD through Git records the return in its reflog.
        // Verify the original branch in the same transaction. Reattaching
        // then changes only the spelling of HEAD, never its commit.
        if point.tip != self.original {
            let edits = format!(
                "verify {} {}\nupdate HEAD {} {}\n",
                self.reference(),
                self.original,
                self.original,
                point.tip
            );
            if !control::transaction(root, &edits)? {
                return Err(Changed);
            }
        }
        self.attach(self.original)
    }

    fn attach(&self, target: &str) -> Result<(), Error> {
        let name = self.reference();
        let edit = if target == self.original {
            format!("verify {name} {target}")
        } else {
            format!("update {name} {target} {}", self.original)
        };
        // File-backed HEAD only (ready rejects reftable). Hold its lock
        // through the branch CAS even on Git without symref-update. A crash
        // between publications leaves a detached tip for manual inspection.
        let private = open_dir(&self.checkout.layout().private).map_err(|_| Changed)?;
        let mut lock = index::FileLock::head(&private).map_err(|error| match error {
            index::Error::Busy => Busy,
            _ => Unavailable,
        })?;
        if control::object(&private, "HEAD", target.len())? != target {
            return Err(Changed);
        }
        let stamp = lock
            .stage(format!("ref: {name}\n").as_bytes())
            .map_err(|_| Unavailable)?;
        if !control::transaction(self.checkout.selected(), &format!("{edit}\n"))? {
            return Err(Changed);
        }
        lock.publish(stamp).map_err(|_| Unavailable)?;
        if !self
            .check(target, true, Intent::Inspect)?
            .status
            .entries
            .is_empty()
        {
            return Err(Changed);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
