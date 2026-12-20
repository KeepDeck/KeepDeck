//! What a session's doors take from the page and give it back: the spawn
//! request, the events of a live session, the end of an exact-session stop —
//! and the two readings of the request that are rules: which program it runs,
//! and which of its secrets a session holds.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::mode::SessionMode;
use super::sessions::{PaneSecrets, Secret};

/// The host allows a single active recipe per plugin across all workspaces.
/// Each terminal keeps its own directory, credentials and team.
#[derive(Clone, Debug, Deserialize, Serialize, Eq, Hash, PartialEq, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "pty/")]
pub struct SharedService {
    pub plugin: String,
    pub key: String,
    pub command: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    /// Profile variable names. Only the host resolves their values.
    #[ts(optional)]
    pub inherit_env: Option<Vec<String>>,
    pub ready: Readiness,
    pub client_flag: String,
    /// Per-pane adapter input, consumed before acquiring a PTY.
    #[ts(optional)]
    pub client_config: Option<String>,
    #[ts(optional)]
    pub client_arg_index: Option<usize>,
    #[ts(optional)]
    pub channel_env: Option<String>,
    // A short-lived operation identifier, never part of server identity.
    #[ts(optional)]
    pub handoff: Option<String>,
    /// Where the client connects instead of the server: a built-in native
    /// adapter's own endpoint in front of it. Never read from the page.
    #[serde(skip)]
    #[ts(skip)]
    pub client_endpoint: Option<String>,
}

/// A loopback URL announced on stdout, or an endpoint in a private directory.
#[derive(Clone, Debug, Deserialize, Serialize, Eq, Hash, PartialEq, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "pty/")]
pub enum Readiness {
    JsonLine {
        field: String,
        #[serde(rename = "passwordEnv")]
        password_env: String,
        #[ts(optional, inline)]
        probe: Option<LoopbackProbe>,
    },
    UnixSocket {
        prefix: String,
        #[ts(optional, inline)]
        probe: Option<WebSocketProbe>,
    },
}

#[derive(Clone, Debug, Deserialize, Serialize, Eq, Hash, PartialEq, TS)]
#[serde(rename_all = "camelCase")]
pub enum LoopbackProbe {
    Tcp,
}

#[derive(Clone, Debug, Deserialize, Serialize, Eq, Hash, PartialEq, TS)]
#[serde(tag = "kind", rename = "webSocket", rename_all = "camelCase")]
pub struct WebSocketProbe {
    pub method: String,
    pub params: String,
    pub result_field: String,
    pub then: String,
}

/// The spawn request on the wire. `command` defaults to the user's shell.
/// camelCase like every multi-word wire DTO: Tauri's own case conversion
/// covers command PARAMETER names only — struct FIELDS are raw serde, and a
/// missing rename here once made `envDefaults` silently deserialize to an
/// empty default (opencode skills died without a single error).
#[derive(Debug, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "pty/")]
pub struct SpawnSpec {
    #[ts(optional)]
    pub service: Option<SharedService>,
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
    /// counts, from this terminal, speaks for its pane (the sessions
    /// machine's `judge_caller`). None for a session that is no pane's.
    #[serde(default)]
    pub secrets: SpawnSecrets,
    /// Where its output goes, for its life. A request without one is Bytes,
    /// as every session was before the mode.
    #[serde(default)]
    pub mode: SessionMode,
}

/// A pane's two secrets on the wire, one per door: the MCP server's and the
/// bridge's.
#[derive(Debug, Default, Deserialize, TS)]
#[ts(export, export_to = "pty/")]
pub struct SpawnSecrets {
    #[ts(optional)]
    pub mcp: Option<String>,
    #[ts(optional)]
    pub bridge: Option<String>,
}

impl SpawnSecrets {
    fn present(secret: &str) -> bool {
        !secret.is_empty()
    }

    /// A native client binds both authenticated doors to one pane. A
    /// short-lived service handoff carries no such authority.
    pub fn admits_client(&self, handoff: Option<&str>) -> bool {
        handoff.is_none()
            && self.mcp.as_deref().is_some_and(Self::present)
            && self.bridge.as_deref().is_some_and(Self::present)
    }

    /// The secrets a session started with them holds: an empty one is none,
    /// so no door counts it and a caller naming the empty string speaks for
    /// nobody. Decided here alone — the page hands its plan's secrets over
    /// as it holds them.
    pub fn held(self) -> PaneSecrets {
        let given =
            |secret: Option<String>| secret.filter(|s| Self::present(s)).map(Secret::new);
        PaneSecrets {
            mcp: given(self.mcp),
            bridge: given(self.bridge),
        }
    }
}

/// What a session tells the page over its channel: a Bytes session its
/// output and then its exit, a Pane session — whose output goes to its
/// screen — only its exit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
#[ts(export, export_to = "pty/")]
pub enum SessionEvent {
    /// Output bytes from the PTY, base64 — at most one message's worth of
    /// them per message. As a JSON array of numbers every terminal byte cost
    /// the page 13–18 bytes of garbage; as base64, 3–5.
    Output { data: String },
    /// The session's child process exited.
    Exit { success: bool, code: Option<u32> },
}

/// How an exact-session stop ended, for the door that asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "pty/")]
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
