//! Terminal leases end synchronously. A request never holds the registry lock
//! during IO. Shared connections outlive any single terminal using them.
use crate::domain::{
    joined, update, Definition, Effect, Event, Failure, Method, Operation, Recipe, State, Target,
};
use keepdeck_fsm_runtime::step;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::task::JoinSet;
use tokio::time::{timeout, timeout_at, Instant};
use tokio_util::sync::CancellationToken;

pub(crate) mod accounts;
pub(crate) mod login;
pub mod oauth;
pub(crate) mod request;
#[cfg(test)]
mod tests;
mod transport;
use transport::Connection;

/// How long the joined list waits for its servers. The CLI it is for, kimi,
/// holds a session's first request only so long for its MCP servers and offers
/// that session no tool that came later, so one slow server must not cost it
/// the others. KeepDeck's kimi plugin has it wait a little longer than this;
/// the plugin's own test reads this line and holds the two together.
const JOINED_LIST: Duration = Duration::from_secs(5);

#[derive(Default)]
struct Pool {
    state: State,
    terminals: BTreeMap<u64, CancellationToken>,
    clients: BTreeMap<u64, Arc<Connection>>,
}

#[derive(Clone)]
pub struct Connections {
    pool: Arc<Mutex<Pool>>,
    version: &'static str,
    accounts: crate::Accounts,
}

pub struct Lease {
    pool: Arc<Mutex<Pool>>,
    id: u64,
}

impl Drop for Lease {
    fn drop(&mut self) {
        let mut pool = self.pool.lock().unwrap();
        let effects = step(&mut pool.state, Event::Release(self.id), update);
        let closed = pool
            .terminals
            .remove(&self.id)
            .expect("live terminal lease");
        let retired: Vec<_> = effects
            .into_iter()
            .filter_map(|effect| match effect {
                Effect::Retire(id) => pool.clients.remove(&id),
                _ => unreachable!("release only retires connections"),
            })
            .collect();
        closed.cancel();
        drop(pool);
        drop(retired);
    }
}

impl Connections {
    pub fn new(version: &'static str) -> Self {
        Self {
            pool: Default::default(),
            version,
            accounts: Default::default(),
        }
    }

    pub fn with_accounts(mut self, accounts: crate::Accounts) -> Self {
        self.accounts = accounts;
        self
    }

    pub fn attach(
        &self,
        token: &str,
        cwd: &str,
        definitions: Vec<Definition>,
    ) -> Result<Lease, Failure> {
        let mut pool = self.pool.lock().unwrap();
        let event = Event::Attach {
            token,
            cwd,
            definitions,
        };
        match step(&mut pool.state, event, update).as_slice() {
            [Effect::Attached(id)] => {
                pool.terminals.insert(*id, CancellationToken::new());
                Ok(Lease {
                    pool: self.pool.clone(),
                    id: *id,
                })
            }
            [Effect::Rejected(reason)] => Err(*reason),
            _ => unreachable!("one outcome per attach"),
        }
    }

    pub async fn request(
        &self,
        token: &str,
        server: &str,
        method: &str,
        params: Value,
    ) -> Result<Value, Failure> {
        let asked = method;
        let method = Method::parse(method)?;
        let (closed, binding, connection) = {
            let mut pool = self.pool.lock().unwrap();
            let (id, binding) = pool.state.resolve(token, server)?;
            let connection = pool.clients.entry(binding.id)
                .or_insert_with(|| Arc::new(Connection::new(self.accounts.clone())))
                .clone();
            (pool.terminals[&id].clone(), binding, connection)
        };
        let recipe = &binding.recipe;
        let result = match method {
            Method::Initialize => {
                let instructions = connection.instructions(recipe, &closed);
                within_lease(&closed, instructions).await.map(|instructions| {
                    let mut reply = self.introduction(server, &params);
                    if let Some(instructions) = instructions {
                        reply["instructions"] = instructions.into();
                    }
                    reply
                })
            }
            Method::Ping => Ok(json!({})),
            Method::Tools(operation) => {
                let reply = connection.invoke(recipe, operation, params, &closed);
                within_lease(&closed, reply).await
            }
        };
        if closed.is_cancelled() {
            return Err(Failure::Closed);
        }
        let result = result.map_err(|failure| {
            if let Target::Http { url, oauth: Some(id), .. } = &recipe.target {
                let status = self.accounts.status(recipe.workspace.as_deref(), url, id);
                if matches!(status, crate::McpLoginResult::Expired | crate::McpLoginResult::Account { expired: true, .. }) {
                    return Failure::SignInRequired;
                }
            }
            failure
        });
        if let Err(failure) = &result {
            log::warn!("mcp: {server}: {asked} failed: {failure:?}");
        }
        result
    }

    /// Restart the server a library entry names, for every terminal that uses
    /// it. How many there were: terminals share one or have their own. One that
    /// did not start again is tried anew by the next request or restart.
    pub async fn restart(&self, server: &str, workspace: Option<&str>) -> Result<usize, Failure> {
        let running: Vec<_> = {
            let pool = self.pool.lock().unwrap();
            let bindings = pool.state.bindings(server, workspace).into_values();
            bindings
                .filter_map(|binding| Some((pool.clients.get(&binding.id)?.clone(), binding)))
                .collect()
        };
        let mut restarts = JoinSet::new();
        for (connection, binding) in running {
            restarts.spawn(async move { connection.restart(&binding.recipe).await });
        }
        let mut outcome = Ok(0);
        while let Some(restart) = restarts.join_next().await {
            match restart.unwrap_or(Err(Failure::Launch)) {
                Ok(was_running) => outcome = outcome.map(|count| count + usize::from(was_running)),
                Err(failure) => {
                    log::warn!("mcp: {server}: restart failed: {failure:?}");
                    outcome = Err(failure);
                }
            }
        }
        outcome
    }

    /// Every server of a terminal as one named `library`, for a CLI that can
    /// be told of only one. Nothing is opened before the tools are asked for.
    pub async fn request_joined(
        &self,
        token: &str,
        method: &str,
        mut params: Value,
    ) -> Result<Value, Failure> {
        let kind = Method::parse(method)?;
        let servers = self.pool.lock().unwrap().state.servers(token)?;
        match kind {
            Method::Initialize => Ok(self.introduction("library", &params)),
            Method::Ping => Ok(json!({})),
            Method::Tools(Operation::List) => self.list_joined(token, servers).await,
            Method::Tools(Operation::Call) => {
                let (server, tool) = params
                    .get("name")
                    .and_then(Value::as_str)
                    .and_then(joined::parts)
                    .map(|(server, tool)| (server.to_owned(), tool.to_owned()))
                    .ok_or(Failure::InvalidRequest)?;
                params["name"] = tool.into();
                self.request(token, &server, method, params).await
            }
        }
    }

    /// The tools of the servers that answered in time. One that did not, or
    /// failed, is left out and logged. A late one goes on starting for as long
    /// as the terminal is open, so the next list finds it ready.
    async fn list_joined(&self, token: &str, servers: Vec<String>) -> Result<Value, Failure> {
        let asked: Vec<_> = servers
            .into_iter()
            .map(|server| {
                let (pool, token, name) = (self.clone(), token.to_owned(), server.clone());
                let list = tokio::spawn(async move {
                    pool.request(&token, &name, "tools/list", json!({})).await
                });
                (server, list)
            })
            .collect();
        let deadline = Instant::now() + JOINED_LIST;
        let mut tools = Vec::new();
        for (server, list) in asked {
            let answer = match timeout_at(deadline, list).await {
                Ok(Ok(answer)) => answer,
                Ok(Err(_)) => Err(Failure::List),
                Err(_) => Err(Failure::Timeout),
            };
            let mut answer = match answer {
                Ok(answer) => answer,
                Err(Failure::Closed) => return Err(Failure::Closed),
                Err(failure) => {
                    log::warn!("mcp: {server} is left out of a terminal's tools: {failure:?}");
                    continue;
                }
            };
            for tool in answer["tools"].as_array_mut().into_iter().flatten() {
                if let Some(name) = tool["name"].as_str() {
                    tool["name"] = joined::name(&server, name).into();
                    tools.push(tool.take());
                }
            }
        }
        Ok(json!({ "tools": tools }))
    }

    fn introduction(&self, name: &str, params: &Value) -> Value {
        json!({
            "protocolVersion": params.get("protocolVersion").and_then(Value::as_str).unwrap_or("2025-06-18"),
            "capabilities": {"tools": {}},
            "serverInfo": {"name": name, "version": self.version}
        })
    }
}

/// Work on a connection, for as long as the terminal that asked is open.
async fn within_lease<T>(
    closed: &CancellationToken,
    work: impl Future<Output = Result<T, Failure>>,
) -> Result<T, Failure> {
    tokio::select! {
        biased;
        _ = closed.cancelled() => Err(Failure::Closed),
        reply = timeout(Duration::from_secs(90), work) => reply.map_err(|_| Failure::Timeout)?,
    }
}
