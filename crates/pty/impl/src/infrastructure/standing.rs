//! Where a process stands to a session's terminal, as the kernel tells it:
//! the fact the caller rule ([`crate::domain::sessions::judge_caller`]) is
//! given about a process before it lets one speak for a pane.

use crate::domain::sessions::Standing;
use keepdeck_pty::PtySession;
#[cfg(unix)]
use keepdeck_pty::{parent_of, session_of};

/// How process `pid` stands to `session`'s terminal, or None when it does
/// not belong to it. Where it fits more than one standing, the strictest is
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
pub fn standing(session: &PtySession, pid: u32) -> Option<Standing> {
    #[cfg(unix)]
    {
        let leader = session.pid()?;
        if session.retired() {
            return None;
        }
        let inside = |pid| session_of(pid) == Some(leader);
        let found = if inside(pid) {
            Some(Standing::InTerminal)
        } else if parent_of(pid).is_some_and(inside) {
            Some(Standing::ChildOfTerminal)
        } else if session_of(pid).and_then(parent_of).is_some_and(inside) {
            Some(Standing::SessionFromTerminal)
        } else {
            None
        };
        // The wait may have retired this pid during the kernel lookups.
        found.filter(|_| !session.retired())
    }
    #[cfg(not(unix))]
    {
        let _ = pid;
        Some(Standing::InTerminal)
    }
}

#[cfg(all(test, unix))]
mod tests;
