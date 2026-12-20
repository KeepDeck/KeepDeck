//! The client can emit hooks immediately. Release its PTY only after the pane has
//! a live session. The child replaces itself with the original client.
//! The private socket carries one byte, never agent traffic.
use super::{Activation, SessionMachine, SpawnSpec};
use std::io::{self, Read};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::net::UnixListener;

const MODE: &str = "--await-service-client";
const TIMEOUT: Duration = Duration::from_secs(15);

pub(crate) fn run_if_waiting() {
    let mut args = std::env::args_os().skip(1);
    if args.next().as_deref() != Some(MODE.as_ref()) {
        return;
    }
    let Some((socket, command)) = args.next().zip(args.next()) else {
        std::process::exit(2);
    };
    if wait(Path::new(&socket)).is_err() {
        eprintln!("Service pane was not activated");
        std::process::exit(1);
    }
    let error = Command::new(command).args(args).exec();
    eprintln!("Service client failed to start: {error}");
    std::process::exit(1);
}

fn wait(path: &Path) -> io::Result<()> {
    let mut socket = UnixStream::connect(path)?;
    socket.set_read_timeout(Some(TIMEOUT))?;
    let mut ready = [0];
    socket.read_exact(&mut ready)?;
    if ready != [1] {
        return Err(io::Error::other("activation rejected"));
    }
    Ok(())
}

pub(super) fn stage(
    spec: &mut SpawnSpec,
    profile: &Path,
    sessions: SessionMachine,
    grant: Arc<Activation>,
) -> Result<tokio::task::JoinHandle<()>, String> {
    let path = profile.join("ready.sock");
    let listener = UnixListener::bind(&path).map_err(|_| "cannot bind activation socket")?;
    let host = std::env::current_exe().map_err(|_| "missing host executable")?;
    let command = spec
        .command
        .replace(host.display().to_string())
        .ok_or("missing client")?;
    let prefix = [MODE.to_string(), path.display().to_string(), command];
    let plan = spec.service.as_mut().ok_or("missing service")?;
    let index = plan.client_arg_index.unwrap_or_default();
    if index > spec.args.len() {
        return Err("invalid argument index".into());
    }
    plan.client_arg_index = Some(index + prefix.len());
    spec.args.splice(..0, prefix);

    Ok(tokio::spawn(async move {
        let release = admit(listener, &sessions, &grant);
        if !matches!(tokio::time::timeout(TIMEOUT, release).await, Ok(Ok(()))) {
            grant.revoke();
        }
    }))
}

pub(crate) async fn admit(
    listener: UnixListener,
    sessions: &SessionMachine,
    grant: &Activation,
) -> io::Result<()> {
    let (mut child, _) = listener.accept().await?;
    drop(listener);
    if grant.active.get().is_none() {
        log::info!("service client waiting for activation pane={}", grant.pane);
    }
    grant.ready.notified().await;
    if grant.live(sessions) {
        child.write_all(&[1]).await?;
    }
    Ok(())
}
