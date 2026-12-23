use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use rmcp::service::RunningService;
use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
use rmcp::transport::{StreamableHttpClientTransport, TokioChildProcess};
use rmcp::{RoleClient, ServiceExt};
use serde_json::{json, Value};
use tokio::process::Command;
use tokio::sync::Mutex;

use super::{Recipe, Target};
use crate::domain::{Failure, Operation};

type Client = RunningService<RoleClient, ()>;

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
            if let Some(client) = slot.as_ref().filter(|c| !c.is_closed()) {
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
            let tools = client.list_all_tools().await.map_err(|_| Failure::List)?;
            return Ok(json!({ "tools": tools }));
        }
        let params = serde_json::from_value(params).map_err(|_| Failure::InvalidRequest)?;
        let result = client.call_tool(params).await.map_err(|_| Failure::Call)?;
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
                .envs(env);
            let (transport, _) = TokioChildProcess::builder(child)
                .stderr(Stdio::null())
                .spawn()
                .map_err(|_| Failure::Launch)?;
            ().serve(transport).await.map_err(|_| Failure::Initialize)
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
            ().serve(transport)
                .await
                .map_err(|_| Failure::HttpInitialize)
        }
    }
}
