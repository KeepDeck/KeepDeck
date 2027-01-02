//! Rust only. The source owner authorizes one operation on an exact target
//! before queuing work. Never accept a caller, a grant or an author over IPC.
use crate::forgotten::{Gate, Source};
use crate::session_machine::Tag;
use keepdeck_discussions::{Ack, Authority, Presence, Store, Subject};
use keepdeck_discussions_api::{
    anchor::Anchor, Author, Failure, GitProvenance, Notice, Operation, Presentation, Reply,
    Request, Target,
};
use keepdeck_fsm_runtime::At;
use keepdeck_git::checkout::Checkout;
use keepdeck_git_operations::infrastructure::review::{identify, ReviewFile, Selection};
use keepdeck_git_operations::infrastructure::review_access::{Held, ReviewAccess};
use keepdeck_lifecycle::domain::machine::{start::Slot, LaunchOwner, SessionState, State};
use keepdeck_lifecycle_api::{PaneId, SessionId, TeamId, WorkspaceId};
use keepdeck_mcp_connections::ResourceGrant;
use keepdeck_pty_sessions::domain::sessions::Sessions;
use std::cell::OnceCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;
use tokio::sync::watch;

pub(crate) mod bridge;
pub(crate) mod input;
pub mod mail;
pub(crate) mod mcp;
pub(crate) mod review;
pub(crate) mod storage;
#[cfg(test)]
mod tests;

type Current = Arc<Mutex<Option<ResourceGrant>>>;

enum Caller {
    User {
        page: u64,
        scope: Option<Box<ReviewAccess>>,
    },
    Agent {
        original: ResourceGrant,
        current: Current,
        // A terminal plugin authenticates one conversation within a shared PTY.
        conversation: Option<Arc<str>>,
    },
}

#[derive(PartialEq, Eq)]
struct Identity {
    subject: Subject,
    page: u64,
    root: u64,
    team: Option<u64>,
    recipients: review::Membership,
}

impl Identity {
    fn matches(&self, approved: &Self, request: &Request) -> bool {
        self.subject == approved.subject
            && self.page == approved.page
            && self.root == approved.root
            && self.team == approved.team
            && (matches!(request, Request::Notify { .. }) || self.recipients == approved.recipients)
    }
}

#[derive(Default)]
struct Activation {
    guard: Mutex<()>,
    cancelled: AtomicBool,
}

/// Each approval has its own cell. The owner must drop this handle on
/// cancellation and before replacing the resource, rights or activation.
/// A later approval can never re-enable a ticket already in the queue.
#[must_use]
pub struct Revocation(Arc<Activation>);

impl Drop for Revocation {
    fn drop(&mut self) {
        let _held = self.0.guard.lock().unwrap_or_else(|e| e.into_inner());
        self.0.cancelled.store(true, Ordering::Release);
    }
}

pub struct Ticket {
    home: Arc<()>,
    caller: Caller,
    identity: Identity,
    deadline: Instant,
    active: Arc<Activation>,
    operation: Operation,
}

type Verify = Box<dyn Fn(&Target, &Request, &AtomicBool) -> Option<()>>;

struct GitAccess {
    checkout: Checkout,
    selection: Selection,
    /// What the request has open, renewed at each gate.
    opened: OnceCell<Rc<ReviewFile>>,
}

impl GitAccess {
    fn file(&self, cancel: &AtomicBool) -> Option<Rc<ReviewFile>> {
        if let Some(file) = self.opened.get() {
            let file = file.clone();
            return file.renew(&self.checkout, &self.selection, cancel).ok();
        }
        let file = ReviewFile::reopen(&self.checkout, &self.selection, cancel).ok()?;
        let _ = self.opened.set(file.clone());
        Some(file)
    }

    fn verify(
        &self,
        target: &Target,
        request: &Request,
        cancel: &AtomicBool,
    ) -> Option<GitProvenance> {
        let file = self.file(cancel)?;
        if &target.resource.source != file.source() || target.presentation != file.presentation() {
            return None;
        }
        if let Request::Create {
            anchor: Some(anchor),
            ..
        } = request
        {
            let Anchor::GitV1(lines) = anchor else {
                return None;
            };
            let confirmed = file
                .capture(&target.presentation, lines.side, lines.lines.clone())
                .ok()?;
            if &confirmed != anchor {
                return None;
            }
        }
        Some(file.provenance().clone())
    }
}

/// Resolved only from the recipient's live authority at dispatch time.
pub enum Destination {
    InApp {
        page: u64,
    },
    Mail {
        pane: String,
        session: u64,
        assignment_uuid: String,
    },
}

/// A trusted, nonblocking local receiver. It must deduplicate by Notice.id,
/// acknowledge only after acceptance, and never reenter this store.
pub type Receiver = Box<dyn Fn(Destination, &Notice) -> Ack>;

enum Grant {
    Approved(Box<Ticket>, Verify, Option<Receiver>),
    Git(Box<Ticket>, GitAccess),
    Cleanup(Operation),
    Storage {
        page: u64,
        operation: Operation,
        deadline: Instant,
    },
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
    _activation: Option<MutexGuard<'a, ()>>,
    _checkout: Option<Held<'a>>,
    state: watch::Ref<'a, At<State>>,
    sessions: Option<watch::Ref<'a, At<Sessions<Tag>>>>,
    grant: Option<MutexGuard<'a, Option<ResourceGrant>>>,
    git: Option<GitProvenance>,
    recipients: Option<review::Membership>,
}

fn live_session(
    state: &State,
    rows: &Sessions<Tag>,
    workspace: &WorkspaceId,
    pane: PaneId,
) -> Option<SessionId> {
    let fact = state.starts.facts.as_ref()?.panes.get(&pane)?;
    let Slot::Live { session: id, .. } = fact.slot else {
        return None;
    };
    let session = state.sessions.get(&id)?;
    let owner = LaunchOwner::Pane { pane };
    let tag = rows.live_tag(id.0)?;
    (session.workspace.as_ref() == Some(workspace)
        && session.owner == owner
        && session.state == SessionState::Live
        && tag.owner == owner
        && Some(tag.attempt) == session.attempt)
        .then_some(id)
}

fn notice_recipients(request: &Request) -> Option<&[Author]> {
    match request {
        Request::Publish { recipients, .. } | Request::Notify { recipients, .. } => {
            Some(recipients)
        }
        Request::RetryNotification { recipient, .. } => Some(std::slice::from_ref(recipient)),
        _ => None,
    }
}

impl Access {
    fn live<'a>(&'a self, caller: &'a Caller, target: &Target) -> Option<(Identity, Live<'a>)> {
        self.live_scope(
            caller,
            &target.resource.workspace,
            &target.resource.instance,
        )
    }

    fn live_request<'a>(
        &'a self,
        caller: &'a Caller,
        target: &Target,
        request: &Request,
    ) -> Option<(Identity, Live<'a>)> {
        let (mut identity, live) = self.live(caller, target)?;
        if matches!(request, Request::CurrentRoundSource { .. })
            && (!matches!(caller, Caller::User { scope: Some(_), .. }) || live._checkout.is_none())
        {
            return None;
        }
        if live._checkout.is_none()
            && (matches!(request, Request::LinkTask { .. } | Request::Input(_))
                || (matches!(caller, Caller::User { .. })
                    && matches!(
                        request,
                        Request::PastDrafts { .. }
                            | Request::Discussions { .. }
                            | Request::DiscussionsAt { .. }
                            | Request::DiscussionPlaces { .. }
                            | Request::OpenDiscussions { .. }
                            | Request::DiscussedReviews { .. }
                            | Request::DiscardDraft { .. }
                            | Request::DeleteComment { .. }
                            | Request::Notify { .. }
                            | Request::RetryNotification { .. }
                            | Request::NotificationDeliveries { .. }
                    )))
        {
            return None;
        }
        if let Request::Assign {
            assignment_uuid, ..
        } = request
        {
            let Caller::User {
                scope: Some(scope), ..
            } = caller
            else {
                return None;
            };
            // Even with the workspace root selected, bind the candidate's
            // team generation before queuing. A checkout can move away and back.
            if let Some(uuid) = assignment_uuid {
                let (_, _, generation) =
                    review::candidates(scope, &live.state.value).find(|(_, id, _)| *id == uuid)?;
                identity.team = Some(generation);
            }
        }
        if let Caller::User {
            scope: Some(scope), ..
        } = caller
        {
            if let Some(recipients) = notice_recipients(request) {
                // Pin the exact assignment and directory generation at admission
                // for a new outbox entry. A receipt can outlive its recipient.
                identity.recipients = review::membership(
                    scope,
                    &live.state.value,
                    recipients,
                    matches!(request, Request::Notify { .. }),
                )?;
            }
        }
        Some((identity, live))
    }

    fn live_scope<'a>(
        &'a self,
        caller: &'a Caller,
        workspace_id: &str,
        instance: &str,
    ) -> Option<(Identity, Live<'a>)> {
        let mut source = Source::from(workspace_id);
        let mut grant = None;
        let mut pane = None;
        let mut team = None;
        if let Caller::Agent {
            original, current, ..
        } = caller
        {
            // Another request of the same agent may be using the grant. Wait
            // for it: only an empty or replaced cell means a revocation.
            // Every holder is synchronous. Take this cell before the watches,
            // and never wait for the store while holding it.
            let held = current.lock().ok()?;
            if held.as_ref()? != original
                || original.workspace != workspace_id
                || original.instance != instance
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
        let workspace = WorkspaceId(workspace_id.to_owned());
        let machine = &state.value;
        if machine
            .forgotten
            .source(&workspace, team.as_ref(), pane.as_ref())
        {
            return None;
        }
        let root = machine.live_roots().0.get(&workspace)?;
        if root.instance != instance {
            return None;
        }
        let mut sessions = None;
        let mut checkout = None;
        let (subject, generation) = match caller {
            Caller::User { page, scope } => {
                if let Some(scope) = scope {
                    if scope.target().workspace != workspace || scope.target().instance != instance
                    {
                        return None;
                    }
                    checkout = Some(scope.hold(machine.live_roots())?);
                }
                if *page != machine.page {
                    return None;
                }
                (Subject::User, None)
            }
            Caller::Agent {
                original,
                conversation,
                ..
            } => {
                let pane = pane?;
                let team = team?;
                let fact = machine.starts.facts.as_ref()?.panes.get(&pane)?;
                if let Some(expected) = conversation {
                    let bound = fact.conversation.as_ref()?;
                    if fact.remote
                        || !fact.bound
                        || bound.session != expected.as_ref()
                        || bound.agent != fact.agent
                    {
                        return None;
                    }
                }
                let rows = self.sessions.borrow();
                self.sessions.has_changed().ok()?;
                if fact.workspace != workspace
                    || fact.instance != instance
                    || fact.team != team
                    || live_session(machine, &rows.value, &workspace, pane)?
                        != SessionId(original.session)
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
            recipients: HashMap::new(),
        };
        Some((
            identity,
            Live {
                _activation: None,
                _checkout: checkout,
                state,
                sessions,
                grant,
                git: None,
                recipients: None,
            },
        ))
    }
}

impl Authority for Access {
    // The guard pins the checkout or the original live agent session.
    // Discussions also matches the agent and epoch to the public review.
    fn can_present(&self, _: &Grant, guard: &Self::Guard<'_>, _: &Target, _: &str) -> bool {
        guard
            .as_ref()
            .is_some_and(|live| live._checkout.is_some() || live.grant.is_some())
    }

    type Grant = Grant;
    type Guard<'a> = Option<Live<'a>>;

    fn git_provenance<'a>(&self, guard: &'a Self::Guard<'_>) -> Option<&'a GitProvenance> {
        guard.as_ref()?.git.as_ref()
    }

    fn git_descends(&self, grant: &Grant, older: &str, newer: &str) -> Option<bool> {
        let Grant::Git(ticket, access) = grant else {
            return None;
        };
        let checkout = &access.checkout;
        checkout.verify().ok()?;
        let result = keepdeck_git::compare::range::descends(
            checkout,
            older,
            newer,
            &ticket.active.cancelled,
        )?;
        checkout.verify().ok()?;
        Some(result)
    }

    fn storage_workspace_visible(&self, guard: &Self::Guard<'_>, workspace: &str) -> bool {
        guard.as_ref().is_some_and(|live| {
            !live
                .state
                .value
                .forgotten
                .source(&WorkspaceId(workspace.to_owned()), None, None)
        })
    }

    fn recipient_presence<'r>(
        &self,
        guard: &Self::Guard<'_>,
        target: &Target,
        recipients: &'r [Author],
    ) -> Vec<(&'r Author, Option<Presence>)> {
        let Some(live) = guard else {
            return recipients
                .iter()
                .map(|recipient| (recipient, None))
                .collect();
        };
        let machine = &live.state.value;
        let workspace = WorkspaceId(target.resource.workspace.clone());
        let unscoped = live.recipients.is_none().then(|| {
            review::assignment_holders(machine, recipients.iter().filter_map(review::recipient_uuid))
        });
        let resolve = |recipient: &Author| {
            let Some(uuid) = review::recipient_uuid(recipient) else {
                return Some(Presence::Ready);
            };
            let pane = if let Some(members) = &live.recipients {
                members.get(uuid)?.0
            } else {
                let pane = unscoped.as_ref()?.get(uuid).copied().flatten()?;
                let fact = machine.starts.facts.as_ref()?.panes.get(&pane)?;
                let root = machine.live_roots().0.get(&workspace)?;
                if fact.workspace != workspace
                    || fact.instance != root.instance
                    || !root.teams.contains_key(&fact.team)
                    || machine
                        .forgotten
                        .source(&workspace, Some(&fact.team), Some(&pane))
                {
                    return None;
                }
                if let Some(grant) = &live.grant {
                    if grant.as_ref()?.team != fact.team.0 {
                        return None;
                    }
                }
                pane
            };
            let rows = &live.sessions.as_ref()?.value;
            Some(if live_session(machine, rows, &workspace, pane).is_some() {
                Presence::Ready
            } else {
                Presence::Stopped
            })
        };
        recipients
            .iter()
            .map(|recipient| (recipient, resolve(recipient)))
            .collect()
    }

    fn notify(&self, grant: &Grant, guard: &Self::Guard<'_>, notice: &Notice) -> Option<Ack> {
        let live = guard.as_ref()?;
        let Grant::Approved(ticket, _, Some(receive)) = grant else {
            return None;
        };
        let destination = match &ticket.identity.subject {
            Subject::User => Destination::InApp {
                page: live.state.value.page,
            },
            Subject::Agent { assignment_uuid } => {
                let now = live.grant.as_ref()?.as_ref()?;
                Destination::Mail {
                    pane: now.pane.clone(),
                    session: now.session,
                    assignment_uuid: assignment_uuid.clone(),
                }
            }
            Subject::Lifecycle => return None,
        };
        Some(receive(destination, notice))
    }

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
            (
                Grant::Storage {
                    page,
                    operation: expected,
                    deadline,
                },
                Operation::Storage(_),
            ) if expected == operation => {
                let state = self.lifecycle.borrow();
                self.lifecycle.has_changed().ok()?;
                if state.value.page != *page || Instant::now() >= *deadline {
                    return None;
                }
                Some((
                    Subject::User,
                    Some(Live {
                        _activation: None,
                        _checkout: None,
                        state,
                        sessions: None,
                        grant: None,
                        git: None,
                        recipients: None,
                    }),
                ))
            }
            (
                Grant::Approved(ticket, _, _) | Grant::Git(ticket, _),
                Operation::Draft { target, request },
            ) if Arc::ptr_eq(&self.home, &ticket.home) && &ticket.operation == operation => {
                // Check before reopening the source, then release watch and
                // owner guards during Git I/O. Reacquire before touching the
                // transaction or passing the result to the response sink.
                let cancelled = &ticket.active.cancelled;
                if cancelled.load(Ordering::Acquire)
                    || Instant::now() >= ticket.deadline
                    || !self
                        .live_request(&ticket.caller, target, request)?
                        .0
                        .matches(&ticket.identity, request)
                {
                    return None;
                }
                let git = match grant {
                    Grant::Git(_, access) => Some(access.verify(target, request, cancelled)?),
                    Grant::Approved(_, verify, _) => {
                        verify(target, request, cancelled)?;
                        None
                    }
                    _ => return None,
                };
                let active = ticket.active.guard.lock().ok()?;
                if cancelled.load(Ordering::Acquire) {
                    return None;
                }
                let (mut now, mut live) = self.live_request(&ticket.caller, target, request)?;
                if live.sessions.is_none()
                    && notice_recipients(request).is_some_and(|recipients| {
                        recipients
                            .iter()
                            .any(|who| matches!(who, Author::Agent { .. }))
                    })
                {
                    live.sessions = Some(self.sessions.borrow());
                    self.sessions.has_changed().ok()?;
                }
                if !now.matches(&ticket.identity, request) || Instant::now() >= ticket.deadline {
                    return None;
                }
                live._activation = Some(active);
                live.git = git;
                if matches!(ticket.caller, Caller::User { scope: Some(_), .. })
                    && notice_recipients(request).is_some()
                {
                    // Outbox writes still require the recipient pinned at approval.
                    now.recipients.retain(|uuid, member| {
                        ticket.identity.recipients.get(uuid) == Some(&*member)
                    });
                    live.recipients = Some(now.recipients);
                }
                Some((now.subject, Some(live)))
            }
            _ => None,
        }
    }
}

#[derive(Clone)]
pub struct Discussions {
    mail: mail::Registry,
    wake: Arc<dyn Fn() + Send + Sync>,
    access: Access,
    store: Result<Arc<Store<Access>>, Failure>,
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
            store: store.map(Arc::new),
            mail: mail::Registry::default(),
            wake: Arc::new(|| {}),
        }
    }

    pub(crate) fn with_wake(mut self, wake: impl Fn() + Send + Sync + 'static) -> Self {
        self.wake = Arc::new(wake);
        self
    }

    /// The trusted user action on the page authorized by the source owner.
    pub fn user(
        &self,
        page: u64,
        target: Target,
        request: Request,
        deadline: Instant,
    ) -> Result<(Ticket, Revocation), Failure> {
        self.approve(
            Caller::User { page, scope: None },
            target,
            request,
            deadline,
        )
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
            Caller::Agent {
                original,
                current,
                conversation: None,
            },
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
        if matches!(request, Request::Notify { .. })
            && !keepdeck_discussions::request_within_storage_limits(&request)
        {
            return Err(Failure::Invalid);
        }
        let identity = self
            .access
            .live_request(&caller, &target, &request)
            .ok_or(Failure::Denied)?
            .0;
        if Instant::now() >= deadline {
            return Err(Failure::Denied);
        }
        let active = Arc::new(Activation::default());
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

    /// On the database worker. Keep the authorized checkout pinned while
    /// checking its selection at each gate. `file` is that selection, if the
    /// caller has opened it already. Deliver must not block, reenter
    /// the authority or drop the revocation handle inside the sink.
    pub fn execute_git(
        &self,
        ticket: Ticket,
        checkout: Checkout,
        selection: Selection,
        file: Option<Rc<ReviewFile>>,
        deliver: impl FnOnce(Result<Reply, Failure>),
    ) -> Result<(), Failure> {
        self.execute(
            Grant::Git(
                Box::new(ticket),
                GitAccess {
                    checkout,
                    selection,
                    opened: file.map_or_else(OnceCell::new, OnceCell::from),
                },
            ),
            deliver,
        )
    }

    /// Revalidate the checkout for stored discussions even when the file
    /// that prompted the review no longer exists.
    pub fn execute_stored(
        &self,
        ticket: Ticket,
        checkout: impl Into<Arc<Checkout>>,
        receiver: Option<Receiver>,
        deliver: impl FnOnce(Result<Reply, Failure>),
    ) -> Result<(), Failure> {
        let checkout = checkout.into();
        let verify = move |target: &Target, request: &Request, _: &AtomicBool| {
            if target.presentation != Presentation::Unavailable
                || !keepdeck_discussions::supports_stored_review(request)
            {
                return None;
            }
            checkout.verify().ok()?;
            let source = identify(&checkout).ok()?;
            checkout.verify().ok()?;
            (source == target.resource.source).then_some(())
        };
        self.execute(
            Grant::Approved(Box::new(ticket), Box::new(verify), receiver),
            deliver,
        )
    }

    fn execute(
        &self,
        grant: Grant,
        deliver: impl FnOnce(Result<Reply, Failure>),
    ) -> Result<(), Failure> {
        let op = match &grant {
            Grant::Approved(ticket, _, _) | Grant::Git(ticket, _) => &ticket.operation,
            Grant::Cleanup(op) | Grant::Storage { operation: op, .. } => op,
        };
        let result = self
            .store
            .as_ref()
            .map_err(|e| *e)?
            .execute(&grant, op, deliver);
        // A committed batch may have lost its response. Wake outside every
        // guard, without carrying data or treating the event as a receipt.
        if let Operation::Draft {
            request:
                Request::Publish { .. } | Request::Notify { .. } | Request::RetryNotification { .. },
            ..
        } = op
        {
            (self.wake)();
        }
        result
    }

    fn with_current_assignment(
        &self,
        resource: &keepdeck_discussions_api::Resource,
        review_uid: &str,
        assignment_uuid: &str,
        epoch: &str,
        send: impl FnOnce() -> bool,
    ) -> bool {
        self.store.as_ref().is_ok_and(|store| {
            store.with_current_assignment(resource, review_uid, assignment_uuid, epoch, send)
        })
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
