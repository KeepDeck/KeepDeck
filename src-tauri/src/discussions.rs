//! Rust only. The source owner authorizes one operation on an exact target
//! before queuing work. Never accept a caller, a grant or an author over IPC.
use crate::forgotten::{Gate, Source};
use crate::session_machine::Tag;
use keepdeck_discussions::{Authority, Store, Subject};
use keepdeck_discussions_api::{anchor::Anchor, Failure, Operation, Reply, Request, Target};
use keepdeck_fsm_runtime::At;
use keepdeck_git_operations::infrastructure::review::ReviewFile;
use keepdeck_lifecycle::domain::machine::{start::Slot, LaunchOwner, SessionState, State};
use keepdeck_lifecycle_api::{PaneId, SessionId, TeamId, WorkspaceId};
use keepdeck_mcp_connections::ResourceGrant;
use keepdeck_pty_sessions::domain::sessions::Sessions;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;
use tokio::sync::watch;

#[cfg(test)]
mod tests;

type Current = Arc<Mutex<Option<ResourceGrant>>>;

enum Caller {
    User {
        page: u64,
    },
    Agent {
        original: ResourceGrant,
        current: Current,
    },
}

#[derive(PartialEq, Eq)]
struct Identity {
    subject: Subject,
    page: u64,
    root: u64,
    team: Option<u64>,
}

/// Each approval has its own cell. The owner must drop this handle on
/// cancellation and before replacing the resource, rights or activation.
/// A later approval can never re-enable a ticket already in the queue.
#[must_use]
pub struct Revocation(Arc<Mutex<bool>>);

impl Drop for Revocation {
    fn drop(&mut self) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = false;
    }
}

pub struct Ticket {
    home: Arc<()>,
    caller: Caller,
    identity: Identity,
    deadline: Instant,
    active: Arc<Mutex<bool>>,
    operation: Operation,
}

enum Grant {
    Approved(Box<Ticket>),
    Cleanup(Operation),
}

#[derive(Clone)]
struct Access {
    home: Arc<()>,
    gate: Gate,
    lifecycle: watch::Receiver<At<State>>,
    sessions: watch::Receiver<At<Sessions<Tag>>>,
}

// These reads pin the publications only for a synchronous store step.
// No lookups, awaits or callbacks into either machine while held.
struct Live<'a> {
    _state: watch::Ref<'a, At<State>>,
    _sessions: Option<watch::Ref<'a, At<Sessions<Tag>>>>,
    _grant: Option<MutexGuard<'a, Option<ResourceGrant>>>,
}

impl Access {
    fn live<'a>(&'a self, caller: &'a Caller, target: &Target) -> Option<(Identity, Live<'a>)> {
        let resource = &target.resource;
        let mut source = Source::from(resource.workspace.as_str());
        let mut grant = None;
        let mut pane = None;
        let mut team = None;
        if let Caller::Agent { original, current } = caller {
            let held = current.try_lock().ok()?;
            if held.as_ref()? != original
                || original.workspace != resource.workspace
                || original.instance != resource.instance
                || original.resource.is_empty()
            {
                return None;
            }
            let id = PaneId::parse(&original.pane)?;
            if id.to_string() != original.pane {
                return None;
            }
            pane = Some(id);
            team = Some(TeamId(original.team.clone()));
            source.team = Some(original.team.clone());
            source.pane = Some(original.pane.clone());
            grant = Some(held);
        }
        // Gate itself reads lifecycle. Ask it before taking a watch read,
        // then check the forgotten set again in the pinned publication.
        self.gate.admit(&source).ok()?;
        let state = self.lifecycle.borrow();
        self.lifecycle.has_changed().ok()?;
        let workspace = WorkspaceId(resource.workspace.clone());
        let machine = &state.value;
        if machine
            .forgotten
            .source(&workspace, team.as_ref(), pane.as_ref())
        {
            return None;
        }
        let root = machine.live_roots().0.get(&workspace)?;
        if root.instance != resource.instance {
            return None;
        }
        let mut sessions = None;
        let (subject, generation) = match caller {
            Caller::User { page } => {
                if *page != machine.page {
                    return None;
                }
                (Subject::User, None)
            }
            Caller::Agent { original, .. } => {
                let pane = pane?;
                let team = team?;
                let fact = machine.starts.facts.as_ref()?.panes.get(&pane)?;
                let id = SessionId(original.session);
                let session = machine.sessions.get(&id)?;
                let owner = LaunchOwner::Pane { pane };
                let rows = self.sessions.borrow();
                self.sessions.has_changed().ok()?;
                let tag = rows.value.live_tag(original.session)?;
                if fact.workspace != workspace
                    || fact.instance != resource.instance
                    || fact.team != team
                    || !matches!(fact.slot, Slot::Live {session, ..} if session == id)
                    || session.workspace.as_ref() != Some(&workspace)
                    || session.owner != owner
                    || session.state != SessionState::Live
                    || tag.owner != owner
                    || Some(tag.attempt) != session.attempt
                {
                    return None;
                }
                sessions = Some(rows);
                let assignment_uuid = machine.assignment_uuid(pane)?.to_owned();
                (
                    Subject::Agent { assignment_uuid },
                    Some(root.teams.get(&team)?.generation),
                )
            }
        };
        let identity = Identity {
            subject,
            page: machine.page,
            root: root.directory.generation,
            team: generation,
        };
        Some((
            identity,
            Live {
                _state: state,
                _sessions: sessions,
                _grant: grant,
            },
        ))
    }
}

impl Authority for Access {
    type Grant = Grant;
    type Guard<'a> = Option<(MutexGuard<'a, bool>, Live<'a>)>;

    fn lock<'a>(
        &'a self,
        grant: &'a Grant,
        operation: &Operation,
    ) -> Option<(Subject, Self::Guard<'a>)> {
        match (grant, operation) {
            (Grant::Cleanup(expected), Operation::ForgetWorkspace { .. })
                if expected == operation =>
            {
                Some((Subject::Lifecycle, None))
            }
            (Grant::Approved(ticket), Operation::Draft { target, .. })
                if Arc::ptr_eq(&self.home, &ticket.home) && &ticket.operation == operation =>
            {
                let active = ticket.active.lock().ok()?;
                if !*active {
                    return None;
                }
                let (now, live) = self.live(&ticket.caller, target)?;
                if now != ticket.identity || Instant::now() >= ticket.deadline {
                    return None;
                }
                Some((now.subject, Some((active, live))))
            }
            _ => None,
        }
    }
}

#[derive(Clone)]
pub struct Discussions {
    access: Access,
    store: Arc<Mutex<Result<Store<Access>, Failure>>>,
}

impl Discussions {
    pub(crate) fn open(
        path: PathBuf,
        gate: Gate,
        lifecycle: watch::Receiver<At<State>>,
        sessions: watch::Receiver<At<Sessions<Tag>>>,
    ) -> Self {
        let access = Access {
            home: Arc::new(()),
            gate,
            lifecycle,
            sessions,
        };
        let store = Store::open(&path, access.clone());
        if store.is_err() {
            log::error!("discussions store unavailable");
        }
        Self {
            access,
            store: Arc::new(Mutex::new(store)),
        }
    }

    /// The trusted user action on the page authorized by the source owner.
    pub fn user(
        &self,
        page: u64,
        target: Target,
        request: Request,
        deadline: Instant,
    ) -> Result<(Ticket, Revocation), Failure> {
        self.approve(Caller::User { page }, target, request, deadline)
    }

    /// The resolver must bind its opaque resource key to this exact target
    /// and request, and advance generation under current before any change.
    /// Call outside the MCP action lock, before waiting for a worker.
    pub fn agent(
        &self,
        original: ResourceGrant,
        current: Current,
        target: Target,
        request: Request,
        deadline: Instant,
    ) -> Result<(Ticket, Revocation), Failure> {
        self.approve(
            Caller::Agent { original, current },
            target,
            request,
            deadline,
        )
    }

    fn approve(
        &self,
        caller: Caller,
        target: Target,
        request: Request,
        deadline: Instant,
    ) -> Result<(Ticket, Revocation), Failure> {
        let identity = self.access.live(&caller, &target).ok_or(Failure::Denied)?.0;
        if Instant::now() >= deadline {
            return Err(Failure::Denied);
        }
        let active = Arc::new(Mutex::new(true));
        let ticket = Ticket {
            home: self.access.home.clone(),
            caller,
            identity,
            deadline,
            active: active.clone(),
            operation: Operation::Draft {
                target: Box::new(target),
                request,
            },
        };
        Ok((ticket, Revocation(active)))
    }

    /// On a blocking worker, with the file reopened on the authorized
    /// checkout at save time. Deliver must be a nonblocking, nonreentrant
    /// response sink. Release the revocation handle outside the sink.
    pub fn execute_git(
        &self,
        ticket: Ticket,
        file: &ReviewFile,
        deliver: impl FnOnce(Result<Reply, Failure>),
    ) -> Result<(), Failure> {
        let Operation::Draft { target, request } = &ticket.operation else {
            return Err(Failure::Denied);
        };
        if &target.resource.source != file.source() || target.presentation != file.presentation() {
            return Err(Failure::Denied);
        }
        if let Request::Create {
            anchor: Some(anchor),
            ..
        } = request
        {
            let Anchor::GitV1(selection) = anchor else {
                return Err(Failure::Denied);
            };
            let confirmed = file
                .capture(
                    &target.presentation,
                    selection.side,
                    selection.lines.clone(),
                )
                .map_err(|_| Failure::Denied)?;
            if &confirmed != anchor {
                return Err(Failure::Denied);
            }
        }
        self.execute(Grant::Approved(Box::new(ticket)), deliver)
    }

    fn execute(
        &self,
        grant: Grant,
        deliver: impl FnOnce(Result<Reply, Failure>),
    ) -> Result<(), Failure> {
        let op = match &grant {
            Grant::Approved(ticket) => &ticket.operation,
            Grant::Cleanup(op) => op,
        };
        let mut held = self.store.lock().map_err(|_| Failure::Unavailable)?;
        held.as_mut().map_err(|e| *e)?.execute(&grant, op, deliver)
    }

    pub(crate) fn forget(&self, workspace: &str) -> Result<(), String> {
        let grant = Grant::Cleanup(Operation::ForgetWorkspace {
            workspace: workspace.to_owned(),
        });
        let mut removed = false;
        let result = self.execute(grant, |answer| removed = answer == Ok(Reply::Forgotten));
        if result.is_ok() && removed {
            Ok(())
        } else {
            Err("unavailable".into())
        }
    }
}
