// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    keepdeck_lib::run_service_client_if_requested();
    // `keepdeck --mcp-shim` is the stdio adapter MCP clients spawn — a pure
    // byte pump that must never boot Tauri, log, or touch the home beyond
    // the socket. Decided before anything else runs.
    if let Some(mode) = keepdeck_lib::mcp_shim_mode(std::env::args()) {
        std::process::exit(keepdeck_lib::run_mcp_shim(mode));
    }
    // `keepdeck --restore-usage <backup>` works on the usage history with the
    // app closed. It ends the process, and so does any option there is not.
    keepdeck_lib::run_usage_restore_if_requested();
    keepdeck_lib::run()
}
