//! What a session's doors take from the page and give it back: the spawn
//! request, the events of a live session, the end of an exact-session stop —
//! and the two readings of the request that are rules: which program it runs,
//! and which of its secrets a session holds.

use serde::{Deserialize, Serialize};

use super::sessions::{PaneSecrets, Secret};

/// The spawn request on the wire. `command` defaults to the user's shell.
/// camelCase like every multi-word wire DTO: Tauri's own case conversion
/// covers command PARAMETER names only — struct FIELDS are raw serde, and a
/// missing rename here once made `envDefaults` silently deserialize to an
/// empty default (opencode skills died without a single error).
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpawnSpec {
    pub command: Option<String>,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: Vec<(String, String)>,
    #[serde(default)]
    pub env_defaults: Vec<(String, String)>,
    pub cwd: Option<String>,
    pub cols: u16,
    pub rows: u16,
    /// The pane's secrets, as its plan minted them: whoever names one a door
    /// counts, from this terminal, speaks for its pane
    /// ([`super::sessions::judge_caller`]). None for a session that is no
    /// pane's.
    #[serde(default)]
    pub secrets: SpawnSecrets,
}

/// A pane's two secrets on the wire, one per door: the MCP server's and the
/// bridge's.
#[derive(Debug, Default, Deserialize)]
pub struct SpawnSecrets {
    pub mcp: Option<String>,
    pub bridge: Option<String>,
}

impl SpawnSecrets {
    /// The secrets a session started with them holds: an empty one is none,
    /// so no door counts it and a caller naming the empty string speaks for
    /// nobody. Decided here alone — the page hands its plan's secrets over
    /// as it holds them.
    pub fn held(self) -> PaneSecrets {
        let given =
            |secret: Option<String>| secret.filter(|secret| !secret.is_empty()).map(Secret::new);
        PaneSecrets {
            mcp: given(self.mcp),
            bridge: given(self.bridge),
        }
    }
}

/// Event DTO streamed to the webview over the per-session channel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum SessionEvent {
    /// Output bytes from the PTY, base64 — at most one message's worth of
    /// them per message. As a JSON array of numbers every terminal byte cost
    /// the page 13–18 bytes of garbage; as base64, 3–5.
    Output { data: String },
    /// The session's child process exited.
    Exit { success: bool, code: Option<u32> },
}

/// How an exact-session stop ended, for the door that asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Stopped {
    Exited,
    Forced,
    Unconfirmed,
    /// No such session, or the sessions machine is gone.
    Unknown,
}

/// The program to spawn: an explicit non-blank command wins, else the
/// caller's `shell`, else `/bin/sh`.
pub fn resolve_command(command: Option<String>, shell: Option<String>) -> String {
    nonblank(command)
        .or_else(|| nonblank(shell))
        .unwrap_or_else(|| "/bin/sh".to_string())
}

fn nonblank(value: Option<String>) -> Option<String> {
    value.filter(|v| !v.trim().is_empty())
}

#[cfg(test)]
mod tests;
