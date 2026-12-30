use super::{contents, current, objects, stack::Stack, *};
use crate::{
    commit,
    index::{discard, inputs::index_stat, Base, Edit, FileLock, Head, Inputs, WORK_BYTES},
    operation::control::Outcome,
    status::StatusKind,
};
use keepdeck_fs::beneath::open_dir;
use std::collections::HashSet;
use Error::Uncertain;

#[derive(Clone, Hash, Eq, PartialEq)]
pub enum Action {
    /// Each selected byte name is paired with explicit untracked consent.
    Save {
        paths: Vec<(Vec<u8>, bool)>,
        message: String,
    },
    Apply {
        key: Key,
        index: bool,
        pop: bool,
    },
    Drop {
        key: Key,
    },
}

pub struct Plan {
    pub files: Vec<File>,
    pub conflicts: Vec<Vec<u8>>,
    pub oid: String,
    /// Applying only the working image may leave a unique index version.
    pub retains: bool,
    pub evidence: String,
}

struct Job {
    plan: Plan,
    stack: Stack,
    work: Vec<discard::Entry>,
    directories: directories::Missing,
    index: Vec<Option<Stage>>,
    digest: Option<[u8; 32]>,
}

fn paths(files: &[File]) -> Vec<Vec<u8>> {
    files.iter().map(|f| f.path.clone()).collect()
}

fn build(
    c: &Checkout,
    version: &str,
    action: &Action,
    seconds: Option<u64>,
    cancelled: &AtomicBool,
) -> Result<Job, Error> {
    check(cancelled)?;
    let snap = current(c, version)?;
    check(cancelled)?;
    if snap.operation != Some(operation::Operation::None) || snap.status.submodules_unchecked {
        return Err(Unsupported);
    }
    let base = Base::read(c)?;
    let head = base.oid.as_deref().ok_or(Unsupported)?;
    let stack = Stack::read(c)?;
    check(cancelled)?;
    if commit::hook(c.selected(), "reference-transaction")? {
        return Err(Unsupported);
    }
    operation::control::check_symbolic_users(c, "refs/stash").map_err(|_| Unsupported)?;
    let mut inputs = Inputs::index_only(&base.layout)?;
    let digest = inputs.index_digest()?;
    let save = matches!(action, Action::Save { .. });
    let mut files = match action {
        Action::Save { paths, message } => {
            if message.trim().is_empty()
                || message.len() > 1024
                || message.chars().any(char::is_control)
            {
                return Err(Invalid);
            }
            if paths.len() > discard::MAX_FILES {
                return Err(TooLarge);
            }
            let mut selected = Vec::new();
            for (p, untracked) in paths {
                if !snap.status.entries.iter().any(|row| {
                    row.path.as_ref() == p
                        && matches!(row.kind, StatusKind::Untracked) == *untracked
                }) {
                    return Err(Changed);
                }
                selected.push(File {
                    path: p.clone(),
                    base: None,
                    index: None,
                    working: None,
                    untracked: *untracked,
                });
            }
            selected.sort_by(|a, b| a.path.cmp(&b.path));
            selected
        }
        Action::Apply { key, .. } | Action::Drop { key } => {
            stack.check(key)?;
            contents(c, &key.oid, cancelled)?
        }
    };
    let paths = paths(&files);
    if save {
        validate_paths(&paths)?;
    }
    let mut work = Vec::new();
    let mut directories = directories::Missing::default();
    let mut index = Vec::new();
    let mut conflicts = Vec::new();
    if matches!(action, Action::Apply { .. }) {
        // There is no unambiguous single working image for overlapping
        // tracked and untracked layers. Never install either one implicitly.
        for pair in paths.windows(2) {
            if pair[0] == pair[1] {
                conflicts.push(pair[0].clone());
            }
        }
    }
    let mut retains = false;
    let inspect_only = match action {
        Action::Drop { key } => Some(key),
        Action::Apply { key, .. } if !conflicts.is_empty() => Some(key),
        _ => None,
    };
    let (oid, time) = if let Some(key) = inspect_only {
        (key.oid.clone(), 0)
    } else {
        if files.is_empty() || files.len() > discard::MAX_FILES {
            return Err(Unsupported);
        }
        check(cancelled)?;
        let mut edit = Edit::preview(&base, &mut inputs, cancelled)?;
        let staged = edit.working_base(&paths)?;
        edit.git(&["read-tree", head], &[], 0)?;
        let committed = edit.selected(&paths)?;
        let root = open_dir(c.selected())?;
        let mut names = HashSet::new();
        let mut remaining = WORK_BYTES;
        for ((file, before), at_head) in files.iter_mut().zip(staged).zip(committed) {
            check(cancelled)?;
            if !names.insert(file.path.to_ascii_lowercase()) {
                return Err(Unsupported);
            }
            let mut read = || -> Result<_, Error> {
                let Some((dir, name)) = discard::directory_if_present(&root, &file.path)? else {
                    if save || before.is_some() || at_head.is_some() || file.working.is_none() {
                        return Err(Unsupported);
                    }
                    return Ok((directories.record(&root, &file.path)?, None));
                };
                let image = discard::working(&dir, name, &mut remaining)?;
                Ok((discard::id(&dir)?, image))
            };
            let (parent, original) = match read() {
                Ok(pair) => pair,
                Err(Unsupported) if !save => {
                    conflicts.push(file.path.clone());
                    continue;
                }
                Err(e) => return Err(e),
            };
            let live = discard::working_stage(&edit, original.as_ref())?;
            if save {
                if file.untracked != (before.is_none() && at_head.is_none())
                    || !file.untracked && before.is_none() && live.is_some()
                    || before == at_head && before == live
                {
                    return Err(Unsupported);
                }
                file.base = at_head;
                file.index = before;
                file.working = live;
                index.push(file.base.clone());
            } else {
                if before != file.base || at_head != before || live != before {
                    conflicts.push(file.path.clone());
                    continue;
                }
                if matches!(action, Action::Apply { index: true, .. }) {
                    index.push(file.index.clone());
                } else {
                    retains |= file.index != file.base && file.index != file.working;
                    index.push(before);
                }
            }
            let desired = if save { &file.base } else { &file.working };
            let discarded = desired
                .as_ref()
                .map(|s| discard::target(&edit, s, original.as_ref(), 0, &mut remaining))
                .transpose()?;
            work.push(discard::Entry {
                path: file.path.clone(),
                parent,
                original,
                discarded,
            });
        }
        match action {
            Action::Save { message, .. } => {
                objects::create(c, &edit, head, &files, message, seconds)?
            }
            Action::Apply { key, .. } => (key.oid.clone(), 0),
            Action::Drop { .. } => return Err(Invalid),
        }
    };
    check(cancelled)?;
    inputs.verify(&base.layout, &[])?;
    stack.verify(c)?;
    check(cancelled)?;
    base.verify(c)?;
    current(c, version)?;
    let proof = operation::fingerprint((
        &base.layout.root,
        version,
        action,
        digest,
        stack.top(),
        &oid,
        &files,
        &work,
        &directories,
        &conflicts,
    ));
    let plan = Plan {
        files,
        conflicts,
        oid,
        retains,
        evidence: format!("{time:016x}{proof:016x}"),
    };
    Ok(Job {
        plan,
        stack,
        work,
        directories,
        index,
        digest,
    })
}

pub fn preview(c: &Checkout, version: &str, action: &Action) -> Result<Plan, Error> {
    preview_with_cancel(c, version, action, &AtomicBool::new(false))
}

pub fn preview_with_cancel(
    c: &Checkout,
    version: &str,
    action: &Action,
    cancelled: &AtomicBool,
) -> Result<Plan, Error> {
    let job = build(c, version, action, None, cancelled)?;
    check(cancelled)?;
    Ok(job.plan)
}

impl Job {
    fn install(
        &mut self,
        c: &Checkout,
        base: &Base,
        head: &mut Head,
        mut lock: FileLock,
        held: &FileLock,
    ) -> Result<(), Error> {
        let paths = paths(&self.plan.files);
        let mut inputs = Inputs::index_only(&base.layout)?;
        if inputs.index_digest()? != self.digest {
            return Err(Changed);
        }
        let private = inputs.private.try_clone()?;
        let before = index_stat(&private)?;
        let mode = inputs.mode;
        let mut edit = Edit::new(base, &mut inputs, false)?;
        let staged = edit.working_base(&paths)?;
        let replace = staged != self.index;
        if replace {
            edit.overlay(&paths, &self.index, self.plan.oid.len())?;
            lock.write(&edit.index, mode)?;
        }
        let stamp = lock.owned()?;
        let root = open_dir(c.selected())?;
        let mut verify = || {
            base.verify(c)?;
            inputs.verify(&base.layout, &[])?;
            self.stack.verify(c)
        };
        let mut guard = || {
            head.verify()?;
            held.owned()?;
            if lock.owned()? != stamp || index_stat(&private)? != before {
                return Err(Changed);
            }
            Ok(())
        };
        if !self.directories.is_empty() {
            verify()?;
            guard()?;
            self.directories.create(&root, &mut self.work)?;
        }
        discard::install(
            &root,
            self.work.iter().filter(|e| e.original != e.discarded),
            false,
            verify,
            guard,
        )?;
        let mut budget = WORK_BYTES;
        for e in &self.work {
            let (dir, name) = discard::directory(&root, &e.path)?;
            if discard::id(&dir)? != e.parent
                || discard::working(&dir, name, &mut budget)? != e.discarded
            {
                return Err(Uncertain);
            }
        }
        inputs.verify(&base.layout, &[])?;
        base.verify(c)?;
        head.verify()?;
        held.owned()?;
        self.stack.verify(c)?;
        if replace {
            lock.publish(stamp)?;
        }
        Ok(())
    }
}

pub fn run(c: &Checkout, version: &str, action: &Action, expected: &str) -> Result<Outcome, Error> {
    let time = u64::from_str_radix(expected.get(..16).ok_or(Changed)?, 16).map_err(|_| Changed)?;
    let base = Base::read(c)?;
    let lock = FileLock::index(&open_dir(&base.layout.private)?)?;
    let mut head = Head::acquire(&base)?;
    let mut job = build(c, version, action, Some(time), &AtomicBool::new(false))?;
    if job.plan.evidence != expected || !job.plan.conflicts.is_empty() {
        return Err(Changed);
    }
    base.verify(c)?;
    head.verify()?;
    lock.owned()?;
    let apply = || -> Result<(), Error> {
        match action {
            Action::Drop { key } => return job.stack.remove(c, key),
            Action::Save { message, .. } => {
                let mut inputs = Inputs::index_only(&base.layout)?;
                if inputs.index_digest()? != job.digest {
                    return Err(Changed);
                }
                let edit = Edit::publishing(&base, &mut inputs, &head)?.durable();
                for (file, entry) in job.plan.files.iter().zip(&job.work) {
                    if discard::working_stage(&edit, entry.original.as_ref())? != file.working {
                        return Err(Changed);
                    }
                }
                let oid = objects::create(
                    c,
                    &edit,
                    base.oid.as_deref().ok_or(Changed)?,
                    &job.plan.files,
                    message,
                    Some(time),
                )?
                .0;
                if oid != job.plan.oid
                    || contents(c, &job.plan.oid, &AtomicBool::new(false))? != job.plan.files
                {
                    return Err(Changed);
                }
                job.stack = job.stack.push(c, &job.plan.oid, message)?;
            }
            Action::Apply { .. } => (),
        }
        let held = job.stack.lock(c)?;
        job.install(c, &base, &mut head, lock, &held)?;
        drop(held);
        if let Action::Apply { key, pop: true, .. } = action {
            if !job.plan.retains {
                job.stack.remove(c, key)?;
            }
        }
        Ok(())
    };
    Ok(if apply().is_ok() {
        Outcome::Completed
    } else {
        Outcome::Unknown
    })
}
