//! Optional native preparation for a built-in service client. A plugin
//! can subscribe on the existing service and attest calls made by that
//! process. The host owns the lease, PTY registration and end of access.
use crate::{bridge::{Admitted, Inbound, Report}, native_plugins::SERVICE_ADAPTERS, session_machine::SessionMachine};
use keepdeck_lifecycle_api::{AttemptId, ModelChoice, PaneId, SessionId};
use keepdeck_pty_sessions::domain::{sessions::Secret, wire::SpawnSpec};
use keepdeck_pty_sessions::infrastructure::client::Activation;
use keepdeck_pty_sessions::infrastructure::ServiceLease;
use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::Arc;
pub(crate) mod launch;
pub(crate) use launch::run_if_waiting;

/// Emits a report as the page event named.
pub(crate) type Deliver = Box<dyn Fn(&'static str, Admitted<Report>) + Send + Sync>;
/// A page event, the process that vouches for it and its payload.
pub(crate) type Publish = Box<dyn Fn(&'static str, u32, serde_json::Value) + Send + Sync>;

/// A native adapter can identify a process and project what it reports, but
/// cannot choose which pane or terminal receives the report.
struct Registration {
    gate: Arc<Activation>,
    deliver: Deliver,
    // A resumed conversation can start working before its TUI. Keep only
    // the latest snapshot of each event until a live terminal can vouch for it.
    pending: std::sync::Mutex<BTreeMap<&'static str, (u32, serde_json::Value)>>,
}

impl Registration {
    fn activate(&self, id: SessionId) {
        let mut pending = self.pending.lock().unwrap();
        self.gate.activate(id);
        for (event, (pid, payload)) in std::mem::take(&mut *pending) {
            self.publish(event, pid, payload);
        }
    }

    fn observe(&self, event: &'static str, pid: u32, payload: serde_json::Value) {
        let mut pending = self.pending.lock().unwrap();
        if self.gate.pending() {
            pending.insert(event, (pid, payload));
        } else {
            drop(pending);
            self.publish(event, pid, payload);
        }
    }

    fn publish(&self, event: &'static str, pid: u32, payload: serde_json::Value) {
        if let Some(id) = self.gate.live_session() {
            (self.deliver)(event, Admitted {
                terminal_id: Some(id),
                report: Report {
                    pane_id: self.gate.pane.to_string(),
                    reporter: Some(pid.to_string()),
                    payload,
                },
            });
        }
    }
}

pub(crate) struct Request<'a> {
    pub spec: &'a mut SpawnSpec,
    pub config: &'a str,
    pub address: &'a str,
    pub profile: &'a Path,
    pub activation: Arc<Activation>,
    pub publish: Publish,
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

/// What a connected adapter holds, and what it did with the model asked for.
pub(crate) struct Connected {
    pub client: Box<dyn Send>,
    /// The model the service itself says the conversation runs on, never a
    /// copy of the request. None when the spec asks for none.
    pub applied: Option<ModelChoice>,
}

pub(crate) struct Adapter {
    pub plugin: &'static str,
    pub connect: fn(Request<'_>) -> Result<Connected, String>,
    pub mcp: McpCaller,
    pub report: HookCaller,
    pub role_installed: fn(PaneId, SessionId, &str) -> bool,
}

pub(crate) fn role_installed(pane: PaneId, terminal: SessionId, conversation: &str) -> bool {
    SERVICE_ADAPTERS.iter().any(|adapter| (adapter.role_installed)(pane, terminal, conversation))
}

#[cfg(feature = "host-harness")]
mod harness;
#[cfg(test)]
pub(crate) mod testing;

pub(crate) struct Client {
    #[cfg(feature = "host-harness")]
    delay: bool,
    registration: Arc<Registration>,
    launch: tokio::task::JoinHandle<()>,
    _connection: Box<dyn Send>,
    _profile: tempfile::TempDir,
    _lease: ServiceLease,
}

impl Client {
    pub fn registration(&self) -> impl FnOnce(SessionId) + Send + 'static {
        let activation = Arc::downgrade(&self.registration);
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
        self.registration.gate.revoke();
        self.launch.abort();
    }
}

/// The spec to open the terminal with, and what the service was made to hold
/// for it.
pub(crate) struct Prepared {
    pub spec: SpawnSpec,
    pub client: Option<Client>,
    /// As in [`Connected`]; None where no adapter ran.
    pub applied: Option<ModelChoice>,
}

impl Prepared {
    fn without_client(spec: SpawnSpec) -> Self {
        Self { spec, client: None, applied: None }
    }
}

pub(crate) async fn prepare(
    sessions: &SessionMachine,
    attempt: AttemptId,
    pane: Option<PaneId>,
    mut spec: SpawnSpec,
    deliver: Deliver,
) -> Result<Prepared, String> {
    let admitted = spec.admits_client();
    let Some(plan) = spec.service.as_mut() else {
        return Ok(Prepared::without_client(spec));
    };
    let Some(config) = plan.client_config.take() else {
        return Ok(Prepared::without_client(spec));
    };
    let adapter = SERVICE_ADAPTERS.iter().find(|a| a.plugin == plan.plugin);
    #[cfg(test)]
    let adapter = adapter.or((plan.plugin == testing::PLUGIN).then_some(&testing::ADAPTER));
    let adapter = adapter.ok_or("no built-in adapter for the requested service client")?;
    let pane = pane.ok_or("service client requires a pane")?;
    if !admitted {
        return Err("service client requires an authenticated pane".into());
    }
    let lease = sessions.acquire_service(plan, Some(attempt)).await?;
    // The blocking work below is waited for, never interrupted.
    if sessions.check(attempt).is_err() {
        return Err("service client launch cancelled".into());
    }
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
        let registration = Arc::new(Registration {
            gate: activation.clone(),
            deliver,
            pending: Default::default(),
        });
        let reports = registration.clone();
        let Connected { client: connection, applied } = (adapter.connect)(Request {
            spec: &mut spec,
            config: &config,
            address: &lease.address()?,
            profile: profile.path(),
            activation: activation.clone(),
            publish: Box::new(move |event, pid, payload| reports.observe(event, pid, payload)),
            table,
        })?;
        let launch = launch::stage(&mut spec, profile.path(), activation)?;
        Ok(Prepared {
            spec,
            applied,
            client: Some(Client {
                #[cfg(feature = "host-harness")]
                delay,
                registration,
                launch,
                _connection: connection,
                _profile: profile,
                _lease: lease,
            }),
        })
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

#[test]
fn reports_belong_to_the_registered_lifetime_only() {
    use serde_json::json;
    let gate = Arc::new(Activation::new(PaneId(5), |_| Some(PaneId(5))));
    let (send, received) = std::sync::mpsc::channel();
    let reports = Registration {
        gate: gate.clone(),
        deliver: Box::new(move |event, report| send.send((event, report)).unwrap()),
        pending: Default::default(),
    };
    reports.observe("status", 42, json!("old"));
    reports.observe("report", 42, json!("model"));
    reports.observe("status", 42, json!("pending"));
    assert!(received.try_recv().is_err());
    reports.activate(SessionId(7));
    let held = || received.try_recv().map(|(event, admitted)| (event, admitted.report.payload)).unwrap();
    assert_eq!(held(), ("report", json!("model")));
    assert_eq!(held(), ("status", json!("pending")));
    reports.observe("status", 42, json!("live"));
    gate.revoke();
    reports.observe("status", 42, json!("retired"));
    let (_, admitted) = received.try_recv().unwrap();
    assert_eq!(admitted.terminal_id, Some(SessionId(7)));
    assert_eq!(admitted.report.pane_id, PaneId(5).to_string());
    assert_eq!(admitted.report.reporter.as_deref(), Some("42"));
    assert_eq!(admitted.report.payload, "live");
    assert!(received.try_recv().is_err());
}
