//! The host harness's binary: the app on Tauri's test runtime, serving the
//! page's tests over its stdin and stdout (see `keepdeck_lib::harness`).

fn main() {
    keepdeck_lib::run_service_client_if_requested();
    // The test host is also the executable named by mcp_connection_command.
    if let Some(mode) = keepdeck_lib::mcp_shim_mode(std::env::args()) {
        std::process::exit(keepdeck_lib::run_mcp_shim(mode));
    }
    keepdeck_lib::harness::serve();
}
