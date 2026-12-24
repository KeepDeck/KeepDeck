use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rmcp::service::RunningService;
use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
use rmcp::transport::StreamableHttpClientTransport;
use rmcp::{RoleClient, ServiceExt};
use serde_json::{json, Value};
use tokio::process::{ChildStdin, ChildStdout};
use tokio::sync::Mutex;

use super::{Recipe, Target};
use crate::domain::{Failure, Operation};

/// How long a server is given to end by itself once its stdin closes.
const EOF_GRACE: Duration = Duration::from_secs(3);

/// How long one that did not is given once asked, before it is killed.
const TERM_GRACE: Duration = Duration::from_millis(500);

/// A server's process, stopped when dropped, with whatever it started.
struct Server(Option<keepdeck_proc::Helper>);

impl Drop for Server {
    fn drop(&mut self) {
        let Some(mut process) = self.0.take() else {
            return;
        };
        // The waits block, and this is dropped on the async runtime. The app's
        // exit does not depend on this thread: it stops every helper itself.
        // Without a thread the process is dropped here, which stops it too.
        let _ = std::thread::Builder::new()
            .name("mcp-server-stop".into())
            .spawn(move || {
                if process.wait_until(Instant::now() + EOF_GRACE).is_some() {
                    return;
                }
                process.terminate_tree();
                if process.wait_until(Instant::now() + TERM_GRACE).is_none() {
                    process.kill_tree();
                    let _ = process.wait();
                }
            });
    }
}

/// A connection to a server and, for one KeepDeck runs, its process. The
/// fields drop in order: closing the connection closes the server's stdin.
struct Client {
    service: RunningService<RoleClient, ()>,
    _server: Option<Server>,
}

#[derive(Default)]
pub(super) struct Connection(Mutex<Option<Arc<Client>>>);

impl Connection {
    /// The live client, opened by whoever needs it first.
    async fn client(
        &self,
        recipe: &Recipe,
        closed: &tokio_util::sync::CancellationToken,
    ) -> Result<Arc<Client>, Failure> {
        // Serialize opening only. The SDK correlates concurrent calls.
        let client = {
            let mut slot = self.0.lock().await;
            if closed.is_cancelled() {
                return Err(Failure::Closed);
            }
            if let Some(client) = slot.as_ref().filter(|c| !c.service.is_closed()) {
                client.clone()
            } else {
                let client = Arc::new(
                    tokio::time::timeout(Duration::from_secs(15), connect(recipe))
                        .await
                        .map_err(|_| Failure::StartupTimeout)??,
                );
                *slot = Some(client.clone());
                client
            }
        };
        if closed.is_cancelled() {
            return Err(Failure::Closed);
        }
        Ok(client)
    }

    /// What the server tells a model about itself, if it says anything.
    pub(super) async fn instructions(
        &self,
        recipe: &Recipe,
        closed: &tokio_util::sync::CancellationToken,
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
        closed: &tokio_util::sync::CancellationToken,
    ) -> Result<Value, Failure> {
        let client = self.client(recipe, closed).await?;
        // Do not retry a call. A disconnected peer may have run it.
        if matches!(operation, Operation::List) {
            let tools = client.service.list_all_tools().await.map_err(|_| Failure::List)?;
            return Ok(json!({ "tools": tools }));
        }
        let params = serde_json::from_value(params).map_err(|_| Failure::InvalidRequest)?;
        let result = client.service.call_tool(params).await.map_err(|_| Failure::Call)?;
        serde_json::to_value(result).map_err(|_| Failure::InvalidResult)
    }
}

async fn connect(recipe: &Recipe) -> Result<Client, Failure> {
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
                .stderr(Stdio::null());
            let mut process = keepdeck_proc::spawn(&mut child).map_err(|_| Failure::Launch)?;
            let pipes = (process.stdout.take(), process.stdin.take());
            // Held before the handshake, which may fail or be given up on.
            let server = Server(Some(process));
            let (Some(stdout), Some(stdin)) = pipes else {
                return Err(Failure::Launch);
            };
            let stdout = ChildStdout::from_std(stdout).map_err(|_| Failure::Launch)?;
            let stdin = ChildStdin::from_std(stdin).map_err(|_| Failure::Launch)?;
            let service = ().serve((stdout, stdin)).await.map_err(|_| Failure::Initialize)?;
            Ok(Client {
                service,
                _server: Some(server),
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
                _server: None,
            })
        }
    }
}
