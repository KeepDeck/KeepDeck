//! Private Git configuration and object store for operations allowed to use
//! an external service. No live checkout, user Git config, helpers or
//! alternates are inherited. Only the specific adapter can opt into access.
use crate::{cmd, guard, GitError};
use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;
use tempfile::TempDir;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Error {
    Cancelled,
    Timeout,
    TooLarge,
    Unavailable,
    Failed,
}

/// Never pass command arguments or diagnostics back across this boundary.
pub(crate) fn run(
    command: Command,
    input: Stdio,
    cap: usize,
    cancelled: &AtomicBool,
) -> Result<Vec<u8>, Error> {
    run_until(
        command,
        input,
        cap,
        cancelled,
        Instant::now() + cmd::GIT_TIMEOUT,
    )
}

pub(crate) fn run_until(
    command: Command,
    input: Stdio,
    cap: usize,
    cancelled: &AtomicBool,
    deadline: Instant,
) -> Result<Vec<u8>, Error> {
    let remaining = deadline
        .checked_duration_since(Instant::now())
        .ok_or(Error::Timeout)?;
    let output = cmd::run_interruptible(
        command,
        input,
        Vec::new(),
        Some(cap),
        Some(remaining),
        Some(cancelled),
    );
    if cancelled.load(Ordering::Acquire) {
        return Err(Error::Cancelled);
    }
    match output {
        Ok(out) if out.truncated => Err(Error::TooLarge),
        Ok(out) => Ok(out.bytes),
        Err(GitError::Timeout { .. }) => Err(Error::Timeout),
        Err(GitError::Spawn(_)) => Err(Error::Unavailable),
        Err(_) => Err(Error::Failed),
    }
}

/// Bound files written by this Git and its descendants. A stdout cap
/// cannot stop index-pack writing to disk. Never lift an inherited limit.
pub(crate) fn limit_file(command: &mut Command, bytes: u64) {
    use rustix::process::{getrlimit, setrlimit, Resource, Rlimit};
    use std::os::unix::process::CommandExt;
    let limit = Some(
        getrlimit(Resource::Fsize)
            .current
            .unwrap_or(bytes)
            .min(bytes),
    );
    // SAFETY: only setrlimit and errno conversion run between fork and exec.
    // A failed syscall prevents exec, without changing the parent's limits.
    unsafe {
        command.pre_exec(move || {
            setrlimit(
                Resource::Fsize,
                Rlimit {
                    current: limit,
                    maximum: limit,
                },
            )?;
            Ok(())
        });
    }
}

/// Bind consent to this particular SSH agent, not a replaceable symlink.
#[derive(Eq, PartialEq)]
pub(crate) struct Agent {
    path: PathBuf,
    identity: (u64, u64),
}

impl Agent {
    pub(crate) fn new(path: &Path) -> Option<Self> {
        if !path.is_absolute() {
            return None;
        }
        let path = path.canonicalize().ok()?;
        let identity = Self::identity(&path)?;
        Some(Self { path, identity })
    }

    fn identity(path: &Path) -> Option<(u64, u64)> {
        let meta = path.symlink_metadata().ok()?;
        meta.file_type()
            .is_socket()
            .then(|| (meta.dev(), meta.ino()))
    }

    pub(crate) fn verified(&self) -> Option<&Path> {
        (Self::identity(&self.path) == Some(self.identity)).then_some(&self.path)
    }
}

pub(crate) struct Scratch(TempDir);

impl Scratch {
    pub(crate) fn empty() -> Result<Self, Error> {
        Self::empty_in(&std::env::temp_dir())
    }

    pub(crate) fn empty_in(parent: &Path) -> Result<Self, Error> {
        tempfile::Builder::new()
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir_in(parent)
            .map(Self)
            .map_err(|_| Error::Unavailable)
    }

    pub(crate) fn preserve(&mut self) {
        self.0.disable_cleanup(true);
    }

    pub(crate) fn new(oid_len: usize, cancelled: &AtomicBool) -> Result<Self, Error> {
        let format = match oid_len {
            40 => "--object-format=sha1",
            64 => "--object-format=sha256",
            _ => return Err(Error::Unavailable),
        };
        let dir = Self::empty()?;
        let mut init = dir.git();
        init.args(["init", "--bare", "--quiet", "--template=", format, "."]);
        run(init, Stdio::null(), 1024, cancelled)?;
        Ok(dir)
    }

    pub(crate) fn root(&self) -> &Path {
        self.0.path()
    }

    fn program(&self, path: &str) -> Command {
        let mut command = Command::new(path);
        command
            .current_dir(self.root())
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", self.root())
            .env("TMPDIR", self.root())
            .env("LC_ALL", "C");
        command
    }

    pub(crate) fn git(&self) -> Command {
        let mut git = self.program("/usr/bin/git");
        guard::local_only(&mut git);
        git.env("GIT_DIR", self.root())
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_ATTR_NOSYSTEM", "1")
            .env("GIT_PROTOCOL_FROM_USER", "0")
            .args([
                "--no-replace-objects",
                "--no-optional-locks",
                "-c",
                "core.hooksPath=/dev/null",
                "-c",
                "core.fsmonitor=false",
                "-c",
                "gc.auto=0",
                "-c",
                "maintenance.auto=false",
            ]);
        git
    }

    pub(crate) fn signer(&self) -> Command {
        self.program("/usr/bin/ssh-keygen")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    #[test]
    fn temporary_service_repository_has_no_user_git_configuration_or_live_objects() {
        let cancelled = AtomicBool::new(false);
        for (width, format) in [(40, "sha1"), (64, "sha256")] {
            let scratch = Scratch::new(width, &cancelled).unwrap();
            let root = scratch.root().to_path_buf();
            assert_eq!(root.metadata().unwrap().permissions().mode() & 0o077, 0);
            assert!(!root.join("objects/info/alternates").exists());
            assert!(!root.join("hooks").exists());
            std::fs::write(root.join(".gitconfig"), "[user]\nname = private-token\n").unwrap();
            let mut probe = scratch.git();
            assert_eq!(probe.get_program(), OsStr::new("/usr/bin/git"));
            probe.args(["rev-parse", "--show-object-format", "--is-bare-repository"]);
            assert_eq!(
                run(probe, Stdio::null(), 128, &cancelled).unwrap(),
                format!("{format}\ntrue\n").into_bytes()
            );
            let mut settings = scratch.git();
            settings.args(["config", "--get", "user.name"]);
            assert_eq!(
                run(settings, Stdio::null(), 128, &cancelled),
                Err(Error::Failed)
            );
            let signer = scratch.signer();
            assert_eq!(signer.get_program(), OsStr::new("/usr/bin/ssh-keygen"));
            assert!(!signer.get_envs().any(|(key, _)| key == "SSH_AUTH_SOCK"));
            drop(scratch);
            assert!(!root.exists());
        }
    }

    #[test]
    fn refusals_and_truncation_never_return_arguments_or_partial_output() {
        let cancelled = AtomicBool::new(false);
        let scratch = Scratch::new(40, &cancelled).unwrap();
        let mut cap = scratch.git();
        cap.args(["rev-parse", "--git-dir"]);
        assert_eq!(run(cap, Stdio::null(), 1, &cancelled), Err(Error::TooLarge));
        let mut fail = scratch.git();
        fail.args(["rev-parse", "--verify", "private-token"]);
        assert_eq!(
            run(fail, Stdio::null(), 256, &cancelled),
            Err(Error::Failed)
        );
        let mut write = scratch.git();
        write.args(["config", "user.name", "unpublished"]);
        cancelled.store(true, Ordering::Release);
        assert_eq!(
            run(write, Stdio::null(), 128, &cancelled),
            Err(Error::Cancelled)
        );
        assert!(!std::fs::read_to_string(scratch.root().join("config"))
            .unwrap()
            .contains("unpublished"));
    }
}
