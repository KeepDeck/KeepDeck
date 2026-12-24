use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use keepdeck_proc::Helper;
use rmcp::service::RunningService;
use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
use rmcp::transport::StreamableHttpClientTransport;
use rmcp::{RoleClient, ServiceError, ServiceExt};
use serde_json::{json, Value};
use tokio::io::{AsyncRead, AsyncReadExt, ReadBuf};
use tokio::process::{ChildStderr, ChildStdin, ChildStdout};
use tokio::sync::Mutex;
use tokio_util::sync::{CancellationToken, WaitForCancellationFutureOwned};

use super::{Recipe, Target};
use crate::domain::{Failure, Operation};

/// How long a server is given to end by itself once its connection is over.
const EOF_GRACE: Duration = Duration::from_secs(3);

/// How long one that did not is given once asked, before it is killed.
const TERM_GRACE: Duration = Duration::from_millis(500);

/// How often a server's thread looks whether its process is still there.
const EXIT_POLL: Duration = Duration::from_millis(250);

/// How much of the end of a server's stderr the log keeps.
const STDERR_TAIL: usize = 4096;

/// How long to wait for the last of it: a process the server left may hold
/// the stream open.
const STDERR_GRACE: Duration = Duration::from_millis(200);

/// A server's stdout. The connection holds it to its end, however it ends,
/// and the thread that owns the process waits for it to go.
struct Output {
    stdout: ChildStdout,
    /// The server is gone, which ends its output: a process it left may hold
    /// the pipe open and never write to it.
    exited: Pin<Box<WaitForCancellationFutureOwned>>,
    /// Told once the server ends its output; let go with the connection.
    ended: mpsc::Sender<()>,
}

impl AsyncRead for Output {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        // What it wrote before it went is read first.
        let before = buf.filled().len();
        let read = match Pin::new(&mut self.stdout).poll_read(cx, buf) {
            Poll::Pending => self.exited.as_mut().poll(cx).map(Ok),
            read => read,
        };
        if read.is_ready() && buf.filled().len() == before {
            let _ = self.ended.send(());
        }
        read
    }
}

/// The end of a stream, read as it comes so its writer never blocks on it.
/// The receiver hears nothing, but is let go once the stream is over.
fn tail(mut stream: ChildStderr) -> (Arc<std::sync::Mutex<Vec<u8>>>, mpsc::Receiver<()>) {
    let kept = Arc::new(std::sync::Mutex::new(Vec::new()));
    let (open, over) = mpsc::channel();
    let sink = kept.clone();
    tokio::spawn(async move {
        let _open = open;
        let mut chunk = [0; 1024];
        while let Ok(read @ 1..) = stream.read(&mut chunk).await {
            let mut kept = sink.lock().unwrap();
            kept.extend_from_slice(&chunk[..read]);
            let over = kept.len().saturating_sub(STDERR_TAIL);
            if over > 0 {
                // Whole lines only: half a secret would not be known for one.
                let line = kept[over..].iter().position(|byte| *byte == b'\n');
                kept.drain(..line.map_or(over, |end| over + end + 1));
            }
        }
    });
    (kept, over)
}

/// The shortest value of a server's environment taken for a secret: a shorter
/// one is a flag or a number, found in any text.
const SECRET_LENGTH: usize = 8;

/// A server's own words, fit for the log: what its environment holds is named,
/// not shown.
fn masked(said: &str, env: &BTreeMap<String, String>) -> String {
    let secrets = env.iter().filter(|(_, value)| value.len() >= SECRET_LENGTH);
    secrets.fold(said.trim().to_owned(), |said, (name, value)| {
        said.replace(value.as_str(), &format!("<{name}>"))
    })
}

/// Wait for a server whose connection is over, and stop one that stays, with
/// whatever it started.
fn end(process: &mut Helper) -> std::io::Result<ExitStatus> {
    if let Some(status) = process.wait_until(Instant::now() + EOF_GRACE) {
        return Ok(status);
    }
    process.terminate_tree();
    if let Some(status) = process.wait_until(Instant::now() + TERM_GRACE) {
        return Ok(status);
    }
    process.kill_tree();
    process.wait()
}

/// A server's process as its connection sees it.
struct Started {
    /// Cancelled once the process is gone.
    gone: CancellationToken,
    exited: CancellationToken,
    stdout: Output,
    stdin: ChildStdin,
}

/// Start a server and the thread that owns its process. The app's exit does
/// not depend on that thread: it stops every helper itself.
fn start(
    name: &str,
    env: &BTreeMap<String, String>,
    command: &mut Command,
) -> Result<Started, Failure> {
    let mut process = keepdeck_proc::spawn(command).map_err(|error| {
        log::warn!("mcp: {name} did not start: {error}");
        Failure::Launch
    })?;
    let pipes = (process.stdin.take(), process.stdout.take(), process.stderr.take());
    let (Some(stdin), Some(stdout), Some(stderr)) = pipes else {
        return Err(Failure::Launch);
    };
    let stdin = ChildStdin::from_std(stdin).map_err(|_| Failure::Launch)?;
    let stdout = ChildStdout::from_std(stdout).map_err(|_| Failure::Launch)?;
    let (stderr, stderr_over) = tail(ChildStderr::from_std(stderr).map_err(|_| Failure::Launch)?);
    let (connected, connection_over) = mpsc::channel();
    let gone = CancellationToken::new();
    let exited = CancellationToken::new();
    let output = Output {
        stdout,
        exited: Box::pin(exited.clone().cancelled_owned()),
        ended: connected,
    };
    let started = Started {
        gone: gone.clone(),
        exited: exited.clone(),
        stdout: output,
        stdin,
    };
    let last = gone.drop_guard();
    let env = env.clone();
    let server = format!("{name} (pid {})", process.id());
    log::info!("mcp: {server} started");
    // Without a thread the process is dropped here, which stops it too.
    std::thread::Builder::new()
        .name("mcp-server".into())
        .spawn(move || {
            let (mut by_itself, mut seen_gone) = (false, false);
            loop {
                match connection_over.recv_timeout(EXIT_POLL) {
                    Ok(()) => by_itself = true,
                    Err(RecvTimeoutError::Disconnected) => break,
                    Err(RecvTimeoutError::Timeout) => {
                        // One look later, so what it wrote last is read first.
                        if seen_gone {
                            exited.cancel();
                        }
                        seen_gone = process.wait_until(Instant::now()).is_some();
                    }
                }
            }
            let by_itself = by_itself || exited.is_cancelled();
            let status = match end(&mut process) {
                Ok(status) => status.to_string(),
                Err(error) => format!("exit unknown: {error}"),
            };
            // Whatever it left in its group goes before another is started.
            drop(process);
            drop(last);
            if !by_itself || keepdeck_proc::quitting() {
                log::info!("mcp: {server} closed, {status}");
                return;
            }
            let _ = stderr_over.recv_timeout(STDERR_GRACE);
            let stderr = stderr.lock().unwrap();
            let stderr = masked(&String::from_utf8_lossy(&stderr), &env);
            log::warn!("mcp: {server} ended by itself, {status}; stderr: {stderr}");
        })
        .map_err(|_| Failure::Launch)?;
    Ok(started)
}

/// A connection to a server.
struct Client {
    service: RunningService<RoleClient, ()>,
    /// For a server KeepDeck runs: cancelled once it is gone, or as good as.
    /// Its output ends with it.
    exited: Option<CancellationToken>,
}

impl Client {
    /// Whether the connection is over. The SDK's `is_closed` tells only of
    /// this side's own closing: a server that ended leaves it false.
    fn is_over(&self) -> bool {
        self.service.is_closed()
            || self.service.is_transport_closed()
            || self.exited.as_ref().is_some_and(CancellationToken::is_cancelled)
    }

    /// End the connection, the requests open on it too.
    fn close(&self) {
        self.service.cancellation_token().cancel();
    }

    /// What a request that failed says of the server: `otherwise`, unless the
    /// connection went with it.
    fn failure(&self, error: ServiceError, otherwise: Failure) -> Failure {
        match (error, &self.exited) {
            (ServiceError::TransportClosed, _) => Failure::Lost,
            // It reads no more, whether or not it still runs. Over HTTP one
            // request that was not sent says nothing of the rest.
            (ServiceError::TransportSend(_), Some(exited)) => {
                exited.cancel();
                Failure::Lost
            }
            _ => otherwise,
        }
    }
}

#[derive(Default)]
struct Slot {
    client: Option<Arc<Client>>,
    /// Cancelled once the process last started here is gone, whatever became
    /// of its handshake.
    gone: Option<CancellationToken>,
    /// Some terminal asked for the server, whatever came of it.
    wanted: bool,
}

#[derive(Default)]
pub(super) struct Connection(Mutex<Slot>);

/// Open a connection in place of the one in `slot`, once the process before it
/// is gone: two at once could fight over a port or a lock.
async fn reopen(slot: &mut Slot, recipe: &Recipe) -> Result<Arc<Client>, Failure> {
    if let Some(gone) = &slot.gone {
        gone.cancelled().await;
    }
    slot.client = None;
    slot.gone = None;
    let client = tokio::time::timeout(Duration::from_secs(15), connect(recipe, &mut slot.gone))
        .await
        .map_err(|_| Failure::StartupTimeout)??;
    Ok(slot.client.insert(Arc::new(client)).clone())
}

impl Connection {
    /// The live client, opened by whoever needs it first, and again by
    /// whoever finds it over.
    async fn client(
        &self,
        recipe: &Recipe,
        closed: &CancellationToken,
    ) -> Result<Arc<Client>, Failure> {
        // Serialize opening only. The SDK correlates concurrent calls.
        let client = {
            let mut slot = self.0.lock().await;
            if closed.is_cancelled() {
                return Err(Failure::Closed);
            }
            slot.wanted = true;
            match slot.client.as_ref().filter(|client| !client.is_over()) {
                Some(client) => client.clone(),
                None => reopen(&mut slot, recipe).await?,
            }
        };
        if closed.is_cancelled() {
            return Err(Failure::Closed);
        }
        Ok(client)
    }

    /// Close the connection, its server with it, and open it anew: one that
    /// failed to open too. Whether there was anything to restart: a server
    /// nobody has asked for yet is not started.
    pub(super) async fn restart(&self, recipe: &Recipe) -> Result<bool, Failure> {
        let mut slot = self.0.lock().await;
        if !slot.wanted {
            return Ok(false);
        }
        if let Some(client) = &slot.client {
            client.close();
        }
        reopen(&mut slot, recipe).await?;
        Ok(true)
    }

    /// What the server tells a model about itself, if it says anything.
    pub(super) async fn instructions(
        &self,
        recipe: &Recipe,
        closed: &CancellationToken,
    ) -> Result<Option<String>, Failure> {
        let client = self.client(recipe, closed).await?;
        Ok(client
            .service
            .peer_info()
            .and_then(|info| info.instructions.clone()))
    }

    pub(super) async fn invoke(
        &self,
        recipe: &Recipe,
        operation: Operation,
        params: Value,
        closed: &CancellationToken,
    ) -> Result<Value, Failure> {
        let client = self.client(recipe, closed).await?;
        // Do not retry a call. A disconnected peer may have run it.
        if matches!(operation, Operation::List) {
            let tools = client.service.list_all_tools().await;
            let tools = tools.map_err(|error| client.failure(error, Failure::List))?;
            return Ok(json!({ "tools": tools }));
        }
        let params = serde_json::from_value(params).map_err(|_| Failure::InvalidRequest)?;
        let result = client.service.call_tool(params).await;
        let result = result.map_err(|error| client.failure(error, Failure::Call))?;
        serde_json::to_value(result).map_err(|_| Failure::InvalidResult)
    }
}

async fn connect(recipe: &Recipe, gone: &mut Option<CancellationToken>) -> Result<Client, Failure> {
    match &recipe.target {
        Target::Stdio { command, args, env } => {
            let path = keepdeck_env::augmented_path();
            let mut child = Command::new(keepdeck_env::resolve_program(command, path));
            child.env_clear().env("PATH", path);
            for name in [
                "HOME",
                "USER",
                "LOGNAME",
                "SHELL",
                "LANG",
                "TMPDIR",
                "XDG_CONFIG_HOME",
                "XDG_DATA_HOME",
                "XDG_CACHE_HOME",
            ] {
                if let Some(value) = std::env::var_os(name) {
                    child.env(name, value);
                }
            }
            child
                .current_dir(recipe.cwd.as_deref().ok_or(Failure::Directory)?)
                .args(args)
                .envs(env)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            let server = start(&recipe.name, env, &mut child)?;
            *gone = Some(server.gone);
            let service = ().serve((server.stdout, server.stdin)).await.map_err(|error| {
                let error = masked(&error.to_string(), env);
                log::warn!("mcp: {} did not initialize: {error}", recipe.name);
                Failure::Initialize
            })?;
            Ok(Client {
                service,
                exited: Some(server.exited),
            })
        }
        Target::Http {
            url,
            headers,
            bearer_token,
        } => {
            let client = reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .map_err(|_| Failure::HttpClient)?;
            let mut config = StreamableHttpClientTransportConfig::with_uri(url.clone());
            if let Some(token) = bearer_token {
                config = config.auth_header(token.clone());
            }
            let headers = headers
                .iter()
                .map(|(key, value)| {
                    let key = key.parse().map_err(|_| Failure::HeaderName)?;
                    let value = value.parse().map_err(|_| Failure::HeaderValue)?;
                    Ok((key, value))
                })
                .collect::<Result<_, Failure>>()?;
            let transport =
                StreamableHttpClientTransport::with_client(client, config.custom_headers(headers));
            let service = ().serve(transport).await.map_err(|_| Failure::HttpInitialize)?;
            Ok(Client {
                service,
                exited: None,
            })
        }
    }
}
