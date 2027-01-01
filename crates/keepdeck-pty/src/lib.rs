//! `keepdeck-pty` — the process layer for KeepDeck.
//!
//! [`PtySession::spawn`] starts a command in a pseudo-terminal and hands back
//! its two halves: the [`PtySession`], which takes input, resize and the stop
//! signals, and the [`PtyOutput`], the terminal's reading end together with
//! the child. One thread owns the output: it reads it to the end and only then
//! reaps the child, so every byte the child wrote is read before its exit is
//! known. It is pure Rust over `portable-pty` with NO dependency on Tauri or
//! any UI, and a POSIX utility with no rule of its own: who reads the output,
//! what happens when its reader falls behind and when a session is stopped are
//! the PTY feature's (`crates/pty/impl`).
//!
//! Adapted from AnyClaude's `ChildPty`, reimplemented and owned here: dropped the
//! anyclaude debug-trace hook and the winit-shaped `drain()` polling model, and
//! added child-exit signaling (needed for per-pane status).

use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::Duration;

use portable_pty::{
    native_pty_system, Child, ChildKiller, CommandBuilder, MasterPty, PtySize,
};

/// Terminal size in character cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TermSize {
    pub cols: u16,
    pub rows: u16,
}

impl Default for TermSize {
    /// A conventional 80x24 terminal.
    fn default() -> Self {
        Self { cols: 80, rows: 24 }
    }
}

/// What to spawn in a pane's PTY.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PtySpec {
    /// Program to run (e.g. the user's shell, or a coding-agent CLI).
    pub command: String,
    /// Arguments to `command`.
    pub args: Vec<String>,
    /// Extra environment for the child, on top of the inherited environment.
    pub env: Vec<(String, String)>,
    /// Environment DEFAULTS: applied only when the key is absent from the
    /// inherited environment, so a value the user set themselves (shell
    /// profile, launchctl) is never silently overridden. Applied before
    /// `env`, which always wins.
    pub env_defaults: Vec<(String, String)>,
    /// Working directory; defaults to the host process's cwd when `None`.
    pub cwd: Option<PathBuf>,
    /// Initial terminal size.
    pub size: TermSize,
}

impl PtySpec {
    /// A bare session that just runs `command` (no args/env) at `size`.
    pub fn command(command: impl Into<String>, size: TermSize) -> Self {
        Self {
            command: command.into(),
            args: Vec::new(),
            env: Vec::new(),
            env_defaults: Vec::new(),
            cwd: None,
            size,
        }
    }
}

/// How a child process ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExitInfo {
    /// Whether the process exited successfully (status 0, not killed).
    pub success: bool,
    /// The exit code, when one is available.
    pub code: Option<u32>,
}

/// First signal to send the PTY process group before escalating to KILL.
#[derive(Clone, Copy)]
pub enum StopSignal {
    Terminate,
    Hangup,
}

impl StopSignal {
    #[cfg(unix)]
    fn send(self, pid: i32) {
        let signal = match self {
            Self::Terminate => libc::SIGTERM,
            Self::Hangup => libc::SIGHUP,
        };
        signal_tree(pid, signal);
    }
}

/// A live PTY-backed session.
///
/// Dropping the handle leaves the child running until it exits on its own
/// (whoever owns its [`PtyOutput`] reads to the end and reaps it); call
/// [`kill`] to terminate it. Nor does it write the end of input into the
/// terminal: the writer is the output's too, and goes with whichever goes
/// last.
///
/// All methods take `&self` and each control surface guards only its own
/// state: a `write_all` blocked on a full PTY input buffer (a child that
/// stopped draining stdin) must never delay [`kill`] or [`resize`] — one lock
/// across all three turned a hung agent into an uncloseable pane.
///
/// [`kill`]: PtySession::kill
/// [`resize`]: PtySession::resize
pub struct PtySession {
    stop: StopSignal,
    /// Resize path — independent of the writer.
    master: Mutex<Box<dyn MasterPty + Send>>,
    /// Write path — the only lock a blocking `write_all` holds. Shared
    /// with the session's [`PtyOutput`] (see [`Writer`]).
    writer: Writer,
    /// Kill fallback (non-Unix / no pid); the Unix path needs no lock at all.
    killer: Mutex<Box<dyn ChildKiller + Send + Sync>>,
    /// Child pid — the group id every signal below is aimed at (Unix).
    pid: Option<u32>,
    /// The same child remains available if its reader goes away.
    reaper: Arc<Reaper>,
}

impl PtySession {
    /// Spawn `spec` in a fresh PTY. Returns the session handle and the
    /// session's output, for one thread to read to the end and then reap the
    /// child ([`PtyOutput`]).
    pub fn spawn(spec: PtySpec) -> io::Result<(Self, PtyOutput)> {
        Self::spawn_without(spec, &[], StopSignal::Terminate)
    }

    /// Exclude inherited namespaces and defaults before applying explicit
    /// variables for this launch. A host may itself run in a pane.
    pub fn spawn_without(
        spec: PtySpec,
        excluded_prefixes: &[&str],
        stop: StopSignal,
    ) -> io::Result<(Self, PtyOutput)> {
        let pty = native_pty_system();
        let pair = pty
            .openpty(pty_size(spec.size.cols, spec.size.rows))
            .map_err(to_io)?;

        // Rebuild PATH so a GUI-launched (stripped-PATH) instance finds the
        // user's CLIs, and resolve the program against it (CommandBuilder won't
        // search our augmented PATH for a bare name on its own).
        let path_env = keepdeck_env::augmented_path();
        let mut cmd = CommandBuilder::new(keepdeck_env::resolve_program(&spec.command, path_env));
        cmd.args(&spec.args);
        cmd.env("PATH", path_env);
        cmd.env("TERM", "xterm-256color");
        // A UTF-8 locale when the inherited environment selects none (GUI
        // launch), or locale-sensitive tools in the pane — pbcopy above all —
        // treat text as MacRoman and garble every non-ASCII copy.
        if let Some(lang) = keepdeck_env::utf8_lang() {
            cmd.env("LANG", lang);
        }
        for (key, value) in &spec.env_defaults {
            if std::env::var_os(key).is_none() {
                cmd.env(key, value);
            }
        }
        if !excluded_prefixes.is_empty() {
            let removed: Vec<_> = cmd
                .iter_full_env_as_str()
                .filter(|(key, _)| {
                    excluded_prefixes
                        .iter()
                        .any(|prefix| key.starts_with(prefix))
                })
                .map(|(key, _)| key.to_owned())
                .collect();
            for key in removed {
                cmd.env_remove(key);
            }
        }

        for (key, value) in &spec.env {
            cmd.env(key, value);
        }

        // Acquire both handles before spawn. A failure to duplicate one
        // can then be reported without leaving a child to account for.
        let reader = pair.master.try_clone_reader().map_err(to_io)?;
        let writer = pair.master.take_writer().map_err(to_io)?;
        // portable-pty 0.9 substitutes HOME if its own is_dir check fails.
        // Check an explicit cwd as late as we can. A change between these
        // two checks is still a race inside spawn_command.
        cmd.cwd(match spec.cwd {
            Some(dir) => {
                if !dir.metadata()?.is_dir() {
                    return Err(io::ErrorKind::NotADirectory.into());
                }
                dir
            }
            None => std::env::current_dir()?,
        });
        let child = pair.slave.spawn_command(cmd).map_err(to_io)?;
        drop(pair.slave);
        let killer = child.clone_killer();
        let pid = child.process_id();
        let reaper = Arc::new(Reaper {
            child: Mutex::new(child),
            status: WaitStatus::default(),
        });
        let writer: Writer = Arc::new(Mutex::new(writer));
        Ok((
            Self {
                stop,
                master: Mutex::new(pair.master),
                writer: Arc::clone(&writer),
                killer: Mutex::new(killer),
                pid,
                reaper: reaper.clone(),
            },
            PtyOutput {
                stop,
                reader,
                reaper,
                _writer: writer,
            },
        ))
    }

    /// Write input bytes to the PTY (keystrokes, pasted text). May block until
    /// the child drains its stdin; only the writer lock is held meanwhile.
    pub fn write(&self, bytes: &[u8]) -> io::Result<()> {
        let mut writer = self.writer.lock().expect("pty writer poisoned");
        writer.write_all(bytes)?;
        writer.flush()
    }

    /// Resize the PTY to `cols` x `rows` character cells.
    pub fn resize(&self, cols: u16, rows: u16) -> io::Result<()> {
        self.master
            .lock()
            .expect("pty master poisoned")
            .resize(pty_size(cols, rows))
            .map_err(to_io)
    }

    /// Only a successful wait on this child proves its exit.
    pub fn has_exited(&self) -> bool {
        self.reaper.status.exit.get().is_some()
    }

    /// Once the reader has gone, recover its result or wait again on
    /// the very same child. Never look up a replacement by pid.
    pub fn wait_after_reader(&self) -> io::Result<ExitInfo> {
        self.reaper.wait()
    }

    /// A pid whose child was reaped or lost can be reused by the OS.
    pub fn retired(&self) -> bool {
        self.reaper.status.retired.load(Ordering::Acquire)
    }

    /// The child's pid — the leader of the terminal's session and of the
    /// process group every signal below is aimed at — when there is one.
    pub fn pid(&self) -> Option<u32> {
        self.pid
    }

    /// Ask the child's whole tree to stop, and return without waiting.
    ///
    /// SIGTERM by default. Interactive shells can instead receive SIGHUP
    /// so they forward it to jobs in separate process groups.
    /// The Unix path takes no lock, so this always lands even while a write is
    /// blocked on a hung child.
    ///
    /// The signal goes to the child's process GROUP: the PTY spawn made the
    /// child a session leader (its pid doubles as the pgid), and a non-
    /// interactive `sh -c` runs without job control, so a run command's whole
    /// tree — `&`-backgrounded children included — shares that group. Killing
    /// only the leader let those children outlive the pane. A process that
    /// double-forks out of the session (a self-daemonizer) is beyond any
    /// group signal; that one is out of scope by design.
    pub fn signal_stop(&self) -> io::Result<()> {
        #[cfg(unix)]
        if let Some(pid) = self.pid {
            if self.retired() {
                return Ok(());
            }
            self.stop.send(pid as i32);
            return Ok(());
        }
        // No pid, or non-Unix: fall back to the killer's signal.
        self.killer.lock().expect("pty killer poisoned").kill()
    }

    /// End the child's whole tree outright. Nothing survives SIGKILL and
    /// nothing gets to clean up, so this is the last resort after
    /// [`signal_stop`] and a grace have gone by.
    pub fn force_stop(&self) {
        #[cfg(unix)]
        if let Some(pid) = self.pid {
            if self.retired() {
                return;
            }
            signal_tree(pid as i32, libc::SIGKILL);
        }
    }

    /// Terminate the child: [`signal_stop`] now, [`force_stop`] after
    /// `grace` if it is still alive — so a well-behaved agent can clean up,
    /// but a trap that swallows the signal can't survive a close.
    ///
    /// Returns immediately; the escalation runs on its own thread, because the
    /// caller is a pane closing and must not sit through the grace period.
    /// A caller taking down MANY sessions at once wants the primitives instead
    /// — one shared wait rather than one per session.
    ///
    /// [`signal_stop`]: Self::signal_stop
    /// [`force_stop`]: Self::force_stop
    pub fn kill(&self, grace: Duration) -> io::Result<()> {
        self.signal_stop()?;
        #[cfg(unix)]
        if let Some(pid) = self.pid {
            force_stop_after_grace(pid as i32, self.reaper.status.retired.clone(), grace);
        }
        Ok(())
    }
}

/// A session's output: the master's reading end, and the child.
///
/// One thread owns it, reads it to the end and only then reaps the child
/// ([`wait`]) — owning the child here rather than in a separate waiter is
/// what guarantees every output byte is read before the exit is known.
///
/// It must be read. A PTY master that stops being read fills its kernel
/// buffer within about a kilobyte, and the child then blocks mid-write —
/// alive, silent, and indistinguishable from a hang. A reader that will read
/// no more lets the session go through [`abandon`].
///
/// [`wait`]: PtyOutput::wait
/// [`abandon`]: PtyOutput::abandon
pub struct PtyOutput {
    stop: StopSignal,
    reader: Box<dyn Read + Send>,
    reaper: Arc<Reaper>,
    /// Kept, never written: the session's writer lives as long as its
    /// output is read (see [`Writer`]).
    _writer: Writer,
}

/// A session's writer, shared by its [`PtySession`] and its [`PtyOutput`].
/// Dropped, the writer of a Unix terminal writes the end of input into it —
/// a newline and EOF — and a terminal still open on its other side echoes
/// them back as output (`\r\n^D\b\b`). A session handle dropped while its
/// child still runs, at the app's exit, put that echo in the pane's output;
/// held by the output too, the writer goes once the output is read to its
/// end, when nothing is left to echo it.
type Writer = Arc<Mutex<Box<dyn Write + Send>>>;

impl PtyOutput {
    /// Read the next output into `buf`, waiting for some. `Ok(0)` once the
    /// child, and everything that inherited its terminal, has closed it.
    pub fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.reader.read(buf)
    }

    /// Reap the child — called once its output has been read to the end —
    /// and say how it ended.
    pub fn wait(self) -> io::Result<ExitInfo> {
        self.reaper.wait()
    }

    /// Let the session go unread: stop the child's whole tree — TERM now,
    /// KILL once `grace` has gone by — drain the terminal to its end and reap
    /// the child. The bytes go nowhere, on purpose.
    ///
    /// The whole tree, because signalling the leader alone leaves a run
    /// command's backgrounded children behind (`tests/kill_tree.rs`), and one
    /// of those still holding the terminal open is what would keep the drain
    /// going. And the drain, because a child blocked writing into a full
    /// buffer does not act on any signal until that write can complete: a
    /// reader that just stopped would leave the very orphan it meant to
    /// avoid.
    pub fn abandon(mut self, grace: Duration) -> io::Result<ExitInfo> {
        {
            let mut child = self.reaper.child.lock().expect("pty child");
            stop_disowned(child.as_mut(), &self.reaper.status.retired, grace, self.stop);
        }
        let mut buf = [0u8; 4096];
        while matches!(self.reader.read(&mut buf), Ok(n) if n > 0) {}
        self.wait()
    }
}

/// Only the reader waits during normal operation. If it disappears, the
/// session still owns this handle. Signalling never takes the wait lock.
struct Reaper {
    child: Mutex<Box<dyn Child + Send + Sync>>,
    status: WaitStatus,
}

impl Reaper {
    fn wait(&self) -> io::Result<ExitInfo> {
        let mut child = self.child.lock().expect("pty child");
        self.status.wait(|| child.wait())
    }
}

#[derive(Default)]
struct WaitStatus {
    exit: OnceLock<ExitInfo>,
    // A pid may also be unsafe to signal when the OS no longer recognises
    // this child. That alone does not give us an exit status.
    retired: Arc<AtomicBool>,
}

impl WaitStatus {
    fn wait(&self, mut wait: impl FnMut() -> io::Result<portable_pty::ExitStatus>) -> io::Result<ExitInfo> {
        if let Some(info) = self.exit.get() {
            return Ok(*info);
        }
        #[cfg(unix)]
        if self.retired.load(Ordering::Acquire) {
            return Err(io::Error::from_raw_os_error(libc::ECHILD));
        }
        loop {
            match wait() {
                Ok(status) => {
                    self.retired.store(true, Ordering::Release);
                    let info = ExitInfo { success: status.success(), code: Some(status.exit_code()) };
                    return Ok(*self.exit.get_or_init(|| info));
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => {
                    #[cfg(unix)]
                    if error.raw_os_error() == Some(libc::ECHILD) {
                        self.retired.store(true, Ordering::Release);
                    }
                    return Err(error);
                }
            }
        }
    }
}

/// Stop a child nobody is listening to any more, tree and all.
///
/// The same escalation a closing pane gets, and for the reason that pane's
/// path already documents: `child.kill()` reaches one process with one
/// catchable signal, which is how a run command's backgrounded children used
/// to outlive their pane. Here the stakes are the terminal itself — anything
/// left holding it open keeps the drain that follows running.
fn stop_disowned(
    child: &mut (dyn Child + Send + Sync),
    retired: &Arc<AtomicBool>,
    grace: Duration,
    stop: StopSignal,
) {
    #[cfg(unix)]
    if let Some(pid) = child.process_id() {
        stop.send(pid as i32);
        force_stop_after_grace(pid as i32, retired.clone(), grace);
        return;
    }
    let _ = child.kill();
}

/// End the tree led by `pid` outright once `grace` has gone by, unless it
/// left on its own first. On its own thread: both callers — a pane closing a
/// session, and a reader letting one go — must return without sitting
/// through the grace period.
#[cfg(unix)]
fn force_stop_after_grace(pid: i32, retired: Arc<AtomicBool>, grace: Duration) {
    thread::spawn(move || {
        thread::sleep(grace);
        if !retired.load(Ordering::Acquire) {
            signal_tree(pid, libc::SIGKILL);
        }
    });
}

/// Send `sig` to the process group led by `pid`, falling back to the lone
/// process when the group signal is refused (ESRCH: the group dissolved
/// between the liveness check and this call).
#[cfg(unix)]
fn signal_tree(pid: i32, sig: libc::c_int) {
    // SAFETY: kill(2) on a group/process we spawned; ESRCH is harmless.
    unsafe {
        if libc::kill(-pid, sig) != 0 {
            libc::kill(pid, sig);
        }
    }
}

/// The session `pid` belongs to, or None when there is no such process.
#[cfg(unix)]
pub fn session_of(pid: u32) -> Option<u32> {
    let pid = libc::pid_t::try_from(pid).ok().filter(|pid| *pid > 0)?;
    // SAFETY: getsid(2) only reads; an unknown pid is ESRCH, answered as None.
    let sid = unsafe { libc::getsid(pid) };
    u32::try_from(sid).ok()
}

/// The process that started `pid`, or None when it cannot be told.
#[cfg(target_os = "macos")]
pub fn parent_of(pid: u32) -> Option<u32> {
    let pid = libc::c_int::try_from(pid).ok().filter(|pid| *pid > 0)?;
    // SAFETY: zeroed is a valid proc_bsdinfo, and proc_pidinfo writes at most
    // the size it is given; a short or failed read is answered as None.
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    let read = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDTBSDINFO,
            0,
            (&mut info as *mut libc::proc_bsdinfo).cast(),
            size,
        )
    };
    (read == size && info.pbi_ppid > 0).then_some(info.pbi_ppid)
}

/// The process that started `pid`, or None when it cannot be told. The
/// fourth field of `/proc/<pid>/stat`, read after the command name's closing
/// parenthesis — the name itself may hold spaces and parentheses.
#[cfg(all(unix, not(target_os = "macos")))]
pub fn parent_of(pid: u32) -> Option<u32> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let after_name = &stat[stat.rfind(')')? + 1..];
    after_name.split_whitespace().nth(1)?.parse().ok().filter(|ppid| *ppid > 0)
}

/// Build a `PtySize` of `cols` x `rows` cells (pixel dimensions unused).
fn pty_size(cols: u16, rows: u16) -> PtySize {
    PtySize {
        rows,
        cols,
        pixel_width: 0,
        pixel_height: 0,
    }
}

/// Map `portable-pty`'s error type into `io::Error` so the crate's surface is
/// std-only.
fn to_io<E: std::fmt::Display>(err: E) -> io::Error {
    io::Error::other(err.to_string())
}

#[cfg(unix)]
mod peer;
#[cfg(unix)]
pub use peer::peer_pid;

#[cfg(test)]
mod tests {
    use super::*;
    use portable_pty::ExitStatus;

    #[test]
    fn only_a_status_proves_exit_and_a_later_wait_recovers_it() {
        let status = WaitStatus::default();
        let mut calls = 0;
        let error = status.wait(|| {
            calls += 1;
            if calls == 1 {
                Err(io::ErrorKind::Interrupted.into())
            } else {
                Err(io::Error::other("wait failed"))
            }
        });
        assert!(error.is_err());
        assert_eq!(calls, 2);
        assert!(status.exit.get().is_none());
        let late = status.wait(|| Ok(ExitStatus::with_exit_code(7))).unwrap();
        assert_eq!(late, ExitInfo { success: false, code: Some(7) });
        assert_eq!(status.wait(|| panic!("already reaped")).unwrap(), late);
        assert!(status.retired.load(Ordering::Acquire));
    }

    #[cfg(unix)]
    #[test]
    fn losing_the_child_disables_signals_without_claiming_an_exit() {
        let status = WaitStatus::default();
        assert!(status.wait(|| Err(io::Error::from_raw_os_error(libc::ECHILD))).is_err());
        assert!(status.retired.load(Ordering::Acquire));
        assert!(status.exit.get().is_none());
        assert!(status.wait(|| panic!("the pid can be reused")).is_err());
    }
}
