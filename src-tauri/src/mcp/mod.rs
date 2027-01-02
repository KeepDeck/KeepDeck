//! The TRANSPORT's front door: its five Tauri commands, and the ONLY place
//! its parts are wired together — the socket lifecycle ([`server`]), the
//! webview bridge ([`bridge`]) and the shim's flag ([`shim`]). The parts never
//! import each other's IMPLEMENTATIONS — the bridge depends only on the
//! server's `LineHandler` port type — so each stays testable alone, and a
//! future second transport (or a per-connection identity handler) edits this
//! file, not them.
//!
//! [`library`] is a sibling feature, not part of that wiring: it keeps the
//! user's server definitions on disk and owns its own commands.

pub(crate) mod bridge;
pub(crate) mod connections;
pub(crate) mod git;
pub mod library;
pub(crate) mod server;
pub(crate) mod shim;

use std::path::PathBuf;

use tauri::{Manager, State};

use bridge::McpBridge;
use server::McpServer;
use shim::SHIM_FLAG;

/// A missing home means no persistence environment at all — the transport
/// refuses to run rather than invent a location.
fn socket_path() -> Result<PathBuf, String> {
    crate::paths::mcp_socket()
        .ok_or_else(|| "no home directory to hold the MCP socket".to_string())
}

/// Builds before the socket moved into `mcp/` left a `<home>/mcp.sock`
/// behind. Best-effort tidy, and only when nothing answers on it — an
/// older build still serving its own socket is left alone.
fn sweep_legacy_socket() {
    let Some(legacy) = crate::paths::keepdeck_home().map(|home| home.join("mcp.sock")) else {
        return;
    };
    if std::fs::symlink_metadata(&legacy).is_ok()
        && std::os::unix::net::UnixStream::connect(&legacy).is_err()
    {
        let _ = std::fs::remove_file(&legacy);
    }
}

#[tauri::command(async)]
pub fn mcp_enable<R: tauri::Runtime>(app: tauri::AppHandle<R>, server: State<McpServer>) -> Result<String, String> {
    sweep_legacy_socket();
    let path = socket_path()?;
    let served = server.enable(&path, bridge::webview_handler(app))?;
    log::info!("mcp: socket up at {}", served.display());
    Ok(served.display().to_string())
}

#[tauri::command(async)]
pub fn mcp_disable(server: State<McpServer>) {
    server.disable();
    log::info!("mcp: socket down");
}

#[tauri::command]
pub(crate) fn mcp_admit<R: tauri::Runtime>(
    webview: tauri::Webview<R>,
    bridge: State<McpBridge>,
    id: u64,
    challenge: String,
    name: Option<String>,
    epoch: Option<String>,
) {
    if webview.label() == crate::window_frame::MAIN {
        bridge.native.decide(id, &challenge, name, epoch);
    }
}

#[tauri::command]
pub(crate) fn mcp_review_seats<R: tauri::Runtime>(
    webview: tauri::Webview<R>,
    bridge: State<McpBridge>,
    page: u64,
    sequence: u64,
    seats: Vec<crate::discussions::mcp::Seat>,
) -> Result<(), ()> {
    if webview.label() != crate::window_frame::MAIN {
        return Err(());
    }
    let owner = bridge.native.owner.clone();
    if !owner.replace(page, sequence, seats) {
        return Err(());
    }
    tauri::async_runtime::spawn_blocking(move || owner.refresh());
    Ok(())
}

#[tauri::command]
pub fn mcp_respond(bridge: State<McpBridge>, id: u64, reply: String) {
    if !bridge.resolve(id, reply) {
        log::debug!("mcp: reply {id} could not be delivered to an active, authorized request");
    }
}

/// Restart the server a library entry names, wherever terminals of this app
/// use it through KeepDeck. How many were running.
#[tauri::command]
pub async fn mcp_restart(
    bridge: State<'_, McpBridge>,
    project_id: Option<String>,
    name: String,
) -> Result<usize, String> {
    let restarted = bridge.connections.restart(&name, project_id.as_deref()).await;
    restarted.map_err(|failure| connections::message(failure).into())
}

/// The stdio invocation an MCP client spawns to reach the deck — command
/// and args SEPARATELY, because that is the shape client configs take (a
/// concatenated string breaks the moment the install path holds a space).
/// It names THIS binary and THIS socket explicitly: the shim has a
/// default-path fallback, but that resolves from the CLIENT's environment —
/// a shell that sets XDG_CONFIG_HOME (or KEEPDECK_HOME) would derive a
/// different home than the Finder-launched app and connect to nothing.
/// It is the same for every pane: which one a shim serves it reads from the
/// bridge variable it inherits ([`shim`]), so no secret stands in an argv or
/// in a config file several panes read.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpConnection {
    pub command: String,
    pub args: Vec<String>,
}

#[tauri::command]
pub fn mcp_connection_command<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
) -> Result<McpConnection, String> {
    let binary = tauri::process::current_binary(&app.env()).map_err(|e| e.to_string())?;
    Ok(McpConnection {
        command: binary.display().to_string(),
        args: vec![SHIM_FLAG.to_string(), socket_path()?.display().to_string()],
    })
}
