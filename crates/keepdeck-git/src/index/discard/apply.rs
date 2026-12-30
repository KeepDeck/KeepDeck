//! The caller holds the checkout's write permit. Git's locks cover the
//! entire publication, but cannot serialize external working-tree editors.
use super::*;
use crate::{
    conflict,
    index::{inputs::index_stat, FileLock, Head},
};
use keepdeck_fs::beneath::Stat;
use Error::Uncertain;

fn failure(error: conflict::Error) -> Error {
    match error {
        conflict::Error::Changed => Changed,
        conflict::Error::Unsupported => Unsupported,
        conflict::Error::TooLarge => TooLarge,
        conflict::Error::Unavailable => Unavailable,
        conflict::Error::Busy => Error::Busy,
        conflict::Error::Uncertain => Uncertain,
    }
}

struct Target<'a> {
    entry: &'a Entry,
    dir: File,
    name: &'a OsStr,
    before: Option<&'a Image>,
    after: Option<&'a Image>,
    original: Option<(File, Stat)>,
}

impl<'a> Target<'a> {
    fn open(root: &File, entry: &'a Entry, restoring: bool) -> Result<Self, Error> {
        let (dir, name) = directory(root, &entry.path)?;
        if id(&dir)? != entry.parent {
            return Err(Changed);
        }
        let (before, after) = if restoring {
            (&entry.discarded, &entry.original)
        } else {
            (&entry.original, &entry.discarded)
        };
        let original = if let Some(image) = before {
            let file = open_beneath(&dir, Path::new(name)).map_err(|_| Changed)?;
            let stamp = stat_of(&file)?;
            if save::replaceable(&file).map_err(failure)? != image.mode {
                return Err(Changed);
            }
            save::matches(&file, stamp, &image.data).map_err(failure)?;
            Some((file, stamp))
        } else {
            None
        };
        Ok(Self {
            entry,
            dir,
            name,
            before: before.as_ref(),
            after: after.as_ref(),
            original,
        })
    }

    fn verify(&self, root: &File) -> Result<(), Error> {
        if id(&directory(root, &self.entry.path)?.0)? != self.entry.parent {
            return Err(Changed);
        }
        match (&self.original, stat_at(&self.dir, self.name)) {
            (Some((_, expected)), Ok(current)) if *expected == current => Ok(()),
            (None, Err(e)) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            _ => Err(Changed),
        }
    }

    // Allocate and sync every destination before touching any selected
    // file. For removals, check that a future creation can preserve the
    // original ownership and metadata in this same directory.
    fn stage(&self) -> Result<save::Pending<'_>, Error> {
        let image = self.after.or(self.before).ok_or(Invalid)?;
        let pending = save::Pending::write(&self.dir, image.mode, &image.data).map_err(failure)?;
        pending
            .check(
                self.original.as_ref().map(|(f, _)| f),
                image.mode,
                &image.data,
            )
            .map_err(failure)?;
        Ok(pending)
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn install(&self, pending: &save::Pending<'_>) -> Result<(), Error> {
        match (&self.original, self.before, self.after) {
            (Some((file, stamp)), Some(old), Some(new)) => pending
                .publish(self.name, file, (*stamp, &old.data), &new.data, || Ok(()))
                .map_err(failure),
            (Some((file, stamp)), Some(old), None) => {
                conflict::delete(&self.dir, self.name, file, *stamp, &old.data, || Ok(()))
                    .map_err(failure)
            }
            (None, None, Some(new)) => pending
                .create(self.name, new.mode, &new.data)
                .map_err(failure),
            _ => Err(Invalid),
        }
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    fn install(&self, _: &save::Pending<'_>) -> Result<(), Error> {
        Err(Unsupported)
    }
}

impl Candidate {
    /// Record the verified archive in the caller's durable journal before
    /// any working edit. A partial batch is uncertain: inspect, never retry.
    pub fn apply_recorded(
        self,
        checkout: &Checkout,
        backup: &Path,
        prepared: impl FnOnce([u8; 32]) -> io::Result<()>,
    ) -> Result<(), Error> {
        if checkout.selected() != checkout.layout().root
            || identity(checkout)? != self.archive.checkout
        {
            return Err(Changed);
        }
        let base = Base::read(checkout)?;
        let mut inputs = Inputs::index_only(&base.layout)?;
        let lock = FileLock::index(&inputs.private)?;
        let mut head = Head::acquire(&base)?;
        if base.evidence(inputs.index_digest()?) != self.expected {
            return Err(Changed);
        }
        let private = inputs.private.try_clone()?;
        let stamp = index_stat(&private)?;
        let restoring = self.restore.is_some();
        let fresh = match self.restore {
            Some(digest) => restore(checkout, &self.version, backup, digest)?,
            None => {
                let paths = self
                    .changes
                    .iter()
                    .map(|c| c.path.clone())
                    .collect::<Vec<_>>();
                prepare(checkout, &self.version, &paths)?
            }
        };
        if fresh != self {
            return Err(Changed);
        }
        drop(fresh);
        let digest = match self.restore {
            Some(digest) => digest,
            None => self
                .backup(checkout, backup)
                .map_err(|_| Error::Recording)?,
        };
        prepared(digest).map_err(|_| Error::Recording)?;
        if Archive::load(checkout, backup, digest)? != self.archive {
            return Err(Changed);
        }
        snapshot(checkout, &self.version)?;
        let root = open_dir(checkout.selected())?;
        let entries = self
            .archive
            .entries
            .iter()
            .filter(|entry| self.changes.iter().any(|change| change.path == entry.path));
        install(
            &root,
            entries,
            restoring,
            || {
                base.verify(checkout)?;
                inputs.verify(&base.layout, &[])
            },
            || {
                lock.owned()?;
                head.verify()?;
                if index_stat(&private)? != stamp {
                    return Err(Changed);
                }
                Ok(())
            },
        )?;
        head.verify().map_err(|_| Uncertain)?;
        lock.owned().map_err(|_| Uncertain)?;
        let actual = self
            .archive
            .inspect(checkout, &self.expected)
            .map_err(|_| Uncertain)?;
        let expected = if restoring {
            State::Original
        } else {
            State::Discarded
        };
        if !actual.head_matches
            || !actual.index_matches
            || actual.files.iter().any(|(_, state)| *state != expected)
        {
            return Err(Uncertain);
        }
        Ok(())
    }
}

pub(in crate::index) fn install<'a>(
    root: &File,
    entries: impl Iterator<Item = &'a Entry>,
    restoring: bool,
    verify: impl FnOnce() -> Result<(), Error>,
    mut guard: impl FnMut() -> Result<(), Error>,
) -> Result<(), Error> {
    let targets = entries
        .map(|e| Target::open(root, e, restoring))
        .collect::<Result<Vec<_>, _>>()?;
    let staged = targets
        .iter()
        .map(Target::stage)
        .collect::<Result<Vec<_>, _>>()?;
    verify()?;
    for target in &targets {
        target.verify(root)?;
    }
    for (i, (target, pending)) in targets.iter().zip(&staged).enumerate() {
        let mut apply = || -> Result<(), Error> {
            guard()?;
            target.verify(root)?;
            target.install(pending)
        };
        apply().map_err(|e| if i == 0 { e } else { Uncertain })?;
    }
    Ok(())
}
