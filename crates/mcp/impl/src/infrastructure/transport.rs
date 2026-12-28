use std::error::Error;
use std::future::Future;
use std::pin::Pin;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use keepdeck_proc::Helper;
use rmcp::service::{ClientInitializeError, RunningService};
use rmcp::transport::streamable_http_client::{
    StreamableHttpClientTransportConfig, StreamableHttpError,
};
use rmcp::transport::StreamableHttpClientTransport;
use rmcp::{RoleClient, ServiceError, ServiceExt};
use serde_json::{json, Value};
use tokio::io::{AsyncRead, AsyncReadExt, ReadBuf};
use tokio::process::{ChildStderr, ChildStdin, ChildStdout};
use tokio::sync::Mutex;
use tokio_util::sync::{CancellationToken, WaitForCancellationFutureOwned};

use super::{Recipe, Target};
use crate::domain::{Failure, Operation};

mod authorized;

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

/// The end of what a server wrote to its stderr.
#[derive(Default)]
pub(super) struct Tail {
    pub(super) kept: Vec<u8>,
    /// There was more before it.
    pub(super) cut: bool,
}

/// Read a stderr as it comes, so its writer never blocks on it. The receiver
/// hears nothing, but is let go once the stream is over.
fn tail(mut stream: ChildStderr) -> (Arc<std::sync::Mutex<Tail>>, mpsc::Receiver<()>) {
    let tail = Arc::<std::sync::Mutex<Tail>>::default();
    let (open, over) = mpsc::channel();
    let sink = tail.clone();
    tokio::spawn(async move {
        let _open = open;
        let mut chunk = [0; 1024];
        while let Ok(read @ 1..) = stream.read(&mut chunk).await {
            let mut tail = sink.lock().unwrap();
            tail.kept.extend_from_slice(&chunk[..read]);
            let over = tail.kept.len().saturating_sub(STDERR_TAIL);
            tail.kept.drain(..over);
            tail.cut |= over > 0;
        }
    });
    (tail, over)
}

/// The shortest setting taken for a secret: a shorter one is a flag or a
/// number, found in any text.
const SECRET_LENGTH: usize = 8;

/// The settings of a server the log names and does not show, the longest
/// first: one may hold another.
pub(super) struct Secrets(Vec<(String, String)>);

impl Secrets {
    pub(super) fn of(target: &Target) -> Self {
        let named = |(name, value): (&String, &String)| (name.clone(), value.clone());
        let mut secrets: Vec<_> = match target {
            Target::Stdio { env, .. } => env.iter().map(named).collect(),
            Target::Http { url, headers, bearer_token, .. } => {
                let token = bearer_token.iter().map(|token| ("token".into(), token.clone()));
                // An error shows the address as it was parsed.
                let parsed = reqwest::Url::parse(url).map(String::from).ok();
                let address = parsed.into_iter().chain([url.clone()]);
                let address = address.map(|url| ("address".into(), url));
                headers.iter().map(named).chain(token).chain(address).collect()
            }
        };
        secrets.retain(|(_, value)| value.len() >= SECRET_LENGTH);
        secrets.sort_by_key(|(_, value)| std::cmp::Reverse(value.len()));
        Self(secrets)
    }

    pub(super) fn mask(&self, said: &str) -> String {
        self.0.iter().fold(said.trim().to_owned(), |said, (name, value)| {
            said.replace(value.as_str(), &format!("<{name}>"))
        })
    }

    /// A cut tail may begin inside a secret, which is then not known for one:
    /// as much as the longest takes is left out there.
    pub(super) fn mask_tail(&self, tail: &Tail) -> String {
        let said = self.mask(&String::from_utf8_lossy(&tail.kept));
        if !tail.cut {
            return said;
        }
        let mut from = self.0.first().map_or(0, |(_, longest)| longest.len()).min(said.len());
        while !said.is_char_boundary(from) {
            from += 1;
        }
        format!("…{}", &said[from..])
    }
}

/// What caused `error`. The SDK's HTTP error names no source for the client's
/// own, which it only quotes.
fn cause<'e>(error: &'e (dyn Error + 'static)) -> Option<&'e (dyn Error + 'static)> {
    match error.downcast_ref::<StreamableHttpError<reqwest::Error>>() {
        Some(StreamableHttpError::Client(client)) => client.source(),
        _ => error.source(),
    }
}

/// Why a handshake failed, down to the first cause.
fn told(error: &ClientInitializeError) -> String {
    let error = match error {
        ClientInitializeError::LegacyFallbackFailed { fallback, .. } => fallback,
        error => error,
    };
    let mut error: &(dyn Error + 'static) = match error {
        ClientInitializeError::TransportError { error, .. } => error.error.as_ref(),
        error => error,
    };
    let mut told = error.to_string();
    while let Some(deeper) = cause(error) {
        told = format!("{told}: {deeper}");
        error = deeper;
    }
    told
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
    secrets: Secrets,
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
            let stderr = secrets.mask_tail(&stderr.lock().unwrap());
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

pub(super) struct Connection {
    slot: Mutex<Slot>,
    accounts: crate::Accounts,
}

/// Open a connection in place of the one in `slot`, once the process before it
/// is gone: two at once could fight over a port or a lock.
async fn reopen(slot: &mut Slot, recipe: &Recipe, accounts: &crate::Accounts) -> Result<Arc<Client>, Failure> {
    if let Some(gone) = &slot.gone {
        gone.cancelled().await;
    }
    slot.client = None;
    slot.gone = None;
    let client = tokio::time::timeout(Duration::from_secs(15), connect(recipe, &mut slot.gone, accounts))
        .await
        .map_err(|_| Failure::StartupTimeout)??;
    Ok(slot.client.insert(Arc::new(client)).clone())
}

impl Connection {
    pub(super) fn new(accounts: crate::Accounts) -> Self {
        Self { slot: Mutex::default(), accounts }
    }

    /// The live client, opened by whoever needs it first, and again by
    /// whoever finds it over.
    async fn client(
        &self,
        recipe: &Recipe,
        closed: &CancellationToken,
    ) -> Result<Arc<Client>, Failure> {
        // Serialize opening only. The SDK correlates concurrent calls.
        let client = {
            let mut slot = self.slot.lock().await;
            if closed.is_cancelled() {
                return Err(Failure::Closed);
            }
            slot.wanted = true;
            match slot.client.as_ref().filter(|client| !client.is_over()) {
                Some(client) => client.clone(),
                None => reopen(&mut slot, recipe, &self.accounts).await?,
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
        let mut slot = self.slot.lock().await;
        if !slot.wanted {
            return Ok(false);
        }
        if let Some(client) = &slot.client {
            client.close();
        }
        reopen(&mut slot, recipe, &self.accounts).await?;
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

async fn connect(
    recipe: &Recipe,
    gone: &mut Option<CancellationToken>,
    accounts: &crate::Accounts,
) -> Result<Client, Failure> {
    let not_open = |error: &ClientInitializeError, failure| {
        let error = Secrets::of(&recipe.target).mask(&told(error));
        log::warn!("mcp: {} did not initialize: {error}", recipe.name);
        failure
    };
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
            let server = start(&recipe.name, Secrets::of(&recipe.target), &mut child)?;
            *gone = Some(server.gone);
            let service = ().serve((server.stdout, server.stdin)).await;
            let service = service.map_err(|error| not_open(&error, Failure::Initialize))?;
            Ok(Client {
                service,
                exited: Some(server.exited),
            })
        }
        Target::Http {
            url,
            headers,
            bearer_token,
            oauth,
        } => {
            let mut config = StreamableHttpClientTransportConfig::with_uri(url.clone());
            if let Some(token) = bearer_token {
                config = config.auth_header(token.clone());
            }
            let custom = headers
                .iter()
                .map(|(key, value)| {
                    let key = key.parse().map_err(|_| Failure::HeaderName)?;
                    let value = value.parse().map_err(|_| Failure::HeaderValue)?;
                    Ok((key, value))
                })
                .collect::<Result<_, Failure>>()?;
            config = config.custom_headers(custom);
            let service = if let Some(id) = oauth {
                if bearer_token.is_some() {
                    return Err(Failure::InvalidRequest);
                }
                let access = accounts
                    .access(recipe.workspace.as_deref(), &recipe.name, url, id, headers)
                    .map_err(|_| Failure::HttpInitialize)?;
                let client = authorized::Authorized::new(url, access)?;
                // A normal client shutdown still sends DELETE for a live session.
                let closed = client.expired.child_token();
                let transport = StreamableHttpClientTransport::with_client(
                    client,
                    config.reinit_on_expired_session(false),
                );
                // An upstream may echo the bearer in its diagnostics.
                ().serve_with_ct(transport, closed).await.map_err(|_| Failure::HttpInitialize)?
            } else {
                let client = reqwest::Client::builder()
                    .redirect(reqwest::redirect::Policy::none())
                    .build()
                    .map_err(|_| Failure::HttpClient)?;
                let transport = StreamableHttpClientTransport::with_client(client, config);
                ().serve(transport).await.map_err(|error| not_open(&error, Failure::HttpInitialize))?
            };
            Ok(Client {
                service,
                exited: None,
            })
        }
    }
}
