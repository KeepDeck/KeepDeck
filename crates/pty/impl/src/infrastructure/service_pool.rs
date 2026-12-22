//! One independently supervised process per built-in plugin. Only the
//! worker owns the child. A late release never needs a lock
//! held during a different generation's handshake.
use super::service_process::{socket_directory, valid_key, ServiceProcess};
use crate::domain::service::{self, Effect, Event, State, Ticket};
use crate::domain::wire::SharedService;
use keepdeck_fsm_runtime::{Effects, Events, Runtime};
use keepdeck_pty::PtySpec;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::thread;
use std::time::Duration;

// Keep a retiring group discoverable until Ended. A weak slot alone could
// vanish during the last lease's Drop, before the previous child was reaped.
type Groups = HashMap<String, Arc<Group>>;

#[derive(Clone, PartialEq, Eq)]
struct ServerRecipe {
    command: String,
    args: Vec<String>,
    key: String,
    env: Vec<(String, String)>,
    inherit_env: Option<Vec<String>>,
    ready: crate::domain::wire::Readiness,
    channel_env: Option<String>,
}

impl From<&SharedService> for ServerRecipe {
    fn from(plan: &SharedService) -> Self {
        Self {
            command: plan.command.clone(),
            args: plan.args.clone(),
            key: plan.key.clone(),
            env: plan.env.clone(),
            inherit_env: plan.inherit_env.clone(),
            ready: plan.ready.clone(),
            channel_env: plan.channel_env.clone(),
        }
    }
}

type Transfers = HashMap<String, Arc<tokio::sync::Notify>>;

#[derive(Default)]
pub(super) struct Pool {
    closing: AtomicBool,
    next: AtomicU64,
    groups: Mutex<Groups>,
    preparations: Mutex<HashMap<(String, String), Option<Lease>>>,
}

struct Group {
    recipe: ServerRecipe,
    transfers: Mutex<Transfers>,
    machine: Runtime<State, Event>,
    worker: Arc<Worker>,
}

/// Private material never enters the machine's observable state.
struct Endpoint {
    generation: u64,
    process: Weak<Mutex<ServiceProcess>>,
    channel: Option<tempfile::TempDir>,
}

#[derive(Default)]
struct Worker {
    closed: AtomicBool,
    stop: AtomicBool,
    thread: Mutex<Option<thread::JoinHandle<()>>>,
    endpoint: Mutex<Option<Endpoint>>,
}

struct Handler {
    worker: Arc<Worker>,
    plan: ServerRecipe,
}

impl Effects<Effect, Event> for Handler {
    fn run(&mut self, effect: Effect, events: &Events<Event>) {
        let worker = self.worker.clone();
        let generation = match effect {
            Effect::Stop(_) => {
                worker.cancel();
                return;
            }
            Effect::Start(generation) => generation,
        };
        let mut slot = worker.thread.lock().expect("service worker");
        if worker.closed.load(Ordering::Acquire) {
            events.send(Event::Ended(generation, "the app is exiting".into()));
            return;
        }
        // Ended is emitted only after the previous tree has been reaped.
        worker.stop.store(false, Ordering::Release);
        let plan = self.plan.clone();
        let target = worker.clone();
        let sender = events.clone();
        let started = thread::Builder::new()
            .name("shared-service".into())
            .spawn(move || {
                let reason = std::panic::catch_unwind(|| target.serve(generation, &plan, &sender))
                    .unwrap_or_else(|_| Err("service worker failed".into()));
                *target.endpoint.lock().expect("service endpoint") = None;
                sender.send(Event::Ended(generation, reason.err().unwrap_or_default()));
            });
        match started {
            Ok(handle) => *slot = Some(handle),
            Err(_) => {
                events.send(Event::Ended(
                    generation,
                    "could not start service worker".into(),
                ));
            }
        }
    }
}

impl Worker {
    fn serve(
        &self,
        generation: u64,
        plan: &ServerRecipe,
        events: &Events<Event>,
    ) -> Result<(), String> {
        let cancelled = || self.stop.load(Ordering::Acquire);
        let mut env = Vec::new();
        for name in plan.inherit_env.iter().flatten() {
            if name.starts_with("KEEPDECK_") || name.is_empty() || name.contains(['=', '\0']) {
                return Err("invalid inherited service variable".into());
            }
            match std::env::var(name) {
                Ok(value) => env.push((name.clone(), value)),
                Err(std::env::VarError::NotPresent) => {}
                Err(_) => return Err("invalid service environment".into()),
            }
        }
        env.extend_from_slice(&plan.env);
        let channel = if let Some(name) = &plan.channel_env {
            if !valid_key(name) {
                return Err("invalid service channel variable".into());
            }
            let directory = socket_directory()?;
            env.push((name.clone(), directory.path().display().to_string()));
            Some(directory)
        } else {
            None
        };
        // A service outlives individual worktrees. It must not inherit the
        // first client's project or keep a removed project as its cwd.
        let root = socket_directory()?;
        let cwd = root.path().to_str().ok_or("invalid service directory")?;
        let process = ServiceProcess::start(
            &plan.command,
            &plan.args,
            &env,
            cwd,
            &plan.ready,
            &cancelled,
        )?;
        let process = Arc::new(Mutex::new(process));
        *self.endpoint.lock().expect("service endpoint") = Some(Endpoint {
            generation,
            process: Arc::downgrade(&process),
            channel,
        });
        if events.send(Event::Ready(generation)) {
            while !cancelled() {
                if !process.lock().expect("service process").alive() {
                    return Err("shared service exited".into());
                }
                thread::park_timeout(Duration::from_millis(200));
            }
        }
        Ok(())
    }

    fn cancel(&self) {
        self.stop.store(true, Ordering::Release);
        if let Some(worker) = self.thread.lock().expect("service worker").as_ref() {
            worker.thread().unpark();
        }
    }

    fn shutdown(&self) {
        self.closed.store(true, Ordering::Release);
        // Serialise with the install of the handle, even if shutdown comes
        // before the runtime first handles Start.
        let mut slot = self.thread.lock().expect("service worker");
        self.stop.store(true, Ordering::Release);
        if let Some(worker) = slot.take() {
            worker.thread().unpark();
            let _ = worker.join();
        }
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        self.worker.shutdown();
    }
}

pub struct Lease {
    group: Arc<Group>,
    ticket: Ticket,
    released: bool,
    transfer: Option<(String, Arc<tokio::sync::Notify>)>,
}

impl Lease {
    /// Recheck at the spawn boundary. The monitor may still be asleep
    /// when a second client arrives just after the server died.
    fn endpoint<T>(
        &self,
        use_endpoint: impl FnOnce(&ServiceProcess, &Endpoint) -> T,
    ) -> Result<T, String> {
        let outcome = self
            .group
            .machine
            .state()
            .borrow()
            .value
            .outcome(self.ticket);
        let generation = outcome.ok_or("service unavailable")??;
        let endpoint = self.group.worker.endpoint.lock().expect("service endpoint");
        let endpoint = endpoint
            .as_ref()
            .filter(|e| e.generation == generation)
            .ok_or("service exited before client startup")?;
        let process = endpoint
            .process
            .upgrade()
            .ok_or("service exited before client startup")?;
        let mut process = process.lock().expect("service process");
        if !process.alive() {
            return Err("service exited before client startup".into());
        }
        Ok(use_endpoint(&process, endpoint))
    }

    /// Return the private address to a trusted native client only.
    pub fn address(&self) -> Result<String, String> {
        self.endpoint(|process, _| process.endpoint().to_owned())
    }

    pub(super) fn prepare(&self, client: &mut PtySpec, plan: &SharedService) -> Result<(), String> {
        self.endpoint(|process, endpoint| {
            let index = plan.client_arg_index.unwrap_or_default();
            // A native adapter's endpoint lives as long as the client it was
            // prepared for, in the same process: only the server's is probed.
            let address = plan
                .client_endpoint
                .as_deref()
                .unwrap_or(process.endpoint());
            client
                .args
                .splice(index..index, [plan.client_flag.clone(), address.to_owned()]);
            if let (Some(name), Some(directory)) = (&plan.channel_env, &endpoint.channel) {
                client
                    .env
                    .push((name.clone(), directory.path().display().to_string()));
            }
            if let Some((name, value)) = process.client_env() {
                client.env.push((name.to_owned(), value.to_owned()));
            }
        })
    }

    // A chain of short-lived clients can hand a server to its next client.
    // Register before spawn so an early exit event cannot race its successor.
    fn transfer(&mut self, key: &str, helper: bool) {
        let mut pending = self.group.transfers.lock().expect("service transfers");
        if let Some(previous) = pending.remove(key) {
            previous.notify_one();
        }
        if helper {
            let signal = Arc::new(tokio::sync::Notify::new());
            pending.insert(key.to_owned(), signal.clone());
            self.transfer = Some((key.to_owned(), signal));
        }
    }

    fn remove_transfer(&mut self) {
        if let Some((key, signal)) = self.transfer.take() {
            let mut pending = self.group.transfers.lock().expect("service transfers");
            if pending
                .get(&key)
                .is_some_and(|next| Arc::ptr_eq(next, &signal))
            {
                pending.remove(&key);
            }
        }
    }

    /// Cleanup of an abandoned preparation is bounded even when the page
    /// disappears before it can request the actual terminal. Whether the
    /// server goes on without this client, as [`Lease::release`] says it; one
    /// kept for the next client does.
    pub(super) async fn finish(self) -> bool {
        if self.transfer.is_some() {
            tokio::spawn(async move {
                if let Some((_, signal)) = &self.transfer {
                    let _ = tokio::time::timeout(Duration::from_secs(5), signal.notified()).await;
                }
                self.release().await;
            });
            true
        } else {
            self.release().await
        }
    }

    /// Called only once the session row exists. A loss before registration
    /// stays observable until release. Stop the exact session, never its pane.
    pub(super) fn on_loss(&self, stop: impl FnOnce() + Send + 'static) {
        let mut states = self.group.machine.state();
        let ticket = self.ticket;
        tokio::spawn(async move {
            let lost = states
                .wait_for(|at| !matches!(at.value.outcome(ticket), Some(Ok(_))))
                .await
                .is_ok_and(|at| matches!(at.value.outcome(ticket), Some(Err(_))));
            if lost {
                log::warn!("shared service exited, stopping its terminal");
                stop();
            }
        });
    }

    /// The delivery thread waits for cleanup before announcing Exited.
    /// Whether a server goes on: this one, for its other clients, or already
    /// the next.
    pub async fn release(mut self) -> bool {
        self.released = true;
        let mut states = self.group.machine.state();
        self.group.machine.send(Event::Release(self.ticket));
        let retired = states.wait_for(|at| at.value.retired(self.ticket)).await;
        retired.map_or(true, |at| at.value.runs())
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        self.remove_transfer();
        if !self.released {
            self.group.machine.send(Event::Release(self.ticket));
        }
    }
}

impl Pool {
    // Registration alone cannot start a server. Only a granted helper can
    // pin its generation. The page releases it at binding or after rollback.
    pub(super) async fn preparation(
        &self,
        plugin: String,
        key: String,
        begin: bool,
    ) -> Result<(), String> {
        if plugin.is_empty() || key.is_empty() {
            return Err("invalid service preparation".into());
        }
        let held = {
            let mut active = self.preparations.lock().expect("service preparations");
            if begin {
                if self.closing.load(Ordering::Acquire) {
                    return Err("the app is exiting".into());
                }
                active.entry((plugin, key)).or_default();
                return Ok(());
            }
            active.remove(&(plugin, key)).flatten()
        };
        if let Some(lease) = held {
            lease.release().await;
        }
        Ok(())
    }

    pub(super) fn drop_preparations(&self) {
        self.preparations
            .lock()
            .expect("service preparations")
            .clear();
    }

    pub(super) async fn attach(
        &self,
        plan: &SharedService,
        client: &PtySpec,
        helper: bool,
        cancelled: impl Fn() -> bool,
    ) -> Result<Lease, String> {
        client
            .cwd
            .as_ref()
            .and_then(|path| path.to_str())
            .filter(|cwd| !cwd.is_empty())
            .ok_or("shared terminal requires a directory")?;
        if let Some(key) = &plan.handoff {
            let id = (plan.plugin.clone(), key.clone());
            let pin = {
                let active = self.preparations.lock().expect("service preparations");
                match active.get(&id) {
                    Some(Some(lease)) => {
                        lease.address()?;
                        false
                    }
                    Some(None) => true,
                    None => false,
                }
            };
            if pin {
                let held = self.acquire(plan, &cancelled).await?;
                let mut active = self.preparations.lock().expect("service preparations");
                let slot = active.get_mut(&id).ok_or("service preparation ended")?;
                slot.get_or_insert(held);
            }
        }
        let mut lease = self.acquire(plan, cancelled).await?;
        if let Some(key) = &plan.handoff {
            let active = self.preparations.lock().expect("service preparations");
            if !active.contains_key(&(plan.plugin.clone(), key.clone())) {
                // Older clients hand off between successive helpers only.
                lease.transfer(key, helper);
            }
        }
        Ok(lease)
    }

    pub(super) async fn acquire(
        &self,
        plan: &SharedService,
        cancelled: impl Fn() -> bool,
    ) -> Result<Lease, String> {
        if plan.plugin.is_empty() || plan.env.iter().any(|(key, _)| !valid_key(key)) {
            return Err("invalid service recipe".into());
        }
        let recipe = ServerRecipe::from(plan);
        let group = {
            let mut groups = self.groups.lock().expect("service registry");
            if self.closing.load(Ordering::Acquire) {
                return Err("the app is exiting".into());
            }
            groups.retain(|_, group| {
                Arc::strong_count(group) > 1 || !group.machine.state().borrow().value.idle()
            });
            if let Some(active) = groups.get(&plan.plugin) {
                if active.recipe != recipe {
                    return Err("this plugin already has a server with different settings".into());
                }
                active.clone()
            } else {
                let worker = Arc::new(Worker::default());
                let handler = Handler {
                    worker: worker.clone(),
                    plan: recipe.clone(),
                };
                let group = Arc::new(Group {
                    recipe,
                    transfers: Mutex::default(),
                    machine: Runtime::start(
                        State::default(),
                        service::update,
                        service::work,
                        handler,
                    ),
                    worker,
                });
                groups.insert(plan.plugin.clone(), group.clone());
                group
            }
        };
        let ticket = self.next.fetch_add(1, Ordering::Relaxed);
        let lease = Lease {
            group,
            ticket,
            released: false,
            transfer: None,
        };
        let machine = &lease.group.machine;
        let mut states = machine.state();
        if cancelled() {
            return Err("service request cancelled".into());
        }
        machine.send(Event::Request(ticket));
        // A release may only test for retirement once its request has
        // appeared. Initially an unknown ticket also looks retired.
        drop(
            states
                .wait_for(|at| !at.value.retired(ticket))
                .await
                .map_err(|_| "service manager stopped")?,
        );
        loop {
            if self.closing.load(Ordering::Acquire) || cancelled() {
                lease.release().await;
                return Err("service request cancelled".into());
            }
            if let Some(outcome) = states.borrow_and_update().value.outcome(ticket) {
                outcome?;
                break;
            }
            if let Ok(Err(_)) =
                tokio::time::timeout(Duration::from_millis(10), states.changed()).await
            {
                return Err("service manager stopped".into());
            }
        }
        Ok(lease)
    }

    #[cfg(test)]
    pub(super) async fn wait_for_waiters(&self, n: usize) {
        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                let found = self
                    .groups
                    .lock()
                    .unwrap()
                    .values()
                    .any(|group| group.machine.state().borrow().value.waiting.len() == n);
                if found {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap();
    }

    pub(super) fn shutdown(&self) {
        self.closing.store(true, Ordering::Release);
        self.drop_preparations();
        let groups = std::mem::take(&mut *self.groups.lock().expect("service registry"));
        thread::scope(|scope| {
            for group in groups.into_values() {
                scope.spawn(move || group.worker.shutdown());
            }
        });
    }
}
