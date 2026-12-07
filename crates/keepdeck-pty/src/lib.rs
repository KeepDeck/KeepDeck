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

pub mod sessions;

use sessions::Standing;

use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use portable_pty::{
    native_pty_system, Child, ChildKiller, CommandBuilder, MasterPty, PtySize,
};

/// How long a child gets between being asked to stop and being made to.
///
/// It has to cover the CLI's own shutdown, not just the shell's: an agent
/// flushes its transcript and releases the lock it holds on its session file
/// on the way out, and one killed before it can is exactly the state that
/// refuses to resume afterwards.
pub const STOP_GRACE: Duration = Duration::from_secs(3);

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
    /// The exit code, when one is available (absent if the wait itself failed).
    pub code: Option<u32>,
}

/// A live PTY-backed session.
///
/// Dropping the handle leaves the child running until it exits on its own
/// (whoever owns its [`PtyOutput`] reads to the end and reaps it); call
/// [`kill`] to terminate it.
///
/// All methods take `&self` and each control surface guards only its own
/// state: a `write_all` blocked on a full PTY input buffer (a child that
/// stopped draining stdin) must never delay [`kill`] or [`resize`] — one lock
/// across all three turned a hung agent into an uncloseable pane.
///
/// [`kill`]: PtySession::kill
/// [`resize`]: PtySession::resize
pub struct PtySession {
    /// Resize path — independent of the writer.
    master: Mutex<Box<dyn MasterPty + Send>>,
    /// Write path — the only lock a blocking `write_all` holds.
    writer: Mutex<Box<dyn Write + Send>>,
    /// Kill fallback (non-Unix / no pid); the Unix path needs no lock at all.
    killer: Mutex<Box<dyn ChildKiller + Send + Sync>>,
    /// Child pid — the group id every signal below is aimed at (Unix).
    pid: Option<u32>,
    /// Set by the reaper once the child is waited on, so `kill`'s escalation
    /// timer never signals an already-reaped (possibly recycled) pid.
    exited: Arc<AtomicBool>,
}

impl PtySession {
    /// Spawn `spec` in a fresh PTY. Returns the session handle and the
    /// session's output, for one thread to read to the end and then reap the
    /// child ([`PtyOutput`]).
    pub fn spawn(spec: PtySpec) -> io::Result<(Self, PtyOutput)> {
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
        cmd.cwd(match spec.cwd {
            Some(dir) => dir,
            None => std::env::current_dir()?,
        });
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
        for (key, value) in &spec.env {
            cmd.env(key, value);
        }

        let mut child = pair.slave.spawn_command(cmd).map_err(to_io)?;
        // Drop the slave so the master reports EOF once the child closes its end.
        drop(pair.slave);

        let killer = child.clone_killer();
        let pid = child.process_id();
        // A failure after the child has spawned must not leak it — dropping the
        // handle leaves it running per this crate's contract, so kill + reap on
        // each error path.
        let reader = match pair.master.try_clone_reader() {
            Ok(reader) => reader,
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(to_io(e));
            }
        };
        let writer = match pair.master.take_writer() {
            Ok(writer) => writer,
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(to_io(e));
            }
        };

        let exited = Arc::new(AtomicBool::new(false));
        Ok((
            Self {
                master: Mutex::new(pair.master),
                writer: Mutex::new(writer),
                killer: Mutex::new(killer),
                pid,
                exited: exited.clone(),
            },
            PtyOutput {
                reader,
                child,
                exited,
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

    /// Whether the child has been reaped.
    ///
    /// Its [`PtyOutput`] sets it as it reaps, so this is also the only safe
    /// guard on signalling: once a group empties, the kernel may recycle its
    /// id, and a late signal would land on a stranger.
    pub fn has_exited(&self) -> bool {
        self.exited.load(Ordering::Relaxed)
    }

    /// How process `pid` stands to this terminal, or None when it does not
    /// belong to it. Where it fits more than one standing, the strictest is
    /// the answer.
    ///
    /// The spawn made the child a session leader, and everything it starts
    /// stays in that session unless it leaves on purpose — a tool call, a
    /// nested CLI all run in it: [`Standing::InTerminal`]. Some agents start
    /// their own helpers detached all the same (kimi spawns every MCP server
    /// with `setsid`, opencode 2.x runs its agent in a `serve` it starts
    /// detached), and those are still the agent's: their PARENT runs here,
    /// [`Standing::ChildOfTerminal`]. Each leads a session of its own as
    /// well, which is why the strictest standing wins: read one step further
    /// out, the MCP door would refuse them. The agents start their hooks
    /// detached too, behind a shell that leads the new session (claude,
    /// codex and kimi alike): such a hook's session was started from here,
    /// [`Standing::SessionFromTerminal`].
    ///
    /// Nothing chains further. A process admitted through its parent is not
    /// one whose children count, or a daemon started from here would bring
    /// in every worker under it (task-376, verified live). The daemon some
    /// agent started from here inherited this terminal's environment, secrets
    /// included, then left the session; its workers are its children, so
    /// neither they nor anything they start — their hooks' sessions included
    /// — has a parent in this terminal (claude 2.1.303, verified live). None
    /// too once the child has been reaped, because its id may already belong
    /// to a stranger, and for a session whose leader is gone: a pid the
    /// kernel no longer names is told by no parent.
    ///
    /// Non-Unix has no sessions to ask about, and answers in the terminal.
    pub fn standing(&self, pid: u32) -> Option<Standing> {
        #[cfg(unix)]
        {
            let leader = self.pid?;
            if self.has_exited() {
                return None;
            }
            let inside = |pid| session_of(pid) == Some(leader);
            if inside(pid) {
                Some(Standing::InTerminal)
            } else if parent_of(pid).is_some_and(inside) {
                Some(Standing::ChildOfTerminal)
            } else if session_of(pid).and_then(parent_of).is_some_and(inside) {
                Some(Standing::SessionFromTerminal)
            } else {
                None
            }
        }
        #[cfg(not(unix))]
        {
            let _ = pid;
            Some(Standing::InTerminal)
        }
    }

    /// Ask the child's whole tree to stop, and return without waiting.
    ///
    /// SIGTERM rather than the bare `ChildKiller::kill`, which only sends a
    /// catchable SIGHUP — and a CLI that holds its own children survives one.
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
            if self.has_exited() {
                return Ok(());
            }
            signal_tree(pid as i32, libc::SIGTERM);
            return Ok(());
        }
        // No pid, or non-Unix: fall back to the killer's signal.
        self.killer.lock().expect("pty killer poisoned").kill()
    }

    /// End the child's whole tree outright. Nothing survives SIGKILL and
    /// nothing gets to clean up, so this is the last resort after
    /// [`signal_stop`] and [`STOP_GRACE`] have gone by.
    pub fn force_stop(&self) {
        #[cfg(unix)]
        if let Some(pid) = self.pid {
            if self.has_exited() {
                return;
            }
            signal_tree(pid as i32, libc::SIGKILL);
        }
    }

    /// Terminate the child: [`signal_stop`] now, [`force_stop`] after
    /// [`STOP_GRACE`] if it is still alive — so a well-behaved agent can clean
    /// up, but a trap that swallows the signal can't survive a close.
    ///
    /// Returns immediately; the escalation runs on its own thread, because the
    /// caller is a pane closing and must not sit through the grace period.
    /// A caller taking down MANY sessions at once wants the primitives instead
    /// — one shared wait rather than one per session.
    ///
    /// [`signal_stop`]: Self::signal_stop
    /// [`force_stop`]: Self::force_stop
    pub fn kill(&self) -> io::Result<()> {
        self.signal_stop()?;
        #[cfg(unix)]
        if let Some(pid) = self.pid {
            force_stop_after_grace(pid as i32, self.exited.clone(), STOP_GRACE);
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
    reader: Box<dyn Read + Send>,
    child: Box<dyn Child + Send + Sync>,
    /// Shared with the [`PtySession`]: set once the child is reaped.
    exited: Arc<AtomicBool>,
}

impl PtyOutput {
    /// Read the next output into `buf`, waiting for some. `Ok(0)` once the
    /// child, and everything that inherited its terminal, has closed it.
    pub fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.reader.read(buf)
    }

    /// Reap the child — called once its output has been read to the end —
    /// and say how it ended.
    pub fn wait(mut self) -> ExitInfo {
        let info = match self.child.wait() {
            Ok(status) => ExitInfo {
                success: status.success(),
                code: Some(status.exit_code()),
            },
            Err(_) => ExitInfo {
                success: false,
                code: None,
            },
        };
        self.exited.store(true, Ordering::Relaxed);
        info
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
    pub fn abandon(mut self, grace: Duration) {
        stop_disowned(self.child.as_mut(), &self.exited, grace);
        let mut buf = [0u8; 4096];
        while matches!(self.reader.read(&mut buf), Ok(n) if n > 0) {}
        let _ = self.child.wait();
        self.exited.store(true, Ordering::Relaxed);
    }
}

/// Stop a child nobody is listening to any more, tree and all.
///
/// The same escalation a closing pane gets, and for the reason that pane's
/// path already documents: `child.kill()` reaches one process with one
/// catchable signal, which is how a run command's backgrounded children used
/// to outlive their pane. Here the stakes are the terminal itself — anything
/// left holding it open keeps the drain that follows running.
fn stop_disowned(child: &mut (dyn Child + Send + Sync), exited: &Arc<AtomicBool>, grace: Duration) {
    #[cfg(unix)]
    if let Some(pid) = child.process_id() {
        signal_tree(pid as i32, libc::SIGTERM);
        force_stop_after_grace(pid as i32, exited.clone(), grace);
        return;
    }
    let _ = child.kill();
}

/// End the tree led by `pid` outright once `grace` has gone by, unless it
/// left on its own first. On its own thread: both callers — a pane closing a
/// session, and a reader letting one go — must return without sitting
/// through the grace period.
#[cfg(unix)]
fn force_stop_after_grace(pid: i32, exited: Arc<AtomicBool>, grace: Duration) {
    thread::spawn(move || {
        thread::sleep(grace);
        if !exited.load(Ordering::Relaxed) {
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
fn session_of(pid: u32) -> Option<u32> {
    let pid = libc::pid_t::try_from(pid).ok().filter(|pid| *pid > 0)?;
    // SAFETY: getsid(2) only reads; an unknown pid is ESRCH, answered as None.
    let sid = unsafe { libc::getsid(pid) };
    u32::try_from(sid).ok()
}

/// The process that started `pid`, or None when it cannot be told.
#[cfg(target_os = "macos")]
fn parent_of(pid: u32) -> Option<u32> {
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
fn parent_of(pid: u32) -> Option<u32> {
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
