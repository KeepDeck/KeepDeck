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

type Client = RunningService<RoleClient, ()>;

#[derive(Default)]
pub(super) struct Connection(Mutex<Option<Arc<Client>>>);

impl Connection {
    pub(super) async fn invoke(
        &self,
        recipe: &Recipe,
        method: &str,
        params: Value,
        closed: &tokio_util::sync::CancellationToken,
    ) -> Result<Value, &'static str> {
        // Serialize opening only. The SDK correlates concurrent calls.
        let client = {
            let mut slot = self.0.lock().await;
            if closed.is_cancelled() {
                return Err("MCP terminal closed");
            }
            if let Some(client) = slot.as_ref().filter(|c| !c.is_closed()) {
                client.clone()
            } else {
                let client = Arc::new(
                    tokio::time::timeout(Duration::from_secs(15), connect(recipe))
                        .await
                        .map_err(|_| "MCP startup timed out")??,
                );
                *slot = Some(client.clone());
                client
            }
        };
        if closed.is_cancelled() {
            return Err("MCP terminal closed");
        }
        // Do not retry a call. A disconnected peer may have run it.
        if method == "tools/list" {
            let tools = client
                .list_all_tools()
                .await
                .map_err(|_| "Cannot list MCP tools")?;
            return Ok(json!({ "tools": tools }));
        }
        let params = serde_json::from_value(params).map_err(|_| "Invalid MCP tool request")?;
        let result = client
            .call_tool(params)
            .await
            .map_err(|_| "MCP tool request failed")?;
        serde_json::to_value(result).map_err(|_| "Invalid MCP tool result")
    }
}

async fn connect(recipe: &Recipe) -> Result<Client, &'static str> {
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
                .current_dir(recipe.cwd.as_deref().ok_or("Missing MCP directory")?)
                .args(args)
                .envs(env);
            let (transport, _) = TokioChildProcess::builder(child)
                .stderr(Stdio::null())
                .spawn()
                .map_err(|_| "Cannot launch MCP server")?;
            ().serve(transport)
                .await
                .map_err(|_| "MCP server did not initialize")
        }
        Target::Http {
            url,
            headers,
            bearer_token,
        } => {
            let client = reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .map_err(|_| "Cannot create MCP HTTP client")?;
            let mut config = StreamableHttpClientTransportConfig::with_uri(url.clone());
            if let Some(token) = bearer_token {
                config = config.auth_header(token.clone());
            }
            let headers = headers
                .iter()
                .map(|(key, value)| {
                    let key = key.parse().map_err(|_| "Invalid MCP header name")?;
                    let value = value.parse().map_err(|_| "Invalid MCP header value")?;
                    Ok((key, value))
                })
                .collect::<Result<_, &'static str>>()?;
            let transport =
                StreamableHttpClientTransport::with_client(client, config.custom_headers(headers));
            ().serve(transport)
                .await
                .map_err(|_| "MCP HTTP server did not initialize")
        }
    }
}
