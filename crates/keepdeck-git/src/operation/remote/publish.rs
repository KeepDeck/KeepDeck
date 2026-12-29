//! Edit a private copy with Git's config parser. The shared file is
//! replaced once, after any obsolete tracking refs have been retired.
use super::{
    config, contents, control, inspect, root, tracking, Action, Checkout, Error, Error::*, Inputs,
    Outcome, Settings,
};
use crate::{guard, index::FileLock, refs};
use keepdeck_fs::beneath::{open_beneath, open_dir, Stat};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

type Edit<'a> = dyn Fn(&[&str]) -> Result<(), Error> + 'a;

fn stage(action: &Action, input: &Inputs, edit: &Edit<'_>) -> Result<(), Error> {
    let name = action.name();
    let prefix = format!("remote.{name}");
    match action {
        Action::Rename { new_name, .. } => {
            let new = format!("remote.{new_name}");
            edit(&["--rename-section", &prefix, &new])?;
            if input.settings.fetched.contains(name) {
                edit(&[&format!("{new}.fetch"), &config::fetch(new_name)])?;
            }
        }
        Action::Remove { .. } => edit(&["--remove-section", &prefix])?,
        Action::Add { url, push, .. } | Action::SetUrl { url, push, .. } => {
            edit(&[&format!("{prefix}.url"), url])?;
            if matches!(action, Action::Add { .. }) {
                edit(&[&format!("{prefix}.fetch"), &config::fetch(name)])?;
            }
            if let Some(push) = push {
                edit(&[&format!("{prefix}.pushurl"), push])?;
            } else if input.plan.old_push.is_some() {
                edit(&["--unset", &format!("{prefix}.pushurl")])?;
            }
        }
    }
    if action.moves_tracking(&input.plan) {
        let settings = &input.settings;
        let redirect = |key: &str| match action {
            Action::Rename { new_name, .. } => edit(&[key, new_name]),
            _ => edit(&["--unset", key]),
        };
        if settings.default.as_deref() == Some(name) {
            redirect("remote.pushDefault")?;
        }
        for (branch, row) in &settings.tracking {
            let prefix = format!("branch.{branch}");
            if row.remote.as_deref() == Some(name) {
                redirect(&format!("{prefix}.remote"))?;
                if row.merge.is_some() && action.clears(&input.plan) {
                    edit(&["--unset", &format!("{prefix}.merge")])?;
                }
            }
            if row.push.as_deref() == Some(name) {
                redirect(&format!("{prefix}.pushRemote"))?;
            }
        }
    }
    Ok(())
}

fn renamed(name: &str, new_name: &str, reference: &[u8]) -> Result<String, Error> {
    let tail = reference
        .strip_prefix(format!("refs/remotes/{name}/").as_bytes())
        .and_then(|s| std::str::from_utf8(s).ok())
        .ok_or(Unsupported)?;
    Ok(format!("refs/remotes/{new_name}/{tail}"))
}

fn check_refs(checkout: &Checkout, action: &Action, input: &Inputs) -> Result<(), Error> {
    let refs = refs::read(checkout.selected())?;
    let old = action.name();
    let current = tracking(checkout, &refs, old)?;
    if action.moves_tracking(&input.plan) {
        if !current.is_empty() {
            return Err(Changed);
        }
    } else if current != input.tracking {
        return Err(Changed);
    }
    if let Action::Rename { new_name, .. } = action {
        let moved = tracking(checkout, &refs, new_name)?;
        if moved.len() != input.tracking.len() {
            return Err(Changed);
        }
        for (before, after) in input.tracking.iter().zip(&moved) {
            let target = before
                .symbolic
                .as_deref()
                .map(|s| renamed(old, new_name, s))
                .transpose()?;
            if renamed(old, new_name, &before.name)?.as_bytes() != after.name
                || before.oid != after.oid
                || target.as_deref().map(str::as_bytes) != after.symbolic.as_deref()
            {
                return Err(Changed);
            }
        }
    }
    Ok(())
}

fn confirmed(checkout: &Checkout, action: &Action, input: &Inputs) -> Result<(), Error> {
    root(checkout)?;
    let settings = Settings::read(checkout)?;
    check_refs(checkout, action, input)?;
    let old = action.name();
    let name = action.destination().unwrap_or(old);
    if action.moves_tracking(&input.plan)
        && (!settings.affected(old).is_empty() || settings.default.as_deref() == Some(old))
    {
        return Err(Changed);
    }
    if matches!(action, Action::Rename { .. } | Action::Remove { .. })
        && settings.remotes.contains_key(old)
    {
        return Err(Changed);
    }
    if !matches!(action, Action::Remove { .. }) {
        let info = settings.remotes.get(name).ok_or(Changed)?;
        config::effective(checkout.selected(), info)?;
        match action {
            Action::Rename { .. } => {
                if info.url != input.plan.old_url
                    || info.push != input.plan.old_push
                    || settings.affected(name) != input.settings.affected(old)
                    || (settings.default.as_deref() == Some(name))
                        != (input.settings.default.as_deref() == Some(old))
                    || settings.fetched.contains(name) != input.settings.fetched.contains(old)
                {
                    return Err(Changed);
                }
            }
            Action::Add { url, push, .. } | Action::SetUrl { url, push, .. } => {
                if info.url.as_ref() != Some(url)
                    || &info.push != push
                    || settings.fetched.contains(name)
                        != (matches!(action, Action::Add { .. })
                            || input.settings.fetched.contains(old))
                {
                    return Err(Changed);
                }
            }
            Action::Remove { .. } => unreachable!(),
        }
    }
    root(checkout)
}

pub(super) struct Config {
    lock: FileLock,
    stamp: Stat,
    digest: [u8; 32],
}

impl Config {
    pub(super) fn publish(mut self) -> Result<(), Error> {
        self.lock.verify(self.stamp, self.digest)?;
        self.lock.publish(self.stamp)?;
        Ok(())
    }
}

pub(super) fn prepare(
    checkout: &Checkout,
    bytes: &[u8],
    stage: impl FnOnce(&Edit<'_>) -> Result<(), Error>,
) -> Result<Config, Error> {
    // The full config may contain credentials unrelated to this remote.
    let scratch = tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()
        .map_err(|_| Unavailable)?;
    let file = scratch.path().join("config");
    fs::write(&file, bytes).map_err(|_| Unavailable)?;
    let path = file.to_str().ok_or(Unsupported)?;
    stage(&|args| {
        let mut command = vec!["config", "--file", path, "--no-includes"];
        command.extend_from_slice(args);
        guard::read(checkout.selected(), &command, 1024)
            .map(|_| ())
            .map_err(|_| Unavailable)
    })?;
    if fs::metadata(&file).map_err(|_| Unavailable)?.len() > super::MAX_CONFIG {
        return Err(Unsupported);
    }
    let common = open_dir(&checkout.layout().common).map_err(|_| Changed)?;
    let mut lock = FileLock::config(&common)?;
    let mode = open_beneath(&common, Path::new("config"))
        .and_then(|f| f.metadata())
        .map_err(|_| Changed)?
        .permissions()
        .mode()
        & 0o777;
    lock.write(&file, Some(mode))?;
    let (stamp, digest) = lock.digest()?;
    Ok(Config {
        lock,
        stamp,
        digest,
    })
}

pub(super) fn apply(
    checkout: &Checkout,
    version: &str,
    action: &Action,
    input: &Inputs,
) -> Result<Outcome, Error> {
    let dir = checkout.selected();
    let config = prepare(checkout, &input.bytes, |edit| stage(action, input, edit))?;
    if inspect(checkout, version, action)?.plan != input.plan {
        return Err(Changed);
    }
    // Older Git can run reference-transaction hooks during remote rename
    // even with core.hooksPath=/dev/null. Use the guarded ref writer.
    if !input.plan.refs.is_empty() {
        let mut edits = String::new();
        let mut head = None;
        for (reference, entry) in input.plan.refs.iter().zip(&input.tracking) {
            edits.push_str(&format!("delete {reference} {}\n", entry.oid));
            if let Action::Rename { name, new_name } = action {
                let new = renamed(name, new_name, &entry.name)?;
                if let Some(target) = &entry.symbolic {
                    let target = renamed(name, new_name, target)?;
                    head = Some(control::command(dir, &["symbolic-ref", &new, &target])?);
                } else {
                    edits.push_str(&format!("create {new} {}\n", entry.oid));
                }
            }
        }
        if !control::transaction(dir, &edits)? {
            return Ok(Outcome::Unknown);
        }
        if let Some((git, shown)) = head {
            if guard::run(git, shown, 1024).is_err() {
                return Ok(Outcome::Unknown);
            }
        }
    }
    // From here even a failed verification may follow a committed ref
    // transaction. Never publish a new fetch URL over stale tracking data.
    let publish = || -> Result<(), Error> {
        root(checkout)?;
        if contents(checkout)? != input.bytes {
            return Err(Changed);
        }
        check_refs(checkout, action, input)?;
        config.publish()?;
        confirmed(checkout, action, input)
    };
    Ok(if publish().is_ok() {
        Outcome::Completed
    } else {
        Outcome::Unknown
    })
}
