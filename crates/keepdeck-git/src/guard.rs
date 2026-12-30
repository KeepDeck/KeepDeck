//! Local Git reads and private index edits.
#[cfg(unix)]
mod frozen;
use crate::{cmd, GitError};
#[cfg(unix)]
pub(crate) use frozen::Frozen;
use std::collections::HashSet;
use std::ffi::OsStr;
#[cfg(unix)]
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::AtomicBool;

pub(crate) fn command(dir: &Path, args: &[&str]) -> (Command, Vec<String>) {
    command_os(dir, args.iter().map(OsStr::new))
}

// Even diff-tree can read the working index and invoke core.fsmonitor.
// Hooks must also stay off for scratch indexes and verify-only transactions.
pub(crate) fn command_os<'a>(
    dir: &Path,
    args: impl IntoIterator<Item = &'a OsStr>,
) -> (Command, Vec<String>) {
    let (mut git, shown) = cmd::git_command(
        dir,
        [
            "--no-optional-locks",
            "--no-replace-objects",
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.splitIndex=false",
        ]
        .into_iter()
        .map(OsStr::new)
        .chain(args),
    );
    local_only(&mut git);
    (git, shown)
}

// Deny every transport even on Git versions without the lazy-fetch switch.
pub(crate) fn local_only(git: &mut Command) {
    git.env("GIT_ALLOW_PROTOCOL", "")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env_remove("GIT_ICASE_PATHSPECS")
        .env_remove("GIT_LITERAL_PATHSPECS")
        .env_remove("GIT_GLOB_PATHSPECS")
        .env_remove("GIT_NOGLOB_PATHSPECS");
}

pub(crate) fn read(dir: &Path, args: &[&str], cap: usize) -> Result<cmd::CappedBytes, GitError> {
    read_with_cancel(dir, args, cap, None)
}

pub(crate) fn read_with_cancel(
    dir: &Path,
    args: &[&str],
    cap: usize,
    cancelled: Option<&AtomicBool>,
) -> Result<cmd::CappedBytes, GitError> {
    let (git, shown) = command(dir, args);
    run_with_cancel(git, shown, cap, cancelled)
}

/// One complete text response, including all commands used to list paths.
pub(crate) const TEXT_MAX_BYTES: usize = 8 * 1024 * 1024;

/// Complete records for callers whose result has no truncation flag.
pub(crate) fn text(dir: &Path, args: &[&str]) -> Result<String, GitError> {
    let (git, shown) = command(dir, args);
    complete_text(git, shown, TEXT_MAX_BYTES)
}

pub(crate) fn complete_text(
    git: Command,
    shown: Vec<String>,
    budget: usize,
) -> Result<String, GitError> {
    let output = run(git, shown, budget)?;
    // Missing reflogs can be normal command failures. An overflow must
    // propagate even when the captured prefix ends exactly on a record.
    let overflow = || GitError::InvalidInput("Git output exceeds the byte limit".into());
    if output.truncated {
        return Err(overflow());
    }
    let text = String::from_utf8_lossy(&output.bytes);
    if text.len() > budget {
        return Err(overflow());
    }
    Ok(text.into_owned())
}

// Writing an index can rehash a racily clean file outside the selected
// paths. Status also hashes working files. Fail if Git needs a clean driver
// rather than silently comparing unfiltered bytes. Only request key names.
pub(crate) fn guarded_command(
    dir: &Path,
    args: &[&str],
) -> Result<(Command, Vec<String>), GitError> {
    let (mut git, shown) = command(dir, args);
    // Read-only status and diff take no optional locks. Their filter probes
    // need not include hook configuration, however many hooks the repo has.
    let hooks = !matches!(args, ["status", ..] | ["--literal-pathspecs", "diff", ..]);
    let pattern = if hooks {
        r"^(filter|hook)\."
    } else {
        r"^filter\."
    };
    // Prove that this Git honors our environment overrides in the same
    // process that lists driver names. A config file cannot supply command
    // scope. A missing probe or truncated listing must never mean no filters.
    let (mut probe, probe_args) = command(
        dir,
        &[
            "config",
            "--includes",
            "-z",
            "--show-scope",
            "--name-only",
            "--get-regexp",
            pattern,
        ],
    );
    const PROBE: &str = "filter.keepdeck.guard";
    probe
        .env("GIT_CONFIG_COUNT", "1")
        .env("GIT_CONFIG_KEY_0", PROBE)
        .env("GIT_CONFIG_VALUE_0", "1");
    let invalid = || GitError::InvalidInput("Git configuration".into());
    let keys = run(probe, probe_args, 16 * 1024).map_err(|_| invalid())?;
    if keys.truncated {
        return Err(invalid());
    }
    let mut fields = keys
        .bytes
        .strip_suffix(&[0])
        .ok_or_else(invalid)?
        .split(|b| *b == 0);
    let mut supported = false;
    let mut drivers = HashSet::new();
    let mut names = HashSet::new();
    while let Some(scope) = fields.next() {
        let key = fields.next().ok_or_else(invalid)?;
        if scope == b"command" && key == PROBE.as_bytes() {
            supported = true;
        } else if key.starts_with(b"hook.") {
            if let Some(name) = key.strip_suffix(b".command") {
                names.insert(name);
            }
        } else if let Some(driver) = key
            .strip_suffix(b".clean")
            .or_else(|| key.strip_suffix(b".process"))
        {
            drivers.insert(driver);
        }
    }
    // Bound the environment passed to exec. Using separate keys and values
    // preserves driver names byte-for-byte, including dots and '='.
    if !supported || drivers.len() + names.len() > 128 {
        return Err(invalid());
    }
    let mut n = 0;
    let mut set = |key: &[u8], value: &str| -> Result<(), GitError> {
        #[cfg(unix)]
        let key = OsStr::from_bytes(key);
        #[cfg(not(unix))]
        let key = OsStr::new(std::str::from_utf8(key).map_err(|_| invalid())?);
        git.env(format!("GIT_CONFIG_KEY_{n}"), key)
            .env(format!("GIT_CONFIG_VALUE_{n}"), value);
        n += 1;
        Ok(())
    };
    // hooksPath only redirects traditional hooks. Disable entire events
    // even if another hook appears after the probe. Git 2.54 understands
    // only per-name switches, so also disable every configured command.
    if hooks {
        set(b"hook.post-index-change.enabled", "false")?;
        set(b"hook.reference-transaction.enabled", "false")?;
        for name in names {
            set(&[name, b".enabled"].concat(), "false")?;
        }
    }
    for driver in drivers {
        for (suffix, value) in [(".clean", ""), (".process", ""), (".required", "true")] {
            set(&[driver, suffix.as_bytes()].concat(), value)?;
        }
    }
    git.env("GIT_CONFIG_COUNT", n.to_string());
    Ok((git, shown))
}

pub(crate) fn run(
    git: Command,
    shown: Vec<String>,
    cap: usize,
) -> Result<cmd::CappedBytes, GitError> {
    run_with_cancel(git, shown, cap, None)
}

fn run_with_cancel(
    git: Command,
    shown: Vec<String>,
    cap: usize,
    cancelled: Option<&AtomicBool>,
) -> Result<cmd::CappedBytes, GitError> {
    cmd::run_interruptible(
        git,
        Stdio::null(),
        shown,
        Some(cap),
        Some(cmd::GIT_TIMEOUT),
        cancelled,
    )
}
