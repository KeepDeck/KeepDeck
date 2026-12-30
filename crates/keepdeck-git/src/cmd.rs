use std::cell::Cell;
use std::ffi::OsStr;
use std::io::Read;
use std::path::Path;
use std::process::{ChildStderr, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::error::GitError;

thread_local! {
    /// Every git process this crate has spawned ON THIS THREAD, counted at
    /// the one boundary that spawns them. Per thread, not per process: the
    /// crate spawns on the caller's thread (the engine's reader threads spawn
    /// nothing), and a caller measuring one read's cost must not see the
    /// processes of whatever else is running — the test harness runs its
    /// tests in parallel, and a process-wide count charged one test's
    /// worktree setup to another's measured read.
    static SPAWNS: Cell<u64> = const { Cell::new(0) };
}

/// How many git processes the crate has spawned so far on the calling thread
/// — a monotonic count, so a caller measures a read's cost as a difference.
/// The unit that matters for a read that fans out per worktree is processes,
/// not seconds: seconds vary with the machine, the count is the design.
pub fn spawns() -> u64 {
    SPAWNS.with(Cell::get)
}

/// Both buffered commands and the graph stream use the same process
/// boundary. Start draining stderr before either caller can block on IO.
pub(crate) fn spawn(
    mut command: Command,
    stdin: Stdio,
) -> Result<(keepdeck_proc::Helper, StderrDrain), GitError> {
    SPAWNS.with(|count| count.set(count.get() + 1));
    command
        .stdin(stdin)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = keepdeck_proc::spawn(&mut command).map_err(GitError::Spawn)?;
    let stderr = StderrDrain::start(child.stderr.take().expect("stderr was piped"));
    Ok((child, stderr))
}

/// How long one READ may run. Every read this crate makes answers in
/// milliseconds on a healthy repository, and in seconds on a monorepo; a git
/// that has said nothing in this long is stuck — a hook or a filter waiting
/// on something, a network filesystem gone away — and a caller holding an
/// IPC slot for it forever helps nobody. It is killed, and the caller hears
/// [`GitError::Timeout`]. Provisioning runs on no clock at all
/// ([`run_git_provisioning`]).
pub const GIT_TIMEOUT: Duration = Duration::from_secs(30);

/// Outer bound on collecting a failed command's diagnostic after exit.
const STDERR_GRACE: Duration = Duration::from_millis(500);

/// How long a child gets to end on its own once its output was cut at the
/// cap. Our end of the pipe closes with the cut, so a git still writing
/// dies of the broken pipe at once — and a git that had already finished
/// keeps its own exit, failure included. One waiting on something else (a
/// filter, a hook) writes nothing and hears nothing; it is killed after
/// this, and that kill is ours to forgive.
const CAP_GRACE: Duration = Duration::from_millis(250);

/// How much of a failed command's stderr an error carries. The error is
/// shown, logged and sent over IPC; git's failures say what they have to say
/// in the first lines, and a chatty hook could otherwise put a megabyte in
/// each. Cut with a mark, never silently.
pub const STDERR_MAX_BYTES: usize = 2048;

/// Output read under a byte cap: the text up to the cap, cut at the last
/// line break within it so no line arrives half, and whether anything was
/// left behind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Capped {
    pub text: String,
    pub truncated: bool,
}

/// [`Capped`] before decoding: the bytes as git wrote them, for a reader that
/// must judge them itself (is this text at all?) rather than receive a lossy
/// string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CappedBytes {
    pub bytes: Vec<u8>,
    pub truncated: bool,
}

impl CappedBytes {
    pub(crate) fn lossy(self) -> Capped {
        Capped {
            text: String::from_utf8_lossy(&self.bytes).into_owned(),
            truncated: self.truncated,
        }
    }
}

/// Run `git -C <dir> <args...>` and return its stdout on success.
///
/// Args are `AsRef<OsStr>` so callers can pass paths losslessly. A
/// `to_string_lossy` would corrupt a non-UTF-8 path (real on Linux).
/// A non-zero exit becomes
/// [`GitError::Command`] carrying the args and stderr; a git that has not
/// finished within [`GIT_TIMEOUT`] is killed and becomes [`GitError::Timeout`].
///
/// The child runs with [`keepdeck_env::augmented_path`], not the inherited
/// `PATH`: a GUI-launched app gets launchd's stripped `PATH`
/// (`/usr/bin:/bin:/usr/sbin:/sbin`), under which "git" resolves to Apple's
/// copy instead of the user's, and — worse — git's OWN children inherit that
/// `PATH`, so a repo whose config names a bare `git-lfs filter-process`
/// (`filter.lfs.required=true`) fails every checkout with exit 128. Setting
/// `PATH` on the command also directs the program lookup itself (documented
/// std behavior), so both git and its subprocesses resolve like they do in the
/// user's terminal.
pub(crate) fn run_git<I, S>(dir: &Path, args: I) -> Result<String, GitError>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let (command, shown) = git_command(dir, args);
    run(command, shown, None, Some(GIT_TIMEOUT)).map(|out| out.lossy().text)
}

/// Run `git -C <dir> <args...>` with no clock on it — for PROVISIONING:
/// `worktree add` runs the checkout's smudge filters (LFS pulls whole
/// files) and its post-checkout hook, and a large tree on a slow disk takes
/// as long as it takes; killing it at thirty seconds would leave a half-made
/// worktree where the read timeout only drops a stale answer. The rest of
/// the engine still applies — its own process group, the bounded stderr
/// drain — which is what a plain `.output()` never had.
pub(crate) fn run_git_provisioning<I, S>(dir: &Path, args: I) -> Result<String, GitError>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let (command, shown) = git_command(dir, args);
    run(command, shown, None, None).map(|out| out.lossy().text)
}

/// Run `git -C <dir> <args...>` and return its raw stdout up to `max_bytes`.
///
/// The counterpart of [`run_git`] for commands whose output has no natural
/// bound — a diff of a generated file can run to hundreds of megabytes, and
/// holding every byte before anyone could decide it was too much is not an
/// option. Stdout is read as a stream and the child is killed once the cap
/// is passed. Below the cap this behaves exactly like [`run_git`]. Past the
/// cap, only the exit WE caused is forgiven — a git that failed on its own
/// after writing more than the cap is still a failure, not a long answer.
pub(crate) fn run_git_capped_bytes<I, S>(
    dir: &Path,
    args: I,
    max_bytes: usize,
) -> Result<CappedBytes, GitError>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let (command, shown) = git_command(dir, args);
    run(command, shown, Some(max_bytes), Some(GIT_TIMEOUT))
}

/// Local-only capped read whose owner can revoke it even while stdout is blocked.
pub(crate) fn run_git_cancellable<'a>(
    dir: &Path,
    args: impl IntoIterator<Item = &'a OsStr>,
    max_bytes: usize,
    cancelled: Option<&AtomicBool>,
) -> Result<CappedBytes, GitError> {
    let (command, shown) = crate::guard::command_os(dir, args);
    run_interruptible(
        command,
        Stdio::null(),
        shown,
        Some(max_bytes),
        Some(GIT_TIMEOUT),
        cancelled,
    )
}

pub(crate) fn probe_paths(
    dir: &Path,
    flags: &[&str],
    cancelled: Option<&AtomicBool>,
) -> Result<Vec<u8>, GitError> {
    let mut args = vec!["rev-parse", "--path-format=absolute"];
    args.extend_from_slice(flags);
    let out = run_git_cancellable(dir, args.iter().map(OsStr::new), 64 * 1024, cancelled)?;
    if out.truncated {
        return Err(GitError::InvalidInput(
            "Git directory response exceeded the limit".into(),
        ));
    }
    Ok(out.bytes)
}

/// `git -C <dir> <args...>` with the crate's PATH, and the args as an error
/// names them (display-only; the command itself gets the lossless OsStrs).
pub(crate) fn git_command<I, S>(dir: &Path, args: I) -> (Command, Vec<String>)
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let args: Vec<S> = args.into_iter().collect();
    let mut command = Command::new("git");
    // A hook can launch the application with repository-local variables.
    // Discovery, reads and writes must all honor the same explicit -C.
    for name in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_COMMON_DIR",
        "GIT_IMPLICIT_WORK_TREE",
        "GIT_PREFIX",
        "GIT_CEILING_DIRECTORIES",
        "GIT_DISCOVERY_ACROSS_FILESYSTEM",
        "GIT_CONFIG",
        "GIT_CONFIG_PARAMETERS",
        "GIT_CONFIG_COUNT",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_OBJECT_DIRECTORY",
        "GIT_INDEX_FILE",
        "GIT_SHALLOW_FILE",
        "GIT_GRAFT_FILE",
        "GIT_NO_REPLACE_OBJECTS",
        "GIT_REPLACE_REF_BASE",
    ] {
        command.env_remove(name);
    }
    command
        .env("PATH", keepdeck_env::augmented_path())
        .arg("-C")
        .arg(dir)
        .args(&args);
    let shown = args
        .iter()
        .map(|a| a.as_ref().to_string_lossy().into_owned())
        .collect();
    (command, shown)
}

fn run(
    command: Command,
    shown: Vec<String>,
    cap: Option<usize>,
    timeout: Option<Duration>,
) -> Result<CappedBytes, GitError> {
    run_interruptible(command, Stdio::null(), shown, cap, timeout, None)
}

fn check(cancelled: Option<&AtomicBool>) -> Result<(), GitError> {
    if cancelled.is_some_and(|flag| flag.load(Ordering::Acquire)) {
        return Err(GitError::Spawn(std::io::ErrorKind::Interrupted.into()));
    }
    Ok(())
}

// Keep the helper on the waiting thread. A detached pipe reader cannot
// prevent it from killing and reaping the whole group on cancellation.
fn until<T>(
    deadline: Instant,
    cancelled: Option<&AtomicBool>,
    mut wait: impl FnMut(Instant) -> Option<T>,
) -> Option<T> {
    let Some(flag) = cancelled else {
        return wait(deadline);
    };
    while !flag.load(Ordering::Acquire) {
        let next = deadline.min(Instant::now() + Duration::from_millis(20));
        let result = wait(next);
        if result.is_some() || next == deadline {
            return result;
        }
    }
    None
}

/// Buffered commands spawn, stream stdout (under the cap,
/// when there is one), bound the whole thing by `timeout` (when there is
/// one), drain stderr on the side, and kill the child — with its process
/// group — when the cap or the clock says so.
///
/// Both pipes are read on their own threads: reading stdout on this thread
/// would block for as long as a stuck child keeps the pipe open, past any
/// deadline; the threads block instead, and this thread only waits on
/// channels with timeouts. The child is a helper ([`keepdeck_proc`]): it
/// leads its own process group, so a kill reaches git's children too — a
/// diff driver, a filter, a hook — which a kill of git alone left running,
/// holding the pipes open; and the app's exit stops it, as it stops a
/// provisioning run on no clock.
pub(crate) fn run_interruptible(
    command: Command,
    stdin: Stdio,
    shown: Vec<String>,
    cap: Option<usize>,
    timeout: Option<Duration>,
    cancelled: Option<&AtomicBool>,
) -> Result<CappedBytes, GitError> {
    capture(
        command,
        stdin,
        shown,
        cap,
        timeout,
        cancelled,
        Exit::Success,
    )
    .map(|out| out.expect("ordinary commands never accept missing results"))
}

/// Config and hook lookups use exit 1 with empty stdout for no match.
/// A partial answer on failure must never be treated as absence.
#[cfg(unix)]
pub(crate) fn lookup(
    command: Command,
    shown: Vec<String>,
    cap: usize,
    cancelled: &AtomicBool,
    no_match: &str,
) -> Result<Option<CappedBytes>, GitError> {
    capture(
        command,
        Stdio::null(),
        shown,
        Some(cap),
        Some(GIT_TIMEOUT),
        Some(cancelled),
        Exit::Lookup(no_match),
    )
}

enum Exit<'a> {
    Success,
    Lookup(&'a str),
    Porcelain(&'a mut bool),
}

/// A push refusal is reported on stdout with exit 1. Only a complete
/// porcelain reply can distinguish rejection from a lost acknowledgement.
#[cfg(unix)]
pub(crate) fn push_reply(command: Command, cancelled: &AtomicBool) -> Option<(bool, Vec<u8>)> {
    let mut success = true;
    let out = capture(
        command,
        Stdio::null(),
        Vec::new(),
        Some(64 * 1024),
        Some(GIT_TIMEOUT),
        Some(cancelled),
        Exit::Porcelain(&mut success),
    )
    .ok()??;
    (!out.truncated).then_some((success, out.bytes))
}

fn capture(
    command: Command,
    stdin: Stdio,
    shown: Vec<String>,
    cap: Option<usize>,
    timeout: Option<Duration>,
    cancelled: Option<&AtomicBool>,
    exit: Exit<'_>,
) -> Result<Option<CappedBytes>, GitError> {
    check(cancelled)?;
    let (mut child, stderr) = spawn(command, stdin)?;
    let started = Instant::now();

    let mut stdout = child.stdout.take().expect("stdout was piped");
    let (stdout_tx, stdout_rx) = mpsc::channel();
    // One byte past the cap tells "exactly at the cap" from "more to come".
    let want = cap.map_or(u64::MAX, |cap| cap as u64 + 1);
    std::thread::spawn(move || {
        let mut buf = Vec::with_capacity(cap.unwrap_or(64 * 1024).min(64 * 1024));
        let read = (&mut stdout).take(want).read_to_end(&mut buf);
        let _ = stdout_tx.send((buf, read.err()));
    });

    // Stdout ends with the child (or at the cap) — or the clock runs out.
    let deadline = timeout.map(|timeout| started + timeout);
    let streamed = match deadline {
        Some(deadline) => until(deadline, cancelled, |until| {
            match stdout_rx.recv_timeout(until.saturating_duration_since(Instant::now())) {
                Ok(streamed) => Some(streamed),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => Some((Vec::new(), None)),
            }
        }),
        None => Some(stdout_rx.recv().unwrap_or((Vec::new(), None))),
    };
    let Some((mut buf, read_error)) = streamed else {
        child.kill_tree();
        let _ = child.wait();
        check(cancelled)?;
        return Err(GitError::Timeout {
            args: shown,
            after: started.elapsed(),
        });
    };

    let truncated = cap.is_some_and(|cap| buf.len() > cap);
    if truncated {
        // Whole lines only: cut at the last line break inside the cap, so the
        // reader never sees a line that stops mid-way. A single line longer
        // than the cap is kept as it is — there is no better place to cut.
        buf.truncate(cap.unwrap_or(buf.len()));
        if let Some(nl) = buf.iter().rposition(|b| *b == b'\n') {
            buf.truncate(nl + 1);
        }
    }
    let answer = CappedBytes {
        bytes: buf,
        truncated,
    };

    // The rest is not wanted. The reader thread has closed our end of the
    // pipe by now (see `CAP_GRACE`), so a child still writing ends on the
    // broken pipe; one that has nothing left to say is bound by the clock —
    // a hook it waits on could hold it open indefinitely.
    let bound = if truncated {
        let grace = Instant::now() + CAP_GRACE;
        Some(deadline.map_or(grace, |deadline| deadline.min(grace)))
    } else {
        deadline
    };
    let exited = match bound {
        Some(bound) => until(bound, cancelled, |until| child.wait_until(until)),
        None => child.wait().ok(),
    };
    let status = match exited {
        Some(status) => status,
        None => {
            child.kill_tree();
            let _ = child.wait();
            check(cancelled)?;
            if truncated {
                // Ours to forgive: the child was cut off, not failing.
                return Ok(Some(answer));
            }
            return Err(GitError::Timeout {
                args: shown,
                after: started.elapsed(),
            });
        }
    };
    // Release our helper's process group before waiting for any diagnostic.
    drop(child);
    check(cancelled)?;
    if let Some(error) = read_error {
        return Err(GitError::Spawn(error));
    }

    // A death by our closed pipe is ours; any other non-zero exit is the
    // child's own — a git that failed after writing more than the cap is
    // still a failure, not a long answer.
    let cut_off = truncated && died_of_broken_pipe(&status);
    if !cut_off && !status.success() {
        let stderr = stderr.finish_interruptible(cancelled);
        check(cancelled)?;
        if status.code() == Some(1) && !answer.truncated {
            match exit {
                Exit::Lookup(expected)
                    if answer.bytes.is_empty() && (stderr.is_empty() || stderr == expected) =>
                {
                    return Ok(None)
                }
                Exit::Porcelain(success) => {
                    *success = false;
                    return Ok(Some(answer));
                }
                _ => {}
            }
        }
        return Err(GitError::Command {
            args: shown,
            status: status.code(),
            stderr,
        });
    }
    Ok(Some(answer))
}

#[cfg(unix)]
fn died_of_broken_pipe(status: &ExitStatus) -> bool {
    use std::os::unix::process::ExitStatusExt;
    const SIGPIPE: i32 = 13;
    status.signal() == Some(SIGPIPE)
}

#[cfg(not(unix))]
fn died_of_broken_pipe(_status: &ExitStatus) -> bool {
    false
}

/// Start before consuming stdout. A full stderr pipe can stop Git from
/// writing the next record to stdout.
pub(crate) struct StderrDrain {
    owner: Arc<()>,
    prefix: mpsc::Receiver<Vec<u8>>,
}

impl StderrDrain {
    pub(crate) fn start(pipe: ChildStderr) -> Self {
        Self::drain(pipe, cfg!(unix))
    }

    fn drain(mut pipe: ChildStderr, can_poll: bool) -> Self {
        let owner = Arc::new(());
        let live = Arc::downgrade(&owner);
        let (tx, prefix) = mpsc::channel();
        std::thread::spawn(move || {
            // One extra byte distinguishes an exact fit from a cut.
            let limit = STDERR_MAX_BYTES + 1;
            let mut head = Some(Vec::with_capacity(limit));
            let mut buf = [0; 8192];
            loop {
                let finished = live.strong_count() == 0;
                if finished && head.as_ref().is_none_or(|bytes| bytes.len() == limit) {
                    break;
                }
                // A writer outside the helper group can keep the pipe open
                // forever. After exit, collect only bytes already available.
                #[cfg(unix)]
                if can_poll {
                    use rustix::event::{poll, PollFd, PollFlags, Timespec};
                    let mut fds = [PollFd::new(&pipe, PollFlags::IN)];
                    let timeout = Timespec {
                        tv_sec: 0,
                        tv_nsec: if finished { 0 } else { 50_000_000 },
                    };
                    match poll(&mut fds, Some(&timeout)) {
                        Ok(0) if !finished => continue,
                        Err(rustix::io::Errno::INTR) => continue,
                        Ok(0) | Err(_) => break,
                        Ok(_) => {}
                    }
                }
                match pipe.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        if let Some(bytes) = &mut head {
                            bytes.extend_from_slice(&buf[..n.min(limit - bytes.len())]);
                            // A blocking read may never return again. Send the final
                            // prefix now, then keep draining while the owner lives.
                            if !can_poll && bytes.len() == limit {
                                let _ = tx.send(std::mem::take(bytes));
                                head = None;
                            }
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }
            drop(pipe);
            if let Some(bytes) = head {
                let _ = tx.send(bytes);
            }
        });
        Self { owner, prefix }
    }

    pub(crate) fn finish(self) -> String {
        self.finish_interruptible(None)
    }

    fn finish_interruptible(self, cancelled: Option<&AtomicBool>) -> String {
        drop(self.owner);
        let bytes = until(
            Instant::now() + STDERR_GRACE,
            cancelled,
            |deadline| match self
                .prefix
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            {
                Ok(bytes) => Some(bytes),
                Err(RecvTimeoutError::Disconnected) => Some(Vec::new()),
                Err(RecvTimeoutError::Timeout) => None,
            },
        );
        stderr_head(&bytes.unwrap_or_default())
    }
}

/// The head of a failed command's stderr, as the error keeps it: trimmed,
/// cut at [`STDERR_MAX_BYTES`] with a mark when there was more.
fn stderr_head(bytes: &[u8]) -> String {
    if bytes.len() <= STDERR_MAX_BYTES {
        return String::from_utf8_lossy(bytes).trim().to_string();
    }
    let head = String::from_utf8_lossy(&bytes[..STDERR_MAX_BYTES]);
    format!("{} …", head.trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    /// The engine on `sh`, so a test scripts the child's behaviour instead of
    /// needing a repository shaped to provoke it.
    fn sh(script: &str, cap: Option<usize>, timeout: Duration) -> Result<Capped, GitError> {
        let mut command = Command::new("sh");
        command.args(["-c", script]);
        run(command, vec!["sh".into(), "-c".into()], cap, Some(timeout)).map(CappedBytes::lossy)
    }

    #[cfg(unix)]
    #[test]
    fn only_a_lookup_with_empty_output_can_treat_exit_one_as_no_match() {
        let query = |script| {
            let mut command = Command::new("sh");
            command.args(["-c", script]);
            lookup(command, vec![], 8, &AtomicBool::new(false), "")
        };
        assert!(query("exit 1").unwrap().is_none());
        assert!(query("printf partial; exit 1").is_err());
        assert!(query("printf failure >&2; exit 1").is_err());
        assert!(query("exit 2").is_err());
        assert!(sh("exit 1", Some(8), GIT_TIMEOUT).is_err());
    }

    #[test]
    fn a_run_on_no_clock_waits_for_the_child_however_long() {
        let mut command = Command::new("sh");
        command.args(["-c", "sleep 0.5; echo done"]);
        let out = run(command, vec!["sh".into()], None, None).unwrap().lossy();
        assert_eq!(out.text, "done\n");
    }

    fn scratch(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "keepdeck-git-cmd-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn a_normal_answer_comes_back_whole() {
        let out = sh("printf 'a\\nb\\n'", None, GIT_TIMEOUT).unwrap();
        assert_eq!(out.text, "a\nb\n");
        assert!(!out.truncated);
    }

    #[test]
    fn cancellation_interrupts_a_blocked_read_and_a_wait_after_eof() {
        for close in ["", "exec 1>&-;"] {
            let dir = tempfile::tempdir().unwrap();
            let ready = dir.path().join("ready");
            let mut command = Command::new("sh");
            command
                .current_dir(dir.path())
                .args(["-c", &format!("{close} : >ready; exec sleep 30")]);
            let cancelled = AtomicBool::new(false);
            let timeout = Duration::from_secs(5);
            let start = Instant::now();
            std::thread::scope(|scope| {
                let reader = scope.spawn(|| {
                    run_interruptible(
                        command,
                        Stdio::null(),
                        vec![],
                        Some(8),
                        Some(timeout),
                        Some(&cancelled),
                    )
                });
                while !ready.exists() && start.elapsed() < timeout {
                    std::thread::yield_now();
                }
                assert!(ready.exists());
                cancelled.store(true, Ordering::Release);
                assert!(matches!(reader.join().unwrap(), Err(GitError::Spawn(e))
                    if e.kind() == std::io::ErrorKind::Interrupted));
                assert!(start.elapsed() < timeout);
            });
        }
    }

    #[test]
    fn a_child_that_never_answers_is_killed_at_the_timeout() {
        let started = Instant::now();
        let err = sh("sleep 30", None, Duration::from_millis(200)).unwrap_err();
        assert!(
            matches!(err, GitError::Timeout { .. }),
            "expected a timeout, got {err:?}"
        );
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "the timeout bounds the call: {:?}",
            started.elapsed()
        );
    }

    #[test]
    fn a_timeout_takes_the_childs_own_children_with_it() {
        // `sleep` is sh's CHILD (a forked one — `&`), so a kill of sh alone
        // would leave it running for its 30 seconds. Its pid lands in a file.
        let dir = scratch("group");
        let pid_file = dir.join("pid");
        let script = format!("sleep 30 & echo $! > '{}'; wait", pid_file.display());
        let err = sh(&script, None, Duration::from_millis(300)).unwrap_err();
        assert!(matches!(err, GitError::Timeout { .. }), "{err:?}");

        let pid = fs::read_to_string(&pid_file).unwrap().trim().to_string();
        // `kill -0` succeeds while the process is there; give the signal a
        // moment to land.
        let gone = (0..50).any(|_| {
            std::thread::sleep(Duration::from_millis(20));
            !Command::new("kill")
                .args(["-0", &pid])
                .status()
                .map(|s| s.success())
                .unwrap_or(false)
        });
        assert!(gone, "the grandchild sleep {pid} outlived the kill");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_grandchild_holding_stderr_does_not_hold_the_answer() {
        // The subshell keeps only the INHERITED stderr (stdout goes away);
        // sh itself exits at once. The old drain joined stderr's EOF, which
        // came thirty seconds later.
        let started = Instant::now();
        let out = sh("(sleep 30 >/dev/null) & echo out", None, GIT_TIMEOUT).unwrap();
        assert_eq!(out.text, "out\n");
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "the answer waited for the grandchild: {:?}",
            started.elapsed()
        );
    }

    #[test]
    fn inherited_stderr_keeps_a_short_failure_after_the_leader_exits() {
        let err = sh(
            "sleep 30 >/dev/null & echo failure >&2; exit 17",
            None,
            GIT_TIMEOUT,
        )
        .unwrap_err();
        assert!(
            matches!(&err, GitError::Command { status: Some(17), stderr, .. }
            if stderr == "failure"),
            "{err:?}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn an_open_writer_cannot_hide_a_partial_error() {
        use std::{io::Write, os::fd::OwnedFd};
        let (reader, mut writer) = std::io::pipe().unwrap();
        writer.write_all(b"short\n").unwrap();
        let drain = StderrDrain::start(ChildStderr::from(OwnedFd::from(reader)));
        assert_eq!(drain.finish(), "short");
        assert_eq!(
            writer.write(b"more").unwrap_err().kind(),
            std::io::ErrorKind::BrokenPipe
        );
    }

    #[cfg(unix)]
    #[test]
    fn releasing_the_owner_stops_a_full_drain_even_with_an_idle_open_writer() {
        use std::{io::Write, os::fd::OwnedFd};
        let (reader, mut writer) = std::io::pipe().unwrap();
        let StderrDrain { owner, prefix } =
            StderrDrain::start(ChildStderr::from(OwnedFd::from(reader)));
        // Fill the retained prefix. A running command still needs the sink.
        writer.write_all(&[0; 65536]).unwrap();
        drop(owner);
        assert_eq!(
            prefix.recv_timeout(STDERR_GRACE).unwrap().len(),
            STDERR_MAX_BYTES + 1
        );
        assert_eq!(
            writer.write(b"more").unwrap_err().kind(),
            std::io::ErrorKind::BrokenPipe
        );
    }

    #[cfg(unix)]
    #[test]
    fn blocking_drain_delivers_a_full_prefix_before_eof_and_keeps_reading() {
        use std::io::Write;
        let (reader, mut writer) = std::io::pipe().unwrap();
        let pipe = std::os::fd::OwnedFd::from(reader);
        let drain = StderrDrain::drain(ChildStderr::from(pipe), false);
        writer.write_all(&[b'x'; STDERR_MAX_BYTES + 1]).unwrap();
        let prefix = drain.prefix.recv_timeout(STDERR_GRACE).unwrap();
        assert_eq!(prefix, [b'x'; STDERR_MAX_BYTES + 1]);
        // A live process can still write more than the pipe capacity. Keep
        // the writer open until the caller releases ownership.
        let (tx, rx) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            let result = writer.write_all(&[b'y'; 8192].repeat(256));
            let _ = tx.send((result, writer));
        });
        let (result, writer) = rx.recv_timeout(GIT_TIMEOUT).unwrap();
        result.unwrap();
        drop(drain.owner);
        drop(writer);
        worker.join().unwrap();
        assert_eq!(
            drain.prefix.recv_timeout(STDERR_GRACE),
            Err(RecvTimeoutError::Disconnected)
        );
    }

    #[test]
    fn inherited_stderr_delivers_the_full_prefix_before_eof() {
        use std::io::Write;

        // Helper's process-group cleanup is Unix-only. Reap the writer even
        // if it blocks on stderr before ready or an assertion unwinds.
        struct Writer(keepdeck_proc::Helper);
        impl Drop for Writer {
            fn drop(&mut self) {
                if !matches!(self.0.try_wait(), Ok(Some(_))) {
                    self.0.kill_tree();
                    let _ = self.0.wait();
                }
            }
        }

        const ROLE: &str = "KEEPDECK_TEST_STDERR_ROLE";
        const READY: &str = "KEEPDECK_TEST_STDERR_READY";
        const TEST: &str = "cmd::tests::inherited_stderr_delivers_the_full_prefix_before_eof";
        let mut command = Command::new(std::env::current_exe().unwrap());
        command.args(["--exact", TEST, "--nocapture"]);
        match std::env::var(ROLE).as_deref() {
            Ok("writer") => {
                let mut stderr = std::io::stderr().lock();
                stderr.write_all(&[b'x'; STDERR_MAX_BYTES + 1]).unwrap();
                // More than the pipe can hold, even after the prefix was sent.
                for _ in 0..256 {
                    stderr.write_all(&[b'y'; 8192]).unwrap();
                }
                drop(stderr);
                assert!(command.env(ROLE, "holder").status().unwrap().success());
                return;
            }
            Ok("holder") => {
                // Retain stderr until finish. Bound this wait independently
                // in case the writer is killed without its descendants.
                let ready = PathBuf::from(std::env::var_os(READY).unwrap());
                fs::File::create_new(&ready).unwrap();
                let deadline = Instant::now() + GIT_TIMEOUT;
                while ready.exists() {
                    assert!(Instant::now() < deadline, "stderr holder stalled");
                    std::thread::sleep(Duration::from_millis(10));
                }
                return;
            }
            _ => {}
        }

        let dir = tempfile::tempdir().unwrap();
        let ready = dir.path().join("ready");
        command.env(ROLE, "writer").env(READY, &ready);
        let (child, drain) = spawn(command, Stdio::null()).unwrap();
        let mut writer = Writer(child);
        let child = &mut writer.0;
        let deadline = Instant::now() + GIT_TIMEOUT;
        while !ready.exists() {
            assert!(child.try_wait().unwrap().is_none());
            assert!(Instant::now() < deadline, "stderr writer stalled");
            std::thread::sleep(Duration::from_millis(10));
        }
        let message = drain.finish();
        fs::remove_file(ready).unwrap();
        assert!(child.wait_until(deadline).unwrap().success());
        assert_eq!(message, format!("{} …", "x".repeat(STDERR_MAX_BYTES)));
    }

    #[test]
    fn cancellation_does_not_wait_for_a_stalled_diagnostic() {
        let (_pending, prefix) = mpsc::channel();
        let drain = StderrDrain {
            owner: Arc::new(()),
            prefix,
        };
        let cancelled = AtomicBool::new(true);
        let start = Instant::now();
        assert_eq!(drain.finish_interruptible(Some(&cancelled)), "");
        assert!(start.elapsed() < STDERR_GRACE);
    }

    #[test]
    fn output_past_the_cap_is_cut_at_a_line_and_the_child_stopped() {
        let started = Instant::now();
        // `yes` writes forever; the cap ends it. In the shell's place, as git
        // is started: a shell that waits for it ends by its own exit code.
        let out = sh("exec yes", Some(1000), GIT_TIMEOUT).unwrap();
        assert!(out.truncated);
        assert!(out.text.len() <= 1000);
        assert!(out.text.ends_with('\n'), "cut at a line break");
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn stderr_drain_keeps_only_the_prefix_before_formatting() {
        let mut command = Command::new("sh");
        command
            .args([
                "-c",
                "printf 'first' >&2 && exec head -c 4194304 /dev/zero >&2",
            ])
            .stderr(Stdio::piped());
        let mut child = keepdeck_proc::spawn(&mut command).unwrap();
        let drain = StderrDrain::start(child.stderr.take().unwrap());
        assert!(child
            .wait_until(Instant::now() + GIT_TIMEOUT)
            .unwrap()
            .success());
        let raw = drain.prefix.recv_timeout(STDERR_GRACE).unwrap();
        assert_eq!(raw.len(), STDERR_MAX_BYTES + 1);
        assert!(
            raw.capacity() < 4 * 1024 * 1024,
            "the drain retained the entire allocation"
        );
        assert!(raw.starts_with(b"first"));
    }

    #[test]
    fn a_full_stderr_pipe_never_blocks_stdout_or_the_timeout() {
        let out = sh(
            "head -c 4194304 /dev/zero >&2 && printf done",
            None,
            GIT_TIMEOUT,
        )
        .unwrap();
        assert_eq!(out.text, "done");
        let started = Instant::now();
        let error = sh("exec yes >&2", None, Duration::from_millis(200)).unwrap_err();
        assert!(matches!(error, GitError::Timeout { .. }));
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn a_failure_keeps_a_bounded_head_of_stderr() {
        let script = "head -c 4194304 /dev/zero | tr '\\0' x 1>&2 && exit 3";
        let err = sh(script, None, GIT_TIMEOUT).unwrap_err();
        let GitError::Command { status, stderr, .. } = err else {
            panic!("expected a command failure, got {err:?}");
        };
        assert_eq!(status, Some(3));
        assert_eq!(stderr, format!("{} …", "x".repeat(STDERR_MAX_BYTES)));
    }

    #[test]
    fn a_child_that_fails_on_its_own_past_the_cap_is_still_a_failure() {
        // Everything is written at once and the child exits 7 by itself —
        // its exit, not a cut, so it must not be forgiven as one.
        let err = sh(
            "head -c 5000 /dev/zero | tr '\\0' y; exit 7",
            Some(1000),
            GIT_TIMEOUT,
        )
        .unwrap_err();
        assert!(
            matches!(
                err,
                GitError::Command {
                    status: Some(7),
                    ..
                }
            ),
            "{err:?}"
        );
    }

    #[test]
    fn a_child_with_nothing_more_to_say_after_the_cap_is_stopped_not_awaited() {
        // Past the cap, the child writes nothing more (so no broken pipe
        // ends it) and would sit for thirty seconds; the grace ends it.
        let started = Instant::now();
        let out = sh("yes | head -c 5000; sleep 30", Some(1000), GIT_TIMEOUT).unwrap();
        assert!(out.truncated);
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "waited for the child: {:?}",
            started.elapsed()
        );
    }
}
