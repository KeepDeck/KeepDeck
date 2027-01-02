//! Host projection of the built-in activation. Lifecycle owns placement,
//! the PTY machine owns the live terminal, Discussions owns attribution.
use super::*;
use crate::mcp::git::{Ask, Intent};
use keepdeck_discussions::recipients::{Holder, Place, Team};
use keepdeck_discussions_api::Resource;
use keepdeck_git::compare::shelf::{Shared, Shelf};
use keepdeck_git_operations::domain::reading::Reading;
use keepdeck_git_operations::infrastructure::review::Pair;
use keepdeck_lifecycle_api::LiveDirectory;
use keepdeck_mcp_connections::WorkerRequest;
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::Path;
use std::sync::OnceLock;

mod execute;
#[cfg(test)]
pub(super) mod fixture;

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum PanelProcess {
    Terminal,
    Worker,
}

#[derive(Clone, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Seat {
    pane: String,
    session: u64,
    workspace: String,
    instance: String,
    team: String,
    assignment: String,
    role: String,
    role_id: Option<String>,
    shared: bool,
    panel: Option<PanelProcess>,
    epoch: String,
}

impl Seat {
    fn team(&self) -> Team {
        Team {
            workspace: self.workspace.clone(),
            instance: self.instance.clone(),
            id: self.team.clone(),
        }
    }
}

type Teammates = HashMap<Place, Holder>;

fn teammates<'a>(seats: impl Iterator<Item = &'a Seat>) -> Teammates {
    let mut found = Teammates::new();
    for seat in seats {
        let place = Place {
            team: seat.team(),
            role: seat.role.clone(),
        };
        found
            .entry(place)
            .and_modify(Holder::joined)
            .or_insert_with(|| Holder::new(seat.assignment.clone()));
    }
    found
}

struct Mount {
    checkout: Arc<Checkout>,
    resource: Resource,
    _mail: mail::Registration,
}

struct Lease {
    seat: Seat,
    original: ResourceGrant,
    current: Current,
    identity: Identity,
    directory: LiveDirectory,
    mount: OnceLock<Mount>,
    opening: Mutex<()>,
    files: Keys<execute::Known>,
    cursors: Keys<execute::More>,
    readings: Keys<Reading, 2>,
    comparisons: Keys<Arc<Pair>>,
    /// The changed files of local observations and commit comparisons.
    shelf: Shelf,
}

const MAX_KEYS: usize = 64;

type Entry<T, const LIMITS: usize> = (String, [usize; LIMITS], T);

/// What an agent can name again in this session, in a bounded number and
/// size. The key unused for the longest time goes first, so a lost answer
/// can still be asked for again.
struct Keys<T, const LIMITS: usize = 1> {
    entries: Mutex<VecDeque<Entry<T, LIMITS>>>,
    bytes: [usize; LIMITS],
    closed: AtomicBool,
}

impl<T> Keys<T> {
    fn new(bytes: usize) -> Self {
        Self::bounded([bytes])
    }

    fn keep(&self, key: String, size: usize, value: T) -> Result<(), Failure> {
        self.keep_sized(key, [size], value)
    }

    fn find(&self, key: &str) -> Result<Option<T>, Failure>
    where
        T: Clone,
    {
        self.visit(key, T::clone)
    }
}

impl<T, const LIMITS: usize> Keys<T, LIMITS> {
    fn bounded(bytes: [usize; LIMITS]) -> Self {
        Self {
            entries: Mutex::default(),
            bytes,
            closed: AtomicBool::new(false),
        }
    }

    fn keep_sized(&self, key: String, size: [usize; LIMITS], value: T) -> Result<(), Failure> {
        let mut entries = self.entries.lock().map_err(|_| Failure::Unavailable)?;
        if self.closed.load(Ordering::Acquire) {
            return Err(Failure::Denied);
        }
        let exceeds = |size: &[usize; LIMITS]| size.iter().zip(self.bytes).any(|(&n, cap)| n > cap);
        entries.retain(|(k, ..)| k != &key);
        if exceeds(&size) {
            return Ok(());
        }
        let mut total = std::array::from_fn(|i| {
            size[i] + entries.iter().map(|(_, size, _)| size[i]).sum::<usize>()
        });
        while entries.len() == MAX_KEYS || exceeds(&total) {
            let (_, size, _) = entries.pop_front().ok_or(Failure::Unavailable)?;
            for (total, size) in total.iter_mut().zip(size) {
                *total -= size;
            }
        }
        entries.push_back((key, size, value));
        Ok(())
    }

    /// Keep a borrowed value charged to its budget until the caller has used it.
    fn visit<U>(&self, key: &str, read: impl FnOnce(&T) -> U) -> Result<Option<U>, Failure> {
        let mut entries = self.entries.lock().map_err(|_| Failure::Unavailable)?;
        if self.closed.load(Ordering::Acquire) {
            return Err(Failure::Denied);
        }
        let at = entries.iter().position(|(k, ..)| k == key);
        let Some(entry) = at.and_then(|at| entries.remove(at)) else {
            return Ok(None);
        };
        entries.push_back(entry);
        Ok(entries.back().map(|(_, _, value)| read(value)))
    }

    fn close(&self) {
        self.closed.store(true, Ordering::Release);
        self.clear();
    }

    fn clear(&self) {
        let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        let gone = std::mem::take(&mut *entries);
        drop(entries);
        drop(gone);
    }
}

impl Lease {
    fn caller(&self, conversation: Option<&Arc<str>>) -> Caller {
        Caller::Agent {
            original: self.original.clone(),
            current: self.current.clone(),
            conversation: conversation.cloned(),
        }
    }

    fn bind(
        service: &Discussions,
        seat: &Seat,
        page: u64,
        generation: u64,
        shared: Arc<Shared>,
    ) -> Option<Self> {
        let original = ResourceGrant {
            pane: seat.pane.clone(),
            session: seat.session,
            workspace: seat.workspace.clone(),
            instance: seat.instance.clone(),
            team: seat.team.clone(),
            role: seat.role.clone(),
            role_id: seat.role_id.clone(),
            resource: uuid::Uuid::new_v4().to_string(),
            generation,
        };
        let current = Arc::new(Mutex::new(Some(original.clone())));
        let caller = Caller::Agent {
            original: original.clone(),
            current: current.clone(),
            conversation: None,
        };
        let (identity, live) =
            service
                .access
                .live_scope(&caller, &seat.workspace, &seat.instance)?;
        if identity.page != page
            || !matches!(&identity.subject, Subject::Agent{assignment_uuid} if assignment_uuid == &seat.assignment)
        {
            return None;
        }
        let directory = directory(&live, seat)?.clone();
        Some(Self {
            seat: seat.clone(),
            original,
            current,
            identity,
            directory,
            mount: OnceLock::new(),
            opening: Mutex::new(()),
            files: Keys::new(execute::RECORDS),
            cursors: Keys::new(0),
            readings: Keys::bounded([
                4 * 1024 * 1024,
                1024 * 1024 - MAX_KEYS * size_of::<Entry<Reading, 2>>(),
            ]),
            comparisons: Keys::new(0),
            shelf: Shelf::new(shared),
        })
    }

    fn held<T>(
        &self,
        service: &Discussions,
        conversation: Option<&Arc<str>>,
        check: impl FnOnce(&MutexGuard<'_, Option<ResourceGrant>>) -> T,
    ) -> Option<T> {
        let caller = self.caller(conversation);
        let (identity, live) =
            service
                .access
                .live_scope(&caller, &self.seat.workspace, &self.seat.instance)?;
        if identity != self.identity || directory(&live, &self.seat)? != &self.directory {
            return None;
        }
        Some(check(live.grant.as_ref()?))
    }

    /// Free what the session has kept, once its grant is gone. A call that is
    /// still running can list nothing more. Not under the registry lock: it
    /// closes files and frees megabytes.
    fn close(&self) {
        self.shelf.close();
        self.readings.close();
        self.files.clear();
        self.cursors.clear();
        self.comparisons.clear();
    }

    fn revoke(&self) {
        self.current
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
    }

    // Only on a blocking worker, never under a grant or the registry lock.
    fn open(self: &Arc<Self>, service: &Discussions) -> Option<&Mount> {
        if let Some(mount) = self.mount.get() {
            return Some(mount);
        }
        let _opening = self.opening.lock().ok()?;
        if let Some(mount) = self.mount.get() {
            return Some(mount);
        }
        self.held(service, None, |_| ())?;
        let root = Path::new(&self.directory.cwd);
        let checkout = Checkout::open(root).ok()?;
        if checkout.selected() != checkout.layout().root {
            return None;
        }
        let resource = Resource {
            workspace: self.original.workspace.clone(),
            instance: self.original.instance.clone(),
            source: identify(&checkout).ok()?,
        };
        let expected = resource.clone();
        let weak = Arc::downgrade(self);
        let access = service.access.clone();
        let registration = service
            .register_mail(
                self.original.clone(),
                self.current.clone(),
                Checkout::open(root).ok()?,
                move |grant, target, request| {
                    let Some(lease) = weak.upgrade() else {
                        return false;
                    };
                    if &lease.original != grant
                        || target.resource != expected
                        || target.presentation != Presentation::Unavailable
                        || !matches!(
                            request,
                            Request::MailInbox
                                | Request::DeliveredNoticeIds
                                | Request::Deliver { .. }
                        )
                    {
                        return false;
                    }
                    let caller = lease.caller(None);
                    access
                        .live(&caller, target)
                        .is_some_and(|(id, _)| id == lease.identity)
                },
            )
            .ok()?;
        checkout.verify().ok()?;
        self.held(service, None, |_| ())?;
        self.mount
            .set(Mount {
                checkout: Arc::new(checkout),
                resource,
                _mail: registration,
            })
            .ok()?;
        self.mount.get()
    }
}

fn directory<'a>(live: &'a Live<'_>, seat: &Seat) -> Option<&'a LiveDirectory> {
    live.state
        .value
        .live_roots()
        .0
        .get(&WorkspaceId(seat.workspace.clone()))?
        .teams
        .get(&TeamId(seat.team.clone()))
}

#[derive(Default)]
struct Registry {
    page: u64,
    sequence: u64,
    generation: u64,
    seats: BTreeMap<String, Seat>,
    /// Who can be named by role among `seats`. The two change together.
    teammates: Arc<Teammates>,
    leases: BTreeMap<String, Arc<Lease>>,
    shared: Arc<Shared>,
}

impl Registry {
    /// `gone` is for the caller to close once the registry is unlocked.
    fn resolve(
        &mut self,
        service: &Discussions,
        pane: &str,
        gone: &mut Option<Arc<Lease>>,
    ) -> Option<Arc<Lease>> {
        let seat = self.seats.get(pane)?;
        if let Some(lease) = self.leases.get(pane) {
            // A busy cell is not a revocation. Only rotate the grant on
            // actual replacement. Each caller still needs its own live guard.
            let attached = {
                let state = service.access.lifecycle.borrow();
                let roots = state.value.live_roots();
                roots
                    .0
                    .get(&WorkspaceId(seat.workspace.clone()))
                    .is_some_and(|root| {
                        root.instance == seat.instance
                            && root.directory.generation == lease.identity.root
                            && root.teams.get(&TeamId(seat.team.clone())) == Some(&lease.directory)
                    })
            };
            if &lease.seat == seat && attached && lease.current.lock().ok()?.is_some() {
                return Some(lease.clone());
            }
            lease.revoke();
            *gone = self.leases.remove(pane);
        }
        self.generation = self.generation.checked_add(1)?;
        let shared = self.shared.clone();
        let lease = Lease::bind(service, seat, self.page, self.generation, shared)?;
        let lease = Arc::new(lease);
        self.leases.insert(pane.to_owned(), lease.clone());
        Some(lease)
    }
}

#[derive(Default)]
pub(crate) struct Owner {
    service: OnceLock<Discussions>,
    registry: Mutex<Registry>,
    versions: watch::Sender<BTreeMap<String, (u64, String)>>,
}

impl Owner {
    pub(crate) fn connect(self: &Arc<Self>, service: Discussions) {
        let mut lifecycle = service.access.lifecycle.clone();
        let mut sessions = service.access.sessions.clone();
        if self.service.set(service).is_err() {
            return;
        }
        // The page can publish a seat before lifecycle has confirmed its
        // assignment or the PTY has appeared. Neither changes the root. Take
        // the initial value here so a save racing task startup is observed.
        let placement = |state: &State| {
            (
                state.live_roots().0.clone(),
                (
                    state.page,
                    state.saved,
                    state.starts.facts.as_ref().map(|f| (f.seq, f.deck_rev)),
                ),
            )
        };
        let mut last = placement(&lifecycle.borrow_and_update().value);
        let weak = Arc::downgrade(self);
        tauri::async_runtime::spawn(async move {
            loop {
                let roots_changed = tokio::select! {
                    update = lifecycle.changed() => {
                        if update.is_err() { break; }
                        let next = placement(&lifecycle.borrow_and_update().value);
                        let changed = !Arc::ptr_eq(&last.0, &next.0);
                        if !changed && last.1 == next.1 { continue; }
                        last = next;
                        changed
                    }
                    update = sessions.changed() => {
                        if update.is_err() { break; }
                        false
                    }
                };
                let Some(owner) = weak.upgrade() else { break };
                if !roots_changed && owner.fully_bound() {
                    continue;
                }
                let _ =
                    tauri::async_runtime::spawn_blocking(move || owner.register(!roots_changed))
                        .await;
            }
        });
    }

    fn fully_bound(&self) -> bool {
        // Never block the async watcher behind a grant check. A worker can
        // safely recheck the newest seats when registration is in flight.
        self.registry.try_lock().is_ok_and(|registry| {
            // A lease without a Git mount can be a valid non-Git checkout.
            // Do not probe its disk again for every terminal update.
            registry.leases.len() == registry.seats.len()
        })
    }

    /// Withdraw every obsolete cell before background mail registration.
    pub(crate) fn replace(&self, page: u64, sequence: u64, seats: Vec<Seat>) -> bool {
        let Some(service) = self.service.get() else {
            return false;
        };
        // Both are made before the lock is taken, and what they replace is
        // freed after it is released, so no call waits for either.
        let mut next: BTreeMap<_, _> = seats.into_iter().map(|s| (s.pane.clone(), s)).collect();
        let mut teammates = Arc::new(teammates(next.values()));
        let Ok(mut registry) = self.registry.lock() else {
            return false;
        };
        if page != service.access.lifecycle.borrow().value.page
            || (registry.page == page && sequence <= registry.sequence)
        {
            return false;
        }
        let same_page = registry.page == page;
        let mut gone = Vec::new();
        registry.leases.retain(|pane, lease| {
            if same_page && next.get(pane) == Some(&lease.seat) {
                return true;
            }
            lease.revoke();
            gone.push(lease.clone());
            false
        });
        self.versions.send_replace(
            next.iter()
                .map(|(pane, seat)| (pane.clone(), (seat.session, seat.epoch.clone())))
                .collect(),
        );
        std::mem::swap(&mut registry.seats, &mut next);
        std::mem::swap(&mut registry.teammates, &mut teammates);
        registry.page = page;
        registry.sequence = sequence;
        drop(registry);
        gone.iter().for_each(|lease| lease.close());
        true
    }

    fn resolve(&self, service: &Discussions, pane: &str) -> Option<(Arc<Lease>, Arc<Teammates>)> {
        let mut gone = None;
        let found = {
            let mut registry = self.registry.lock().ok()?;
            let lease = registry.resolve(service, pane, &mut gone);
            lease.map(|lease| (lease, registry.teammates.clone()))
        };
        if let Some(lease) = gone {
            lease.close();
        }
        found
    }

    pub(crate) fn versions(&self) -> watch::Receiver<BTreeMap<String, (u64, String)>> {
        self.versions.subscribe()
    }

    pub(crate) fn refresh(&self) {
        self.register(false);
    }

    fn register(&self, unbound_only: bool) {
        let Some(service) = self.service.get() else {
            return;
        };
        let Ok(registry) = self.registry.lock() else {
            return;
        };
        let panes = registry
            .seats
            .keys()
            .filter(|pane| !unbound_only || !registry.leases.contains_key(*pane))
            .cloned()
            .collect::<Vec<_>>();
        drop(registry);
        for pane in panes {
            if let Some((lease, _)) = self.resolve(service, &pane) {
                lease.open(service);
            }
        }
    }

    pub(crate) fn begin(
        &self,
        pane: &str,
        session: Option<u64>,
        via_service: bool,
        ask: impl Into<Ask>,
        deadline: Instant,
    ) -> Option<Call> {
        let service = self.service.get()?.clone();
        let (lease, teammates) = self.resolve(&service, pane)?;
        if lease.seat.shared && !via_service {
            return None;
        }
        let intent = match ask.into() {
            Ask::Ready(intent) => intent,
            Ask::Publish(publish) => {
                publish.addressed(&lease.seat.team(), |place| teammates.get(place))?
            }
        };
        let request = lease.held(&service, None, |held| {
            WorkerRequest::begin(pane, session, deadline, held)
        })??;
        Some(Call {
            service,
            lease,
            request,
            conversation: None,
            intent,
            deadline,
        })
    }
}

/// A request from a terminal's plugin must still belong to the same live
/// requester after crossing the page, including a delayed list reply.
pub(crate) struct Panel {
    service: Discussions,
    lease: Arc<Lease>,
    conversation: Arc<str>,
    pub(crate) native: bool,
}

impl Panel {
    pub(crate) fn current(&self) -> bool {
        self.lease.panel(&self.service, &self.conversation) == Some(self.native)
    }
}

impl Lease {
    fn panel(&self, service: &Discussions, conversation: &Arc<str>) -> Option<bool> {
        if !self.seat.shared || conversation.is_empty() {
            return None;
        }
        let native = matches!(self.seat.panel?, PanelProcess::Worker);
        self.held(service, Some(conversation), |_| native)
    }
}

impl Owner {
    pub(crate) fn panel(&self, pane: &str, session: u64, conversation: &str) -> Option<Panel> {
        let service = self.service.get()?.clone();
        let (lease, _) = self.resolve(&service, pane)?;
        if lease.original.session != session {
            return None;
        }
        let conversation = Arc::from(conversation);
        let native = lease.panel(&service, &conversation)?;
        Some(Panel {
            service,
            lease,
            conversation,
            native,
        })
    }
}

pub(crate) struct Call {
    service: Discussions,
    lease: Arc<Lease>,
    request: WorkerRequest,
    conversation: Option<Arc<str>>,
    intent: Intent,
    deadline: Instant,
}

impl Call {
    pub(crate) fn in_panel(mut self, route: &Panel) -> Option<Self> {
        if !Arc::ptr_eq(&self.lease, &route.lease) {
            return None;
        }
        self.conversation = Some(route.conversation.clone());
        Some(self)
    }
}

pub use execute::Cancellation;
