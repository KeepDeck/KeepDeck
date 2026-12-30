//! What a session's doors take from the page and give it back: the spawn
//! request, the events of a live session, the end of an exact-session stop —
//! and the readings of the request that are rules: which program it runs,
//! whether a session holds its secret, and whether its plan carries the model
//! that was asked for.

use keepdeck_lifecycle_api::ModelChoice;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::mode::SessionMode;
use super::sessions::Secret;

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

/// A plan's word that it carries a model choice.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "pty/")]
pub struct ModelDelivery {
    pub choice: ModelChoice,
    #[ts(inline)]
    pub via: Via,
}

/// What carries the choice to the agent.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, TS)]
#[serde(rename_all = "lowercase")]
pub enum Via {
    /// The arguments or the environment of the plan's own process.
    Process,
    /// The plugin's native adapter, once it runs.
    Native,
}

/// How a plan's word departs from what was asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChoiceFault {
    /// A choice was asked for, and nothing says it is carried.
    Missing,
    /// Another model or another effort is carried.
    Different,
    /// A choice is carried that nobody asked for.
    Unasked,
}

/// What a plan that carries the choice still has to show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owed {
    Nothing,
    /// An adapter only promised it: no terminal opens before it says what it
    /// really applied.
    Confirmation,
}

/// Whether the plan carries what was `wanted`, by what it `said`, and what it
/// owes. The two come from different owners, the start command and the plan,
/// and neither stands in for the other.
pub fn delivered(
    wanted: Option<&ModelChoice>,
    said: Option<&ModelDelivery>,
) -> Result<Owed, ChoiceFault> {
    confirmed(wanted, said.map(|said| &said.choice))?;
    Ok(match said.map(|said| said.via) {
        Some(Via::Native) => Owed::Confirmation,
        Some(Via::Process) | None => Owed::Nothing,
    })
}

/// Whether what was `applied` is what was `wanted`: the same model with the
/// same effort, or nothing on either side.
pub fn confirmed(
    wanted: Option<&ModelChoice>,
    applied: Option<&ModelChoice>,
) -> Result<(), ChoiceFault> {
    match (wanted, applied) {
        (None, None) => Ok(()),
        (None, Some(_)) => Err(ChoiceFault::Unasked),
        (Some(_), None) => Err(ChoiceFault::Missing),
        (Some(wanted), Some(applied)) if wanted != applied => Err(ChoiceFault::Different),
        (Some(_), Some(_)) => Ok(()),
    }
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
    /// The pane's secret, as its plan minted it: whoever names it from this
    /// terminal speaks for its pane (the sessions machine's `judge_caller`).
    /// None for a session that is no pane's.
    #[serde(default)]
    #[ts(optional)]
    pub secret: Option<String>,
    /// Where its output goes, for its life. A request without one is Bytes,
    /// as every session was before the mode.
    #[serde(default)]
    pub mode: SessionMode,
    /// The model the start command asked for.
    #[serde(default)]
    #[ts(optional)]
    pub model_choice: Option<ModelChoice>,
    /// What the plan says it carries of it.
    #[serde(default)]
    #[ts(optional)]
    pub model_delivery: Option<ModelDelivery>,
}

impl SpawnSpec {
    /// The secret a session started with this spec holds: an empty one is
    /// none, so a caller naming the empty string speaks for nobody. Decided
    /// here alone — the page hands its plan's secret over as it holds it.
    pub fn held_secret(&self) -> Option<Secret> {
        self.secret
            .as_deref()
            .filter(|secret| !secret.is_empty())
            .map(Secret::new)
    }

    /// A native client acts for one pane, so it needs that pane's secret. A
    /// short-lived service handoff carries no such authority.
    pub fn admits_client(&self) -> bool {
        let handoff = self.service.as_ref().and_then(|plan| plan.handoff.as_ref());
        handoff.is_none() && self.held_secret().is_some()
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
