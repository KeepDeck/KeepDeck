//! Blocking ownership of one service and its readiness handshake. The pool
//! decides when to reuse or release it. Nothing here opens a pane or a PTY.

use crate::domain::wire::Readiness;
use keepdeck_proc::Helper;
use std::io::{self, BufRead, BufReader, Read};
use std::process::{ChildStdout, Command, Stdio};
use std::sync::mpsc::{self, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};
use tempfile::TempDir;
use uuid::Uuid;

const START_WAIT: Duration = Duration::from_secs(15);
const POLL: Duration = Duration::from_millis(10);
const EOF_GRACE: Duration = Duration::from_millis(250);
const LINE_LIMIT: usize = 16 * 1024;

pub(crate) struct ServiceProcess {
    // Drop the group before removing its private directory.
    child: Helper,
    endpoint: String,
    client_env: Option<(String, String)>,
    directory: Option<TempDir>,
}

impl ServiceProcess {
    pub(crate) fn start(
        command: &str,
        args: &[String],
        env: &[(String, String)],
        cwd: &str,
        ready: &Readiness,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Self, String> {
        check_cancelled(cancelled)?;
        Self::launch(
            service_command(command, args, env, cwd),
            ready,
            START_WAIT,
            cancelled,
        )
    }

    fn launch(
        mut command: Command,
        ready: &Readiness,
        wait: Duration,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Self, String> {
        let mut endpoint = String::new();
        let mut client_env = None;
        let mut directory = None;
        match ready {
            Readiness::JsonLine {
                field,
                password_env,
            } => {
                if field.is_empty() || !valid_key(password_env) {
                    return Err("invalid service readiness settings".into());
                }
                let password = Uuid::new_v4().to_string();
                command.env(password_env, &password).stdout(Stdio::piped());
                client_env = Some((password_env.clone(), password));
            }
            Readiness::UnixSocket { prefix } => {
                let dir = socket_directory()?;
                endpoint = format!("{prefix}{}", dir.path().join("s").display());
                command.arg(&endpoint).stdout(Stdio::null());
                directory = Some(dir);
            }
        }

        // Resolving the program may have waited for a login shell.
        check_cancelled(cancelled)?;
        // From here even a failed or cancelled handshake goes through Drop.
        let child = keepdeck_proc::spawn(&mut command)
            .map_err(|err| format!("could not start service: {err}"))?;
        let mut service = Self {
            child,
            endpoint,
            client_env,
            directory,
        };
        let deadline = Instant::now() + wait;
        match ready {
            Readiness::JsonLine { field, .. } => {
                let stdout = service
                    .child
                    .stdout
                    .take()
                    .ok_or("missing service stdout")?;
                let line = first_line(stdout)?;
                let bytes =
                    service.until_ready(deadline, cancelled, |_| match line.try_recv() {
                        Ok(bytes) => bytes.map(Some),
                        Err(TryRecvError::Empty) => Ok(None),
                        Err(TryRecvError::Disconnected) => Err("service reader stopped".into()),
                    })?;
                service.endpoint = loopback_endpoint(&bytes, field)?;
            }
            Readiness::UnixSocket { prefix } => {
                service.until_ready(deadline, cancelled, |service| {
                    socket_ready(&service.endpoint[prefix.len()..])
                })?;
            }
        }
        check_cancelled(cancelled)?;
        if !service.alive() {
            return Err("service exited during startup".into());
        }
        Ok(service)
    }

    fn until_ready<T>(
        &mut self,
        deadline: Instant,
        cancelled: &dyn Fn() -> bool,
        check: impl Fn(&Self) -> Result<Option<T>, String>,
    ) -> Result<T, String> {
        loop {
            check_cancelled(cancelled)?;
            if !self.alive() {
                return Err("service exited before readiness".into());
            }
            if let Some(result) = check(self)? {
                return Ok(result);
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err("timed out waiting for service readiness".into());
            }
            thread::sleep(POLL.min(left));
        }
    }

    pub(crate) fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    pub(crate) fn endpoint(&self) -> &str {
        &self.endpoint
    }

    pub(crate) fn client_env(&self) -> Option<(&str, &str)> {
        self.client_env
            .as_ref()
            .map(|(key, value)| (key.as_str(), value.as_str()))
    }
}

impl Drop for ServiceProcess {
    fn drop(&mut self) {
        drop(self.child.stdin.take());
        let deadline = Instant::now() + EOF_GRACE;
        // A socket listener may ignore stdin. Give it a chance to unlink
        // its physical endpoint before forcibly reaping the process group.
        if self.directory.is_some() && self.child.wait_until(Instant::now() + POLL).is_none() {
            self.child.terminate_tree();
        }
        if self.child.wait_until(deadline).is_none() {
            self.child.kill_tree();
            let _ = self.child.wait();
        }
        // Helper also stops any remaining group members if the leader exited first.
    }
}

fn check_cancelled(cancelled: &dyn Fn() -> bool) -> Result<(), String> {
    if cancelled() {
        return Err("service startup cancelled".into());
    }
    Ok(())
}

fn valid_key(key: &str) -> bool {
    !key.is_empty() && !key.contains(['=', '\0']) && !key.starts_with("KEEPDECK_")
}

fn service_command(command: &str, args: &[String], env: &[(String, String)], cwd: &str) -> Command {
    let path = keepdeck_env::augmented_path();
    let mut child = Command::new(keepdeck_env::resolve_program(command, path));
    child
        .args(args)
        .current_dir(cwd)
        .env_clear()
        .env("PATH", path)
        .env("LANG", keepdeck_env::FALLBACK_UTF8_LANG)
        .stdin(Stdio::piped())
        .stderr(Stdio::null());
    // Only the system baseline and the service plan. Never copy a pane's environment.
    for key in [
        "HOME",
        "USER",
        "LOGNAME",
        "SHELL",
        "TMPDIR",
        "LANG",
        "LC_ALL",
        "LC_CTYPE",
        "XDG_CONFIG_HOME",
        "XDG_DATA_HOME",
        "XDG_STATE_HOME",
        "XDG_CACHE_HOME",
        "XDG_RUNTIME_DIR",
    ] {
        if let Some(value) = std::env::var_os(key) {
            child.env(key, value);
        }
    }
    for (key, value) in env {
        if valid_key(key) {
            child.env(key, value);
        }
    }
    child
}

// Bound the first record even if the child never emits a newline. Keep draining
// after it so a verbose service cannot stall on a full pipe. Never log its bytes.
fn first_line(stdout: ChildStdout) -> Result<mpsc::Receiver<Result<Vec<u8>, String>>, String> {
    let (send, receive) = mpsc::channel();
    thread::Builder::new()
        .name("service-stdout".into())
        .spawn(move || {
            let mut reader = BufReader::new(stdout);
            let mut bytes = Vec::new();
            let line = match reader
                .by_ref()
                .take(LINE_LIMIT as u64 + 1)
                .read_until(b'\n', &mut bytes)
            {
                Ok(n) if n > LINE_LIMIT => Err("service readiness line too long".into()),
                Ok(_) if bytes.ends_with(b"\n") => Ok(bytes),
                Ok(_) => Err("service closed stdout before readiness".into()),
                Err(_) => Err("could not read service readiness".into()),
            };
            let _ = send.send(line);
            let _ = io::copy(&mut reader, &mut io::sink());
        })
        .map_err(|err| format!("could not start service reader: {err}"))?;
    Ok(receive)
}

fn loopback_endpoint(bytes: &[u8], field: &str) -> Result<String, String> {
    let json: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|_| "invalid service readiness JSON")?;
    let endpoint = json
        .get(field)
        .and_then(|v| v.as_str())
        .ok_or("missing service endpoint")?;
    let port = endpoint
        .strip_prefix("http://127.0.0.1:")
        .and_then(|s| s.parse::<u16>().ok())
        .filter(|&n| n != 0)
        .ok_or("invalid service endpoint")?;
    if endpoint != format!("http://127.0.0.1:{port}") {
        return Err("invalid service endpoint".into());
    }
    Ok(endpoint.into())
}

#[cfg(unix)]
fn socket_directory() -> Result<TempDir, String> {
    use std::os::unix::fs::PermissionsExt;
    // Keep the address within sockaddr_un even with a long macOS TMPDIR.
    tempfile::Builder::new()
        .prefix("kd-")
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir_in("/tmp")
        .map_err(|err| format!("could not create service directory: {err}"))
}

#[cfg(unix)]
fn socket_ready(path: &str) -> Result<Option<()>, String> {
    use std::os::unix::fs::{FileTypeExt, MetadataExt};
    let address = std::path::Path::new(path);
    match std::fs::symlink_metadata(address) {
        // Some servers expose a short physical socket via a logical
        // address. Accept only a private socket in a private directory
        // owned by the same user as the address directory we created.
        Ok(meta) if meta.is_symlink() => {
            let inspect = || -> io::Result<bool> {
                let target = address.canonicalize()?;
                let socket = target.metadata()?;
                let parent = target
                    .parent()
                    .ok_or(io::ErrorKind::InvalidInput)?
                    .metadata()?;
                let uid = address
                    .parent()
                    .ok_or(io::ErrorKind::InvalidInput)?
                    .metadata()?
                    .uid();
                Ok(socket.file_type().is_socket()
                    && socket.uid() == uid
                    && parent.uid() == uid
                    && socket.mode() & 0o077 == 0
                    && parent.mode() & 0o077 == 0)
            };
            match inspect() {
                Ok(true) => Ok(Some(())),
                Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
                _ => Err("expected a private service socket".into()),
            }
        }
        Ok(meta) if meta.file_type().is_socket() => Ok(Some(())),
        Ok(_) => Err("service endpoint is not a Unix socket".into()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(format!("could not inspect service socket: {err}")),
    }
}

#[cfg(not(unix))]
fn socket_directory() -> Result<TempDir, String> {
    Err("Unix sockets are unsupported on this platform".into())
}

#[cfg(not(unix))]
fn socket_ready(_: &str) -> Result<Option<()>, String> {
    unreachable!("socket_directory rejects Unix sockets before spawn")
}

#[cfg(all(test, unix))]
mod tests;
