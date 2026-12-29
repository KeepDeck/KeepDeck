//! No resource lock during the webview round trip. Take the same owner's
//! lock again across the domain decision and the nonblocking effect.
use crate::domain::request::{update, Effect, Event, Grant, State};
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

/// Static Rust routing by MCP wire name. A resolver selects the owner's
/// cell for this tool, the admitted pane and the service path. Arguments
/// can identify the target, never the caller or their permissions. A missing
/// grant on a protected route must never fall back to ordinary dispatch.
pub type ProtectedTools =
    BTreeMap<String, Box<dyn Fn(&str, bool, &Value) -> Option<Authority> + Send + Sync>>;

pub struct Request {
    state: State,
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
    ) -> Option<Self> {
        let authority = if tools.is_empty() {
            None
        } else {
            let frame: Value = serde_json::from_str(line).ok()?;
            match frame["method"].as_str().and_then(|m| Method::parse(m).ok()) {
                Some(Method::Tools(Operation::Call)) => {
                    let params = &frame["params"];
                    match tools.get(params["name"].as_str()?) {
                        Some(resolve) => Some(resolve(pane, via_service, &params["arguments"])?),
                        None => None,
                    }
                }
                _ => None,
            }
        };
        let grant = match &authority {
            Some(owner) => owner.try_lock().ok()?.clone().map(Box::new),
            None => None,
        };
        let mut state = State::New;
        let begin = Event::Begin {
            pane,
            session,
            protected: authority.is_some(),
            remaining: deadline.saturating_duration_since(Instant::now()),
            grant,
        };
        if step(&mut state, begin, update) != [Effect::Park] {
            return None;
        }
        Some(Self {
            state,
            authority,
            deadline,
        })
    }

    /// The request is consumed even on denial. Only an immediate effect
    /// belongs here, never a queued job or a permission for a later write.
    pub fn finish(self, deliver: impl FnOnce() -> bool) -> bool {
        self.finish_at(Instant::now, deliver)
    }

    fn finish_at(mut self, now: impl FnOnce() -> Instant, deliver: impl FnOnce() -> bool) -> bool {
        let locked = match &self.authority {
            Some(owner) => match owner.try_lock() {
                Ok(guard) => Some(guard),
                Err(_) => return false,
            },
            None => None,
        };
        let complete = Event::Complete {
            current: locked.as_deref().and_then(Option::as_ref),
            remaining: self.deadline.saturating_duration_since(now()),
        };
        let delivered = step(&mut self.state, complete, update) == [Effect::Deliver] && deliver();
        drop(locked);
        delivered
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    const CALL: &str = r#"{"id":1,"method":"tools/call","params":{"name":"read","arguments":{"role":"lead","team":"other","generation":7}}}"#;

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

    fn tools(owner: &Authority) -> ProtectedTools {
        let owner = owner.clone();
        let mut tools = ProtectedTools::new();
        tools.insert(
            "read".into(),
            Box::new(move |_, service, _| (!service).then(|| owner.clone())),
        );
        tools
    }

    fn deadline() -> Instant {
        Instant::now() + Duration::from_secs(30)
    }

    #[test]
    fn protected_route_requires_the_owners_grant_for_this_terminal() {
        let owner = Arc::new(Mutex::new(None));
        let tools = tools(&owner);
        let begin = |pane, session, service| {
            Request::begin(&tools, CALL, pane, session, service, deadline())
        };
        assert!(begin("pane", Some(8), false).is_none());
        let list = r#"{"id":2,"method":"tools/list"}"#;
        assert!(Request::begin(&tools, list, "pane", None, true, deadline())
            .unwrap()
            .finish(|| true));
        *owner.lock().unwrap() = Some(grant());
        assert!(begin("pane", Some(8), true).is_none());
        assert!(begin("another", Some(8), false).is_none());
        assert!(begin("pane", None, false).is_none());
        assert!(begin("pane", Some(9), false).is_none());
        assert!(begin("pane", Some(8), false).is_some());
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
            let request =
                Request::begin(&tools(&owner), CALL, "pane", Some(8), false, deadline()).unwrap();
            *owner.lock().unwrap() = change;
            assert!(!request.finish(|| panic!("stale grant delivered")));
        }
    }

    #[test]
    fn effect_runs_under_the_owners_lock_or_not_at_all() {
        let owner = Arc::new(Mutex::new(Some(grant())));
        let tools = tools(&owner);
        let begin = || Request::begin(&tools, CALL, "pane", Some(8), false, deadline());
        let request = begin().unwrap();
        assert!(request.finish(|| owner.try_lock().is_err()));
        let request = begin().unwrap();
        let _held = owner.lock().unwrap();
        assert!(begin().is_none());
        assert!(!request.finish(|| panic!("owner busy")));
    }

    #[test]
    fn deadline_applies_at_admission_and_at_the_effect_even_before_abandon() {
        let owner = Arc::new(Mutex::new(Some(grant())));
        let tools = tools(&owner);
        let end = deadline();
        let begin = |at| Request::begin(&tools, CALL, "pane", Some(8), false, at);
        assert!(begin(Instant::now()).is_none());
        let tick = Duration::from_nanos(1);
        assert!(begin(end).unwrap().finish_at(|| end - tick, || true));
        for now in [end, end + tick] {
            assert!(!begin(end).unwrap().finish_at(|| now, || panic!("expired")));
        }
    }
}
