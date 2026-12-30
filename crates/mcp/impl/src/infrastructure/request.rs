//! No resource lock during the webview round trip. Take the same owner's
//! lock for the owner action, then independently for reply delivery.
use crate::domain::request::{update, Effect, Event, Grant, State, Step};
use crate::domain::{Method, Operation};
use keepdeck_fsm_runtime::step;
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// The authoritative cell for one caller and resource. The owner must
/// revoke or replace the grant under this lock before changing access.
/// A cached copy periodically refreshed from a watch is not sufficient.
pub type Authority = Arc<Mutex<Option<Grant>>>;

/// Only the trusted owner receives this single-use trigger. The bridge id
/// is for correlation only. Neither arguments nor code can be supplied later.
pub type Execute = Box<dyn FnOnce() -> bool + Send>;
type Action = Box<dyn FnOnce(&Grant) + Send>;
type Ready = Box<dyn FnOnce(u64, Execute) + Send>;

/// Bind the action and its validated arguments when resolving the route.
/// Queue preparation outside the lock. The action itself must perform the
/// immediate read or commit and must not wait for the page or the bridge.
pub struct ProtectedCall {
    pub authority: Authority,
    pub action: Action,
    pub ready: Ready,
}

/// Static Rust routing by MCP wire name. A resolver selects the owner's
/// cell for this tool, the admitted pane and the service path. Arguments
/// can identify the target, never the caller or their permissions. A missing
/// grant on a protected route must never fall back to ordinary dispatch.
pub type ProtectedTools<T = ProtectedCall> =
    BTreeMap<String, Box<dyn Fn(&str, bool, &Value) -> Option<T> + Send + Sync>>;

/// A worker holds the owner's *same* guard alongside its other live facts.
/// Never lock the cell recursively or run asynchronous work in these gates.
pub struct WorkerRequest {
    state: State,
    deadline: Instant,
}

impl WorkerRequest {
    pub fn begin(
        pane: &str,
        session: Option<u64>,
        deadline: Instant,
        held: &std::sync::MutexGuard<'_, Option<Grant>>,
    ) -> Option<Self> {
        let state = park(
            pane,
            session,
            deadline,
            true,
            held.as_ref().cloned().map(Arc::new),
        )?;
        Some(Self { state, deadline })
    }

    fn check(&mut self, gate: Step, held: &std::sync::MutexGuard<'_, Option<Grant>>) -> bool {
        let event = Event::Check {
            step: gate,
            current: held.as_ref(),
            remaining: self.deadline.saturating_duration_since(Instant::now()),
        };
        matches!(
            step(&mut self.state, event, update).as_slice(),
            [Effect::Run(_)]
        )
    }

    /// Permission to start once. The owner must independently check the
    /// original grant before each read or commit after releasing this guard.
    pub fn admit(&mut self, held: &std::sync::MutexGuard<'_, Option<Grant>>) -> bool {
        self.check(Step::Execute, held)
    }

    pub fn finish(
        mut self,
        held: &std::sync::MutexGuard<'_, Option<Grant>>,
        send: impl FnOnce() -> bool,
    ) -> bool {
        self.check(Step::Deliver, held) && send()
    }
}

fn park(
    pane: &str,
    session: Option<u64>,
    deadline: Instant,
    protected: bool,
    grant: Option<Arc<Grant>>,
) -> Option<State> {
    let mut state = State::New;
    let begin = Event::Begin {
        pane,
        session,
        protected,
        remaining: deadline.saturating_duration_since(Instant::now()),
        grant,
    };
    (step(&mut state, begin, update) == [Effect::Park]).then_some(state)
}

struct Slot {
    state: State,
    action: Option<Action>,
}

/// The one id rule both sides apply: a string, or an INTEGER-VALUED number
/// within ±(2^53−1) — the range every JSON parser preserves exactly —
/// emitted as an integer. The value test, not the token class: serde keeps
/// `1e2` as a float where JSON.parse yields the integer 100, so filtering
/// on serde's integer types alone made the two sides answer the same
/// request with different ids (round-2 finding).
///
/// Integer tokens are read as integers and never routed through f64 —
/// exactness there must not depend on a float parser. Float-syntax tokens
/// have no other route, which is why this crate enables serde_json's
/// `float_roundtrip` (see Cargo.toml): without it that parser is not
/// correctly rounded, and ids like `9007199254740991.0` land one ULP away
/// from what JSON.parse produces.
pub fn echoable_id(id: Value) -> Option<Value> {
    const SAFE_MAX: i64 = 9_007_199_254_740_991;
    let echo = |value: i64| Value::from(value);
    match id {
        Value::String(_) => Some(id),
        Value::Number(ref n) => {
            if let Some(value) = n.as_i64() {
                return (-SAFE_MAX..=SAFE_MAX).contains(&value).then(|| echo(value));
            }
            if let Some(value) = n.as_u64() {
                return (value <= SAFE_MAX as u64).then(|| echo(value as i64));
            }
            n.as_f64()
                .filter(|f| f.fract() == 0.0 && f.abs() <= SAFE_MAX as f64)
                .map(|f| echo(f as i64))
        }
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RequestError {
    Parse,
    InvalidRequest,
    InvalidParams,
    Denied,
}

pub struct Request {
    slot: Arc<Mutex<Slot>>,
    ready: Option<Ready>,
    authority: Option<Authority>,
    deadline: Instant,
}

impl Request {
    pub fn begin(
        tools: &ProtectedTools,
        line: &str,
        pane: &str,
        session: Option<u64>,
        via_service: bool,
        deadline: Instant,
    ) -> Result<Self, RequestError> {
        let frame: Value = serde_json::from_str(line).map_err(|_| RequestError::Parse)?;
        // Reject uncorrelatable requests before a protected resolver can see
        // their arguments. The notification path never parks a request.
        echoable_id(frame["id"].clone()).ok_or(RequestError::InvalidRequest)?;
        let method = frame["method"]
            .as_str()
            .ok_or(RequestError::InvalidRequest)?;
        let call = match Method::parse(method) {
            Ok(Method::Tools(Operation::Call)) => {
                let params = &frame["params"];
                let name = params["name"].as_str().ok_or(RequestError::InvalidParams)?;
                match tools.get(name) {
                    Some(resolve) => Some(
                        resolve(pane, via_service, &params["arguments"])
                            .ok_or(RequestError::Denied)?,
                    ),
                    None => None,
                }
            }
            _ => None,
        };
        let (authority, action, ready) = match call {
            Some(call) => (Some(call.authority), Some(call.action), Some(call.ready)),
            None => (None, None, None),
        };
        let grant = match &authority {
            Some(owner) => owner
                .try_lock()
                .map_err(|_| RequestError::Denied)?
                .clone()
                .map(Arc::new),
            None => None,
        };
        let state = park(pane, session, deadline, authority.is_some(), grant)
            .ok_or(RequestError::Denied)?;
        Ok(Self {
            slot: Arc::new(Mutex::new(Slot { state, action })),
            ready,
            authority,
            deadline,
        })
    }

    /// Take under the pending-table lock, invoke after releasing it. Only
    /// the pending request owns the slot. An abandoned trigger retains
    /// neither the action nor the grant, even if the owner queues it forever.
    pub fn take_owner(&mut self, id: u64) -> Option<impl FnOnce() + Send + 'static> {
        let ready = self.ready.take()?;
        let owner = Arc::downgrade(self.authority.as_ref()?);
        let pending = Arc::downgrade(&self.slot);
        let deadline = self.deadline;
        let execute = move || {
            let Some(owner) = owner.upgrade() else {
                return false;
            };
            let Ok(locked) = owner.try_lock() else {
                return false;
            };
            let Some(grant) = locked.as_ref() else {
                return false;
            };
            let Some(slot) = pending.upgrade() else {
                return false;
            };
            let Ok(mut slot) = slot.try_lock() else {
                return false;
            };
            let event = Event::Check {
                step: Step::Execute,
                current: Some(grant),
                remaining: deadline.saturating_duration_since(Instant::now()),
            };
            if step(&mut slot.state, event, update) != [Effect::Run(Step::Execute)] {
                return false;
            }
            let Some(action) = slot.action.take() else {
                return false;
            };
            action(grant);
            true
        };
        Some(move || ready(id, Box::new(execute)))
    }

    /// The request is consumed even on denial. Only an immediate effect
    /// belongs here, never a queued job or a permission for a later write.
    pub fn finish(self, deliver: impl FnOnce() -> bool) -> bool {
        self.finish_at(Instant::now, deliver)
    }

    fn finish_at(self, now: impl FnOnce() -> Instant, deliver: impl FnOnce() -> bool) -> bool {
        // Never wait behind a running owner or deliver its premature reply.
        let Ok(slot) = Arc::try_unwrap(self.slot) else {
            return false;
        };
        let Ok(mut slot) = slot.into_inner() else {
            return false;
        };
        let locked = match &self.authority {
            Some(owner) => match owner.try_lock() {
                Ok(guard) => Some(guard),
                Err(_) => return false,
            },
            None => None,
        };
        let complete = Event::Check {
            step: Step::Deliver,
            current: locked.as_deref().and_then(Option::as_ref),
            remaining: self.deadline.saturating_duration_since(now()),
        };
        let delivered =
            step(&mut slot.state, complete, update) == [Effect::Run(Step::Deliver)] && deliver();
        drop(locked);
        delivered
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    const CALL: &str = r#"{"id":1,"method":"tools/call","params":{"name":"read","arguments":{"role":"lead","team":"other","generation":7}}}"#;

    #[test]
    fn worker_admission_and_delivery_share_the_live_guard_without_recursive_locking() {
        let cell = Mutex::new(Some(grant()));
        let mut held = cell.lock().unwrap();
        let limit = Instant::now() + Duration::from_secs(10);
        let begin = || WorkerRequest::begin("pane", Some(8), limit, &held).unwrap();
        assert!(!begin().finish(&held, || panic!()));
        assert!(WorkerRequest::begin("pane", Some(8), Instant::now(), &held).is_none());
        let mut request = begin();
        assert!(request.admit(&held));
        assert!(request.finish(&held, || true));
        let mut replay = begin();
        assert!(replay.admit(&held));
        assert!(!replay.admit(&held));
        let mut stale = begin();
        assert!(stale.admit(&held));
        held.as_mut().unwrap().generation += 1;
        assert!(!stale.finish(&held, || panic!()));
    }

    fn grant() -> Grant {
        Grant {
            pane: "pane".into(),
            session: 8,
            workspace: "workspace".into(),
            instance: "instance".into(),
            team: "team".into(),
            role: "member".into(),
            role_id: Some("review".into()),
            resource: "file".into(),
            generation: 7,
        }
    }

    fn tools(owner: &Authority) -> (ProtectedTools, Arc<AtomicUsize>) {
        let owner = owner.clone();
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = calls.clone();
        let mut tools = ProtectedTools::new();
        tools.insert(
            "read".into(),
            Box::new(move |_, service, _| {
                let check = owner.clone();
                let count = counter.clone();
                (!service).then(|| ProtectedCall {
                    authority: owner.clone(),
                    action: Box::new(move |subject| {
                        assert!(check.try_lock().is_err());
                        assert_eq!(subject, &grant());
                        count.fetch_add(1, Ordering::Relaxed);
                    }),
                    ready: Box::new(|_, execute| {
                        execute();
                    }),
                })
            }),
        );
        (tools, calls)
    }

    fn deadline() -> Instant {
        Instant::now() + Duration::from_secs(30)
    }

    #[test]
    fn invalid_ids_never_reach_a_protected_resolver() {
        let mut routes = ProtectedTools::default();
        routes.insert(
            "read".into(),
            Box::new(|_, _, _| panic!("invalid call reached owner")),
        );
        for id in ["true", "[]", "{}", "0.5", "9007199254740992", "null"] {
            let frame = CALL.replacen("\"id\":1", &format!("\"id\":{id}"), 1);
            let result = Request::begin(&routes, &frame, "pane", Some(8), false, deadline());
            assert_eq!(result.err(), Some(RequestError::InvalidRequest));
        }
    }

    #[test]
    fn protected_route_requires_the_owners_grant_for_this_terminal() {
        let owner = Arc::new(Mutex::new(None));
        let (tools, _) = tools(&owner);
        let begin = |pane, session, service| {
            Request::begin(&tools, CALL, pane, session, service, deadline())
        };
        assert!(begin("pane", Some(8), false).is_err());
        let list = r#"{"id":2,"method":"tools/list"}"#;
        assert!(Request::begin(&tools, list, "pane", None, true, deadline())
            .unwrap()
            .finish(|| true));
        *owner.lock().unwrap() = Some(grant());
        assert!(begin("pane", Some(8), true).is_err());
        assert!(begin("another", Some(8), false).is_err());
        assert!(begin("pane", None, false).is_err());
        assert!(begin("pane", Some(9), false).is_err());
        assert!(begin("pane", Some(8), false).is_ok());
    }

    #[test]
    fn every_change_of_identity_or_access_cancels_the_effect() {
        for change in [
            None,
            Some(Grant {
                pane: "other".into(),
                ..grant()
            }),
            Some(Grant {
                session: 9,
                ..grant()
            }),
            Some(Grant {
                workspace: "other".into(),
                ..grant()
            }),
            Some(Grant {
                instance: "other".into(),
                ..grant()
            }),
            Some(Grant {
                team: "other".into(),
                ..grant()
            }),
            Some(Grant {
                role: "lead".into(),
                ..grant()
            }),
            Some(Grant {
                role_id: None,
                ..grant()
            }),
            Some(Grant {
                resource: "other".into(),
                ..grant()
            }),
        ] {
            let owner = Arc::new(Mutex::new(Some(grant())));
            let (tools, calls) = tools(&owner);
            let mut request =
                Request::begin(&tools, CALL, "pane", Some(8), false, deadline()).unwrap();
            let execute = request.take_owner(1).unwrap();
            *owner.lock().unwrap() = change;
            execute();
            assert_eq!(calls.load(Ordering::Relaxed), 0);
            assert!(!request.finish(|| panic!("stale grant delivered")));
        }
    }

    #[test]
    fn effect_runs_under_the_owners_lock_or_not_at_all() {
        let owner = Arc::new(Mutex::new(Some(grant())));
        let (tools, calls) = tools(&owner);
        let begin = || Request::begin(&tools, CALL, "pane", Some(8), false, deadline());
        let mut request = begin().unwrap();
        request.take_owner(1).unwrap()();
        assert!(request.finish(|| owner.try_lock().is_err()));
        let mut request = begin().unwrap();
        let _held = owner.lock().unwrap();
        assert!(begin().is_err());
        request.take_owner(2).unwrap()();
        assert_eq!(calls.load(Ordering::Relaxed), 1);
        assert!(!request.finish(|| panic!("owner busy")));
    }

    #[test]
    fn deadline_applies_at_admission_and_at_the_effect_even_before_abandon() {
        let owner = Arc::new(Mutex::new(Some(grant())));
        let (tools, calls) = tools(&owner);
        let end = deadline();
        let begin = |at| Request::begin(&tools, CALL, "pane", Some(8), false, at);
        assert!(begin(Instant::now()).is_err());
        let mut expired = begin(end).unwrap();
        expired.deadline = Instant::now();
        expired.take_owner(1).unwrap()();
        assert_eq!(calls.load(Ordering::Relaxed), 0);
        let tick = Duration::from_nanos(1);
        for now in [end - tick, end, end + tick] {
            let mut request = begin(end).unwrap();
            request.take_owner(2).unwrap()();
            assert_eq!(
                request.finish_at(
                    || now,
                    || {
                        assert!(now < end);
                        true
                    }
                ),
                now < end
            );
        }
    }
}
