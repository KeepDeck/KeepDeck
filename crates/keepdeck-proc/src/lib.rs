//! `keepdeck-proc` — the helper processes the app starts outside its terminal
//! sessions: git, a CLI's version probe or warm-up, a plugin's rpc server,
//! the login shell asked for its `PATH`.
//!
//! Each one leads a process group of its own, so a kill reaches whatever it
//! started too — a diff driver, a filter, a node child — which a kill of the
//! process alone left running. And each one is held in one register while it
//! runs, so the app's exit ([`stop_all`]) stops every one still running,
//! children and all: the app ends by `process::exit`, and the threads that
//! own these processes — their deadlines, their kills — die with it. A
//! helper that ended by itself and is let go takes with it what it left in
//! its group: once out of the register, nothing would stop that.
//!
//! A process that leaves its group itself (`setsid`, a daemon) is beyond the
//! group's reach; nothing here follows it.

use std::collections::BTreeMap;
use std::fmt;
use std::io;
use std::ops::{Deref, DerefMut};
use std::process::{Child, Command, ExitStatus};
use std::sync::{Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

/// How often a stop looks whether the groups it asked to stop are gone.
const STOP_POLL: Duration = Duration::from_millis(10);

/// How long what a helper left in its group is given to go once asked, as
/// the helper is let go, before it is killed.
const LET_GO_GRACE: Duration = Duration::from_millis(250);

/// The longest nap of a bounded wait between two looks at the helper.
const WAIT_NAP: Duration = Duration::from_millis(20);

/// The helpers running now, by their entry: each one's process group.
struct Register {
    groups: Mutex<Groups>,
}

struct Groups {
    /// Set by the exit: nothing starts after it.
    closed: bool,
    next: u64,
    running: BTreeMap<u64, u32>,
}

/// The app's one register.
static REGISTER: Register = Register::new();

impl Register {
    const fn new() -> Self {
        Register {
            groups: Mutex::new(Groups {
                closed: false,
                next: 0,
                running: BTreeMap::new(),
            }),
        }
    }

    /// A lock a panic poisoned still holds whole entries: none is half
    /// written.
    fn lock(&self) -> MutexGuard<'_, Groups> {
        self.groups
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn spawn(&'static self, command: &mut Command) -> io::Result<Helper> {
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        // Started under the lock, so the exit either refuses it or sees it.
        let mut groups = self.lock();
        if groups.closed {
            return Err(io::Error::other(Quitting));
        }
        let child = command.spawn()?;
        let entry = groups.next;
        groups.next += 1;
        groups.running.insert(entry, child.id());
        Ok(Helper {
            child,
            entry,
            register: self,
        })
    }

    fn stop_all(&self, grace: Duration) {
        let groups = {
            let mut groups = self.lock();
            groups.closed = true;
            groups.running.values().copied().collect()
        };
        stop_groups(groups, grace);
    }
}

/// Ask every group in `left` to stop, wait until each is gone or `grace` is
/// out, then kill what is left. TERM first: git, among others, takes its
/// lock files away on it, where a KILL leaves them behind for the next run
/// to trip on. A group already gone costs nothing.
fn stop_groups(mut left: Vec<u32>, grace: Duration) {
    left.retain(|&group| signal_group(group, Signal::Term));
    let deadline = Instant::now() + grace;
    loop {
        left.retain(|&group| group_lives(group));
        if left.is_empty() || Instant::now() >= deadline {
            break;
        }
        thread::sleep(STOP_POLL);
    }
    for &group in &left {
        signal_group(group, Signal::Kill);
    }
}

/// Start `command` as a helper: the leader of a process group of its own,
/// held in the register until it is dropped. Refused once the app's exit has
/// begun, with [`Quitting`] as the error's own.
pub fn spawn(command: &mut Command) -> io::Result<Helper> {
    REGISTER.spawn(command)
}

/// Why [`spawn`] refused: the app's exit has begun. Told apart by its type —
/// `error.get_ref()` is one — never by its words.
#[derive(Debug)]
pub struct Quitting;

impl fmt::Display for Quitting {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("refused: the app is quitting")
    }
}

impl std::error::Error for Quitting {}

/// The app is going: every helper still running is asked to stop, its group
/// with it, then killed once `grace` is out; nothing starts after this.
/// Returns once each group is gone or killed. Asked again, it does the same
/// for whatever the first asking left, if anything.
pub fn stop_all(grace: Duration) {
    REGISTER.stop_all(grace);
}

/// Whether the app's exit has begun: a helper that ends now was stopped by
/// it, not by a fault of its own.
pub fn quitting() -> bool {
    REGISTER.lock().closed
}

/// A running helper: its [`Child`], and its place in the register, given up
/// when it is dropped — wait for it before, as for any child. Dropped, it
/// stops what is left in its group, a leader not waited for among it: asked,
/// then killed after a short grace — or, once the app's exit is under way,
/// as the exit stops it.
pub struct Helper {
    child: Child,
    entry: u64,
    register: &'static Register,
}

impl Helper {
    /// Ask this group to finish so a server can remove its socket. The
    /// caller still waits and enforces a deadline with kill_tree.
    pub fn terminate_tree(&self) {
        signal_group(self.child.id(), Signal::Term);
    }

    /// Kill the helper and everything in its process group. Whether it was
    /// there to kill: `false` means it had already gone.
    pub fn kill_tree(&mut self) -> bool {
        let group_signalled = signal_group(self.child.id(), Signal::Kill);
        self.child.kill().is_ok() || group_signalled
    }

    /// Wait for the helper's exit until `deadline`. `None` when it is still
    /// running then — or when the wait itself failed, which says nothing of
    /// the helper, so it may well be running: either way it is the caller's
    /// to end. Polled, not blocked on: std has no bounded wait, and naps
    /// from a millisecond up to [`WAIT_NAP`] cost a quick exit no visible
    /// latency. The last nap ends at the deadline, and one more look is
    /// taken there.
    pub fn wait_until(&mut self, deadline: Instant) -> Option<ExitStatus> {
        let mut nap = Duration::from_millis(1);
        loop {
            match self.child.try_wait() {
                Ok(Some(status)) => return Some(status),
                Ok(None) => {}
                Err(_) => return None,
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return None;
            }
            thread::sleep(nap.min(left));
            nap = (nap * 2).min(WAIT_NAP);
        }
    }
}

impl Deref for Helper {
    type Target = Child;
    fn deref(&self) -> &Child {
        &self.child
    }
}

impl DerefMut for Helper {
    fn deref_mut(&mut self) -> &mut Child {
        &mut self.child
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        // What the helper left — a child that outlived it, its streams its
        // own — goes now: the exit would not find it once the entry goes.
        // While any process of the group is left, its id is no other's; with
        // none, the id is free but handed out again only after every other
        // (ids go in turn), so the ask finds no group and nothing waits.
        // Once the exit is under way the group is the exit's: it was in the
        // exit's sweep before it closed the register, and keeps the exit's
        // grace, which a stop here would cut short.
        let exiting = self.register.lock().closed;
        if !exiting {
            stop_groups(vec![self.child.id()], LET_GO_GRACE);
        }
        self.register.lock().running.remove(&self.entry);
    }
}

#[derive(Clone, Copy)]
enum Signal {
    Term,
    Kill,
}

#[cfg(unix)]
extern "C" {
    fn kill(pid: i32, sig: i32) -> i32;
}

/// Send `signal` to the process group `group` leads. Whether any process of
/// it was there to take it.
#[cfg(unix)]
fn signal_group(group: u32, signal: Signal) -> bool {
    const SIGTERM: i32 = 15;
    const SIGKILL: i32 = 9;
    let number = match signal {
        Signal::Term => SIGTERM,
        Signal::Kill => SIGKILL,
    };
    let Ok(group) = i32::try_from(group) else {
        return false;
    };
    // SAFETY: kill(2) on a group a helper of ours leads: no pointers, and the
    // negative pid names the whole group.
    unsafe { kill(-group, number) == 0 }
}

#[cfg(not(unix))]
fn signal_group(_group: u32, _signal: Signal) -> bool {
    false
}

/// Whether any process of the group is still there — one a helper's owner
/// has not reaped yet among them.
#[cfg(unix)]
fn group_lives(group: u32) -> bool {
    let Ok(group) = i32::try_from(group) else {
        return false;
    };
    // SAFETY: as above; signal 0 only asks whether the group exists.
    if unsafe { kill(-group, 0) } == 0 {
        return true;
    }
    // A group we may not signal still lives; only "no such process" is gone.
    const ESRCH: i32 = 3;
    io::Error::last_os_error().raw_os_error() != Some(ESRCH)
}

#[cfg(not(unix))]
fn group_lives(_group: u32) -> bool {
    false
}

#[cfg(test)]
mod tests;
