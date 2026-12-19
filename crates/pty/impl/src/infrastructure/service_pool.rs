//! Only the session table owns a pool. Waiting for one service must not
//! block unrelated launches or hold the table's process lock.
use super::service_process::ServiceProcess;
use crate::domain::wire::SharedService;
use keepdeck_pty::PtySpec;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};

#[derive(Default)]
pub(super) struct Pool(Mutex<Registry>);

#[derive(Default)]
struct Registry {
    closing: bool,
    groups: HashMap<(SharedService, String), Weak<Mutex<Group>>>,
}

#[derive(Default)]
struct Group {
    closing: bool,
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
    ) -> Result<Lease, String> {
        let cwd = client
            .cwd
            .as_ref()
            .and_then(|path| path.to_str())
            .filter(|cwd| !cwd.is_empty())
            .ok_or("shared terminal requires a directory")?;
        let group = {
            let mut registry = self.0.lock().expect("service registry");
            if registry.closing {
                return Err("the app is exiting".into());
            }
            registry.groups.retain(|_, slot| slot.strong_count() > 0);
            let slot = registry
                .groups
                .entry((plan.clone(), cwd.to_owned()))
                .or_default();
            slot.upgrade().unwrap_or_else(|| {
                let group = Arc::new(Mutex::new(Group::default()));
                *slot = Arc::downgrade(&group);
                group
            })
        };
        let mut state = group.lock().expect("service group");
        if state.closing {
            return Err("the app is exiting".into());
        }
        if !state.current.as_mut().is_some_and(ServiceProcess::alive) {
            state.current = None;
            state.current = Some(ServiceProcess::start(
                &plan.command,
                &plan.args,
                &plan.env,
                cwd,
                &plan.ready,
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

    pub(super) fn shutdown(&self) {
        let groups = {
            let mut registry = self.0.lock().expect("service registry");
            registry.closing = true;
            std::mem::take(&mut registry.groups)
        };
        for group in groups.into_values().filter_map(|slot| slot.upgrade()) {
            let mut state = group.lock().expect("service group");
            state.closing = true;
            state.current = None;
        }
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
