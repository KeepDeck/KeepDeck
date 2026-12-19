//! One independently supervised process per compatibility group. Only the
//! worker owns the child. A late release never needs a lock
//! held during a different generation's handshake.
use super::service_process::ServiceProcess;
use crate::domain::service::{self, Effect, Event, State, Ticket};
use crate::domain::wire::SharedService;
use keepdeck_fsm_runtime::{Effects, Events, Runtime};
use keepdeck_pty::PtySpec;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::thread;
use std::time::Duration;

type Groups = HashMap<(SharedService, String), Weak<Group>>;

#[derive(Default)]
pub(super) struct Pool {
    closing: AtomicBool,
    next: AtomicU64,
    groups: Mutex<Groups>,
}

struct Group {
    machine: Runtime<State, Event>,
    worker: Arc<Worker>,
}

/// Private material never enters the machine's observable state.
struct Endpoint {
    generation: u64,
    process: Weak<Mutex<ServiceProcess>>,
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
    plan: SharedService,
    cwd: String,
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
        let (plan, cwd) = (self.plan.clone(), self.cwd.clone());
        let target = worker.clone();
        let sender = events.clone();
        let started = thread::Builder::new()
            .name("shared-service".into())
            .spawn(move || {
                let reason =
                    std::panic::catch_unwind(|| target.serve(generation, &plan, &cwd, &sender))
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
        plan: &SharedService,
        cwd: &str,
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

pub(super) struct Lease {
    group: Arc<Group>,
    ticket: Ticket,
    released: bool,
}

impl Lease {
    /// Recheck at the spawn boundary. The monitor may still be asleep
    /// when a second client arrives just after the server died.
    pub(super) fn prepare(&self, client: &mut PtySpec, flag: &str) -> Result<(), String> {
        let outcome = self
            .group
            .machine
            .state()
            .borrow()
            .value
            .outcome(self.ticket);
        let generation = outcome.ok_or("service unavailable")??;
        let endpoint = self.group.worker.endpoint.lock().expect("service endpoint");
        let process = endpoint
            .as_ref()
            .filter(|e| e.generation == generation)
            .and_then(|e| e.process.upgrade())
            .ok_or("service exited before client startup")?;
        let mut process = process.lock().expect("service process");
        if !process.alive() {
            return Err("service exited before client startup".into());
        }
        client
            .args
            .splice(0..0, [flag.to_owned(), process.endpoint().to_owned()]);
        if let Some((name, value)) = process.client_env() {
            client.env.push((name.to_owned(), value.to_owned()));
        }
        Ok(())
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
    pub(super) async fn release(mut self) {
        self.released = true;
        let mut states = self.group.machine.state();
        self.group.machine.send(Event::Release(self.ticket));
        drop(states.wait_for(|at| at.value.retired(self.ticket)).await);
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        if !self.released {
            self.group.machine.send(Event::Release(self.ticket));
        }
    }
}

impl Pool {
    pub(super) async fn attach(
        &self,
        plan: &SharedService,
        client: &PtySpec,
        cancelled: impl Fn() -> bool,
    ) -> Result<Lease, String> {
        let cwd = client
            .cwd
            .as_ref()
            .and_then(|path| path.to_str())
            .filter(|cwd| !cwd.is_empty())
            .ok_or("shared terminal requires a directory")?;
        let group = {
            let mut groups = self.groups.lock().expect("service registry");
            if self.closing.load(Ordering::Acquire) {
                return Err("the app is exiting".into());
            }
            groups.retain(|_, slot| slot.strong_count() > 0);
            let slot = groups.entry((plan.clone(), cwd.to_owned())).or_default();
            slot.upgrade().unwrap_or_else(|| {
                let worker = Arc::new(Worker::default());
                let handler = Handler {
                    worker: worker.clone(),
                    plan: plan.clone(),
                    cwd: cwd.to_owned(),
                };
                let group = Arc::new(Group {
                    machine: Runtime::start(
                        State::default(),
                        service::update,
                        service::work,
                        handler,
                    ),
                    worker,
                });
                *slot = Arc::downgrade(&group);
                group
            })
        };
        let ticket = self.next.fetch_add(1, Ordering::Relaxed);
        let lease = Lease {
            group,
            ticket,
            released: false,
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
                    .filter_map(Weak::upgrade)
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
        let groups = std::mem::take(&mut *self.groups.lock().expect("service registry"));
        thread::scope(|scope| {
            for group in groups.into_values().filter_map(|slot| slot.upgrade()) {
                scope.spawn(move || group.worker.shutdown());
            }
        });
    }
}
