//! One selected checkout per activation. The lifecycle link supplies whole
//! snapshots, including at the two ends of every disk request.

pub(crate) mod anchor;
mod branch;
pub(crate) mod comparison;
pub(crate) use integration::{Approval, Preview};
mod conflict;
mod graph;
pub(crate) mod history;
pub(crate) mod index;
mod integration;
pub(crate) mod journal;
pub mod pair;
pub mod reading;
pub(crate) mod reset;
pub(crate) mod review;
pub(crate) mod rewrite;
pub(crate) mod stash;
pub(crate) mod sync;
pub(crate) mod tag_range;
pub mod talk;
pub(crate) use graph::{ChangeSource, Listing, Revision, Stream};
pub mod wire;

pub(crate) const GRAPH_PAGE_SIZE: usize = 128;

use keepdeck_fsm::{stay, to, Next, Owed};
use keepdeck_lifecycle_api::{LiveDirectory, LiveRoots, LiveWorkspace};
use std::collections::BTreeMap;
use std::sync::Arc;
use wire::{
    GitComparison, GitExtent, GitFailure, GitGraphPage, GitGraphRequest, GitLocalRequest,
    GitNotice, GitScope, GitSnapshot, GitTarget, GitTreePage,
};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Roots {
    pub version: u64,
    pub live: LiveRoots,
}

impl Roots {
    pub(crate) fn matches_generation(&self, target: &GitTarget, generation: u64) -> bool {
        self.resolve(target).is_some_and(|at| at.generation == generation)
    }

    pub(crate) fn resolve(&self, target: &GitTarget) -> Option<&LiveDirectory> {
        let ws = self.live.0.get(&target.workspace)?;
        if ws.instance != target.instance || ws.assigned_at != target.assigned_at {
            return None;
        }
        let folder = target.folder_id.as_deref();
        let at = match (&target.linked, &target.team) {
            (Some(_), Some(_)) => return None,
            // Its own grant is the source folder's. Losing that loses this.
            (Some(_), None) => ws.linked_source(folder?)?,
            (None, team) => ws.git_directory(team.as_ref().map(|t| &t.id), folder)?,
        };
        target.team.as_ref().is_none_or(|team| team.assigned_at == at.assigned_at).then_some(at)
    }
}

/// Whether what Git shows of a project is no longer the same. Directories
/// held by panes alone are not Git's: every other field counts.
fn project_changed(before: Option<&Arc<LiveWorkspace>>, now: Option<&Arc<LiveWorkspace>>) -> bool {
    let (Some(before), Some(now)) = (before, now) else {
        return before.is_some() || now.is_some();
    };
    let LiveWorkspace { instance, assigned_at, generation, folders, teams, git_folders, unproven, starts: _ } = &**before;
    *instance != now.instance || *assigned_at != now.assigned_at || *generation != now.generation
        || *folders != now.folders || *teams != now.teams
        || *git_folders != now.git_folders || *unproven != now.unproven
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Catalog {
    Sync {
        version: String,
        attempt: u64,
        preferences: wire::GitSyncPreferences,
    },
    Remotes,
    Worktrees,
    ProjectWorktrees,
    Reflog(Option<String>),
    DiscardPoints { version: String },
    ResetPoints { version: String },
    Stashes { version: String },
    Submodules { version: String },
    Tag { version: String, name: String },
}

// Different branches replace each other in one bounded reflog slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum CatalogSlot {
    Sync,
    Remotes,
    Worktrees,
    ProjectWorktrees,
    Reflog,
    DiscardPoints,
    ResetPoints,
    Stashes,
    Submodules,
    Tag,
}

impl Catalog {
    pub(crate) fn slot(&self) -> CatalogSlot {
        match self {
            Self::Sync { .. } => CatalogSlot::Sync,
            Self::Remotes => CatalogSlot::Remotes,
            Self::Worktrees => CatalogSlot::Worktrees,
            Self::ProjectWorktrees => CatalogSlot::ProjectWorktrees,
            Self::Reflog(_) => CatalogSlot::Reflog,
            Self::DiscardPoints { .. } => CatalogSlot::DiscardPoints,
            Self::ResetPoints { .. } => CatalogSlot::ResetPoints,
            Self::Stashes { .. } => CatalogSlot::Stashes,
            Self::Submodules { .. } => CatalogSlot::Submodules,
            Self::Tag { .. } => CatalogSlot::Tag,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Selection {
    key: String,
    target: GitTarget,
    generation: u64,
    pending: Option<u64>,
    requirements: Option<u64>,
    catalogs: BTreeMap<CatalogSlot, u64>,
    extent: Option<GitExtent>,
    setup: Setup,
    waiting: Option<u64>,
    notice: Notice,
    project_changed: bool,
    graph: graph::Graph,
    comparison: comparison::Comparison,
    conflict: conflict::Conflict,
    planner: integration::Planner,
    sync: sync::Options,
    index: index::Index,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Setup {
    Closed,
    Ready,
    Running(u64),
    Cancelled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Notice {
    Quiet,
    Grouping,
    Ready,
    Lost,
    Stopped,
}

impl Selection {
    // A wait can outlive its grant. Sample lifecycle again when a native
    // notification, rather than a new request, wakes the caller.
    fn wake(&self, effects: &mut Vec<Effect>) {
        if let Some(ask) = self.waiting {
            effects.push(Effect::Check {
                key: self.key.clone(),
                ask,
            });
        }
    }

    fn deliver(&mut self, effects: &mut Vec<Effect>) {
        let Some(ask) = self.waiting else { return };
        if std::mem::take(&mut self.project_changed) {
            self.waiting = None;
            effects.push(Effect::Answer(ask, Ok(Observed::Notice(GitNotice::ProjectFolders))));
            return;
        }
        let notice = match self.notice {
            Notice::Ready => {
                self.notice = Notice::Quiet;
                // Reopen the event gate before the client can start a read.
                effects.push(Effect::Listen(self.key.clone()));
                GitNotice::Changed
            }
            Notice::Lost => {
                self.notice = Notice::Stopped;
                GitNotice::Lost
            }
            _ => return,
        };
        self.waiting = None;
        effects.push(Effect::Answer(ask, Ok(Observed::Notice(notice))));
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct State {
    sync_writes: BTreeMap<u64, sync::Writing>,
    owner: Option<String>,
    last_selection: u64,
    roots: Roots,
    selected: Option<Selection>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Observed {
    Vacant,
    Review(GitTarget, u64),
    Conflict {
        file: Box<wire::GitConflictFile>,
        stamp: String,
    },
    Resolution(wire::GitResolutionOutcome),
    OperationResult(wire::GitConflictOutcome),
    SyncOptions(Arc<sync::Offers>),
    Synced(wire::GitSyncResult),
    Approved(Approval),
    BranchOccupied(Option<String>),
    CommitApproved(Arc<wire::GitCommitPlan>),
    Contact(Arc<wire::GitContact>),
    PushChecked(wire::GitPushCheck),
    Advertisement(wire::GitAdvertisement),
    Selected(GitScope),
    Plan(wire::GitIndexPlan),
    Outcome(wire::GitIndexOutcome),
    Notice(GitNotice),
    Snapshot(Box<GitSnapshot>),
    CommitRequirements(wire::GitCommitRequirements),
    Remotes(Vec<wire::GitRemote>),
    Reflog(wire::GitReflog),
    DiscardPoints(Vec<wire::GitDiscardPoint>),
    ResetPoints(Vec<wire::GitResetPoint>),
    Stashes(Vec<wire::GitStashEntry>),
    Submodules(Vec<wire::GitSubmodule>),
    Tag(wire::GitTag),
    Worktrees(Vec<wire::GitWorktree>),
    ProjectWorktrees(wire::GitProjectWorktrees),
    CommitResult(wire::GitCommitResult),
    Page(GitGraphPage),
    Window(Option<wire::GitGraphWindowPage>),
    Summary(wire::GitBranchSummary),
    Tree(GitTreePage),
    Changes(wire::GitCommitPage),
    Patch(Vec<u8>),
    File(Box<wire::GitFile>),
    Trace(wire::GitTracePage),
    Comparison(Box<GitComparison>),
    LocalComparison(Arc<GitComparison>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Read {
    Open {
        path: String,
        folder: Option<Box<keepdeck_lifecycle_api::LiveGitFolder>>,
        linked: Option<wire::GitLinked>,
    },
    Snapshot { include_shared: bool, preload: bool },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CommitIntent {
    Direct(wire::GitLocalCommitRequest),
    Approved(wire::GitStartRequest),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum OperationWrite {
    AcknowledgePush(String),
    Conflict(wire::GitConflictActionRequest),
    Start {
        id: String,
        plan: Approval,
        sync: Option<wire::GitSyncReceipt>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Event {
    StartSync {
        ask: u64,
        owner: String,
        key: String,
        roots: Roots,
        version: String,
        intent_id: String,
        receipt_id: String,
    },
    CancelSync {
        owner: String,
        key: String,
        intent_id: String,
    },
    Setup {
        owner: String,
        selection: u64,
        roots: Roots,
        ask: u64,
        request: wire::GitSetup,
    },
    CancelSetup { owner: String, selection: u64 },
    SetupFinished {
        ask: u64,
        key: String,
        result: Result<wire::GitConflictOutcome, GitFailure>,
    },
    Review {
        ask: u64,
        owner: String,
        key: String,
        roots: Roots,
    },
    Preview {
        ask: u64,
        owner: String,
        key: String,
        roots: Roots,
        request: Preview,
    },
    InspectContact {
        ask: u64,
        owner: String,
        key: String,
        roots: Roots,
        token: String,
    },
    CancelContact {
        owner: String,
        key: String,
        token: String,
    },
    StartPlan {
        ask: u64,
        owner: String,
        key: String,
        roots: Roots,
        request: wire::GitStartRequest,
    },
    Conflict {
        ask: u64,
        owner: String,
        key: String,
        roots: Roots,
        request: wire::GitConflictRequest,
    },
    SaveResolution {
        ask: u64,
        owner: String,
        key: String,
        roots: Roots,
        request: wire::GitResolutionRequest,
    },
    AcknowledgePush {
        ask: u64,
        owner: String,
        key: String,
        roots: Roots,
        id: String,
    },
    ApplyConflict {
        ask: u64,
        owner: String,
        key: String,
        roots: Roots,
        request: wire::GitConflictActionRequest,
    },
    OperationApplied {
        ask: u64,
        key: String,
        result: Result<wire::GitConflictOutcome, GitFailure>,
    },
    ResolutionSaved {
        ask: u64,
        key: String,
        result: Result<wire::GitResolutionOutcome, GitFailure>,
    },
    Commit {
        ask: u64,
        owner: String,
        key: String,
        roots: Roots,
        request: wire::GitLocalCommitRequest,
    },
    PublishCommit {
        ask: u64,
        owner: String,
        key: String,
        roots: Roots,
        request: wire::GitStartRequest,
    },
    Committed {
        ask: u64,
        key: String,
        result: Result<wire::GitCommitResult, GitFailure>,
    },
    PrepareIndex {
        ask: u64,
        owner: String,
        key: String,
        roots: Roots,
        request: wire::GitIndexRequest,
    },
    Prepared {
        ask: u64,
        key: String,
        roots: Roots,
        result: Result<wire::GitIndexPlan, GitFailure>,
    },
    DecideIndex {
        ask: u64,
        owner: String,
        key: String,
        roots: Roots,
        id: String,
        decision: wire::GitIndexDecision,
    },
    Applied {
        ask: u64,
        key: String,
        result: Result<wire::GitIndexOutcome, GitFailure>,
    },
    ExpireIndex(String),
    Bound(String),
    Revoke(Option<String>),
    CancelCommit {
        owner: String,
        key: String,
        token: String,
    },
    Roots(Roots),
    Discover {
        selection: u64,
        ask: u64,
        owner: String,
        key: String,
        target: GitTarget,
        expected_folder_path: Option<String>,
        roots: Roots,
    },
    Snapshot {
        ask: u64,
        owner: String,
        key: String,
        roots: Roots,
    },
    Catalog {
        catalog: Catalog,
        ask: u64,
        owner: String,
        key: String,
        roots: Roots,
    },
    VacantProjectWorktrees {
        ask: u64,
        owner: String,
        selection: u64,
        roots: Roots,
    },
    CommitRequirements {
        ask: u64,
        owner: String,
        key: String,
        roots: Roots,
    },
    CancelComparison {
        owner: String,
        key: String,
        local: bool,
        attempt: u64,
    },
    Compare {
        ask: u64,
        owner: String,
        key: String,
        request: GitLocalRequest,
        roots: Roots,
    },
    Revision {
        ask: u64,
        owner: String,
        key: String,
        request: Revision,
        roots: Roots,
    },
    ReadFinished {
        ask: u64,
        key: String,
        roots: Roots,
        result: Reply,
    },
    Graph {
        ask: u64,
        owner: String,
        key: String,
        request: GitGraphRequest,
        listing: Listing,
        record: Option<wire::GitGraphRecord>,
        roots: Roots,
    },
    GraphWindow {
        ask: u64,
        owner: String,
        key: String,
        request: wire::GitGraphWindowRequest,
        roots: Roots,
    },
    GraphWindowFinished {
        ask: u64,
        key: String,
        source: wire::GitGraphSource,
        roots: Roots,
        result: Reply,
    },
    Page {
        ask: u64,
        key: String,
        attempt: u64,
        stream: Stream,
        result: Reply,
        roots: Roots,
    },
    ExpirePreload(String),
    Expire {
        stream: Stream,
        key: String,
        attempt: u64,
        next: String,
    },
    Wait {
        ask: u64,
        owner: String,
        key: String,
        roots: Roots,
    },
    Invalidate {
        key: String,
        lost: bool,
    },
    Flush(String),
    Checked {
        key: String,
        ask: u64,
        roots: Roots,
    },
    Observed {
        ask: u64,
        key: String,
        roots: Roots,
        result: Reply,
    },
}

pub(crate) type Reply = Result<Observed, GitFailure>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Effect {
    Setup {
        ask: u64,
        key: String,
        target: GitTarget,
        generation: u64,
        request: wire::GitSetup,
    },
    StopSetup(String),
    ReadPlan {
        ask: u64,
        key: String,
        request: Preview,
    },
    InspectContact {
        ask: u64,
        key: String,
        target: GitTarget,
        generation: u64,
        plan: Arc<wire::GitContact>,
        inspection: sync::Inspection,
    },
    StopPlan,
    ReadConflict {
        ask: u64,
        key: String,
        request: wire::GitConflictRequest,
    },
    StopConflict,
    RunOperation {
        ask: u64,
        key: String,
        target: GitTarget,
        generation: u64,
        request: OperationWrite,
    },
    SaveResolution {
        ask: u64,
        key: String,
        target: GitTarget,
        generation: u64,
        request: wire::GitResolutionRequest,
    },
    Commit {
        ask: u64,
        key: String,
        target: GitTarget,
        generation: u64,
        request: CommitIntent,
    },
    PrepareIndex {
        ask: u64,
        key: String,
        request: wire::GitIndexRequest,
        pair: Option<Arc<GitComparison>>,
    },
    DropIndex,
    ApplyIndex {
        ask: u64,
        key: String,
        target: GitTarget,
        generation: u64,
    },
    AcceptGraph(String),
    RememberSoloPage {
        key: String,
        name: wire::GitName,
        tip: String,
        end: String,
        parent: Option<String>,
    },
    DropPreload,
    AcceptLocal(String),
    StopComparison,
    ReadCatalog {
        catalog: Catalog,
        ask: u64,
        key: String,
        project: Option<Arc<LiveWorkspace>>,
    },
    StopCatalog(CatalogSlot),
    StopRequirements,
    ReadCommitRequirements {
        ask: u64,
        key: String,
    },
    StopRevision,
    ReadRevision {
        key: String,
        ask: u64,
        request: Revision,
    },
    ReadComparison {
        ask: u64,
        key: String,
        request: GitLocalRequest,
    },
    ReadPage {
        ask: u64,
        key: String,
        attempt: u64,
        open: bool,
        listing: Listing,
        record: Option<wire::GitGraphRecord>,
    },
    ReadGraphWindow {
        ask: u64,
        key: String,
        source: wire::GitGraphSource,
        index: u32,
    },
    DropGraphArchive(wire::GitGraphSource),
    StopWalk(Stream),
    Probe {
        ask: u64,
        key: String,
        read: Read,
    },
    Release(String),
    CancelCommit(String),
    Listen(String),
    Check {
        key: String,
        ask: u64,
    },
    Answer(u64, Reply),
}

impl State {
    pub(crate) fn new(roots: Roots) -> Self {
        Self {
            roots,
            ..Self::default()
        }
    }

    pub(crate) fn admits_write(&self, key: &str) -> bool {
        self.selected.as_ref().is_some_and(|s| s.key == key)
    }

    fn reader(
        &mut self,
        roots: Roots,
        owner: &str,
        key: &str,
        ask: u64,
        checkout_only: bool,
        effects: &mut Vec<Effect>,
    ) -> Option<&mut Selection> {
        self.observe(roots, effects);
        let Some(current) = self
            .selected
            .as_mut()
            .filter(|s| s.key == key && self.owner.as_deref() == Some(owner))
        else {
            effects.push(Effect::Answer(ask, Err(GitFailure::Revoked)));
            return None;
        };
        if checkout_only && current.extent != Some(GitExtent::Checkout) {
            effects.push(Effect::Answer(ask, Err(GitFailure::NotCheckout)));
            return None;
        }
        Some(current)
    }

    fn clear(&mut self, cause: GitFailure, effects: &mut Vec<Effect>) {
        if let Some(mut old) = self.selected.take() {
            // Unavailable on an independent read leaves the scope usable.
            // A failed snapshot has revoked that scope.
            let scope_cause = if cause == GitFailure::Changed {
                cause
            } else {
                GitFailure::Revoked
            };
            if matches!(old.setup, Setup::Running(_)) {
                // Cancellation can lose to publication. Only the worker
                // knows whether it moved files, even after reselection.
                effects.push(Effect::StopSetup(old.key.clone()));
            }
            old.index.invalidate(scope_cause, effects);
            old.graph.stop(scope_cause, effects);
            old.comparison.stop(scope_cause, effects);
            old.conflict.stop(scope_cause, effects);
            old.planner.stop(scope_cause, effects);
            for (catalog, ask) in old.catalogs {
                effects.push(Effect::StopCatalog(catalog));
                effects.push(Effect::Answer(ask, Err(scope_cause)));
            }
            if let Some(ask) = old.requirements {
                effects.push(Effect::StopRequirements);
                effects.push(Effect::Answer(ask, Err(scope_cause)));
            }
            for ask in [old.pending, old.waiting].into_iter().flatten() {
                effects.push(Effect::Answer(ask, Err(cause)));
            }
            effects.push(Effect::Release(old.key));
        }
    }

    fn observe(&mut self, roots: Roots, effects: &mut Vec<Effect>) {
        if roots.version <= self.roots.version {
            return;
        }
        let previous = std::mem::replace(&mut self.roots, roots);
        if let Some(selected) = &mut self.selected {
            if !self.roots.matches_generation(&selected.target, selected.generation) {
                self.clear(GitFailure::Revoked, effects);
                return;
            }
            let workspace = &selected.target.workspace;
            if project_changed(previous.live.0.get(workspace), self.roots.live.0.get(workspace)) {
                let slot = CatalogSlot::ProjectWorktrees;
                if let Some(ask) = selected.catalogs.remove(&slot) {
                    effects.push(Effect::StopCatalog(slot));
                    effects.push(Effect::Answer(ask, Err(GitFailure::Stale)));
                }
                if selected.extent == Some(GitExtent::Checkout) {
                    selected.project_changed = true;
                    selected.wake(effects);
                }
            }
        }
    }

    fn step(&mut self, event: Event, effects: &mut Vec<Effect>) {
        match event {
            Event::Setup { ask, owner, selection, roots, request } => {
                self.observe(roots, effects);
                let Some(current) = self.selected.as_mut().filter(|_| {
                    self.owner.as_ref() == Some(&owner) && self.last_selection == selection
                }) else {
                    effects.push(Effect::Answer(ask, Err(GitFailure::Revoked)));
                    return;
                };
                match current.setup {
                    Setup::Ready => {
                        current.setup = Setup::Running(ask);
                        effects.push(Effect::Setup {
                            ask,
                            key: current.key.clone(),
                            target: current.target.clone(),
                            generation: current.generation,
                            request,
                        });
                    }
                    Setup::Running(_) => effects.push(Effect::Answer(ask, Err(GitFailure::Busy))),
                    Setup::Cancelled => effects.push(Effect::Answer(ask, Err(GitFailure::RemoteCancelled))),
                    Setup::Closed => effects.push(Effect::Answer(ask, Err(GitFailure::Revoked))),
                }
            }
            Event::CancelSetup { owner, selection } => {
                // Cancellation can reach the machine ahead of the start IPC.
                if self.owner.as_ref() == Some(&owner) && self.last_selection == selection {
                    if let Some(current) = &mut self.selected {
                        match current.setup {
                            Setup::Ready => current.setup = Setup::Cancelled,
                            Setup::Running(_) => effects.push(Effect::StopSetup(current.key.clone())),
                            _ => {}
                        }
                    }
                }
            }
            Event::SetupFinished { ask, key, result } => {
                if let Some(current) = self.selected.as_mut().filter(|s| {
                    s.key == key && s.setup == Setup::Running(ask)
                }) {
                    current.setup = Setup::Closed;
                    self.clear(GitFailure::Revoked, effects);
                } else if result == Err(GitFailure::RemoteCancelled) {
                    effects.push(Effect::Answer(ask, Err(GitFailure::Revoked)));
                    return;
                }
                effects.push(Effect::Answer(ask, result.map(Observed::OperationResult)));
            }
            Event::Review {
                ask,
                owner,
                key,
                roots,
            } => {
                if let Some(selected) = self.reader(roots, &owner, &key, ask, true, effects) {
                    let review = Observed::Review(selected.target.clone(), selected.generation);
                    effects.push(Effect::Answer(ask, Ok(review)));
                }
            }
            Event::StartSync {
                ask,
                owner,
                key,
                roots,
                version,
                intent_id,
                receipt_id,
            } => {
                if let Some(selected) = self.reader(roots, &owner, &key, ask, true, effects) {
                    selected.start_sync(ask, version, intent_id, receipt_id, effects);
                }
            }
            Event::CancelSync {
                owner,
                key,
                intent_id,
            } => {
                if self.owner.as_ref() == Some(&owner) {
                    if let Some(selected) = self.selected.as_mut().filter(|s| s.key == key) {
                        selected.cancel_sync(&intent_id, effects);
                    }
                    for write in self.sync_writes.values_mut() {
                        write.cancel(&key, &intent_id);
                    }
                }
            }
            Event::Preview {
                ask,
                owner,
                key,
                roots,
                request,
            } => {
                if let Some(selected) = self.reader(roots, &owner, &key, ask, true, effects) {
                    selected.plan(ask, request, effects);
                }
            }
            Event::InspectContact {
                ask,
                owner,
                key,
                roots,
                token,
            } => {
                if let Some(selected) = self.reader(roots, &owner, &key, ask, true, effects) {
                    selected.inspect_contact(ask, token, effects);
                }
            }
            Event::CancelContact { owner, key, token } => {
                if let Some(selected) = self
                    .selected
                    .as_mut()
                    .filter(|s| s.key == key && self.owner.as_ref() == Some(&owner))
                {
                    selected.cancel_contact(&token, effects);
                }
            }
            Event::StartPlan {
                ask,
                owner,
                key,
                roots,
                request,
            } => {
                if let Some(selected) = self.reader(roots, &owner, &key, ask, true, effects) {
                    selected.start_plan(ask, request, effects);
                }
            }
            Event::Conflict {
                ask,
                owner,
                key,
                roots,
                request,
            } => {
                if let Some(selected) = self.reader(roots, &owner, &key, ask, true, effects) {
                    selected.open_conflict(ask, request, effects);
                }
            }
            Event::AcknowledgePush {
                ask,
                owner,
                key,
                roots,
                id,
            } => {
                if let Some(selected) = self.reader(roots, &owner, &key, ask, true, effects) {
                    if selected.index.begin_write(ask) {
                        selected.planner.stop(GitFailure::Stale, effects);
                        effects.push(Effect::RunOperation {
                            ask,
                            key,
                            target: selected.target.clone(),
                            generation: selected.generation,
                            request: OperationWrite::AcknowledgePush(id),
                        });
                    } else {
                        effects.push(Effect::Answer(ask, Err(GitFailure::Busy)));
                    }
                }
            }
            Event::ApplyConflict {
                ask,
                owner,
                key,
                roots,
                request,
            } => {
                if let Some(selected) = self.reader(roots, &owner, &key, ask, true, effects) {
                    selected.apply_conflict(ask, request, effects);
                }
            }
            Event::OperationApplied { ask, key, result } => {
                let mut selected = self.selected.as_mut().filter(|s| s.key == key);
                if let Some(selected) = selected.as_mut() {
                    selected.index.finish_write(ask);
                }
                if let Some(write) = self.sync_writes.remove(&ask) {
                    write.finish(selected, ask, result, effects);
                } else {
                    effects.push(Effect::Answer(ask, result.map(Observed::OperationResult)));
                }
            }
            Event::SaveResolution {
                ask,
                owner,
                key,
                roots,
                request,
            } => {
                if let Some(selected) = self.reader(roots, &owner, &key, ask, true, effects) {
                    selected.save_resolution(ask, request, effects);
                }
            }
            Event::ResolutionSaved { ask, key, result } => {
                if let Some(selected) = self.selected.as_mut().filter(|s| s.key == key) {
                    selected.index.finish_write(ask);
                }
                effects.push(Effect::Answer(ask, result.map(Observed::Resolution)));
            }
            Event::Commit {
                ask,
                owner,
                key,
                roots,
                request,
            } => {
                if let Some(selected) = self.reader(roots, &owner, &key, ask, true, effects) {
                    selected.commit(ask, request, effects);
                }
            }
            Event::PublishCommit {
                ask,
                owner,
                key,
                roots,
                request,
            } => {
                if let Some(selected) = self.reader(roots, &owner, &key, ask, true, effects) {
                    selected.publish_commit(ask, request, effects);
                }
            }
            Event::Committed { ask, key, result } => {
                // As with index publication, the reply survives a change of view.
                if let Some(selected) = self.selected.as_mut().filter(|s| s.key == key) {
                    selected.index.finish_write(ask);
                }
                effects.push(Effect::Answer(ask, result.map(Observed::CommitResult)));
            }
            Event::PrepareIndex {
                ask,
                owner,
                key,
                roots,
                request,
            } => {
                if let Some(selected) = self.reader(roots, &owner, &key, ask, true, effects) {
                    selected.prepare_index(ask, request, effects);
                }
            }
            Event::Prepared {
                ask,
                key,
                roots,
                result,
            } => {
                self.observe(roots, effects);
                if let Some(selected) = self.selected.as_mut().filter(|s| s.key == key) {
                    selected.index.ready(ask, result, effects);
                }
            }
            Event::ExpireIndex(id) => {
                if let Some(selected) = &mut self.selected {
                    selected.index.expire(id, effects);
                }
            }
            Event::DecideIndex {
                ask,
                owner,
                key,
                roots,
                id,
                decision,
            } => {
                if let Some(selected) = self.reader(roots, &owner, &key, ask, true, effects) {
                    selected.decide_index(ask, id, decision, effects);
                }
            }
            Event::Applied { ask, key, result } => {
                // Publication can finish after the initiating view has gone.
                if let Some(selected) = self.selected.as_mut().filter(|s| s.key == key) {
                    selected.index.finish(ask, result);
                }
                effects.push(Effect::Answer(ask, result.map(Observed::Outcome)));
            }
            Event::Bound(owner) => {
                self.clear(GitFailure::Revoked, effects);
                self.owner = Some(owner);
                self.last_selection = 0;
            }
            Event::CancelCommit { owner, key, token } => {
                if let Some(selected) = self
                    .selected
                    .as_mut()
                    .filter(|s| s.key == key && self.owner.as_ref() == Some(&owner))
                {
                    selected.cancel_commit(&token);
                    effects.push(Effect::CancelCommit(token));
                }
            }
            Event::Revoke(owner) => {
                if owner.is_none() || self.owner == owner {
                    self.clear(GitFailure::Revoked, effects);
                    self.owner = None;
                }
            }
            Event::Roots(roots) => self.observe(roots, effects),
            Event::Discover {
                selection,
                ask,
                owner,
                key,
                target,
                expected_folder_path,
                roots,
            } => {
                // A watch update can overtake the request between sampling
                // the lifecycle and enqueuing the event. Require the same
                // attachment at both points, even when its path is unchanged.
                let sampled = roots.resolve(&target).map(|d| d.generation);
                self.observe(roots, effects);
                if self.owner.as_ref() != Some(&owner) || selection <= self.last_selection {
                    effects.push(Effect::Answer(ask, Err(GitFailure::Revoked)));
                    return;
                }
                self.last_selection = selection;
                self.clear(GitFailure::Revoked, effects);
                let Some(at) = self
                    .roots
                    .resolve(&target)
                    .filter(|d| Some(d.generation) == sampled)
                else {
                    effects.push(Effect::Answer(ask, Err(GitFailure::Revoked)));
                    return;
                };
                if expected_folder_path.as_ref().is_some_and(|path| path != &at.cwd) {
                    effects.push(Effect::Answer(ask, Err(GitFailure::Changed)));
                    return;
                }
                // A folder resolved as unproven has no recorded repository to
                // hold the checkout to.
                let folder = target.folder_id.as_ref()
                    .and_then(|id| self.roots.live.0[&target.workspace].git_folders.get(id))
                    .map(|folder| Box::new(folder.clone()));
                let linked = target.linked.clone();
                self.selected = Some(Selection {
                    key: key.clone(),
                    target,
                    generation: at.generation,
                    pending: Some(ask),
                    requirements: None,
                    catalogs: BTreeMap::new(),
                    extent: None,
                    setup: Setup::Closed,
                    waiting: None,
                    notice: Notice::Quiet,
                    project_changed: false,
                    graph: graph::Graph::default(),
                    comparison: comparison::Comparison::default(),
                    conflict: conflict::Conflict::default(),
                    planner: integration::Planner::default(),
                    sync: Default::default(),
                    index: index::Index::default(),
                });
                effects.push(Effect::Probe {
                    ask,
                    key,
                    read: Read::Open { path: at.cwd.clone(), folder, linked },
                });
            }
            Event::Invalidate { key, lost } => {
                if let Some(selected) = self.selected.as_mut().filter(|s| s.key == key) {
                    if lost {
                        selected.notice = Notice::Lost;
                        selected.wake(effects);
                    } else if selected.notice == Notice::Quiet {
                        selected.notice = Notice::Grouping;
                    }
                }
            }
            Event::Flush(key) => {
                if let Some(selected) = self.selected.as_mut().filter(|s| s.key == key) {
                    if selected.notice == Notice::Grouping {
                        selected.notice = Notice::Ready;
                        selected.wake(effects);
                    }
                }
            }
            Event::Checked { key, ask, roots } => {
                self.observe(roots, effects);
                if let Some(selected) = self
                    .selected
                    .as_mut()
                    .filter(|s| s.key == key && s.waiting == Some(ask))
                {
                    selected.deliver(effects);
                }
            }
            Event::Wait {
                ask,
                owner,
                key,
                roots,
            } => {
                self.observe(roots, effects);
                let Some(selected) = self
                    .selected
                    .as_mut()
                    .filter(|s| s.key == key && self.owner.as_ref() == Some(&owner))
                else {
                    effects.push(Effect::Answer(ask, Err(GitFailure::Revoked)));
                    return;
                };
                if selected.waiting.is_some() {
                    effects.push(Effect::Answer(ask, Err(GitFailure::Busy)));
                    return;
                }
                selected.waiting = Some(ask);
                selected.deliver(effects);
            }
            Event::CancelComparison { owner, key, local, attempt } => {
                if let Some(current) = self.selected.as_mut().filter(|s| {
                    s.key == key && self.owner.as_ref() == Some(&owner)
                }) {
                    if local {
                        current.comparison.cancel(attempt, effects);
                    } else {
                        current.graph.cancel_comparison(attempt, effects);
                    }
                }
            }
            Event::Compare {
                ask,
                owner,
                key,
                request,
                roots,
            } => {
                let Some(current) = self.reader(roots, &owner, &key, ask, false, effects) else {
                    return;
                };
                current.comparison.request(key, ask, request, effects);
            }
            Event::Catalog {
                catalog,
                ask,
                owner,
                key,
                roots,
            } => {
                if let Some(current) = self.reader(roots, &owner, &key, ask, true, effects) {
                    if let Catalog::Sync {
                        version,
                        attempt,
                        preferences,
                    } = &catalog
                    {
                        if let Err(error) = current.offer_sync(version, *attempt, preferences) {
                            effects.push(Effect::Answer(ask, Err(error)));
                            return;
                        }
                    }
                    self.read_catalog(catalog, ask, effects);
                }
            }
            Event::VacantProjectWorktrees { ask, owner, selection, roots } => {
                self.observe(roots, effects);
                if self.owner.as_ref() != Some(&owner) || self.last_selection != selection {
                    effects.push(Effect::Answer(ask, Err(GitFailure::Revoked)));
                } else if !self.selected.as_ref().is_some_and(|current| matches!(current.setup, Setup::Ready)) {
                    effects.push(Effect::Answer(ask, Err(GitFailure::NotCheckout)));
                } else {
                    self.read_catalog(Catalog::ProjectWorktrees, ask, effects);
                }
            }
            Event::CommitRequirements {
                ask,
                owner,
                key,
                roots,
            } => {
                let Some(current) = self.reader(roots, &owner, &key, ask, true, effects) else {
                    return;
                };
                if current.requirements.is_some() {
                    effects.push(Effect::Answer(ask, Err(GitFailure::Busy)));
                    return;
                }
                current.requirements = Some(ask);
                effects.push(Effect::ReadCommitRequirements { ask, key });
            }
            Event::ReadFinished {
                ask,
                key,
                roots,
                result,
            } => {
                self.observe(roots, effects);
                let Some(current) = self.selected.as_mut().filter(|s| s.key == key) else {
                    return;
                };
                if let Some(catalog) = current
                    .catalogs
                    .iter()
                    .find_map(|(&kind, &id)| (ask == id).then_some(kind))
                {
                    current.catalogs.remove(&catalog);
                    effects.push(Effect::StopCatalog(catalog));
                    if catalog == CatalogSlot::ProjectWorktrees && current.extent.is_none()
                        && !matches!(current.setup, Setup::Ready)
                    {
                        effects.push(Effect::Answer(ask, Err(GitFailure::Stale)));
                        return;
                    }
                    if let Ok(Observed::SyncOptions(offers)) = &result {
                        if !current.comparison.matches(&offers.options.version) {
                            effects.push(Effect::Answer(ask, Err(GitFailure::Stale)));
                            return;
                        }
                        current.sync.offers = Some(offers.clone());
                    }
                } else if current.requirements == Some(ask) {
                    current.requirements = None;
                    effects.push(Effect::StopRequirements);
                } else if current.planner.pending == Some(ask) && current.planner.direct.is_some() {
                    let cause = result.as_ref().err().copied();
                    if let Some(write) = current.inspected(ask, result, effects) {
                        self.sync_writes.insert(ask, write);
                    }
                    if let Some(error @ (GitFailure::Revoked | GitFailure::Changed)) = cause {
                        self.clear(error, effects);
                    }
                    return;
                } else if current.planner.finish(ask, &result) {
                    if current.planner.transfer().is_none() {
                        effects.push(Effect::StopPlan);
                    }
                } else if current.conflict.finish(ask, &result) {
                    effects.push(Effect::StopConflict);
                } else if current.comparison.finish(ask, &result) {
                    effects.push(Effect::StopComparison);
                } else if current.graph.finish_file(ask) {
                    effects.push(Effect::StopRevision);
                } else {
                    return;
                }
                if let Err(cause @ (GitFailure::Changed | GitFailure::Revoked)) = &result {
                    self.clear(*cause, effects);
                }
                effects.push(Effect::Answer(ask, result));
            }
            Event::Revision {
                ask,
                owner,
                key,
                request,
                roots,
            } => {
                let Some(current) = self.reader(roots, &owner, &key, ask, true, effects) else {
                    return;
                };
                current.graph.open_file(key, ask, request, effects);
            }
            Event::Graph {
                ask,
                owner,
                key,
                request,
                listing,
                record,
                roots,
            } => {
                let Some(current) = self.reader(roots, &owner, &key, ask, true, effects) else {
                    return;
                };
                current.graph.request(key, ask, request, listing, record, effects);
            }
            Event::GraphWindow {
                ask,
                owner,
                key,
                request,
                roots,
            } => {
                let Some(current) = self.reader(roots, &owner, &key, ask, true, effects) else {
                    return;
                };
                current.graph.window(key, ask, request, effects);
            }
            Event::GraphWindowFinished {
                ask,
                key,
                source,
                roots,
                result,
            } => {
                self.observe(roots, effects);
                let Some(current) = self.selected.as_mut().filter(|s| s.key == key) else {
                    return;
                };
                if !current.graph.finish_window(source, ask) {
                    return;
                }
                if let Err(cause @ (GitFailure::Changed | GitFailure::Revoked)) = &result {
                    self.clear(*cause, effects);
                }
                effects.push(Effect::Answer(ask, result));
            }
            Event::Page {
                ask,
                key,
                attempt,
                stream,
                roots,
                result,
            } => {
                self.observe(roots, effects);
                let Some(current) = self.selected.as_mut().filter(|s| s.key == key) else {
                    return;
                };
                if !current.graph.reading(stream, attempt, ask) {
                    return;
                }
                if let Err(cause @ (GitFailure::Changed | GitFailure::Revoked)) = result {
                    self.clear(cause, effects);
                } else {
                    current.graph.finish(stream, ask, result, effects);
                }
            }
            Event::ExpirePreload(key) => {
                if let Some(current) = self.selected.as_mut().filter(|s| s.key == key) {
                    current.graph.stop_preload(effects);
                }
            }
            Event::Expire {
                key,
                attempt,
                next,
                stream,
            } => {
                if let Some(current) = self.selected.as_mut().filter(|s| s.key == key) {
                    current.graph.expire(stream, attempt, next, effects);
                }
            }
            Event::Snapshot {
                ask,
                owner,
                key,
                roots,
            } => {
                let Some(current) = self.reader(roots, &owner, &key, ask, false, effects) else {
                    return;
                };
                if current.pending.is_some() || matches!(current.setup, Setup::Running(_)) {
                    effects.push(Effect::Answer(ask, Err(GitFailure::Busy)));
                    return;
                }
                current.pending = Some(ask);
                let include_shared = current.extent == Some(GitExtent::Checkout);
                effects.push(Effect::Probe {
                    ask,
                    key,
                    read: Read::Snapshot {
                        include_shared,
                        preload: include_shared && current.graph.begin_snapshot(),
                    },
                });
            }
            Event::Observed {
                ask,
                key,
                roots,
                result,
            } => {
                self.observe(roots, effects);
                let Some(current) = self.selected.as_mut().filter(|s| s.key == key) else {
                    // A probe may finish opening a directory after its owner left.
                    effects.push(Effect::Release(key));
                    return;
                };
                if current.pending != Some(ask) {
                    return;
                }
                current.pending = None;
                if matches!(result, Ok(Observed::Vacant)) {
                    current.setup = Setup::Ready;
                }
                if let Ok(Observed::Selected(scope)) = &result {
                    current.extent = Some(scope.extent);
                }
                if let Ok(Observed::Snapshot(snapshot)) = &result {
                    if !current.comparison.matches(&snapshot.version) {
                        current.sync.offers = None;
                        if let Some(old) = current.catalogs.remove(&CatalogSlot::Sync) {
                            effects.push(Effect::StopCatalog(CatalogSlot::Sync));
                            effects.push(Effect::Answer(old, Err(GitFailure::Stale)));
                        }
                        current.index.invalidate(GitFailure::Stale, effects);
                        current.conflict.stop(GitFailure::Stale, effects);
                        // A tracking write can trigger its own snapshot. The
                        // next stage verifies the exact expected ref changes.
                        if !current
                            .planner
                            .direct
                            .as_ref()
                            .is_some_and(sync::Run::continuing)
                        {
                            current.planner.stop(GitFailure::Stale, effects);
                        }
                    }
                    current.comparison.accept(&key, &snapshot.version, effects);
                    if let Some(repo) = &snapshot.repository {
                        current.graph.accept(&key, &repo.graph_version, effects);
                    }
                }
                if let Err(cause) = &result {
                    self.clear(*cause, effects);
                }
                effects.push(Effect::Answer(ask, result));
            }
        }
    }

    fn read_catalog(&mut self, catalog: Catalog, ask: u64, effects: &mut Vec<Effect>) {
        let Some(current) = self.selected.as_mut() else {
            effects.push(Effect::Answer(ask, Err(GitFailure::Revoked)));
            return;
        };
        let slot = catalog.slot();
        if let Some(old) = current.catalogs.insert(slot, ask) {
            effects.push(Effect::StopCatalog(slot));
            effects.push(Effect::Answer(old, Err(GitFailure::Stale)));
        }
        let project = (catalog == Catalog::ProjectWorktrees)
            .then(|| self.roots.live.0.get(&current.target.workspace).cloned())
            .flatten();
        effects.push(Effect::ReadCatalog { catalog, ask, key: current.key.clone(), project });
    }
}

pub(crate) fn update(state: &State, event: Event) -> Next<State, Effect> {
    let mut next = state.clone();
    let mut effects = Vec::new();
    next.step(event, &mut effects);
    let transition = if *state == next { stay() } else { to(next) };
    effects.into_iter().fold(transition, Next::run)
}

// Group a burst from its first event so a busy checkout cannot postpone
// the last notification forever. A change during a read stays ready.
pub(crate) fn work(state: &State) -> Owed<Effect, Event> {
    let owed = Owed::nothing();
    let Some(s) = &state.selected else {
        return owed;
    };
    let owed = if s.notice == Notice::Grouping {
        owed.after(
            std::time::Duration::from_millis(100),
            Event::Flush(s.key.clone()),
        )
    } else {
        owed
    };
    // Prepared transfers retain a temporary repository until approval.
    let owed = if let (Some((_, token)), Some(owner)) = (s.planner.transfer(), &state.owner) {
        owed.after(
            std::time::Duration::from_secs(300),
            Event::CancelContact {
                owner: owner.clone(),
                key: s.key.clone(),
                token: token.to_owned(),
            },
        )
    } else {
        owed
    };
    s.graph.work(&s.key, s.index.work(owed))
}

#[cfg(test)]
mod tests {
    mod graph;
    mod index;
    mod sync;
    use super::*;
    use keepdeck_lifecycle_api::{LiveWorkspace, WorkspaceId};
    use std::collections::BTreeMap;

    fn target() -> GitTarget {
        GitTarget {
            workspace: WorkspaceId("ws-1".into()),
            instance: "first".into(),
            assigned_at: 4,
            team: None, folder_id: Some("root".into()), linked: None,
        }
    }

    fn roots(version: u64) -> Roots {
        let ws = LiveWorkspace {
            instance: target().instance,
            teams: BTreeMap::new(),
            git_folders: BTreeMap::new(),
            unproven: ["root".to_owned()].into(),
            starts: BTreeMap::new(),
            assigned_at: 4,
            generation: 1,
            folders: [("root".to_owned(), LiveDirectory {
                cwd: "/selected".into(),
                assigned_at: 4,
                generation: version,
            })].into(),
        };
        Roots {
            version,
            live: LiveRoots(Arc::new(BTreeMap::from([(
                target().workspace,
                Arc::new(ws),
            )]))),
        }
    }

    fn discover(n: u64) -> Event {
        Event::Discover {
            ask: n,
            owner: "owner".into(),
            selection: n,
            key: n.to_string(),
            target: target(),
            expected_folder_path: None,
            roots: roots(1),
        }
    }

    fn finish(n: u64, version: u64) -> Event {
        Event::Observed {
            ask: n,
            key: n.to_string(),
            roots: roots(version),
            result: Ok(Observed::Selected(GitScope {
                scope: n.to_string(),
                checkout_id: None,
                extent: GitExtent::Checkout,
                linked: false,
                recovery: None,
                earlier_recovery: None,
                index_locked: None,
                pending_pushes: None,
                head: wire::GitHead::Unborn {
                    branch: wire::GitName::Text("main".into()),
                },
            })),
        }
    }

    fn reading(n: u64) -> State {
        let bound = update(&State::new(roots(1)), Event::Bound("owner".into()))
            .state
            .unwrap();
        update(&bound, discover(n)).state.unwrap()
    }

    fn requirements(ask: u64, version: u64) -> Event {
        Event::CommitRequirements {
            ask,
            owner: "owner".into(),
            key: "1".into(),
            roots: roots(version),
        }
    }

    #[test]
    fn setup_waits_for_the_installers_verdict_after_cancellation_or_revocation() {
        use wire::GitConflictOutcome::Partial;
        let vacant = update(&reading(1), Event::Observed {
            ask: 1, key: "1".into(), roots: roots(1), result: Ok(Observed::Vacant),
        }).state.unwrap();
        let started = update(&vacant, Event::Setup {
            ask: 2, owner: "owner".into(), selection: 1, roots: roots(1),
            request: wire::GitSetup::Clone { url: "https://example.invalid/repo".into() },
        }).state.unwrap();
        for stop in [
            Event::CancelSetup { owner: "owner".into(), selection: 1 },
            Event::Roots(roots(2)),
            discover(3),
        ] {
            let cancelled = matches!(stop, Event::CancelSetup { .. });
            let stopped = update(&started, stop);
            assert!(stopped.effects.contains(&Effect::StopSetup("1".into())));
            assert!(!stopped.effects.iter().any(|e| matches!(e, Effect::Answer(2, _))));
            let finish = |result| update(stopped.state.as_ref().unwrap_or(&started),
                Event::SetupFinished { ask: 2, key: "1".into(), result });
            assert!(finish(Ok(Partial)).effects.contains(
                &Effect::Answer(2, Ok(Observed::OperationResult(Partial)))
            ));
            let failure = if cancelled { GitFailure::RemoteCancelled } else { GitFailure::Revoked };
            assert!(finish(Err(GitFailure::RemoteCancelled)).effects.contains(
                &Effect::Answer(2, Err(failure))
            ));
        }
    }

    #[test]
    fn a_vacant_catalog_cannot_publish_after_discovery_replaces_its_selection() {
        let vacant = update(&reading(1), Event::Observed {
            ask: 1, key: "1".into(), roots: roots(1), result: Ok(Observed::Vacant),
        }).state.unwrap();
        let catalog = |owner: &str, selection| Event::VacantProjectWorktrees {
            ask: 2, owner: owner.into(), selection, roots: roots(1),
        };
        for request in [catalog("other", 1), catalog("owner", 0)] {
            assert_eq!(update(&vacant, request).effects, [Effect::Answer(2, Err(GitFailure::Revoked))]);
        }
        let started = update(&vacant, catalog("owner", 1));
        assert!(matches!(started.effects.as_slice(), [Effect::ReadCatalog { ask: 2, .. }]));
        let switched = update(&started.state.unwrap(), discover(3));
        assert!(switched.effects.contains(&Effect::Answer(2, Err(GitFailure::Revoked))));
        let late = update(&switched.state.unwrap(), Event::ReadFinished {
            key: "1".into(), ask: 2, roots: roots(1),
            result: Ok(Observed::ProjectWorktrees(wire::GitProjectWorktrees {
                repositories: Vec::new(), unavailable: Vec::new(),
            })),
        });
        assert!(late.effects.is_empty());
    }

    #[test]
    fn commit_requirements_are_exclusive_and_failure_preserves_a_pending_snapshot() {
        let opened = update(&reading(1), finish(1, 1)).state.unwrap();
        let reading = update(
            &opened,
            Event::Snapshot {
                ask: 2,
                owner: "owner".into(),
                key: "1".into(),
                roots: roots(1),
            },
        )
        .state
        .unwrap();
        let started = update(&reading, requirements(3, 1));
        assert!(matches!(
            started.effects.as_slice(),
            [Effect::ReadCommitRequirements { ask: 3, .. }]
        ));
        let busy = started.state.unwrap();
        assert_eq!(
            update(&busy, requirements(4, 1)).effects,
            [Effect::Answer(4, Err(GitFailure::Busy))]
        );
        let failed = update(
            &busy,
            Event::ReadFinished {
                ask: 3,
                key: "1".into(),
                roots: roots(1),
                result: Err(GitFailure::Unavailable),
            },
        );
        assert_eq!(
            failed.effects,
            [
                Effect::StopRequirements,
                Effect::Answer(3, Err(GitFailure::Unavailable))
            ]
        );
        assert_eq!(failed.state, Some(reading));
    }

    #[test]
    fn commit_requirements_check_grants_at_both_ends_and_discard_late_results() {
        let opened = update(&reading(1), finish(1, 1)).state.unwrap();
        let revoked = Effect::Answer(2, Err(GitFailure::Revoked));
        assert!(update(&opened, requirements(2, 2))
            .effects
            .contains(&revoked));
        let busy = update(&opened, requirements(2, 1)).state.unwrap();
        let done = |version| Event::ReadFinished {
            ask: 2,
            key: "1".into(),
            roots: roots(version),
            result: Ok(Observed::CommitRequirements(wire::GitCommitRequirements {
                hooks: true,
                signing: false,
            })),
        };
        for event in [done(2), Event::Revoke(None), Event::Bound("new".into())] {
            let stopped = update(&busy, event);
            assert!(stopped.effects.contains(&Effect::StopRequirements));
            assert!(stopped.effects.contains(&revoked));
            assert!(!stopped
                .effects
                .iter()
                .any(|e| matches!(e, Effect::Answer(_, Ok(_)))));
            assert!(update(&stopped.state.unwrap(), done(1)).effects.is_empty());
        }
    }

    #[test]
    fn a_reordered_request_or_completion_cannot_replace_the_latest_selection() {
        let first = reading(1);
        let moved = update(&first, discover(3));
        assert!(moved
            .effects
            .contains(&Effect::Answer(1, Err(GitFailure::Revoked))));
        let state = moved.state.unwrap();
        // The old pin may still be alive until the Release effect runs.
        assert!(!state.admits_write("1"));
        let late = update(&state, discover(2));
        assert!(late.state.is_none());
        assert_eq!(late.effects, [Effect::Answer(2, Err(GitFailure::Revoked))]);
        let old = update(&state, finish(1, 1));
        assert!(old.state.is_none());
        assert_eq!(old.effects, [Effect::Release("1".into())]);
        assert!(matches!(
            update(&state, finish(3, 1)).effects.as_slice(),
            [Effect::Answer(3, Ok(_))]
        ));
    }

    #[test]
    fn a_request_cannot_pick_up_a_directory_granted_while_it_waited() {
        let current = update(&State::new(roots(2)), Event::Bound("owner".into()))
            .state
            .unwrap();
        for earlier in [roots(1), Roots::default()] {
            let mut request = discover(1);
            if let Event::Discover { roots, .. } = &mut request {
                *roots = earlier;
            }
            assert_eq!(
                update(&current, request).effects,
                [Effect::Answer(1, Err(GitFailure::Revoked))]
            );
        }
    }

    #[test]
    fn a_new_generation_at_completion_revokes_even_the_same_path_and_assignment() {
        let changed = update(&reading(1), finish(1, 2));
        assert!(changed.state.unwrap().selected.is_none());
        let replies: Vec<_> = changed
            .effects
            .iter()
            .filter(|e| matches!(e, Effect::Answer(..)))
            .collect();
        assert_eq!(replies, [&Effect::Answer(1, Err(GitFailure::Revoked))]);
    }

    #[test]
    fn divergence_only_grants_an_inspection_of_the_same_lease() {
        let mut state = update(&reading(1), finish(1, 1)).state.unwrap();
        let selection = state.selected.as_mut().unwrap();
        selection.comparison.accept("1", "v", &mut vec![]);
        let request = |name: &str, expected: &str| {
            Preview::Contact(wire::GitContactRequest {
                purpose: wire::GitContactPurpose::PublishBranch {
                    branch: "topic".into(),
                    oid: "c".repeat(40),
                    reference: "refs/heads/main".into(),
                    force: Some(wire::GitForceLease {
                        expected: expected.repeat(40),
                        token: "comparison".into(),
                        destination: String::new(),
                    }),
                },
                version: "v".into(),
                attempt: 2,
                name: name.into(),
                direction: wire::GitDirection::Push,
                access: wire::GitAccess::Anonymous,
            })
        };
        let mut initial = request("origin", "b");
        if let Preview::Contact(ref mut r) = initial {
            r.attempt = 1;
            if let wire::GitContactPurpose::PublishBranch { force, .. } = &mut r.purpose {
                *force = None;
            }
        }
        let mut effects = vec![];
        selection.plan(2, request("origin", "b"), &mut effects);
        assert_eq!(effects, [Effect::Answer(2, Err(GitFailure::Stale))]);
        selection.plan(3, initial, &mut vec![]);
        let history = wire::GitPushHistory {
            branch: "topic".into(),
            mode: wire::GitPushMode::Diverged,
            outgoing: vec![],
            outgoing_total: 0,
            lost: vec![wire::GitPlanEntry {
                oid: "b".repeat(40),
                subject: "remote".into(),
            }],
            lost_total: 1,
            destination: "private-binding".into(),
        };
        let plan = Arc::new(wire::GitPushPlan {
            scope: "1".into(),
            version: "v".into(),
            name: "origin".into(),
            reference: "refs/heads/main".into(),
            before: Some("b".repeat(40)),
            after: Some("c".repeat(40)),
            token: "comparison".into(),
            contact: "inspect".into(),
            history: Some(history),
        });
        assert!(selection
            .planner
            .finish(3, &Ok(Observed::Approved(Approval::Push(plan)))));
        let mut effects = vec![];
        selection.start_plan(
            4,
            wire::GitStartRequest {
                id: "id".into(),
                token: "comparison".into(),
            },
            &mut effects,
        );
        assert_eq!(effects, [Effect::Answer(4, Err(GitFailure::Stale))]);
        for invalid in [request("other", "b"), request("origin", "a")] {
            let mut effects = vec![];
            selection.plan(5, invalid, &mut effects);
            assert_eq!(effects, [Effect::Answer(5, Err(GitFailure::Stale))]);
        }
        let mut effects = vec![];
        selection.plan(6, request("origin", "b"), &mut effects);
        assert!(matches!(effects.last(), Some(Effect::ReadPlan {
            request: Preview::Contact(wire::GitContactRequest {
                purpose: wire::GitContactPurpose::PublishBranch { force: Some(lease), .. }, ..
            }), ..
        }) if lease.destination == "private-binding"));
        let mut effects = vec![];
        selection.plan(7, request("origin", "b"), &mut effects);
        assert_eq!(effects, [Effect::Answer(7, Err(GitFailure::Stale))]);
    }

    #[test]
    fn cancelling_inspection_retires_the_click_in_either_ipc_order() {
        let mut state = update(&reading(1), finish(1, 1)).state.unwrap();
        let selection = state.selected.as_mut().unwrap();
        selection.comparison.accept("1", "v", &mut vec![]);
        let request = wire::GitContactRequest {
            purpose: wire::GitContactPurpose::Check,
            version: "v".into(),
            attempt: 1,
            name: "origin".into(),
            direction: wire::GitDirection::Fetch,
            access: wire::GitAccess::Anonymous,
        };
        let next = wire::GitContactRequest { attempt: 2, ..request.clone() };
        selection.plan(2, Preview::Contact(request.clone()), &mut vec![]);
        let plan = Arc::new(wire::GitContact {
            purpose: request.purpose,
            scope: "1".into(),
            version: request.version,
            name: request.name,
            direction: request.direction,
            access: request.access,
            token: "check".into(),
            address: "https://example.invalid/project".into(),
        });
        assert!(selection
            .planner
            .finish(2, &Ok(Observed::Contact(plan.clone()))));
        let cancel = |token: &str| Event::CancelContact {
            owner: "owner".into(),
            key: "1".into(),
            token: token.into(),
        };
        let click = Event::InspectContact {
            ask: 3,
            owner: "owner".into(),
            key: "1".into(),
            roots: roots(1),
            token: "check".into(),
        };
        assert!(update(&state, cancel("old")).state.is_none());
        let early = update(&state, cancel("check")).state.unwrap();
        let stale = [Effect::Answer(3, Err(GitFailure::Stale))];
        assert_eq!(update(&early, click.clone()).effects, stale);
        let started = update(&state, click.clone());
        assert_eq!(
            started.effects,
            [Effect::InspectContact {
                inspection: crate::domain::sync::Inspection::Review,
                ask: 3,
                key: "1".into(),
                target: target(),
                generation: 1,
                plan: plan.clone(),
            }]
        );
        let [Effect::InspectContact { target, generation, .. }] = started.effects.as_slice() else {
            unreachable!()
        };
        assert!(roots(1).matches_generation(target, *generation));
        assert!(!roots(2).matches_generation(target, *generation));
        let active = started.state.unwrap();
        assert_eq!(update(&active, click).effects, stale);
        let stopped = update(&active, cancel("check"));
        assert_eq!(
            stopped.effects,
            [
                Effect::StopPlan,
                Effect::Answer(3, Err(GitFailure::RemoteCancelled))
            ]
        );
        let late = Event::ReadFinished {
            ask: 3,
            key: "1".into(),
            roots: roots(1),
            result: Ok(Observed::Advertisement(wire::GitAdvertisement {
                scope: "1".into(),
                version: "v".into(),
                branches: 1,
                tags: 0,
            })),
        };
        // The discarded worker can finish after a new inspection has begun.
        let mut next_state = stopped.state.unwrap();
        let selection = next_state.selected.as_mut().unwrap();
        selection.plan(4, Preview::Contact(next), &mut vec![]);
        let replacement = Arc::new(wire::GitContact {
            token: "next".into(),
            ..(*plan).clone()
        });
        assert!(selection.planner.finish(4, &Ok(Observed::Contact(replacement))));
        selection.inspect_contact(5, "next".into(), &mut vec![]);
        assert!(update(&next_state, late).effects.is_empty());
        assert!(update(&next_state, cancel("check")).effects.is_empty());
        assert_eq!(
            update(&next_state, cancel("next")).effects,
            [Effect::StopPlan, Effect::Answer(5, Err(GitFailure::RemoteCancelled))]
        );
    }

    #[test]
    fn only_a_nonempty_download_can_be_published_once_before_expiration() {
        let mut state = update(&reading(1), finish(1, 1)).state.unwrap();
        let selection = state.selected.as_mut().unwrap();
        selection.comparison.accept("1", "v", &mut vec![]);
        selection.plan(
            2,
            Preview::Contact(wire::GitContactRequest {
                purpose: wire::GitContactPurpose::Fetch,
                version: "v".into(),
                attempt: 1,
                name: "origin".into(),
                direction: wire::GitDirection::Fetch,
                access: wire::GitAccess::Anonymous,
            }),
            &mut vec![],
        );
        let finish = |changes| Event::ReadFinished {
            ask: 2,
            key: "1".into(),
            roots: roots(1),
            result: Ok(Observed::Approved(Approval::Fetch(Arc::new(
                wire::GitFetchPlan {
                    token: "publish".into(),
                    contact: "receive".into(),
                    name: "origin".into(),
                    scope: "1".into(),
                    version: "v".into(),
                    heads: 1,
                    tip: None,
                    prune: false,
                    changes,
                },
            )))),
        };
        let start = |token: &str| Event::StartPlan {
            ask: 3,
            owner: "owner".into(),
            key: "1".into(),
            roots: roots(1),
            request: wire::GitStartRequest {
                id: "1".into(),
                token: token.into(),
            },
        };
        let empty = update(&state, finish(vec![])).state.unwrap();
        let stale = [Effect::Answer(3, Err(GitFailure::Stale))];
        assert_eq!(update(&empty, start("publish")).effects, stale);
        let ready = update(
            &state,
            finish(vec![wire::GitTrackingChange {
                reference: "refs/remotes/origin/main".into(),
                old: None,
                new: Some("a".repeat(40)),
            }]),
        )
        .state
        .unwrap();
        assert_eq!(update(&ready, start("receive")).effects, stale);
        let expiry = work(&ready)
            .into_iter()
            .find_map(|work| match work {
                keepdeck_fsm::Work::After(_, event @ Event::CancelContact { .. }) => Some(event),
                _ => None,
            })
            .unwrap();
        let expired = update(&ready, expiry);
        assert_eq!(expired.effects, [Effect::StopPlan]);
        assert_eq!(
            update(&expired.state.unwrap(), start("publish")).effects,
            stale
        );
        let writing = update(&ready, start("publish"));
        assert!(matches!(
            writing.effects.as_slice(),
            [Effect::RunOperation { .. }]
        ));
        assert!(!update(&writing.state.unwrap(), start("publish"))
            .effects
            .iter()
            .any(|e| matches!(e, Effect::RunOperation { .. })));
    }

    fn wait(ask: u64) -> Event {
        Event::Wait {
            ask,
            owner: "owner".into(),
            key: "1".into(),
            roots: roots(1),
        }
    }

    #[test]
    fn a_catalog_started_before_a_folder_was_rebound_cannot_publish_after_it_returns() {
        fn project_roots(version: u64, generation: u64) -> Roots {
            let mut state = roots(1);
            state.version = version;
            let workspace = Arc::make_mut(&mut state.live.0)
                .get_mut(&target().workspace)
                .unwrap();
            let other = LiveDirectory { cwd: "/other".into(), assigned_at: 4, generation };
            Arc::make_mut(workspace).folders.insert("other".into(), other);
            state
        }

        let opened = update(&reading(1), finish(1, 1)).state.unwrap();
        let original = project_roots(2, 4);
        let opened = update(&opened, Event::Roots(original.clone())).state.unwrap();
        let opened = update(&opened, wait(2)).state.unwrap();
        let started = update(
            &opened,
            Event::Catalog {
                catalog: Catalog::ProjectWorktrees,
                ask: 3,
                owner: "owner".into(),
                key: "1".into(),
                roots: original.clone(),
            },
        )
        .state
        .unwrap();
        let waiting = update(&started, wait(4)).state.unwrap();
        let completed = |roots| Event::ReadFinished {
            ask: 3,
            key: "1".into(),
            roots,
            result: Ok(Observed::ProjectWorktrees(wire::GitProjectWorktrees {
                repositories: Vec::new(),
                unavailable: Vec::new(),
            })),
        };
        // A pane holding its own directory is nothing Git reads here.
        let mut held = original.clone();
        held.version = 3;
        let workspace = Arc::make_mut(&mut held.live.0).get_mut(&target().workspace).unwrap();
        let start = LiveDirectory { cwd: "/old".into(), assigned_at: 4, generation: 9 };
        Arc::make_mut(workspace).starts.insert(start.cwd.clone(), start);
        let next = update(&waiting, Event::Roots(held));
        assert!(next.effects.is_empty());
        let waiting = next.state.unwrap();
        // The intermediate revocation was coalesced by the lifecycle watch.
        let rebound = project_roots(4, 5);
        let next = update(&waiting, completed(rebound.clone()));
        assert_eq!(
            next.effects,
            [
                Effect::StopCatalog(CatalogSlot::ProjectWorktrees),
                Effect::Answer(3, Err(GitFailure::Stale)),
                Effect::Check { key: "1".into(), ask: 4 },
            ]
        );
        let active = next.state.unwrap();
        assert!(active.admits_write("1"));
        assert!(update(&active, completed(original)).effects.is_empty());
        assert_eq!(
            update(&active, Event::Checked { key: "1".into(), ask: 4, roots: rebound }).effects,
            [Effect::Answer(4, Ok(Observed::Notice(GitNotice::ProjectFolders)))]
        );
    }

    #[test]
    fn a_wait_cannot_deliver_when_the_current_generation_has_already_changed() {
        let open = update(&reading(1), finish(1, 1)).state.unwrap();
        let waiting = update(&open, wait(2)).state.unwrap();
        for lost in [false, true] {
            let first = update(
                &waiting,
                Event::Invalidate {
                    key: "1".into(),
                    lost,
                },
            );
            let ready = if lost {
                first
            } else {
                update(&first.state.unwrap(), Event::Flush("1".into()))
            };
            assert_eq!(
                ready.effects,
                [Effect::Check {
                    key: "1".into(),
                    ask: 2
                }]
            );
            let checked = update(
                &ready.state.unwrap(),
                Event::Checked {
                    key: "1".into(),
                    ask: 2,
                    roots: roots(2),
                },
            );
            assert_eq!(
                checked.effects,
                [
                    Effect::Answer(2, Err(GitFailure::Revoked)),
                    Effect::Release("1".into())
                ]
            );
        }
    }

    #[test]
    fn a_change_during_a_read_remains_ready_and_a_new_selection_cancels_the_wait() {
        let opened = update(&reading(1), finish(1, 1)).state.unwrap();
        let reading = update(
            &opened,
            Event::Snapshot {
                ask: 2,
                owner: "owner".into(),
                key: "1".into(),
                roots: roots(1),
            },
        )
        .state
        .unwrap();
        let dirty = Event::Invalidate {
            key: "1".into(),
            lost: false,
        };
        let burst = update(&reading, dirty.clone()).state.unwrap();
        assert!(update(&burst, dirty).state.is_none());
        let ready = update(&burst, Event::Flush("1".into())).state.unwrap();
        let delivery = update(&ready, wait(3));
        assert_eq!(
            delivery.effects,
            [
                Effect::Listen("1".into()),
                Effect::Answer(3, Ok(Observed::Notice(GitNotice::Changed)))
            ]
        );
        let waiting = update(&delivery.state.unwrap(), wait(4)).state.unwrap();
        assert_eq!(
            update(&waiting, wait(5)).effects,
            [Effect::Answer(5, Err(GitFailure::Busy))]
        );
        let failed = update(
            &waiting,
            Event::Observed {
                ask: 2,
                key: "1".into(),
                roots: roots(1),
                result: Err(GitFailure::Changed),
            },
        );
        for n in [2, 4] {
            assert!(failed
                .effects
                .contains(&Effect::Answer(n, Err(GitFailure::Changed))));
        }
        let moved = update(&waiting, discover(6));
        for n in [2, 4] {
            assert!(moved
                .effects
                .contains(&Effect::Answer(n, Err(GitFailure::Revoked))));
        }
        let stale = update(
            &moved.state.unwrap(),
            Event::Invalidate {
                key: "1".into(),
                lost: true,
            },
        );
        assert!(stale.effects.is_empty() && stale.state.is_none());
    }
}
