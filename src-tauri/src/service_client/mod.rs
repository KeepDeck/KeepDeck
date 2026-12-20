//! Optional native preparation for a built-in service client. A plugin
//! can subscribe on the existing service and attest calls made by that
//! process. The host owns the lease, PTY registration and end of access.
use crate::{bridge::Inbound, native_plugins::SERVICE_ADAPTERS, session_machine::SessionMachine};
use keepdeck_lifecycle::domain::ids::PaneId;
use keepdeck_lifecycle_api::SessionId;
use keepdeck_pty_sessions::domain::{sessions::Secret, wire::SpawnSpec};
use keepdeck_pty_sessions::infrastructure::ServiceLease;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock, Weak};
pub(crate) mod launch;
pub(crate) use launch::run_if_waiting;

pub(crate) struct Request<'a> {
    pub spec: &'a mut SpawnSpec,
    pub config: &'a str,
    pub address: &'a str,
    pub profile: &'a Path,
    pub activation: Arc<Activation>,
}

type McpCaller =
    fn(&SessionMachine, Option<u32>, &Secret, Option<&str>, &str) -> Option<(PaneId, Secret)>;
type HookCaller =
    fn(&SessionMachine, Option<u32>, Option<&str>, &Secret, &Inbound) -> Option<PaneId>;

pub(crate) struct Adapter {
    pub plugin: &'static str,
    pub connect: fn(Request<'_>) -> Result<Box<dyn Send>, String>,
    pub mcp: McpCaller,
    pub report: HookCaller,
}

pub(crate) struct Activation {
    pub pane: PaneId,
    active: OnceLock<SessionId>,
    ready: tokio::sync::Notify,
    revoked: AtomicBool,
    #[cfg(feature = "host-harness")]
    delay: bool,
}

impl Activation {
    pub(crate) fn new(pane: PaneId) -> Self {
        Self {
            pane,
            active: OnceLock::new(),
            ready: Default::default(),
            revoked: false.into(),
            #[cfg(feature = "host-harness")]
            delay: false,
        }
    }

    pub fn activate(self: &Arc<Self>, id: SessionId) {
        #[cfg(feature = "host-harness")]
        if self.delay {
            let client = Arc::downgrade(self);
            tokio::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_secs(6)).await;
                if let Some(client) = client.upgrade() {
                    client.register(id);
                }
            });
            return;
        }
        self.register(id);
    }

    fn register(&self, id: SessionId) {
        if self.active.set(id).is_ok() {
            self.ready.notify_one();
        }
    }

    pub fn revoke(&self) {
        self.revoked.store(true, Ordering::Release);
        self.ready.notify_one();
    }

    pub fn revoked(&self) -> bool {
        self.revoked.load(Ordering::Acquire)
    }

    pub fn pending(&self) -> bool {
        !self.revoked() && self.active.get().is_none()
    }

    pub fn live(&self, sessions: &SessionMachine) -> bool {
        !self.revoked()
            && self.active.get().is_some_and(|id| {
                sessions
                    .machine
                    .state()
                    .borrow()
                    .value
                    .rows
                    .get(&id.0)
                    .is_some_and(|row| row.live() && row.tag.owner.pane() == Some(self.pane))
            })
    }
}

pub(crate) struct Client {
    activation: Arc<Activation>,
    launch: tokio::task::JoinHandle<()>,
    _connection: Box<dyn Send>,
    _profile: tempfile::TempDir,
    _lease: ServiceLease,
}

impl Client {
    pub fn activation(&self) -> Weak<Activation> {
        Arc::downgrade(&self.activation)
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
    if spec.secrets.mcp.is_none() || spec.secrets.bridge.is_none() || plan.handoff.is_some() {
        return Err("service client requires an authenticated pane".into());
    }
    let lease = sessions.acquire_service(plan).await?;
    let sessions = sessions.clone();
    tokio::task::spawn_blocking(move || {
        let profile = tempfile::Builder::new()
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir_in("/tmp")
            .map_err(|_| "cannot prepare client directory")?;
        let activation = Activation::new(pane);
        #[cfg(feature = "host-harness")]
        let activation = Activation {
            delay: spec
                .env
                .iter()
                .position(|(key, _)| key == "KD_TEST_DELAY_ACTIVATION")
                .is_some_and(|i| spec.env.remove(i).1 == "1"),
            ..activation
        };
        let activation = Arc::new(activation);
        let connection = (adapter.connect)(Request {
            spec: &mut spec,
            config: &config,
            address: &lease.address()?,
            profile: profile.path(),
            activation: activation.clone(),
        })?;
        let launch = launch::stage(&mut spec, profile.path(), sessions, activation.clone())?;
        Ok((
            spec,
            Some(Client {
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
    sessions: &SessionMachine,
    peer: Option<u32>,
    client: Option<&Secret>,
    library: Option<&str>,
    line: &str,
) -> Option<(PaneId, Secret)> {
    let token = client?;
    SERVICE_ADAPTERS
        .iter()
        .find_map(|adapter| (adapter.mcp)(sessions, peer, token, library, line))
}

pub(crate) fn report(
    sessions: &SessionMachine,
    peer: Option<u32>,
    reporter: Option<&str>,
    secret: &Secret,
    inbound: &Inbound,
) -> Option<PaneId> {
    SERVICE_ADAPTERS
        .iter()
        .find_map(|adapter| (adapter.report)(sessions, peer, reporter, secret, inbound))
}
