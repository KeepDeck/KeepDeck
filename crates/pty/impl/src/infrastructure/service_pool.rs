//! Only the session table owns a pool. Waiting for one service must not
//! block unrelated launches or hold the table's process lock.
use super::service_process::ServiceProcess;
use crate::domain::wire::SharedService;
use keepdeck_pty::PtySpec;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, TryLockError, Weak};

type Groups = HashMap<(SharedService, String), Weak<Mutex<Group>>>;

#[derive(Default)]
pub(super) struct Pool {
    closing: AtomicBool,
    groups: Mutex<Groups>,
}

#[derive(Default)]
struct Group {
    current: Option<ServiceProcess>,
    generation: u64,
    users: usize,
}

/// One open attempt, transferred to its PTY on success. A late exit of a
/// client of a dead server cannot release a replacement's process.
pub(super) struct Lease {
    group: Arc<Mutex<Group>>,
    generation: u64,
}

impl Pool {
    pub(super) fn attach(
        &self,
        plan: &SharedService,
        client: &mut PtySpec,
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
                let group = Arc::new(Mutex::new(Group::default()));
                *slot = Arc::downgrade(&group);
                group
            })
        };
        let stopped = || self.closing.load(Ordering::Acquire) || cancelled();
        // Another client can be waiting on readiness. A cancelled waiter
        // must neither wait out its timeout nor restart its failed server.
        let mut state = loop {
            if stopped() {
                return Err("service request cancelled".into());
            }
            match group.try_lock() {
                Ok(state) => break state,
                Err(TryLockError::WouldBlock) => {
                    std::thread::sleep(std::time::Duration::from_millis(10))
                }
                Err(TryLockError::Poisoned(_)) => return Err("service group failed".into()),
            }
        };
        if !state.current.as_mut().is_some_and(ServiceProcess::alive) {
            state.current = None;
            // Profile variables are named by the plugin. Resolve them
            // here, so their values never travel over IPC or enter the key.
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
            state.current = Some(ServiceProcess::start(
                &plan.command,
                &plan.args,
                &env,
                cwd,
                &plan.ready,
                &stopped,
            )?);
            state.generation += 1;
            state.users = 0;
        }
        let process = state.current.as_ref().expect("service is ready");
        client.args.splice(
            0..0,
            [plan.client_flag.clone(), process.endpoint().to_owned()],
        );
        if let Some((key, value)) = process.client_env() {
            client.env.push((key.to_owned(), value.to_owned()));
        }
        state.users += 1;
        let generation = state.generation;
        drop(state);
        Ok(Lease { group, generation })
    }

    #[cfg(test)]
    pub(super) async fn wait_for_exit(&self) {
        let group = self
            .groups
            .lock()
            .unwrap()
            .values()
            .next()
            .unwrap()
            .upgrade()
            .unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            while group.lock().unwrap().current.as_mut().unwrap().alive() {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
    }

    pub(super) fn shutdown(&self) {
        self.closing.store(true, Ordering::Release);
        let groups = std::mem::take(&mut *self.groups.lock().expect("service registry"));
        // Share the grace period between groups, just like terminal shutdown.
        std::thread::scope(|scope| {
            for group in groups.into_values().filter_map(|slot| slot.upgrade()) {
                scope.spawn(move || {
                    group.lock().expect("service group").current = None;
                });
            }
        });
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        let mut state = self.group.lock().expect("service group");
        if self.generation == state.generation {
            state.users -= 1;
            if state.users == 0 {
                state.current = None;
            }
        }
    }
}
