//! Statically registered workers for built-in plugins. Reuse the signed
//! application executable, including in the host harness. Dispatch runs
//! before the GUI, logging, user profiles or application state are opened.

#[cfg(unix)]
#[path = "../codex/native/mod.rs"]
mod codex;
#[cfg(unix)]
mod deck;
#[cfg(unix)]
mod relay;
#[cfg(unix)]
pub mod rpc;

pub fn dispatch() {
    if std::env::args_os().nth(1).as_deref() != Some(std::ffi::OsStr::new("--plugin-worker")) {
        return;
    }
    let mut args = std::env::args().skip(2);
    let status = match args.next().as_deref() {
        #[cfg(unix)]
        Some("keepdeck.codex") => codex::run(args.collect()),
        _ => 2,
    };
    std::process::exit(status);
}
