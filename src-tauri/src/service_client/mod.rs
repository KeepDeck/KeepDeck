//! Optional native preparation for a built-in service client. A plugin
//! can subscribe on the existing service and attest calls made by that
//! process. The host owns the lease, PTY registration and end of access.
use crate::{bridge::Inbound, native_plugins::SERVICE_ADAPTERS, session_machine::SessionMachine};
use keepdeck_lifecycle_api::{PaneId, SessionId};
use keepdeck_pty_sessions::domain::{sessions::Secret, wire::SpawnSpec};
use keepdeck_pty_sessions::infrastructure::client::Activation;
use keepdeck_pty_sessions::infrastructure::ServiceLease;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::Arc;
pub(crate) mod launch;
pub(crate) use launch::run_if_waiting;

pub(crate) struct Request<'a> {
    pub spec: &'a mut SpawnSpec,
    pub config: &'a str,
    pub address: &'a str,
    pub profile: &'a Path,
    pub activation: Arc<Activation>,
    pub table: std::sync::Weak<keepdeck_pty_sessions::infrastructure::table::Table>,
}

pub(crate) struct McpAdmission {
    pub activation: std::sync::Weak<Activation>,
    pub pane: PaneId,
    /// Discovery can precede PTY registration. It grants no session-bound tools.
    pub session: Option<SessionId>,
    pub library: Secret,
}

type McpCaller = fn(Option<u32>, &Secret, Option<&str>, &str) -> Option<McpAdmission>;
type HookCaller = fn(Option<u32>, Option<&str>, &Secret, &Inbound) -> Option<(PaneId, SessionId)>;

pub(crate) struct Adapter {
    pub plugin: &'static str,
    pub connect: fn(Request<'_>) -> Result<Box<dyn Send>, String>,
    pub mcp: McpCaller,
    pub report: HookCaller,
    pub role_installed: fn(PaneId, SessionId, &str) -> bool,
}

pub(crate) fn role_installed(pane: PaneId, terminal: SessionId, conversation: &str) -> bool {
    SERVICE_ADAPTERS.iter().any(|adapter| (adapter.role_installed)(pane, terminal, conversation))
}

#[cfg(feature = "host-harness")]
mod harness;

pub(crate) struct Client {
    #[cfg(feature = "host-harness")]
    delay: bool,
    activation: Arc<Activation>,
    launch: tokio::task::JoinHandle<()>,
    _connection: Box<dyn Send>,
    _profile: tempfile::TempDir,
    _lease: ServiceLease,
}

impl Client {
    pub fn registration(&self) -> impl FnOnce(SessionId) + Send + 'static {
        let activation = Arc::downgrade(&self.activation);
        #[cfg(feature = "host-harness")]
        let delay = self.delay;
        move |id| {
            #[cfg(feature = "host-harness")]
            if delay {
                return harness::defer(activation, id);
            }
            if let Some(client) = activation.upgrade() {
                client.activate(id);
            }
        }
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.activation.revoke();
        self.launch.abort();
    }
}

pub(crate) async fn prepare(
    sessions: &SessionMachine,
    pane: Option<PaneId>,
    mut spec: SpawnSpec,
) -> Result<(SpawnSpec, Option<Client>), String> {
    let admitted = spec.admits_client();
    let Some(plan) = spec.service.as_mut() else {
        return Ok((spec, None));
    };
    let Some(config) = plan.client_config.take() else {
        return Ok((spec, None));
    };
    let adapter = SERVICE_ADAPTERS
        .iter()
        .find(|a| a.plugin == plan.plugin)
        .ok_or("no built-in adapter for the requested service client")?;
    let pane = pane.ok_or("service client requires a pane")?;
    if !admitted {
        return Err("service client requires an authenticated pane".into());
    }
    let lease = sessions.acquire_service(plan).await?;
    let rows = sessions.machine.state();
    let table = Arc::downgrade(&sessions.table);
    tokio::task::spawn_blocking(move || {
        let profile = tempfile::Builder::new()
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir_in("/tmp")
            .map_err(|_| "cannot prepare client directory")?;
        #[cfg(feature = "host-harness")]
        let delay = harness::take_delay(&mut spec);
        let activation = Arc::new(Activation::new(pane, move |id| {
            rows.borrow()
                .value
                .live_tag(id.0)
                .and_then(|tag| tag.owner.pane())
        }));
        let connection = (adapter.connect)(Request {
            spec: &mut spec,
            config: &config,
            address: &lease.address()?,
            profile: profile.path(),
            activation: activation.clone(),
            table,
        })?;
        let launch = launch::stage(&mut spec, profile.path(), activation.clone())?;
        Ok((
            spec,
            Some(Client {
                #[cfg(feature = "host-harness")]
                delay,
                activation,
                launch,
                _connection: connection,
                _profile: profile,
                _lease: lease,
            }),
        ))
    })
    .await
    .map_err(|_| "service client preparation failed")?
}

pub(crate) fn mcp(
    peer: Option<u32>,
    client: Option<&Secret>,
    library: Option<&str>,
    line: &str,
) -> Option<McpAdmission> {
    let token = client?;
    SERVICE_ADAPTERS
        .iter()
        .find_map(|adapter| (adapter.mcp)(peer, token, library, line))
}

pub(crate) fn report(
    peer: Option<u32>,
    reporter: Option<&str>,
    secret: &Secret,
    inbound: &Inbound,
) -> Option<(PaneId, SessionId)> {
    SERVICE_ADAPTERS
        .iter()
        .find_map(|adapter| (adapter.report)(peer, reporter, secret, inbound))
}
