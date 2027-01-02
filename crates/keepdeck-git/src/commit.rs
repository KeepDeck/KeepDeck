//! Local staged commits. A draft's requirements do not freeze configuration
//! or grant permission to execute a later commit.

mod publish;
pub(crate) use publish::{input, Person};
pub use publish::{
    prepare, prepare_amend, prepare_signed, Amend, Approval, Candidate, Error, Prepared,
    SigningKey, MAX_MESSAGE_BYTES,
};

use crate::{checkout::Checkout, cmd, guard, GitError};
use rustix::fs::{access, Access};
use std::ffi::OsStr;
use std::io::ErrorKind;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

const EVENTS: &[&str] = &[
    "pre-commit",
    "prepare-commit-msg",
    "commit-msg",
    "post-commit",
    "post-index-change",
    "reference-transaction",
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Requirements {
    /// An executable file or a potentially active configured hook.
    pub hooks: bool,
    pub signing: bool,
}

fn unavailable() -> GitError {
    GitError::InvalidInput("commit requirements unavailable".into())
}

/// Query from the worktree root even when discovery started in a subdirectory.
/// Neither config values nor Git diagnostics leave this boundary.
pub fn requirements(checkout: &Checkout, cancelled: &AtomicBool) -> Result<Requirements, GitError> {
    requirements_for(checkout, cancelled, false)
}

fn requirements_for(
    checkout: &Checkout,
    cancelled: &AtomicBool,
    amend: bool,
) -> Result<Requirements, GitError> {
    requirements_with_hooks(
        checkout,
        cancelled,
        if amend { &["post-rewrite"] } else { &[] },
    )
}

pub(crate) fn requirements_with_hooks(
    checkout: &Checkout,
    cancelled: &AtomicBool,
    extra: &[&'static str],
) -> Result<Requirements, GitError> {
    let read = || {
        checkout.verify_with_cancel(Some(cancelled))?;
        let root = &checkout.layout().root;
        let signing = match probe(
            root,
            &[
                "config",
                "--includes",
                "--type=bool",
                "--default=false",
                "--get",
                "commit.gpgSign",
            ],
            cancelled,
        )?
        .as_deref()
        {
            Some(b"true\n") => true,
            Some(b"false\n") => false,
            _ => return Err(unavailable()),
        };
        let events = EVENTS.iter().chain(extra).copied();
        let files = file_hooks(root, cancelled, events.clone())?;
        let named = configured_hooks(root, cancelled, events)?;
        checkout.verify_with_cancel(Some(cancelled))?;
        Ok(Requirements {
            hooks: files || named,
            signing,
        })
    };
    let result = read();
    if cancelled.load(Ordering::Acquire) {
        return Err(GitError::Spawn(ErrorKind::Interrupted.into()));
    }
    result.map_err(|_| unavailable())
}

// Only built-in discovery commands. The usual read guard overrides
// core.hooksPath, which would hide exactly the hooks we must report.
fn probe(root: &Path, args: &[&str], cancelled: &AtomicBool) -> Result<Option<Vec<u8>>, GitError> {
    let (mut git, shown) = cmd::git_command(
        root,
        [
            "--no-pager",
            "--no-optional-locks",
            "-c",
            "core.fsmonitor=false",
        ]
        .into_iter()
        .chain(args.iter().copied()),
    );
    guard::local_only(&mut git);
    // Some releases warn on an empty hook list. Any other diagnostic
    // makes exit 1 inconclusive, even when stdout is empty.
    git.env("LC_ALL", "C");
    let no_match = match args {
        ["hook", "list", "-z", event] => format!("warning: no hooks found for event '{event}'"),
        _ => String::new(),
    };
    match cmd::lookup(git, shown, 16 * 1024, cancelled, &no_match)? {
        None => Ok(None),
        Some(out) if !out.truncated && !out.bytes.is_empty() => Ok(Some(out.bytes)),
        _ => Err(unavailable()),
    }
}

pub(crate) fn hook(root: &Path, event: &'static str) -> Result<bool, GitError> {
    hooks(root, [event])
}

/// Whether any of these events can run a file or configured hook.
pub fn hooks<const N: usize>(root: &Path, events: [&'static str; N]) -> Result<bool, GitError> {
    let cancelled = AtomicBool::new(false);
    Ok(file_hooks(root, &cancelled, events)? || configured_hooks(root, &cancelled, events)?)
}

fn file_hooks(
    root: &Path,
    cancelled: &AtomicBool,
    events: impl IntoIterator<Item = &'static str>,
) -> Result<bool, GitError> {
    let output = probe(
        root,
        &["rev-parse", "--path-format=absolute", "--git-path", "hooks"],
        cancelled,
    )?
    .ok_or_else(unavailable)?;
    let bytes = output.strip_suffix(b"\n").ok_or_else(unavailable)?;
    let dir = Path::new(OsStr::from_bytes(bytes));
    if !dir.is_absolute() {
        return Err(unavailable());
    }
    if dir == Path::new("/dev/null") {
        return Ok(false);
    }
    let mut found = false;
    for event in events {
        let path = dir.join(event);
        let entry = match path.symlink_metadata() {
            Err(error) if error.kind() == ErrorKind::NotFound => continue,
            other => other.map_err(|_| unavailable())?,
        };
        let file = if entry.is_symlink() {
            path.metadata().map_err(|_| unavailable())?
        } else {
            entry
        };
        if !file.is_file() {
            return Err(unavailable());
        }
        match access(&path, Access::EXEC_OK) {
            Ok(()) => found = true,
            Err(rustix::io::Errno::ACCESS) => {}
            Err(_) => return Err(unavailable()),
        }
    }
    Ok(found)
}

fn configured_hooks(
    root: &Path,
    cancelled: &AtomicBool,
    events: impl IntoIterator<Item = &'static str>,
) -> Result<bool, GitError> {
    let Some(keys) = probe(
        root,
        &[
            "config",
            "--includes",
            "-z",
            "--name-only",
            "--get-regexp",
            r"^hook\.",
        ],
        cancelled,
    )?
    else {
        return Ok(false);
    };
    if !keys.ends_with(&[0]) {
        return Err(unavailable());
    }
    // Never let an older Git fall through to an alias or external git-hook.
    let builtins = probe(root, &["--list-cmds=builtins"], cancelled)?.ok_or_else(unavailable)?;
    if !builtins.split(|b| *b == b'\n').any(|name| name == b"hook") {
        return Err(unavailable());
    }
    for event in events {
        if let Some(list) = probe(root, &["hook", "list", "-z", event], cancelled)? {
            // Hook names are arbitrary bytes. A prefix like "disabled\t"
            // could be part of a name, so it cannot establish absence.
            if !list.ends_with(&[0]) {
                return Err(unavailable());
            }
            return Ok(true);
        }
    }
    Ok(false)
}
