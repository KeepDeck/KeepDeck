//! A terminal owns both of its aliases and a set of server bindings.
//! Commands, credentials and headers live only in active recipes.
use keepdeck_fsm::{stay, to, Next};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

pub(crate) mod account;
pub(crate) mod consent;
pub(crate) mod joined;
pub(crate) mod oauth;
pub(crate) mod request;

#[derive(Clone, Deserialize, Eq, PartialEq)]
#[serde(tag = "transport", rename_all = "camelCase")]
pub(crate) enum Target {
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
        oauth: Option<String>,
    },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Definition {
    name: String,
    pub(crate) workspace: Option<String>,
    #[serde(default)]
    share_connection: bool,
    #[serde(flatten)]
    pub(crate) target: Target,
}

#[derive(PartialEq, Eq)]
pub(crate) struct Recipe {
    pub(crate) name: String,
    pub(crate) workspace: Option<String>,
    pub(crate) cwd: Option<String>,
    pub(crate) target: Target,
}

pub(crate) struct Binding {
    pub id: u64,
    pub recipe: Recipe,
    shared: bool,
}

struct Terminal {
    id: u64,
    servers: BTreeMap<String, Arc<Binding>>,
}

#[derive(Default, Clone)]
pub(crate) struct State {
    terminals: BTreeMap<Arc<str>, Arc<Terminal>>,
    serial: u64,
}

pub(crate) enum Event<'a> {
    Attach {
        token: &'a str,
        cwd: &'a str,
        definitions: Vec<Definition>,
    },
    Release(u64),
}

pub(crate) enum Effect {
    Attached(u64),
    Rejected(Failure),
    Retire(u64),
}

impl State {
    fn allocate(&mut self) -> u64 {
        self.serial += 1;
        self.serial
    }

    pub fn resolve(&self, token: &str, server: &str) -> Result<(u64, Arc<Binding>), Failure> {
        let terminal = self.terminals.get(token).ok_or(Failure::Closed)?;
        let binding = terminal.servers.get(server).ok_or(Failure::Unavailable)?;
        Ok((terminal.id, binding.clone()))
    }

    /// The names of a terminal's servers, in one steady order.
    pub fn servers(&self, token: &str) -> Result<Vec<String>, Failure> {
        let terminal = self.terminals.get(token).ok_or(Failure::Closed)?;
        Ok(terminal.servers.keys().cloned().collect())
    }

    /// The bindings of one library entry, each once however many share it.
    pub fn bindings(&self, server: &str, workspace: Option<&str>) -> BTreeMap<u64, Arc<Binding>> {
        self.terminals
            .values()
            .filter_map(|terminal| terminal.servers.get(server))
            .filter(|binding| binding.recipe.workspace.as_deref() == workspace)
            .map(|binding| (binding.id, binding.clone()))
            .collect()
    }

    // Sharing requires both terminals to opt in and an exact match.
    fn binding(&mut self, recipe: Recipe, shared: bool) -> Arc<Binding> {
        if shared {
            if let Some(binding) = self
                .terminals
                .values()
                .filter_map(|t| t.servers.get(&recipe.name))
                .find(|b| b.shared && b.recipe == recipe)
            {
                return binding.clone();
            }
        }
        Arc::new(Binding {
            id: self.allocate(),
            recipe,
            shared,
        })
    }
}

pub(crate) fn update(state: &State, event: Event<'_>) -> Next<State, Effect> {
    match event {
        Event::Attach {
            token,
            cwd,
            definitions,
        } => {
            if token.is_empty() || state.terminals.contains_key(token) {
                return stay().run(Effect::Rejected(Failure::InvalidIdentity));
            }
            let mut next = state.clone();
            let mut servers = BTreeMap::new();
            for entry in definitions {
                if entry.name.is_empty() || servers.contains_key(&entry.name) {
                    return stay().run(Effect::Rejected(Failure::InvalidName));
                }
                let recipe = Recipe {
                    name: entry.name.clone(),
                    workspace: entry.workspace,
                    cwd: matches!(entry.target, Target::Stdio { .. }).then(|| cwd.to_owned()),
                    target: entry.target,
                };
                servers.insert(entry.name, next.binding(recipe, entry.share_connection));
            }
            let id = next.allocate();
            next.terminals
                .insert(token.into(), Arc::new(Terminal { id, servers }));
            to(next).run(Effect::Attached(id))
        }
        Event::Release(id) => {
            let Some(terminal) = state.terminals.values().find(|t| t.id == id) else {
                return stay();
            };
            let mut next = state.clone();
            next.terminals.retain(|_, t| t.id != id);
            let mut unused: BTreeSet<_> = terminal.servers.values().map(|b| b.id).collect();
            for peer in next.terminals.values() {
                for binding in peer.servers.values() {
                    unused.remove(&binding.id);
                }
            }
            unused
                .into_iter()
                .fold(to(next), |next, id| next.run(Effect::Retire(id)))
        }
    }
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Failure {
    InvalidIdentity,
    InvalidName,
    Closed,
    Unavailable,
    Unsupported,
    Timeout,
    StartupTimeout,
    List,
    InvalidRequest,
    Call,
    /// The server ended, or closed the connection, with the request open.
    Lost,
    InvalidResult,
    Directory,
    Launch,
    Initialize,
    HttpClient,
    HeaderName,
    HeaderValue,
    HttpInitialize,
    SignInRequired,
}

#[derive(Clone, Copy)]
pub(crate) enum Method {
    Initialize,
    Ping,
    Tools(Operation),
}

#[derive(Clone, Copy)]
pub(crate) enum Operation {
    List,
    Call,
}

impl Method {
    pub fn parse(name: &str) -> Result<Self, Failure> {
        match name {
            "initialize" => Ok(Self::Initialize),
            "ping" => Ok(Self::Ping),
            "tools/list" => Ok(Self::Tools(Operation::List)),
            "tools/call" => Ok(Self::Tools(Operation::Call)),
            _ => Err(Failure::Unsupported),
        }
    }
}

#[cfg(test)]
mod tests;
