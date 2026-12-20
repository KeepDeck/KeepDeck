//! Connections to user-configured MCP servers. The terminal lease owns its
//! bindings. Only the authenticated socket handler can use a binding and
//! only a spawn from the host can supply a command or credentials.
#[cfg(test)]
mod tests;
mod transport;

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Deserialize;
use serde_json::{json, Value};
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

use transport::Connection;

#[derive(Clone, Deserialize, Eq, PartialEq)]
#[serde(tag = "transport", rename_all = "camelCase")]
enum Target {
    Stdio {
        command: String,
        args: Vec<String>,
        env: BTreeMap<String, String>,
    },
    Http {
        url: String,
        headers: BTreeMap<String, String>,
        #[serde(rename = "bearerToken")]
        bearer_token: Option<String>,
    },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Definition {
    name: String,
    workspace: Option<String>,
    #[serde(default)]
    share_connection: bool,
    #[serde(flatten)]
    target: Target,
}

#[derive(PartialEq, Eq)]
struct Recipe {
    name: String,
    workspace: Option<String>,
    cwd: Option<String>,
    target: Target,
}

struct Binding {
    recipe: Recipe,
    shared: bool,
    connection: Connection,
}

type Servers = HashMap<String, Arc<Binding>>;
struct Grant {
    servers: Servers,
    closed: CancellationToken,
}

type Registry = Mutex<HashMap<String, Arc<Grant>>>;

#[derive(Clone, Default)]
pub(crate) struct Connections(Arc<Registry>);

pub(crate) struct Lease {
    registry: Arc<Registry>,
    tokens: Vec<String>,
    closed: CancellationToken,
}

impl Drop for Lease {
    fn drop(&mut self) {
        self.closed.cancel();
        let mut registry = self.registry.lock().unwrap();
        for token in &self.tokens {
            registry.remove(token);
        }
    }
}

impl Connections {
    pub(crate) fn attach(
        &self,
        token: &str,
        bridge: Option<&str>,
        cwd: &str,
        definitions: Vec<Definition>,
    ) -> Result<Lease, &'static str> {
        let mut registry = self.0.lock().unwrap();
        // A shared cwd file cannot hold a pane's token. Its shim announces
        // the inherited bridge secret, accepted by the same MCP door.
        let tokens: Vec<_> = std::iter::once(token)
            .chain(bridge)
            .map(str::to_owned)
            .collect();
        if tokens
            .iter()
            .any(|key| key.is_empty() || registry.contains_key(key))
        {
            return Err("Missing or repeated MCP terminal identity");
        }
        let mut servers = Servers::new();
        for definition in definitions {
            let name = definition.name;
            if name.is_empty() || servers.contains_key(&name) {
                return Err("Missing or repeated MCP server name");
            }
            let recipe = Recipe {
                name: name.clone(),
                workspace: definition.workspace,
                cwd: matches!(definition.target, Target::Stdio { .. }).then(|| cwd.to_owned()),
                target: definition.target,
            };
            let shared = definition.share_connection;
            // Keep secrets only in live bindings, never in a persistent
            // pool key. Compare the entire recipe, including env and headers.
            let existing = shared
                .then(|| {
                    registry
                        .values()
                        .filter(|grant| !grant.closed.is_cancelled())
                        .find_map(|peers| {
                            peers
                                .servers
                                .get(&name)
                                .filter(|b| b.shared && b.recipe == recipe)
                                .cloned()
                        })
                })
                .flatten();
            servers.insert(
                name,
                existing.unwrap_or_else(|| {
                    Arc::new(Binding {
                        recipe,
                        shared,
                        connection: Connection::default(),
                    })
                }),
            );
        }
        let closed = CancellationToken::new();
        let grant = Arc::new(Grant {
            servers,
            closed: closed.clone(),
        });
        for key in &tokens {
            registry.insert(key.clone(), grant.clone());
        }
        Ok(Lease {
            registry: self.0.clone(),
            tokens,
            closed,
        })
    }

    pub(crate) async fn request(
        &self,
        token: &str,
        server: &str,
        method: &str,
        params: Value,
    ) -> Result<Value, &'static str> {
        let (closed, binding) = {
            let registry = self.0.lock().unwrap();
            let lease = registry.get(token).ok_or("MCP terminal closed")?;
            let binding = lease
                .servers
                .get(server)
                .cloned()
                .ok_or("MCP server is unavailable for this terminal")?;
            (lease.closed.clone(), binding)
        };
        let result = match method {
            "initialize" => Ok(json!({
                "protocolVersion": params.get("protocolVersion").and_then(Value::as_str).unwrap_or("2025-06-18"),
                "capabilities": {"tools": {}},
                "serverInfo": {"name":server, "version":env!("CARGO_PKG_VERSION")}
            })),
            "ping" => Ok(json!({})),
            "tools/list" | "tools/call" => tokio::select! {
                biased;
                _ = closed.cancelled() => Err("MCP terminal closed"),
                reply = timeout(Duration::from_secs(90),
                    binding.connection.invoke(&binding.recipe, method, params, &closed)
                ) => reply.map_err(|_| "MCP request timed out")?,
            },
            _ => Err("Unsupported MCP method"),
        };
        if closed.is_cancelled() {
            return Err("MCP terminal closed");
        }
        result
    }
}
