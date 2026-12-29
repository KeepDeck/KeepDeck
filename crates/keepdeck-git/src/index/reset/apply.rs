//! Publish working files, index and HEAD in that order. A failure after
//! any publication leaves the archive available for explicit recovery.
use super::{saved::Saved, *};
use crate::{
    index::{inputs::index_stat, FileLock, Head},
    operation::remote::connection::fetch::pack,
};
use std::path::Path;
use std::time::Instant;
use Error::Uncertain;

pub fn run(
    c: &Checkout,
    version: &str,
    target: &str,
    mode: Mode,
    expected: &str,
    path: &Path,
    capacity: u64,
) -> Result<(), Error> {
    let job = build(c, version, target, mode)?;
    if job.plan.evidence != expected {
        return Err(Changed);
    }
    job.publish(c, version, path, Source::New(capacity))
}

pub fn restore(c: &Checkout, version: &str, path: &Path, expected: &str) -> Result<(), Error> {
    let recovery = restore::prepare(c, version, path)?;
    if recovery.job.plan.evidence != expected {
        return Err(Changed);
    }
    recovery.job.publish(c, version, path, Source::Saved(&recovery))
}

#[derive(Clone, Copy)]
enum Source<'a> {
    New(u64),
    Saved(&'a restore::Restore),
}

impl Job {
    fn check_work(&self, c: &Checkout, applied: bool) -> Result<(), Error> {
        let root = open_dir(c.selected())?;
        let mut budget = WORK_BYTES;
        for entry in &self.work {
            let (parent, live) = read_work(&root, &entry.path, self.plan.mode, &mut budget)?;
            let expected = if applied && self.plan.mode == Mode::Hard {
                &entry.discarded
            } else {
                &entry.original
            };
            if parent != entry.parent || &live != expected {
                return Err(Changed);
            }
        }
        Ok(())
    }

    fn publish(
        &self,
        c: &Checkout,
        version: &str,
        path: &Path,
        source: Source<'_>,
    ) -> Result<(), Error> {
        let base = Base::read(c)?;
        if base.branch != self.plan.branch || base.oid.as_deref() != Some(&self.plan.before) {
            return Err(Changed);
        }
        let mut inputs = Inputs::index_only(&base.layout)?;
        let private = inputs.private.try_clone()?;
        let mut lock = FileLock::index(&private)?;
        let before = index_stat(&private)?;
        let mode = inputs.mode;
        if inputs.index_digest()? != Some(self.digest) {
            return Err(Changed);
        }
        let edit = Edit::new(&base, &mut inputs, false)?;
        if edit.fingerprint() != self.config {
            return Err(Changed);
        }
        let raw = std::fs::read(&edit.index)?;
        if edit.tree()? != self.tree {
            return Err(Changed);
        }
        let checksum = match source {
            Source::Saved(recovery) => recovery.checksum,
            Source::New(capacity) => {
                Saved::create(c, path, self, &edit, &raw, capacity)
                    .map_err(|err| {
                        if err == TooLarge {
                            err
                        } else {
                            Error::Recording
                        }
                    })?
                    .digest
            }
        };
        let replace = self.tree != self.next_tree;
        if replace {
            if let Source::Saved(recovery) = source {
                edit.include(&recovery.store)?;
                std::fs::write(&edit.index, &recovery.raw)?;
            } else {
                edit.git(&["read-tree", &self.plan.after], &[], 0)?;
            }
            if edit.tree()? != self.next_tree {
                return Err(Changed);
            }
            lock.write(&edit.index, mode)?;
        }
        let (stamp, digest) = lock.digest()?;
        // A pruned target must exist before Git can prepare the HEAD update.
        // Import only after acquiring the index and validating its replacement.
        let _keep = match source {
            Source::New(_) => None,
            Source::Saved(recovery) => Some(
                pack::install(
                    c,
                    &recovery.store,
                    &recovery.hash,
                    Instant::now() + crate::cmd::GIT_TIMEOUT,
                )
                .map_err(|_| Unsupported)?,
            ),
        };
        let mut head = Head::update(&base, &self.plan.after)?;
        context(c, &base)?;
        base.verify(c)?;
        inputs.verify(&base.layout, &[])?;
        discard::snapshot(c, version)?;
        if Saved::load(c, path)?.digest != checksum {
            return Err(Changed);
        }
        let root = open_dir(c.selected())?;
        let changes = || {
            self.work
                .iter()
                .filter(|e| self.plan.mode == Mode::Hard && e.original != e.discarded)
        };
        discard::install(
            &root,
            changes(),
            false,
            || {
                self.check_work(c, false)?;
                inputs.verify(&base.layout, &[])?;
                base.verify(c)
            },
            || {
                head.verify()?;
                if lock.owned()? != stamp || index_stat(&private)? != before {
                    return Err(Changed);
                }
                Ok(())
            },
        )?;
        let finish = || -> Result<(), Error> {
            self.check_work(c, true)?;
            inputs.verify(&base.layout, &[])?;
            base.verify(c)?;
            head.verify()?;
            lock.verify(stamp, digest)?;
            if replace {
                lock.publish(stamp)?;
            }
            head.commit()?;
            let after = crate::index::evidence(c)?;
            if after
                != base.committed(
                    &self.plan.after,
                    Some(if replace { digest } else { self.digest }),
                )
            {
                return Err(Uncertain);
            }
            self.check_work(c, true)
        };
        finish().map_err(|_| Uncertain)
    }
}
