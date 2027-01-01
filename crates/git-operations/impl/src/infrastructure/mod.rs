//! One local service per host. Only its handler holds directory descriptors.
//! A late open cannot overwrite the descriptor of a newer selection.

mod branch;
mod commit;
mod comparison;
mod conflict;
mod conflict_action;
mod contact;
mod content;
mod graph;
mod index;
mod integration;
mod journal;
mod reflog;
mod remote;
pub mod review;
pub mod review_access;
mod revision;
mod rewrite;
mod setup;
mod snapshot;
mod discard;
mod reset;
mod stash;
mod sync;
mod submodule;
mod tag;
mod tree;
mod worktree;
pub use worktree::failure as worktree_failure;

use crate::domain::wire::{
    GitBranchSummary, GitBranchTarget, GitCommitPage, GitCommitRange, GitCommitRequest,
    GitCommitRequirements, GitComparison, GitExtent, GitFailure, GitFile, GitFileRequest,
    GitGraphPage, GitGraphRecord, GitGraphRequest, GitGraphSource, GitGraphWindowPage,
    GitGraphWindowRequest, GitHead, GitLocalRequest, GitName, GitNotice, GitRangeChoice,
    GitRangeExport, GitScope, GitSearch, GitSnapshot, GitTarget, GitTracePage, GitTraceRequest,
    GitTreeDirectory, GitTreePage,
};
use crate::domain::{
    update, work, Catalog, ChangeSource, Effect, Event, Listing, Observed, Read, Reply, Revision,
    Roots, State, Stream,
};
use keepdeck_fsm_runtime::request::{PendingReplies, Requester, Response};
use keepdeck_fsm_runtime::{supervised, Effects, Events, Runtime};
use keepdeck_git::{checkout::Checkout, repo};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use uuid::Uuid;

type Source = Arc<dyn Fn() -> Roots + Send + Sync>;

/// Updates to shared refs hold the common repository and private index locks.
pub enum Write<'a> {
    Setup(&'a Path),
    Submodule {
        parent: &'a keepdeck_git::layout::Layout,
        relative: &'a str,
        child: Option<&'a keepdeck_git::layout::Layout>,
    },
    Index(&'a keepdeck_git::layout::Layout),
    Resolution(&'a keepdeck_git::layout::Layout),
    Shared(
        &'a keepdeck_git::layout::Layout,
        keepdeck_lifecycle_api::BranchClaim,
    ),
}

type Publish<'a> = Box<dyn FnOnce() -> Result<(), GitFailure> + 'a>;
type WithWrite =
    Arc<dyn Fn(&GitTarget, u64, Write<'_>, Publish<'_>) -> Result<(), GitFailure> + Send + Sync>;

type Selected = Box<dyn Fn(&str) -> bool + Send + Sync>;

struct Writer {
    with_write: WithWrite,
    selected: Arc<OnceLock<Selected>>,
    key: String,
    pin: Option<Arc<Pin>>,
}

fn guarded<T>(
    writer: &Writer,
    target: &GitTarget,
    generation: u64,
    kind: Write<'_>,
    publish: impl FnOnce() -> Result<T, GitFailure>,
) -> Result<T, GitFailure> {
    let mut value = None;
    (writer.with_write)(
        target,
        generation,
        kind,
        Box::new(|| {
            // The repository locks and the lifecycle lease are now held.
            // Admission samples the machine itself, before any delayed Release
            // effect can run. Never hold the state borrow during the write.
            if !writer.selected.get().is_some_and(|current| current(&writer.key)) {
                return Err(GitFailure::Revoked);
            }
            if let Some(pin) = &writer.pin {
                pin.registered()?;
            }
            value = Some(publish()?);
            Ok(())
        }),
    )?;
    value.ok_or(GitFailure::Unavailable)
}

/// Keep the OS subscription alive exactly as long as this checkout.
/// The callback receives true if the source can no longer be trusted.
pub type Signal = Box<dyn Fn(bool) + Send + Sync>;
pub type Subscription = Box<dyn Send>;
type Watch = Arc<dyn Fn(&Checkout, Signal) -> Option<Subscription> + Send + Sync>;

#[derive(Clone)]
struct CheckoutAccess {
    stamp: fn(&Path) -> Option<String>,
    watch: Watch,
}

#[derive(Default)]
struct Pin {
    destination: OnceLock<keepdeck_git::checkout::setup::Destination>,
    cancel_setup: AtomicBool,
    checkout: OnceLock<Checkout>,
    linked: OnceLock<worktree::Picked>,
    commit: Mutex<Option<commit::Prepared>>,
    contact: Mutex<Option<contact::Prepared>>,
    sync: Mutex<Option<sync::Prepared>>,
    sync_source: Mutex<Option<Arc<sync::Source>>>,
    submodule: Mutex<Option<(String, submodule::Held)>>,
    prepared: Mutex<Option<Arc<graph::Tips>>>,
    solo: Mutex<graph::SoloReceipts>,
    local: Mutex<Option<Arc<comparison::Local>>>,
    /// The comparison the page has listed last. Its handler owns it, so a
    /// review opens files from it only while the page still can.
    listed: Mutex<Weak<revision::Table>>,
    subscription: Mutex<Option<Subscription>>,
    gate: Arc<Gate>,
}

impl Pin {
    /// A checkout picked by its registration is usable only while that holds
    /// and the project folder is still the one it was reached through. The
    /// checkout's own verification can see neither change.
    fn registered(&self) -> Result<(), GitFailure> {
        self.linked.get().map_or(Ok(()), worktree::Picked::verify)
    }

    /// Every answer read from the checkout leaves through here. The
    /// registration can pass to a copy while the read is under way, so it is
    /// checked last, and its loss outweighs whatever the read came back with.
    fn serve<T>(&self, read: impl FnOnce(&Self) -> Result<T, GitFailure>) -> Result<T, GitFailure> {
        let result = read(self);
        self.registered()?;
        result
    }
}

#[derive(Default)]
struct Gate {
    queued: AtomicBool,
    lost: AtomicBool,
}

impl Gate {
    fn accept(&self, lost: bool) -> bool {
        if lost {
            return !self.lost.swap(true, Ordering::AcqRel);
        }
        !self.lost.load(Ordering::Acquire) && !self.queued.swap(true, Ordering::AcqRel)
    }
}

#[derive(Clone)]
pub struct GitOperations {
    journal: Arc<journal::Journal>,
    reviews: review_access::Registry,
    requests: Requester<State, Event, u64, Reply>,
    latest: Source,
}

impl GitOperations {
    /// The link also supplies a fresh snapshot at admission and completion
    /// so a delayed watch task cannot extend a directory's lifetime.
    pub fn start(
        stamp: fn(&Path) -> Option<String>,
        manage_worktree: impl Fn(
                &GitTarget,
                u64,
                &keepdeck_git::operation::worktree::Plan,
            ) -> Result<crate::domain::wire::GitConflictOutcome, GitFailure>
            + Send
            + Sync
            + 'static,
        journal_path: std::path::PathBuf,
        with_write: impl Fn(&GitTarget, u64, Write<'_>, Publish<'_>) -> Result<(), GitFailure>
            + Send
            + Sync
            + 'static,
        latest: impl Fn() -> Roots + Send + Sync + 'static,
        watch: impl Fn(&Checkout, Signal) -> Option<Subscription> + Send + Sync + 'static,
    ) -> Self {
        let latest: Source = Arc::new(latest);
        let pending = PendingReplies::default();
        let reviews = review_access::Registry::default();
        let journal = Arc::new(journal::Journal::with_roots(journal_path, latest.clone()));
        let selected = Arc::new(OnceLock::new());
        let handler = Handler {
            selected: selected.clone(),
            reviews: reviews.clone(),
            latest: latest.clone(),
            pending: pending.clone(),
            pin: None,
            index: None,
            journal: journal.clone(),
            with_write: Arc::new(with_write),
            manage_worktree: Arc::new(manage_worktree),
            tips: None,
            preload: None,
            walk: None,
            search: None,
            history_archive: None,
            search_archive: None,
            summary: None,
            tree: None,
            local: None,
            comparison: None,
            conflict: None,
            plan: None,
            transfer: None,
            publishing: None,
            requirements: None,
            catalogs: BTreeMap::new(),
            table: Default::default(),
            changes: None,
            revision: None,
            access: CheckoutAccess { stamp, watch: Arc::new(watch) },
        };
        let machine = Runtime::start(State::new(latest()), update, work, handler);
        let states = machine.state();
        selected.get_or_init(|| Box::new(move |key| {
            let current = states.borrow();
            states.has_changed().is_ok() && current.value.admits_write(key)
        }));
        Self {
            journal,
            reviews,
            requests: Requester::new(machine, pending, |id| id),
            latest,
        }
    }

    pub fn refresh(&self, roots: Roots) -> bool {
        self.requests.send(Event::Roots(roots))
    }

    pub fn bind(&self) -> Result<String, GitFailure> {
        let owner = Uuid::new_v4().to_string();
        self.reviews.bind(owner.clone());
        self.requests
            .send(Event::Bound(owner.clone()))
            .then_some(owner)
            .ok_or(GitFailure::Unavailable)
    }

    pub fn revoke(&self, owner: String) {
        self.reviews.revoke(Some(&owner));
        self.requests.send(Event::Revoke(Some(owner)));
    }

    pub fn page_gone(&self) {
        self.reviews.revoke(None);
        self.requests.send(Event::Revoke(None));
    }

    pub async fn discover(
        &self,
        owner: String,
        target: GitTarget,
        selection: u64,
    ) -> Result<GitScope, GitFailure> {
        self.discover_at(owner, target, selection, None).await
    }

    pub async fn discover_at(
        &self,
        owner: String,
        target: GitTarget,
        selection: u64,
        expected_folder_path: Option<String>,
    ) -> Result<GitScope, GitFailure> {
        match self
            .request(|ask| Event::Discover {
                selection,
                ask,
                owner,
                key: Uuid::new_v4().to_string(),
                target,
                expected_folder_path,
                roots: (self.latest)(),
            })
            .await?
        {
            Observed::Selected(scope) => Ok(scope),
            Observed::Vacant => Err(GitFailure::NotCheckout),
            _ => Err(GitFailure::Unavailable),
        }
    }

    pub async fn snapshot(&self, owner: String, key: String) -> Result<GitSnapshot, GitFailure> {
        match self
            .request(|ask| Event::Snapshot {
                ask,
                owner,
                key,
                roots: (self.latest)(),
            })
            .await?
        {
            Observed::Snapshot(snapshot) => Ok(*snapshot),
            _ => Err(GitFailure::Unavailable),
        }
    }

    pub async fn commit_requirements(
        &self,
        owner: String,
        key: String,
    ) -> Result<GitCommitRequirements, GitFailure> {
        match self
            .request(|ask| Event::CommitRequirements {
                ask,
                owner,
                key,
                roots: (self.latest)(),
            })
            .await?
        {
            Observed::CommitRequirements(requirements) => Ok(requirements),
            _ => Err(GitFailure::Unavailable),
        }
    }

    pub fn cancel_comparison(&self, owner: String, key: String, local: bool, attempt: u64) {
        self.requests.send(Event::CancelComparison { owner, key, local, attempt });
    }

    pub async fn compare_local(
        &self,
        owner: String,
        key: String,
        request: GitLocalRequest,
    ) -> Result<Arc<GitComparison>, GitFailure> {
        match self
            .request(|ask| Event::Compare {
                ask,
                owner,
                key,
                request,
                roots: (self.latest)(),
            })
            .await?
        {
            Observed::LocalComparison(result) => Ok(result),
            _ => Err(GitFailure::Unavailable),
        }
    }

    pub async fn graph(
        &self,
        owner: String,
        key: String,
        request: GitGraphRequest,
    ) -> Result<GitGraphPage, GitFailure> {
        self.graph_recorded(owner, key, request, None, None).await
    }

    pub async fn graph_recorded(
        &self,
        owner: String,
        key: String,
        request: GitGraphRequest,
        query: Option<GitSearch>,
        record: Option<GitGraphRecord>,
    ) -> Result<GitGraphPage, GitFailure> {
        let listing = query.map_or(Listing::History, Listing::Search);
        match self.graph_page(owner, key, request, listing, record).await? {
            Observed::Page(page) => Ok(page),
            _ => Err(GitFailure::Unavailable),
        }
    }

    pub async fn graph_window(
        &self,
        owner: String,
        key: String,
        request: GitGraphWindowRequest,
    ) -> Result<Option<GitGraphWindowPage>, GitFailure> {
        match self
            .request(|ask| Event::GraphWindow {
                ask,
                owner,
                key,
                request,
                roots: (self.latest)(),
            })
            .await?
        {
            Observed::Window(page) => Ok(page),
            _ => Err(GitFailure::Unavailable),
        }
    }

    pub async fn branch_summary(
        &self,
        owner: String,
        key: String,
        request: GitGraphRequest,
        target: GitBranchTarget,
    ) -> Result<GitBranchSummary, GitFailure> {
        match self
            .page(owner, key, request, Listing::Summary(target))
            .await?
        {
            Observed::Summary(summary) => Ok(summary),
            _ => Err(GitFailure::Unavailable),
        }
    }

    pub async fn search(
        &self,
        owner: String,
        key: String,
        request: GitGraphRequest,
        query: GitSearch,
    ) -> Result<GitGraphPage, GitFailure> {
        self.graph_recorded(owner, key, request, Some(query), None).await
    }

    pub async fn tree(
        &self,
        owner: String,
        key: String,
        request: GitGraphRequest,
        directory: GitTreeDirectory,
    ) -> Result<GitTreePage, GitFailure> {
        match self
            .page(owner, key, request, Listing::Tree(directory))
            .await?
        {
            Observed::Tree(page) => Ok(page),
            _ => Err(GitFailure::Unavailable),
        }
    }

    pub async fn changes(
        &self,
        owner: String,
        key: String,
        request: GitGraphRequest,
        range: GitCommitRange,
    ) -> Result<GitCommitPage, GitFailure> {
        match self
            .page(
                owner,
                key,
                request,
                Listing::Changes(ChangeSource::Parent(range)),
            )
            .await?
        {
            Observed::Changes(page) => Ok(page),
            _ => Err(GitFailure::Unavailable),
        }
    }

    pub async fn range(
        &self,
        owner: String,
        key: String,
        request: GitGraphRequest,
        choice: GitRangeChoice,
    ) -> Result<GitCommitPage, GitFailure> {
        match self
            .page(
                owner,
                key,
                request,
                Listing::Changes(ChangeSource::Range(choice)),
            )
            .await?
        {
            Observed::Changes(page) => Ok(page),
            _ => Err(GitFailure::Unavailable),
        }
    }

    pub async fn export_patch(
        &self,
        owner: String,
        key: String,
        request: GitRangeExport,
    ) -> Result<Vec<u8>, GitFailure> {
        match self.revision(owner, key, Revision::Export(request)).await? {
            Observed::Patch(bytes) => Ok(bytes),
            _ => Err(GitFailure::Unavailable),
        }
    }

    pub async fn compare_commit(
        &self,
        owner: String,
        key: String,
        request: GitCommitRequest,
    ) -> Result<GitComparison, GitFailure> {
        match self.revision(owner, key, Revision::Change(request)).await? {
            Observed::Comparison(result) => Ok(*result),
            _ => Err(GitFailure::Unavailable),
        }
    }

    pub async fn file(
        &self,
        owner: String,
        key: String,
        request: GitFileRequest,
    ) -> Result<GitFile, GitFailure> {
        match self.revision(owner, key, Revision::File(request)).await? {
            Observed::File(result) => Ok(*result),
            _ => Err(GitFailure::Unavailable),
        }
    }

    pub async fn file_trace(
        &self,
        owner: String,
        key: String,
        request: GitTraceRequest,
    ) -> Result<GitTracePage, GitFailure> {
        match self.revision(owner, key, Revision::Trace(request)).await? {
            Observed::Trace(result) => Ok(result),
            _ => Err(GitFailure::Unavailable),
        }
    }

    async fn revision(&self, owner: String, key: String, request: Revision) -> Reply {
        self.request(|ask| Event::Revision {
            ask,
            owner,
            key,
            request,
            roots: (self.latest)(),
        })
        .await
    }

    async fn page(
        &self,
        owner: String,
        key: String,
        request: GitGraphRequest,
        listing: Listing,
    ) -> Reply {
        self.graph_page(owner, key, request, listing, None).await
    }

    async fn graph_page(
        &self,
        owner: String,
        key: String,
        request: GitGraphRequest,
        listing: Listing,
        record: Option<GitGraphRecord>,
    ) -> Reply {
        self.request(|ask| Event::Graph {
            ask,
            owner,
            key,
            request,
            listing,
            record,
            roots: (self.latest)(),
        })
        .await
    }

    pub async fn wait(&self, owner: String, key: String) -> Result<GitNotice, GitFailure> {
        match self
            .request(|ask| Event::Wait {
                ask,
                owner,
                key,
                roots: (self.latest)(),
            })
            .await?
        {
            Observed::Notice(notice) => Ok(notice),
            _ => Err(GitFailure::Unavailable),
        }
    }

    async fn request(&self, event: impl FnOnce(u64) -> Event) -> Reply {
        match self.requests.request(event).await {
            Response::Replied(reply) => reply,
            Response::NotSent | Response::Unanswered => Err(GitFailure::Unavailable),
        }
    }
}

enum Reader {
    History {
        shared: Arc<graph::Shared>,
        query: Option<GitSearch>,
        record: Option<(Arc<graph::Archive>, GitGraphRecord)>,
    },
    Summary(GitBranchTarget, Arc<AtomicBool>),
    Tree(tree::Reader, GitTreeDirectory),
    Changes(Arc<revision::Table>, ChangeSource, Arc<AtomicBool>),
}

impl Reader {
    fn read(self, pin: &Pin, tips: &graph::Tips, scope: String) -> Reply {
        match self {
            Self::History { shared, query, record } => {
                let page = graph::read(pin, tips, &shared, scope, query)?;
                if let Some((archive, record)) = record {
                    graph::record(&archive, record, &page);
                }
                Ok(Observed::Page(page))
            }
            Self::Summary(target, cancelled) => {
                graph::summary(pin, tips, scope, target, &cancelled).map(Observed::Summary)
            }
            Self::Changes(table, range, cancelled) => {
                let page = table.page(pin, scope, tips, range, &cancelled)?;
                *pin.listed.lock().unwrap() = Arc::downgrade(&table);
                Ok(Observed::Changes(page))
            }
            Self::Tree(reader, directory) => {
                let checkout = pin.checkout.get().ok_or(GitFailure::Revoked)?;
                let path = match &directory.path {
                    GitName::Text(path) => path.as_bytes(),
                    GitName::Raw { bytes } => bytes,
                };
                let page = reader.read(checkout, &directory.commit, path)?;
                Ok(Observed::Tree(GitTreePage {
                    scope,
                    version: tips.version.clone(),
                    commit: page.commit,
                    tree: page.tree,
                    entries: page.entries,
                    next: page.has_more.then(|| Uuid::new_v4().to_string()),
                }))
            }
        }
    }
}

fn read_requirements(pin: &Pin, cancelled: &AtomicBool) -> Reply {
    let checkout = pin.checkout.get().ok_or(GitFailure::Revoked)?;
    let Ok(found) = keepdeck_git::commit::requirements(checkout, cancelled) else {
        // Only a lost checkout invalidates other reads.
        content::verify(checkout, cancelled)?;
        return Err(GitFailure::Unavailable);
    };
    Ok(Observed::CommitRequirements(GitCommitRequirements {
        hooks: found.hooks,
        signing: found.signing,
    }))
}

struct Handler {
    selected: Arc<OnceLock<Selected>>,
    reviews: review_access::Registry,
    latest: Source,
    pending: PendingReplies<u64, Reply>,
    access: CheckoutAccess,
    with_write: WithWrite,
    manage_worktree: worktree::Manage,
    index: Option<index::Slot>,
    journal: Arc<journal::Journal>,
    pin: Option<(String, Arc<Pin>)>,
    tips: Option<Arc<graph::Tips>>,
    preload: Option<graph::Walk>,
    walk: Option<graph::Walk>,
    search: Option<graph::Walk>,
    history_archive: Option<Arc<graph::Archive>>,
    search_archive: Option<Arc<graph::Archive>>,
    summary: Option<comparison::Pending>,
    tree: Option<tree::Walk>,
    local: Option<Arc<comparison::Local>>,
    comparison: Option<comparison::Pending>,
    conflict: Option<comparison::Pending>,
    plan: Option<comparison::Pending>,
    transfer: Option<contact::Slot>,
    publishing: Option<(String, comparison::Pending)>,
    requirements: Option<comparison::Pending>,
    catalogs: BTreeMap<crate::domain::CatalogSlot, comparison::Pending>,
    table: Arc<revision::Table>,
    changes: Option<comparison::Pending>,
    revision: Option<comparison::Pending>,
}

impl Handler {
    fn archive(&mut self, source: GitGraphSource) -> &mut Option<Arc<graph::Archive>> {
        match source {
            GitGraphSource::History => &mut self.history_archive,
            GitGraphSource::Search => &mut self.search_archive,
        }
    }

    fn drop_archive(&mut self, source: GitGraphSource) {
        if let Some(archive) = self.archive(source).take() {
            archive.close();
        }
    }

    fn writer(&self, key: &str) -> Writer {
        Writer {
            with_write: self.with_write.clone(),
            selected: self.selected.clone(),
            key: key.to_owned(),
            pin: self.checkout_pin(key),
        }
    }

    fn checkout_pin(&self, key: &str) -> Option<Arc<Pin>> {
        self.pin
            .as_ref()
            .filter(|(active, _)| active == key)
            .map(|(_, pin)| pin.clone())
    }

    fn read_selected(
        &self,
        events: &Events<Event>,
        ask: u64,
        key: String,
        read: impl FnOnce(&Pin, String, &AtomicBool) -> Reply + Send + 'static,
    ) -> comparison::Pending {
        let pending = comparison::Pending::default();
        let cancelled = pending.0.clone();
        let pin = self.checkout_pin(&key).as_ref().map(Arc::downgrade);
        let latest = self.latest.clone();
        events.spawn(async move {
            let scope = key.clone();
            let result = supervised(move || {
                Ok(match pin.and_then(|p| p.upgrade()) {
                    Some(pin) => pin.serve(|pin| read(pin, scope, &cancelled)),
                    None => Err(GitFailure::Stale),
                })
            })
            .await
            .unwrap_or(Err(GitFailure::Unavailable));
            Some(Event::ReadFinished {
                ask,
                key,
                result,
                roots: latest(),
            })
        });
        pending
    }
}

impl Effects<Effect, Event> for Handler {
    fn run(&mut self, effect: Effect, events: &Events<Event>) {
        match effect {
            Effect::Setup { ask, key, target, generation, request } => {
                self.setup(events, ask, key, target, generation, request);
            }
            Effect::StopSetup(key) => self.stop_setup(&key),
            Effect::ReadConflict { ask, key, request } => {
                self.conflict = Some(self.read_selected(
                    events,
                    ask,
                    key,
                    move |pin, scope, cancelled| conflict::read(pin, scope, request, cancelled),
                ));
            }
            Effect::StopConflict => self.conflict = None,
            Effect::ReadPlan { ask, key, request } => {
                let local = self.local.clone();
                let journal = self.journal.clone();
                self.plan = None;
                if let Some(pin) = self.checkout_pin(&key) {
                    pin.commit.lock().unwrap().take();
                    pin.contact.lock().unwrap().take();
                    pin.submodule.lock().unwrap().take();
                }
                self.plan =
                    Some(
                        self.read_selected(events, ask, key, move |pin, scope, cancelled| {
                            integration::preview(
                                pin,
                                scope,
                                request,
                                cancelled,
                                &journal,
                                local.as_deref(),
                            )
                        }),
                    );
            }
            Effect::InspectContact {
                ask,
                key,
                target,
                generation,
                plan,
                inspection,
            } => {
                let latest = self.latest.clone();
                let journal = self.journal.clone();
                let slot = contact::Slot::default();
                self.transfer = Some(slot.clone());
                self.plan = Some(
                    self.read_selected(events, ask, key, move |pin, _, cancelled| {
                        // The worker can have waited in the queue since admission.
                        if !latest().matches_generation(&target, generation) {
                            return Err(GitFailure::Revoked);
                        }
                        if cancelled.load(Ordering::Acquire) {
                            return Err(GitFailure::RemoteCancelled);
                        }
                        match inspection {
                            crate::domain::sync::Inspection::Integrate { kind } => {
                                sync::integrate(pin, &plan, kind, cancelled, &journal)
                            }
                            crate::domain::sync::Inspection::Direct(direct) => {
                                sync::inspect(pin, &plan, cancelled, slot, &journal, direct)
                            }
                            crate::domain::sync::Inspection::Review => {
                                contact::inspect(pin, &plan, cancelled, slot, &journal)
                            }
                        }
                    }),
                );
            }
            Effect::StopPlan => {
                self.plan = None;
                if let Some(slot) = self.transfer.take() {
                    // Scratch cleanup can involve many files. Never block the actor.
                    events.spawn(async move {
                        let _ = supervised(move || {
                            drop(slot);
                            Ok(())
                        })
                        .await;
                        None
                    });
                }
            }
            Effect::RunOperation {
                ask,
                key,
                target,
                generation,
                request,
            } => {
                self.run_operation(events, key, ask, target, generation, request);
            }
            Effect::SaveResolution {
                ask,
                key,
                target,
                generation,
                request,
            } => {
                self.save_resolution(events, key, ask, target, generation, request);
            }
            Effect::Commit {
                ask,
                key,
                target,
                generation,
                request,
            } => {
                self.commit(events, key, ask, target, generation, request);
            }
            Effect::PrepareIndex {
                ask,
                key,
                request,
                pair,
            } => self.prepare_index(events, key, ask, request, pair),
            Effect::ApplyIndex {
                ask,
                key,
                target,
                generation,
            } => self.apply_index(events, key, ask, target, generation),
            Effect::DropIndex => self.index = None,
            Effect::AcceptLocal(key) => {
                self.local = self
                    .pin
                    .as_ref()
                    .filter(|(active, _)| *active == key)
                    .and_then(|(_, pin)| pin.local.lock().unwrap().take());
            }
            Effect::StopComparison => self.comparison = None,
            Effect::StopCatalog(catalog) => {
                self.catalogs.remove(&catalog);
            }
            Effect::ReadCatalog { catalog, ask, key, project } => {
                let slot = catalog.slot();
                let journal = self.journal.clone();
                let stamp = self.access.stamp;
                let pending =
                    self.read_selected(
                        events,
                        ask,
                        key,
                        move |pin, scope, cancelled| match catalog {
                            Catalog::Sync {
                                version,
                                preferences,
                                ..
                            } => sync::options(pin, scope, version, preferences, cancelled),
                            Catalog::Submodules { version } => submodule::read(pin, &version, cancelled),
                            Catalog::DiscardPoints { version } => discard::read(pin, &version, &journal, cancelled),
                            Catalog::ResetPoints { version } => reset::read(pin, &version, &journal, cancelled),
                            Catalog::Stashes { version } => stash::read(pin, &version, cancelled),
                            Catalog::Tag { version, name } => {
                                tag::read(pin, &version, &name, cancelled)
                            }
                            Catalog::Remotes => remote::list(pin, scope, cancelled),
                            Catalog::Worktrees { opening } => {
                                worktree::list(pin, opening.as_deref(), cancelled)
                            }
                            Catalog::ProjectWorktrees => {
                                let project = project.ok_or(GitFailure::Stale)?;
                                worktree::project(pin, &project, stamp, cancelled)
                            }
                            Catalog::Reflog(reference) => {
                                reflog::list(pin, reference.as_deref(), cancelled)
                            }
                        },
                    );
                self.catalogs.insert(slot, pending);
            }
            Effect::StopRequirements => self.requirements = None,
            Effect::ReadCommitRequirements { ask, key } => {
                self.requirements =
                    Some(self.read_selected(events, ask, key, |pin, _, cancelled| {
                        read_requirements(pin, cancelled)
                    }));
            }
            Effect::StopRevision => self.revision = None,
            Effect::ReadComparison { ask, key, request } => {
                let local = self.local.clone();
                self.comparison =
                    Some(
                        self.read_selected(events, ask, key, move |pin, scope, cancelled| {
                            local
                                .ok_or(GitFailure::Stale)?
                                .read(pin, scope, request, cancelled)
                                .map(|pair| Observed::LocalComparison(Arc::new(pair)))
                        }),
                    );
            }
            Effect::ReadRevision { ask, key, request } => {
                let table = self.table.clone();
                self.revision = Some(self.read_selected(
                    events,
                    ask,
                    key,
                    move |pin, scope, cancelled| table.read(pin, scope, request, cancelled),
                ));
            }
            Effect::DropPreload => self.preload = None,
            Effect::AcceptGraph(key) => {
                self.table = Default::default();
                self.tips = self
                    .pin
                    .as_ref()
                    .filter(|(active, _)| *active == key)
                    .and_then(|(_, pin)| pin.prepared.lock().unwrap().clone());
            }
            Effect::RememberSoloPage {
                key,
                name,
                tip,
                end,
                parent,
            } => {
                if let (Some(pin), Some(tips)) = (self.checkout_pin(&key), self.tips.as_ref()) {
                    pin.solo
                        .lock()
                        .unwrap()
                        .remember(tips, name, tip, end, parent);
                }
            }
            Effect::DropGraphArchive(source) => self.drop_archive(source),
            Effect::ReadGraphWindow {
                ask,
                key,
                source,
                index,
            } => {
                let archive = self.archive(source).clone();
                let pin = self.checkout_pin(&key).as_ref().map(Arc::downgrade);
                let tips = self.tips.clone();
                let latest = self.latest.clone();
                events.spawn(async move {
                    let scope = key.clone();
                    let result = supervised(move || {
                        Ok(match (pin.and_then(|pin| pin.upgrade()), tips, archive) {
                            (Some(pin), Some(tips), Some(archive)) => {
                                graph::read_window(&pin, &tips, &archive, scope, index)
                                    .map(Observed::Window)
                            }
                            _ => Err(GitFailure::Stale),
                        })
                    })
                    .await
                    .unwrap_or(Err(GitFailure::Unavailable));
                    Some(Event::GraphWindowFinished {
                        ask,
                        key,
                        source,
                        roots: latest(),
                        result,
                    })
                });
            }
            Effect::StopWalk(Stream::History) => self.walk = None,
            Effect::StopWalk(Stream::Search) => self.search = None,
            Effect::StopWalk(Stream::Summary) => self.summary = None,
            Effect::StopWalk(Stream::Tree) => self.tree = None,
            Effect::StopWalk(Stream::Changes) => self.changes = None,
            Effect::ReadPage {
                ask,
                key,
                attempt,
                open,
                listing,
                record,
            } => {
                let (stream, reader) = match listing {
                    Listing::Summary(target) => {
                        let pending = self.summary.insert(comparison::Pending::default());
                        (
                            Stream::Summary,
                            Some(Reader::Summary(target, pending.0.clone())),
                        )
                    }
                    Listing::History | Listing::Search(_) => {
                        let (stream, walk, archive, query) = if let Listing::Search(query) = listing {
                            (Stream::Search, &mut self.search, &mut self.search_archive, Some(query))
                        } else {
                            (Stream::History, &mut self.walk, &mut self.history_archive, None)
                        };
                        if open {
                            *walk = Some(if stream == Stream::History {
                                self.preload.take().unwrap_or_default()
                            } else {
                                graph::Walk::default()
                            });
                        }
                        if open && record.is_some() {
                            *archive = Some(Arc::new(graph::Archive::new(query.clone())));
                        }
                        let record = archive.clone().zip(record);
                        let reader = walk.as_ref().map(|w| Reader::History {
                            shared: w.shared.clone(),
                            query,
                            record,
                        });
                        (stream, reader)
                    }
                    Listing::Changes(range) => {
                        if open {
                            self.table = Default::default();
                            self.changes = Some(comparison::Pending::default());
                        }
                        let reader = self.changes.as_ref().map(|pending| {
                            Reader::Changes(self.table.clone(), range, pending.0.clone())
                        });
                        (Stream::Changes, reader)
                    }
                    Listing::Tree(directory) => {
                        if open {
                            self.tree = Some(tree::Walk::default());
                        }
                        let page = self
                            .tree
                            .as_ref()
                            .map(|walk| Reader::Tree(walk.reader(), directory));
                        (Stream::Tree, page)
                    }
                };
                let pin = self
                    .pin
                    .as_ref()
                    .filter(|(active, _)| *active == key)
                    .map(|(_, pin)| Arc::downgrade(pin));
                let tips = self.tips.clone();
                let latest = self.latest.clone();
                events.spawn(async move {
                    let scope = key.clone();
                    let result = supervised(move || {
                        Ok(match (pin.and_then(|p| p.upgrade()), tips, reader) {
                            (Some(pin), Some(tips), Some(reader)) => {
                                pin.serve(|pin| reader.read(pin, &tips, scope))
                            }
                            _ => Err(GitFailure::Stale),
                        })
                    })
                    .await
                    .unwrap_or(Err(GitFailure::Unavailable));
                    Some(Event::Page {
                        ask,
                        key,
                        attempt,
                        stream,
                        roots: latest(),
                        result,
                    })
                });
            }
            Effect::Answer(ask, result) => {
                self.pending.complete(ask, result);
            }
            Effect::Check { key, ask } => {
                events.send(Event::Checked {
                    key,
                    ask,
                    roots: (self.latest)(),
                });
            }
            Effect::Listen(key) => {
                if let Some((_, pin)) = self.pin.as_ref().filter(|(active, _)| *active == key) {
                    pin.gate.queued.store(false, Ordering::Release);
                }
            }
            Effect::CancelCommit(token) => self.cancel_commit(&token),
            Effect::Release(key) => {
                if self.pin.as_ref().is_some_and(|(active, _)| *active == key) {
                    self.publishing = None;
                    self.preload = None;
                    self.walk = None;
                    self.search = None;
                    self.drop_archive(GitGraphSource::History);
                    self.drop_archive(GitGraphSource::Search);
                    self.summary = None;
                    self.tree = None;
                    self.tips = None;
                    self.comparison = None;
                    self.revision = None;
                    self.changes = None;
                    self.table = Default::default();
                    self.local = None;
                    // A native watcher can join a thread on drop.
                    self.reviews.release(&key);
                    let old = self.pin.take();
                    events.spawn(async move {
                        let _ = supervised(move || {
                            drop(old);
                            Ok(())
                        })
                        .await;
                        None
                    });
                }
            }
            Effect::Probe { ask, key, read } => {
                if matches!(read, Read::Open { .. }) {
                    let pin = Arc::new(Pin::default());
                    self.reviews.select(key.clone(), &pin);
                    self.pin = Some((key.clone(), pin));
                }
                let pin = self
                    .pin
                    .as_ref()
                    .filter(|(active, _)| *active == key)
                    .map(|(_, pin)| Arc::downgrade(pin));
                let preload = matches!(read, Read::Snapshot { preload: true, .. })
                    .then(|| self.preload.insert(graph::Walk::default()).shared.clone());
                let access = self.access.clone();
                let journal = self.journal.clone();
                let notify = events.clone();
                let latest = self.latest.clone();
                events.spawn(async move {
                    let scope = key.clone();
                    let result = supervised(move || {
                        Ok(match pin.and_then(|pin| pin.upgrade()) {
                            Some(pin) => pin.serve(|pin| {
                                probe(pin, scope, read, access, notify, &journal, preload.as_deref())
                            }),
                            None => Err(GitFailure::Revoked),
                        })
                    })
                    .await
                    .unwrap_or(Err(GitFailure::Unavailable));
                    Some(Event::Observed {
                        ask,
                        key,
                        roots: latest(),
                        result,
                    })
                });
            }
        }
    }
}

fn probe(
    pin: &Pin,
    scope: String,
    read: Read,
    access: CheckoutAccess,
    events: Events<Event>,
    journal: &journal::Journal,
    preload: Option<&graph::Shared>,
) -> Reply {
    let (path, folder, linked) = match read {
        Read::Open { path, folder, linked } => (path, folder, linked),
        Read::Snapshot { include_shared, .. } => {
            return snapshot::read(pin, Some(journal), scope, include_shared, preload)
                .map(|value| Observed::Snapshot(Box::new(value)));
        }
    };
    let checkout = match Checkout::open(Path::new(&path)) {
        Ok(checkout) => checkout,
        Err(_) if folder.is_some() || linked.is_some() => return Err(GitFailure::Changed),
        Err(keepdeck_git::GitError::Command { status: Some(128), .. }) => {
            let at = keepdeck_git::checkout::setup::Destination::inspect(Path::new(&path))
                .ok_or(GitFailure::Unavailable)?;
            pin.destination.set(at).map_err(|_| GitFailure::Changed)?;
            return Ok(Observed::Vacant);
        }
        Err(_) => return Err(GitFailure::Unavailable),
    };
    if let Some(folder) = folder {
        // Only the folder's own checkout has to be opened at its root.
        if linked.is_none() && checkout.selected() != checkout.layout().root
            || !matches_folder(&checkout, &folder, access.stamp)
        {
            return Err(GitFailure::Changed);
        }
        checkout.verify().map_err(|_| GitFailure::Changed)?;
    }
    let checkout = match linked {
        Some(picked) => worktree::open_linked(pin, checkout, &picked)?,
        None => checkout,
    };
    pin.checkout
        .set(checkout)
        .map_err(|_| GitFailure::Changed)?;
    let checkout = pin.checkout.get().ok_or(GitFailure::Revoked)?;
    let key = scope.clone();
    let gate = pin.gate.clone();
    let notify = events.clone();
    let signal = Box::new(move |lost: bool| {
        if gate.accept(lost) {
            notify.send(Event::Invalidate {
                key: key.clone(),
                lost,
            });
        }
    });
    let subscription = (access.watch)(checkout, signal);
    // A watcher that partially started may already have reported its loss.
    if subscription.is_none() && pin.gate.accept(true) {
        // Manual reads still work when native watching is unavailable.
        events.send(Event::Invalidate {
            key: scope.clone(),
            lost: true,
        });
    }
    *pin.subscription
        .lock()
        .map_err(|_| GitFailure::Unavailable)? = subscription;
    let dir = checkout.selected();
    let branch = repo::current_branch_bytes(dir).map_err(|_| GitFailure::Changed)?;
    // A missing local object is not evidence that the checkout changed.
    // Still give a concurrent branch switch or replacement precedence.
    let oid = repo::head_commit(dir);
    let full = dir == checkout.layout().root && oid.is_ok();
    let current = oid.as_ref().ok().and_then(|oid| oid.as_deref());
    // Only a pinned root can carry presentation state across discoveries.
    // The final verification below covers this observation as well.
    let checkout_id = if full { review::worktree_id(checkout).ok() } else { None };
    let (recovery, earlier_recovery, pending_pushes) = if full {
        match journal::pending_pushes(checkout, journal) {
            Ok(pending) => {
                let (recovery, earlier) =
                    journal::recover(checkout, journal, branch.as_deref(), current)?;
                (recovery, earlier, pending)
            }
            Err(_) => (
                Some(crate::domain::wire::GitIndexRecovery::Unavailable),
                None,
                None,
            ),
        }
    } else {
        (None, None, None)
    };
    let index_locked = if full {
        journal::index_locked(checkout)
    } else {
        None
    };
    if branch != repo::current_branch_bytes(dir).map_err(|_| GitFailure::Changed)?
        || recovery.is_some()
            && repo::head_commit(dir).map_err(|_| GitFailure::Changed)?.as_deref() != current
    {
        return Err(GitFailure::Changed);
    }
    checkout.verify().map_err(|_| GitFailure::Changed)?;
    let head = git_head(branch, oid.map_err(|_| GitFailure::HeadUnavailable)?)?;
    let layout = checkout.layout();
    Ok(Observed::Selected(GitScope {
        scope,
        checkout_id,
        extent: if dir == layout.root {
            GitExtent::Checkout
        } else {
            GitExtent::Folder
        },
        linked: layout.private != layout.common,
        recovery,
        earlier_recovery,
        index_locked,
        pending_pushes,
        head,
    }))
}

fn matches_folder(
    checkout: &Checkout,
    folder: &keepdeck_lifecycle_api::LiveGitFolder,
    stamp: fn(&Path) -> Option<String>,
) -> bool {
    let layout = checkout.layout();
    layout.root == Path::new(&folder.root)
        && layout.common == Path::new(&folder.common)
        && stamp(checkout.selected()).as_ref() == Some(&folder.identity)
        && stamp(&layout.common).as_ref() == Some(&folder.common_identity)
}

fn git_head(branch: Option<Box<[u8]>>, oid: Option<String>) -> Result<GitHead, GitFailure> {
    Ok(match (branch.map(|b| b.into_vec().into()), oid) {
        (Some(branch), Some(oid)) => GitHead::Branch { branch, oid },
        (Some(branch), None) => GitHead::Unborn { branch },
        (None, Some(oid)) => GitHead::Detached { oid },
        (None, None) => return Err(GitFailure::Changed),
    })
}

#[cfg(test)]
mod tests;
