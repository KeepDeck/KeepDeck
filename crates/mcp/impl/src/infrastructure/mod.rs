//! Terminal leases end synchronously. A request never holds the registry lock
//! during IO. Shared connections outlive any single terminal using them.
use crate::domain::{update, Definition, Effect, Event, Failure, Method, Recipe, State, Target};
use keepdeck_fsm_runtime::step;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

#[cfg(test)]
mod tests;
mod transport;
use transport::Connection;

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
        }
    }

    pub fn attach(
        &self,
        token: &str,
        bridge: Option<&str>,
        cwd: &str,
        definitions: Vec<Definition>,
    ) -> Result<Lease, Failure> {
        let mut pool = self.pool.lock().unwrap();
        let event = Event::Attach {
            token,
            bridge,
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
        let method = Method::parse(method)?;
        let (closed, binding, connection) = {
            let mut pool = self.pool.lock().unwrap();
            let (id, binding) = pool.state.resolve(token, server)?;
            let connection = pool.clients.entry(binding.id).or_default().clone();
            (pool.terminals[&id].clone(), binding, connection)
        };
        let result = match method {
            Method::Initialize => Ok(json!({
                "protocolVersion": params.get("protocolVersion").and_then(Value::as_str).unwrap_or("2025-06-18"),
                "capabilities": {"tools": {}},
                "serverInfo": {"name":server, "version":self.version}
            })),
            Method::Ping => Ok(json!({})),
            Method::Tools(operation) => tokio::select! {
                biased;
                _ = closed.cancelled() => Err(Failure::Closed),
                reply = timeout(Duration::from_secs(90),
                    connection.invoke(&binding.recipe, operation, params, &closed)
                ) => reply.map_err(|_| Failure::Timeout)?,
            },
        };
        if closed.is_cancelled() {
            return Err(Failure::Closed);
        }
        result
    }
}
