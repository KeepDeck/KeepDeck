import { memo, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore, type ReactNode, type SyntheticEvent } from "react";
import type { GitBranchPlan, GitCommitRequirements, GitDiscardPlan, GitFailure, GitGraphRow, GitHead, GitSubmodulePlan, GitResetPlan, GitStashPlan, GitTagPlan, GitOperations, GitRemotePlan, GitWorktreePlan, PluginClipboard, ViewContribution } from "@keepdeck/plugin-api";
import { BackIcon, Button, ContextMenu, GitBranchIcon, RefreshIcon } from "@keepdeck/ui-kit";
import { CommitMessage } from "./CommitMessage";
import type { StepChange } from "@keepdeck/ui-kit/DiffView";
import { isEventNode } from "@keepdeck/ui-kit/useAwayClose";
import { RepositorySetup } from "./RepositorySetup";
import { Navigation } from "./Navigation";
import { ProjectWorktreesContext } from "./ProjectWorktrees";
import { useDirectoryFocus } from "./useDirectoryFocus";
import { useSettings } from "./useSettings";
import type { NavigationItem } from "./navigationModel";
import { actionsFor, remoteBranchSource, type BranchTarget, type GitItem, type OpenMenu, type RemoteSelection, type PushTarget, type TagTarget, type TrackingTarget, type WorktreeTarget } from "./objectMenu";
import { WorktreeForm } from "./WorktreeForm";
import { PushRecovery } from "./PushRecovery";
import { SyncToolbar } from "./SyncToolbar";
import { ToolbarFace } from "./ToolbarFace";
import { ConnectionForm } from "./ContactForm";
import { SubmoduleForm } from "./SubmoduleForm";
import { useRecoveryExport } from "./RecoveryExport";
import { DiscardForm } from "./DiscardForm";
import { ResetForm } from "./ResetForm";
import { StashForm } from "./StashForm";
import { TagForm } from "./TagForm";
import { TrackingForm } from "./TrackingForm";
import { PushForm } from "./PushForm";
import { RemoteForm } from "./RemoteForm";
import { ReflogForm } from "./ReflogForm";
import { BranchForm } from "./BranchForm";
import { NavigationForm } from "./NavigationForm";
import { ConflictEditor } from "./ConflictEditor";
import { Comparison } from "./Comparison";
import { ReviewAccess } from "./ReviewAccess";
import { AssignmentChanges } from "./reviewModel";
import { createFilePreview, type FilePreview, type FileSource } from "./filePreview";
import type { Steps } from "./FileSteps";
import { CommitFiles } from "./CommitFiles";
import { HistoryFiles, historyComparison } from "./HistoryFiles";
import { BranchCounter } from "./BranchRange";
import { BranchReview, BranchReviewMemory } from "./BranchReview";
import { reviewInputCheckout } from "./branchReviewModel";
import type { BranchChoice } from "./branchHistory";
import { tagRef } from "./tagComparison";
import { CommitOptions } from "./CommitOptions";
import type { GitRangeChoice, PluginStorage } from "@keepdeck/plugin-api";
import { direction, RangeHeader } from "./Range";
import { RevisionBrowser, type RevisionFile } from "./RevisionBrowser";
import { commitDate, Graph } from "./Graph";
import { createGraphModel, type GraphModel } from "./graphModel";
import type { FirstPages } from "./history";
import { gitName } from "./names";
import { canCommit, canPreviewCommit, createSession, targetOf, type Session } from "./session";
import { sharedProblems } from "./activity";
import { hasMarkers } from "./resolutionOptions";
import { FileResolution, type ActionControls } from "./ConflictActions";
import { IntegrationPreview, useIntegration } from "./IntegrationPreview";
import { OperationStatus } from "./OperationStatus";
import { hasStaged, workingRows } from "./workingRows";
import { GitActivity } from "./GitActivity";
import { firstStaged, WorkingTree } from "./WorkingTree";
import "./view.css";
import "./checkoutSwitch.css";

const Changes = memo(WorkingTree);

// Keep the last visible layout during discovery. Forms, menus and activity
// live outside these boundaries and retire with the previous scope.
const Hold = memo(function Hold({ children }: { paused: boolean; children: ReactNode }) {
  return children;
}, (_, next) => next.paused);

function block(event: SyntheticEvent) {
  event.preventDefault();
  event.stopPropagation();
}

function CheckoutOverlay({ waiting }: { waiting: boolean }) {
  const [delayed, setDelayed] = useState(false);
  useLayoutEffect(() => {
    if (!waiting) {
      setDelayed(false);
      return;
    }
    const timer = setTimeout(() => setDelayed(true), 120);
    return () => clearTimeout(timer);
  }, [waiting]);
  const visible = waiting && delayed;
  return (
    <div className="kdg-switch" role={visible ? "status" : undefined} aria-hidden={!visible}>
      <span className={visible ? "kdg-refreshing" : undefined}><RefreshIcon />Opening working directory…</span>
    </div>
  );
}

const problems = {
  ...sharedProblems,
  unavailable: "Couldn’t read this repository.",
  revoked: "This working directory is no longer available.",
  changed: "The repository changed while Git was reading it.",
  notCheckout: "No Git working tree found in this directory.",
  busy: "Git is still reading the working tree.",
  stale: "The working tree changed. Refresh to see the latest files.",
} satisfies Record<GitFailure, string>;

function branchLabel(head: GitHead) {
  if (head.kind === "detached") return "Detached at " + head.oid.slice(0, 10);
  return gitName(head.branch) + (head.kind === "unborn" ? " · No commits" : "");
}

function fileLabel(source: FileSource) {
  if (source.kind === "commit") return source.oid.slice(0, 10);
  if (source.view.kind === "staged") return "Staged";
  if (source.view.kind === "working") return "Unstaged";
  return "Ours → Theirs";
}

function commitNotice(requirements: GitCommitRequirements | "checking" | "unavailable") {
  if (requirements === "checking") return "Checking commit requirements…";
  if (requirements === "unavailable") return "Couldn’t check commit hooks or signing.";
  if (requirements.hooks && requirements.signing) return "Commit hooks detected. This checkout also requires signed commits.";
  if (requirements.hooks) return "Commit hooks detected. Use Git in a terminal to run them.";
  if (requirements.signing) return "Signing is required. Select Sign with SSH if Git is configured for SSH signing. For OpenPGP or other formats, commit in a terminal.";
  return null;
}

type Clipboard = Pick<PluginClipboard, "writeText">;
type FormTarget = { type: "recovery" } | { type: "branch"; action: BranchTarget } | { type: "remote"; action: RemoteSelection }
  | { type: "push"; action: PushTarget }
  | { type: "submodule" }
  | { type: "discard"; restore: boolean }
  | { type: "reset"; oid: string | null }
  | { type: "stash" }
  | { type: "tag"; action: TagTarget }
  | { type: "tracking"; action: TrackingTarget }
  | { type: "reflog"; reference: string | null }
  | { type: "worktree"; action: WorktreeTarget };

function Panel({ session, graph, git, preview, clipboard, firstDisplay, reviewMemory }: {
  firstDisplay(target: string): boolean;
  reviewMemory: BranchReviewMemory;
  clipboard: Clipboard;
  session: Session; graph: GraphModel; git: GitOperations; preview: FilePreview;
}) {
  const file = useSyncExternalStore(preview.subscribe, preview.getSnapshot);
  const rebinding = useSyncExternalStore(preview.subscribe, preview.isRebinding);
  const closeDiff = useRef<HTMLButtonElement>(null);
  const previous = useRef<FileSource | null>(null);
  const { selected, replacing, selectedOid } = useSyncExternalStore(graph.history.subscribe, graph.history.getSnapshot);
  const search = useSyncExternalStore(graph.subscribe, graph.getSnapshot);
  const branch = useSyncExternalStore(graph.branch.subscribe, graph.branch.getSnapshot);
  const range = search?.mode === "tagRange" || search?.mode === "branchRange" ? search : undefined;
  const solo = search?.mode === "branchSolo";
  const locating = search?.mode === "tip" || search?.mode === "sha";
  const holdingDetails = !!search?.revalidating || ((!!range || solo) && !!search?.loading && search.revision === undefined)
    || (!range && !!replacing && !!selectedOid && !selected)
    || (locating && search.loading && search.revision === undefined);
  const state = useSyncExternalStore(session.subscribe, session.getSnapshot);
  const { facts, snapshot, scope, failure, loading, watchLost, teamId } = state;
  // A rename above the watched root can escape the native watcher. Listen
  // in the document that owns this renderer, including a detached window.
  const panel = useRef<HTMLElement>(null);
  const toggle = useRef<HTMLButtonElement>(null);
  const [width, setWidth] = useState(0);
  const wide = width >= 1080;
  const [drawer, setDrawer] = useState(false);
  const [menu, setMenu] = useState<{
    point: { x: number; y: number }; item: GitItem; owner: HTMLElement;
  }>();
  const copies = useRecoveryExport(git, scope);
  const exporting = copies.pending;
  const [copyFailed, setCopyFailed] = useState(false);
  const version = snapshot?.repository?.graphVersion;
  const graphKey = JSON.stringify([snapshot?.scope, version]);
  const [pinned, setPinned] = useState<{ key: string; oid: string }>();
  const [comparison, setComparison] = useState<{ key: string; choice: GitRangeChoice; attempt: number }>();
  function compare(choice?: GitRangeChoice) {
    // Even identical inputs start a new selection with its own file IDs.
    setComparison(current => choice && { key: graphKey, choice, attempt: (current?.attempt ?? 0) + 1 });
  }
  const left = pinned?.key === graphKey ? pinned.oid : undefined;
  const target = comparison?.choice.kind === "working" ? comparison.choice.left : comparison?.choice.right;
  const choice = comparison?.key === graphKey && target === selected?.oid &&
    (comparison.choice.kind !== "working" || comparison.choice.version === snapshot?.version) ? comparison.choice : undefined;
  useLayoutEffect(() => {
    if (pinned && !left) setPinned(undefined);
    if (!comparison || choice) return;
    if (comparison.key === graphKey && search?.loading && search.mode === "tip" && search.text === target) return;
    setComparison(undefined);
    if (file?.source.kind === "commit") preview.close();
  }, [pinned, left, comparison, choice, graphKey, search, target, file, preview]);
  // Keep the original file mounted while inspecting one of its commits.
  // A new checkout, graph version or unrelated selection retires the visit.
  const [revision, setRevision] = useState<{
    scope: string; version: string; row: GitGraphRow; parent: string | null; initial?: RevisionFile; visiting?: string;
  }>();
  const browser = revision && revision.scope === snapshot?.scope && revision.version === version &&
    (revision.visiting ?? revision.row.oid) === selected?.oid ? revision : undefined;
  const backToFile = useRef<HTMLButtonElement>(null);
  useLayoutEffect(() => {
    if (revision && !browser) setRevision(undefined);
    if (browser?.visiting) backToFile.current?.focus({ preventScroll: true });
  }, [browser, revision]);
  const enabled = facts.place !== "hidden" && facts.interactive;
  const interactive = enabled && !state.switching;
  const draftDisabled = !interactive || !!state.committing || !!state.applying;
  const integration = useIntegration(git, snapshot, interactive, facts.place);
  const [request, setForm] = useState<{ target: FormTarget; header: boolean; key: string }>();
  const restoreFocus = useRef<FormTarget | undefined>(undefined);
  const discardTools = useRef<HTMLDivElement>(null);
  const [review, setReview] = useState<{ scope: string; version: string }>();
  const reviewing = !!review && review.scope === snapshot?.scope && review.version === snapshot.version &&
    file?.source.kind === "local" && file.source.view.kind === "staged" && !selected;
  useLayoutEffect(() => {
    if (review && !reviewing) setReview(undefined);
  }, [review, reviewing]);
  const accessButton = useRef<HTMLButtonElement>(null);
  const [access, setAccess] = useState<typeof scope>();
  // Scope objects belong to a single discovery, even if a test host reuses
  // an opaque key after the workspace or team changes.
  const assignmentChanges = useMemo<AssignmentChanges | undefined>(() => scope && new AssignmentChanges(), [scope]);
  const accessOpen = !!access && access === scope && interactive && !reviewing && !state.cancellation;
  useLayoutEffect(() => {
    if (access && !accessOpen) setAccess(undefined);
  }, [access, accessOpen]);
  function closeAccess() {
    setAccess(undefined);
    accessButton.current?.focus({ preventScroll: true });
  }
  const formKey = JSON.stringify([facts.place, snapshot?.scope, snapshot?.version, version]);
  const checkoutKey = JSON.stringify([facts.place, snapshot?.scope]);
  const reviewIdentity = facts.place === "hidden" ? undefined : targetOf(facts, teamId);
  const [branchReview, setBranchReview] = useState<string>();
  const branchReviewButton = useRef<HTMLButtonElement>(null);
  const reviewingBranch = !!branchReview && branchReview === reviewIdentity && scope?.extent === "checkout" &&
    !!snapshot?.repository && snapshot.head.kind !== "unborn";
  function closeBranchReview() {
    setBranchReview(undefined);
    branchReviewButton.current?.focus({ preventScroll: true });
  }
  useLayoutEffect(() => {
    if (branchReview && !reviewingBranch && !state.switching) setBranchReview(undefined);
  }, [branchReview, reviewingBranch, state.switching]);
  function keyFor(target?: FormTarget) {
    if (target?.type === "tag" && target.action.kind === "create") {
      return JSON.stringify([checkoutKey, snapshot?.head, target.action.commit]);
    }
    return target?.type === "stash" ? JSON.stringify([checkoutKey, snapshot?.head]) : formKey;
  }
  const activeKey = keyFor(request?.target);
  const form = request?.key === activeKey && interactive ? request : undefined;
  // Crossing the drawer breakpoint must not unmount an annotation in progress.
  const editingTag = form?.target.type === "tag" && form.target.action.kind === "create";
  const visible = !reviewing && !reviewingBranch && (editingTag || (wide ? !state.sidebarCollapsed : drawer && interactive));
  useLayoutEffect(() => {
    if (request && !form) {
      setForm(undefined);
      restoreFocus.current = undefined;
    }
  }, [request, form]);
  useLayoutEffect(() => {
    if (!visible) setForm(undefined);
    if (!form && restoreFocus.current) {
      const { current: origin } = restoreFocus;
      const selector = origin.type === "discard" ? `[data-restore="${origin.restore}"]` : `.kdg-nav-add[data-create="${origin.type}"]`;
      const control = panel.current?.querySelector<HTMLElement>(selector)
        ?? panel.current?.querySelector<HTMLElement>(".kdg-nav-filter input");
      restoreFocus.current = undefined;
      (control ?? toggle.current)?.focus({ preventScroll: true });
    }
  }, [visible, form]);
  useLayoutEffect(() => {
    const node = panel.current;
    if (!node) return;
    const measure = () => setWidth(node.clientWidth);
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(node);
    return () => observer.disconnect();
  }, []);
  useLayoutEffect(() => { setDrawer(false); }, [wide, enabled, facts.place]);
  const navigationRevision = (state.settingsRevision ?? 0) + (state.worktreeRevision ?? 0);
  useLayoutEffect(() => { setMenu(undefined); }, [facts, version, snapshot?.scope, visible, navigationRevision]);
  const openMenu: OpenMenu = useCallback((point, item) => {
    if (panel.current && interactive) setMenu({ point, item, owner: panel.current });
  }, [interactive]);
  function dismissDrawer() {
    setDrawer(false);
    toggle.current?.focus({ preventScroll: true });
  }
  const leaveComparison = useCallback(() => {
    preview.close();
    setRevision(undefined);
    setComparison(undefined);
  }, [preview]);
  const inspectTip = useCallback((oid: string) => {
    leaveComparison();
    graph.openTip(oid);
  }, [graph, leaveComparison]);
  function showBranch(base?: BranchChoice) {
    setBranchReview(undefined);
    enterBody();
    integration.close();
    leaveComparison();
    if (!base && range?.mode === "branchRange") graph.workingTree();
    else graph.openBranch(base);
  }
  function inspect(row: GitGraphRow) {
    leaveComparison();
    graph.history.select(row);
  }
  function soloAction(item: GitItem) {
    if (!("oid" in item && "name" in item) || !canBrowse || navigationBusy || preview.hasDrafts() || !graph.canSolo(item.name)) return;
    const { name } = item;
    return () => {
      enterBody();
      setBranchReview(undefined);
      integration.close();
      leaveComparison();
      graph.openSolo(name);
    };
  }
  function activate(item: NavigationItem, targetOnly = false) {
    integration.close();
    setForm(undefined);
    if (!interactive) return;
    if (!wide) dismissDrawer();
    if ("oid" in item) {
      leaveComparison();
      if (!item.commit) return;
      if (!targetOnly && gitName(item.name).startsWith("refs/tags/")) graph.openTags(tagRef(item));
      else graph.openTip(item.commit);
    } else if (!("remote" in item) && !item.standalone) {
      if (item.folder) session.openFolder(item.folder.id);
      else session.select(item.teamId);
    }
  }
  const copy = useCallback(async (value: string) => {
    setCopyFailed(false);
    try {
      await clipboard.writeText(value);
    } catch {
      setCopyFailed(true);
    }
  }, [clipboard]);
  const source = file?.source;
  const rangeFile = source?.kind === "commit" && source.rangeRevision !== undefined;
  const expiredRangeFile = rangeFile && file?.failure === "stale";
  const diffChoice = rangeFile && range ? historyComparison(range, branch) : choice;
  const merge = file && preview.mergeControls(file);
  const status = file?.merge?.status;
  const lines = file && !reviewing ? preview.lineControls(file) : undefined;
  const openWorkingFile = useCallback((file: FileSource) => {
    // A pending reference lookup must not replace the file's inspector.
    graph.workingTree();
    preview.open(file);
  }, [graph, preview]);
  const steps = useRef<Steps | null>(null);
  const stepChange = useRef<StepChange>(null);
  const navigation = source && { source, close: preview.close, steps };
  useLayoutEffect(() => {
    const old = previous.current;
    previous.current = source ?? null;
    if (source) {
      const doc = closeDiff.current?.ownerDocument;
      // A refresh can re-index the same working file while the user is
      // navigating other rows. Its key includes the staging group.
      const sameFile = old === source || (old?.kind === "local" && source.kind === "local" &&
        old.scope === source.scope && old.key === source.key);
      const active = doc?.activeElement;
      if (!old || active === doc?.body || active?.matches(".kdg-file-steps :disabled") ||
          (!sameFile && active?.matches(".kdg-change"))) {
        closeDiff.current?.focus({ preventScroll: true });
      }
    }
  }, [file, source]);
  useEffect(() => {
    const owner = panel.current?.ownerDocument.defaultView;
    if (!owner) return;
    const refresh = () => {
      // Returning with a copied URL must not replace the setup form
      // or dismiss an installation warning. Open still probes explicitly.
      const { setup, switching } = session.getSnapshot();
      if (!exporting.current && !setup && !switching) session.refresh();
    };
    owner.addEventListener("focus", refresh);
    return () => owner.removeEventListener("focus", refresh);
  }, [facts.place, session, exporting]);
  const repo = snapshot?.repository;
  const canBrowse = interactive && !!snapshot && !!repo && scope?.extent === "checkout";
  const [showRemotes, setShowRemotes] = useState(false);
  const checking = (form?.target.type === "remote" && form.target.action.kind === "contact")
    || (form?.target.type === "branch" && !!remoteBranchSource(form.target.action));
  const remotes = useSettings(visible && canBrowse && snapshot && (showRemotes || checking)
    ? { read: session.remotes, scope: snapshot.scope, revision: navigationRevision } : undefined);
  const [showTrees, setShowTrees] = useState(false);
  const treeAction = form?.target.type === "worktree" ? form.target.action.kind : undefined;
  const trees = useSettings(visible && canBrowse && snapshot && (showTrees || treeAction === "create" || treeAction === "open")
    ? { read: session.worktrees, scope: snapshot.scope, revision: navigationRevision } : undefined);
  const catalogScope = canBrowse ? snapshot?.scope : interactive ? state.setup?.projectScope : undefined;
  const projectBinding = useMemo(() => ({ scope, setup: state.setup, revision: state.projectFolderRevision }),
    [scope, state.setup, state.projectFolderRevision]);
  const projectWorktrees = useSettings(visible && catalogScope && showTrees && session.projectWorktrees
    ? { read: session.projectWorktrees, scope: catalogScope, revision: state.projectRefreshRevision ?? 0, binding: projectBinding }
    : undefined);
  // Keep the navigation rows in place until the lists that were already
  // expanded have either loaded or failed. A collapsed group reads nothing.
  const [handoff, setHandoff] = useState<"switch" | "recheck">();
  const pendingLists = visible && canBrowse && ((showTrees && !trees) || (showRemotes && !remotes));
  const hold = state.switching ? (state.rechecking ? "recheck" : "switch") : pendingLists ? handoff : undefined;
  if (hold !== handoff) setHandoff(hold);
  const switching = !!hold;
  useDirectoryFocus(panel, session, hold === "recheck");
  // Watch events and window focus also read a snapshot. Only animate a
  // refresh the reader requested from the toolbar.
  const [manualRefresh, setManualRefresh] = useState(false);
  if (manualRefresh && !loading) setManualRefresh(false);
  const opening = !snapshot && loading && !state.switching;
  const waiting = switching || opening;
  const selectedPath = state.worktree?.path;
  const directoryKey = targetOf(facts, teamId, state.worktree);
  const ready = !waiting && (snapshot || state.setup) ? directoryKey : undefined;
  useLayoutEffect(() => {
    const node = panel.current;
    if (!node) return;
    if (!ready) {
      delete node.dataset.enter;
      return;
    }
    if (!firstDisplay(ready) && !node.dataset.enter) return;
    const motion = node.ownerDocument.defaultView?.matchMedia?.("(prefers-reduced-motion: reduce)");
    const detach = () => {
      motion?.removeEventListener("change", finish);
      node.removeEventListener("animationend", ended);
    };
    const finish = () => {
      delete node.dataset.enter;
      detach();
    };
    const ended = (event: AnimationEvent) => {
      if (event.target === node && event.animationName === "kdg-checkout-in") finish();
    };
    if (motion?.matches) return finish();
    node.dataset.enter = "checkout";
    // Changing the preference cancels the CSS animation without animationend.
    motion?.addEventListener("change", finish);
    node.addEventListener("animationend", ended);
    return detach;
  }, [firstDisplay, ready]);
  if (facts.place === "hidden") return null;
  const { workspace, places } = facts;
  const head = snapshot?.head ?? scope?.head;
  const current = head?.kind === "branch" && typeof head.branch === "string" ? "refs/heads/" + head.branch : null;
  const name = head && branchLabel(head);
  const directory = selectedPath ? { cwd: selectedPath, name: gitName(selectedPath.split("/").pop() || selectedPath) }
    : teamId === undefined ? workspace : workspace.teams.find(team => team.id === teamId);
  // Nothing stands for a project with no folder or with several.
  const unchosen = failure === "revoked" && !selectedPath && teamId === undefined && !workspace.cwd;
  const first = repo && snapshot && workingRows(snapshot.changes)[0];
  const conflicts = first?.kind === "heading" && first.group === "conflict" ? first.count : 0;
  // Opening a form is safe during a read. Its confirmation still needs
  // the current snapshot and is checked again by the session.
  const navigationBusy = !interactive || copies.exporting || !!state.index || !!state.committing || !!state.applying ||
    scope?.recovery?.kind === "unavailable" || file?.merge?.status === "saving";
  const actions: ActionControls = {
    busy: navigationBusy || loading,
    apply(action, click) {
      if (!snapshot) return;
      const token = action.kind === "resolve" ? file?.merge?.file.token ?? null : null;
      void preview.applyConflict(snapshot, action, token, click);
    },
  };
  const canPlan = interactive && scope?.extent === "checkout" && repo?.operation.kind === "none"
    && scope.recovery?.kind !== "unavailable" && !preview.hasDrafts();
  const canManageWorktrees = canPlan && !state.worktree;
  const canDiscard = canPlan && !scope?.indexLocked;
  function canShow(target: FormTarget) {
    if (target.type === "submodule") return interactive && !!snapshot?.submodulesUnchecked;
    if (target.type === "discard") return target.restore ? canBrowse : canDiscard;
    if (target.type === "recovery") return canBrowse && !!scope?.pendingPushes?.length;
    if (target.type === "remote" && target.action.kind === "contact") return canBrowse;
    if (target.type === "worktree") return target.action.kind === "open" ? canBrowse : canManageWorktrees;
    return canPlan;
  }
  function openWorktree(id: string, click: MouseEvent) {
    if (!catalogScope || navigationBusy) return;
    preview.close();
    integration.close();
    void session.openWorktree(catalogScope, id, click);
  }
  function openForm(target: FormTarget, header = false) {
    if (!canShow(target) || navigationBusy) return;
    integration.close();
    if (wide && state.sidebarCollapsed) session.toggleSidebar();
    if (!wide) setDrawer(true);
    setForm({ target, header, key: keyFor(target) });
  }
  function closeForm() {
    restoreFocus.current = form?.target;
    if (form?.target.type === "discard" && !wide) setDrawer(false);
    setForm(undefined);
  }
  function discardControl(restore: boolean) {
    const expanded = form?.target.type === "discard" && form.target.restore === restore;
    return {
      "data-restore": String(restore),
      expanded,
      onClick: () => expanded ? closeForm() : openForm({ type: "discard", restore }),
    };
  }
  function addControl(target: FormTarget) {
    const expanded = !!form?.header && form.target.type === target.type;
    return {
      expanded, disabled: navigationBusy && !expanded,
      toggle: () => expanded ? closeForm() : openForm(target, true),
    };
  }
  function startPlan(plan: GitSubmodulePlan | GitDiscardPlan | GitResetPlan | GitStashPlan | GitTagPlan | GitBranchPlan | GitRemotePlan | GitWorktreePlan, click: MouseEvent) {
    if (!snapshot) return;
    void session.startPlan(snapshot, plan, click);
    closeForm();
    preview.close();
    graph.workingTree();
  }
  function enterBody(event?: { target: EventTarget }) {
    // Let the trigger toggle its own sheet. Pointer and focus arrive before click.
    if (event && isEventNode(event.target) && discardTools.current?.contains(event.target)) return;
    setForm(undefined);
    setDrawer(false);
  }
  const conflict = snapshot && repo && source?.kind === "local" && source.view.kind === "conflict" &&
    source.scope === snapshot.scope && source.version === snapshot.version && !file?.loading && !file?.merge?.stale
    ? snapshot.changes[source.index] : undefined;
  const replaying = repo?.operation.kind === "rebase" ||
    (repo?.operation.kind === "rewrite" && repo.operation.status.kind === "paused" && repo.operation.status.conflict);
  const last = state.recent?.[0];
  const tip = last?.action === "commit" && last.oid;
  const showCommit = tip && graph.labels(tip) && selected?.oid !== tip && !reviewing
    ? () => inspectTip(tip) : undefined;
  function previousHeadAction(oid: string) {
    if (!interactive || !repo || reviewing || actions.busy || preview.hasDrafts()) return;
    if (graph.labels(oid)) return () => inspectTip(oid);
    // A rewritten tip may no longer be reachable. Use only a row already
    // delivered for this graph, never a cached preview or an arbitrary OID.
    const history = graph.history.getSnapshot();
    if (history.preview || history.replacing) return;
    const index = history.rows.locate(oid);
    const row = index === undefined ? undefined : history.rows.at(index);
    if (row?.oid === oid) return () => {
      leaveComparison();
      graph.clear();
      graph.history.select(row, index);
    };
  }
  const commitButton = snapshot && (
    <button type="button" className="kd-btn kd-btn--sm kd-btn--primary" data-git-commit=""
      disabled={reviewing ? !canPreviewCommit(state) || file.loading || !file.comparison || !!file.failure ||
        file.comparison.scope !== snapshot.scope || file.comparison.version !== snapshot.version : !canCommit(state)}
      onClick={event => {
        void session.commit(snapshot, event.nativeEvent, reviewing ? "preview" : undefined);
        if (reviewing) preview.close();
      }}>
      {state.committing ? "Committing…" : "Commit"}
    </button>
  );
  return (
    <div className="kdg-dock">
    <section ref={panel} className="kdg-panel" aria-label="Git" inert={!interactive || waiting}
      data-opening={opening || undefined} aria-busy={waiting}
      onClickCapture={waiting ? block : undefined} onDoubleClickCapture={waiting ? block : undefined}
      onContextMenuCapture={waiting ? block : undefined} onKeyDownCapture={waiting ? block : undefined}
      onKeyDown={event => {
        if (event.key === "Escape" && !event.defaultPrevented && !event.nativeEvent.isComposing) {
          if (reviewingBranch) {
            event.stopPropagation();
            closeBranchReview();
            return;
          }
          if (accessOpen && !menu && event.target === accessButton.current) {
            event.stopPropagation();
            closeAccess();
            return;
          }
          if (form && !menu) {
            event.stopPropagation();
            closeForm();
            return;
          }
          if (integration.preview && !menu) {
            event.stopPropagation();
            integration.close();
            return;
          }
          if (!drawer && !file && !rebinding && !selected && !range && !solo && !locating) return;
          event.stopPropagation();
          if (drawer) dismissDrawer();
          else if (file || rebinding) preview.close();
          else if ((range || solo) && selected) graph.history.select(null);
          else if (range?.mode === "branchRange" && graph.getInput().text) graph.find("");
          else graph.workingTree();
        }
      }}>
      <Hold paused={switching}>
      <header className="kdg-toolbar">
        {reviewing ? (
          <Button size="sm" variant="ghost" title="Back to changes" onClick={preview.close}><BackIcon /></Button>
        ) : !reviewingBranch && <Button ref={toggle} size="sm" variant="ghost" label="Git navigation" expanded={visible}
          title={visible ? "Hide navigation" : "Show navigation"}
          onClick={() => {
            if (editingTag) setForm(undefined);
            if (wide) {
              if (!editingTag || !state.sidebarCollapsed) session.toggleSidebar();
            } else setDrawer(!visible);
          }}>
          <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" aria-hidden="true">
            <rect x="1.5" y="2.5" width="13" height="11" rx="1" /><path d="M6 3v10" />
          </svg>
        </Button>}
        <strong className="kdg-target" title={directory?.cwd}>{directory?.name ?? "Removed team"}</strong>
        {name && (
          <div className="kdg-branch">
            <GitBranchIcon />
            <strong title={name}>{name}</strong>
            {repo?.upstream && <span className="kdg-upstream" title={gitName(repo.upstream)}>→ {gitName(repo.upstream)}</span>}
            {!!repo?.ahead && <span className="kdg-ahead" aria-label={repo.ahead + " ahead"}>↑{repo.ahead}</span>}
            {!!repo?.behind && <span className="kdg-behind" aria-label={repo.behind + " behind"}>↓{repo.behind}</span>}
            {scope?.extent === "folder" && <span>Folder only</span>}
            {snapshot && !reviewing && <BranchCounter graph={graph} snapshot={snapshot} state={branch}
              active={range?.mode === "branchRange"} open={showBranch} />}
            {snapshot && canBrowse && !reviewing && head?.kind !== "unborn" && <Button ref={branchReviewButton}
              size="sm" pressed={reviewingBranch} disabled={navigationBusy || preview.hasDrafts()}
              onClick={() => {
                if (reviewingBranch) { closeBranchReview(); return; }
                enterBody();
                integration.close();
                setAccess(undefined);
                preview.close();
                setBranchReview(reviewIdentity);
              }}>Review</Button>}
          </div>
        )}
        {state.cancellation ? <Button size="sm" disabled={state.cancellation === "requested" || !interactive}
          onClick={session.cancelCommit}>{state.cancellation === "requested" ? "Cancelling…"
            : state.cancellation === "failed" ? "Retry cancellation" : "Cancel commit"}</Button> :
        reviewing ? <><strong>Commit preview</strong>{commitButton}</> :
        !reviewingBranch && <div className="kdg-toolbar-actions">
          {scope?.extent === "checkout" && !state.worktree &&
            <Button ref={accessButton} size="sm" variant="ghost" disabled={!interactive} expanded={accessOpen}
              onClick={() => accessOpen ? closeAccess() : setAccess(scope)}>Review access</Button>}
          {canBrowse && !!scope?.pendingPushes?.length &&
            <Button size="sm" variant="ghost" disabled={navigationBusy} expanded={form?.target.type === "recovery"}
              onClick={() => form?.target.type === "recovery" ? closeForm() : openForm({ type: "recovery" })}>
              Check push ({scope.pendingPushes.length})
            </Button>}
          {snapshot?.submodulesUnchecked &&
            <Button size="sm" variant="ghost" disabled={navigationBusy} expanded={form?.target.type === "submodule"}
              onClick={() => form?.target.type === "submodule" ? closeForm() : openForm({ type: "submodule" })}>Submodules</Button>}
          {canPlan && head && head.kind !== "unborn" &&
            <Button size="sm" variant="ghost" className="kdg-tool" disabled={navigationBusy} expanded={form?.target.type === "stash"}
              onClick={() => form?.target.type === "stash" ? closeForm() : openForm({ type: "stash" })}>
              <ToolbarFace name="Stash" icon="stash" />
            </Button>}
          <div className="kdg-sync-row">
            {canPlan && snapshot && <SyncToolbar key={JSON.stringify([checkoutKey, snapshot.head])}
              git={git} snapshot={snapshot} session={session} state={state} busy={actions.busy} menuDisabled={navigationBusy}
              review={target => { enterBody(); integration.open(target); }} />}
            <Button size="sm" variant="ghost" title="Refresh Git"
              className={manualRefresh && loading ? "kdg-tool kdg-refreshing" : "kdg-tool"}
              disabled={!interactive || loading} onClick={() => { setManualRefresh(true); session.refreshProject(); }}>
              <ToolbarFace name="Refresh" icon="refresh" />
            </Button>
          </div>
        </div>}
      </header>
      </Hold>
      {accessOpen && <ReviewAccess git={git} scope={access.scope} changes={assignmentChanges}
        panes={workspace.panes} close={closeAccess} />}
      {scope?.extent === "folder" && <p className="kdg-note">
        <bdi className="kd-selectable">{directory?.cwd && gitName(directory.cwd)}</bdi> · Only changes in this folder are shown. Open the working tree root for repository actions.
      </p>}
      {failure ? <p className="kdg-note" role="status">{!unchosen ? problems[failure]
        : places?.length || workspace.teams.some(team => team.cwd) ? "Choose a working directory in Git navigation."
        : "This project has no folder for Git to open yet."}</p>
        : watchLost && <p className="kdg-note" role="status">Automatic updates stopped. Refresh to reconnect.</p>}
      {state.worktreeFailure && state.worktreeFailure !== failure &&
        <p className="kdg-note" role="status">Couldn’t open worktree. {problems[state.worktreeFailure]}</p>}
      {scope?.indexLocked && (
        <p className="kdg-note" role="status">Git’s index was locked on open. Wait for any Git operation to finish, then refresh. If the lock remains, check for an interrupted operation before retrying.</p>
      )}
      {scope?.recovery?.kind === "unavailable" && (
        <p className="kdg-note" role="status">Can’t read the recovery journal. Refresh before staging, unstaging or committing.</p>
      )}
      {copyFailed && <div className="kdg-note" role="alert">Couldn’t copy to the clipboard.{" "}
        <Button size="sm" onClick={() => setCopyFailed(false)}>Dismiss</Button>
      </div>}
      {left && !choice && !file && <div className="kdg-toolbar">
        <span className="kdg-target" role="status" title={left}>Compare from {left.slice(0, 10)} · Right-click another commit or reference</span>
        <Button size="sm" onClick={() => setPinned(undefined)}>Clear</Button>
      </div>}
      {snapshot && repo && <OperationStatus key={snapshot.scope + snapshot.version} snapshot={snapshot}
        controls={actions} conflicts={conflicts} drafts={preview.hasDrafts()} review={integration.open} />}
      {snapshot && integration.preview && <IntegrationPreview preview={integration.preview}
        copy={canManageWorktrees && head?.kind === "branch" ? () => openForm({ type: "worktree",
          action: { kind: "create", commit: head.oid, branch: null } }) : undefined}
        busy={actions.busy || preview.hasDrafts()} close={integration.close} replan={integration.open} edit={integration.edit}
        start={(plan, click) => {
          void session.startPlan(snapshot, plan, click);
          integration.close();
          preview.close();
          graph.workingTree();
        }} />}
      {state.applying && !state.cancellingSync && <p className="kdg-note" role="status">Applying Git operation…</p>}
      <div className="kdg-workspace">
        <ProjectWorktreesContext.Provider value={switching ? undefined : projectWorktrees}>
        <Hold paused={switching}>
        {visible && <Navigation workspace={workspace} folders={places} teamId={teamId} scope={catalogScope} selectedPath={selectedPath}
          openProjectWorktree={catalogScope && !navigationBusy ? openWorktree : undefined} referenceGroups={graph.referenceGroups()}
          onCheckout={canPlan && !navigationBusy ? action => openForm({ type: "branch", action }) : undefined}
          initialFolded={state.folded} onFold={session.fold}
          tagOrder={state.tagOrder} onTagOrder={session.setTagOrder}
          groupHeights={state.groupHeights} onGroupHeights={session.setGroupHeights}
          covered={!!form && width < 520}
          dismissForm={form ? () => setForm(undefined) : undefined}
          addBranch={canPlan ? addControl({ type: "branch", action: {
            kind: "create", oid: head && head.kind !== "unborn" ? head.oid : null, reference: current,
          } }) : undefined}
          addTag={canPlan && head && head.kind !== "unborn" ? addControl({ type: "tag", action: {
            kind: "create", commit: head.oid,
          } }) : undefined}
          addRemote={canPlan ? addControl({ type: "remote", action: { kind: "add" } }) : undefined}
          addWorktree={canManageWorktrees && head && head.kind !== "unborn" ? addControl({ type: "worktree", action: {
            kind: "create", commit: head.oid, branch: head.kind === "branch" && typeof head.branch === "string" ? head.branch : null,
          } }) : undefined}
          worktrees={catalogScope ? {
            list: trees, visible: setShowTrees,
            cwd: directory?.cwd, open: tree => openForm({ type: "worktree", action: { kind: "open", tree } }),
          } : undefined}
          remotes={canBrowse && snapshot ? {
            list: remotes, visible: setShowRemotes,
            edit: remote => openForm({ type: "remote", action: { kind: "setUrl", remote } }),
          } : undefined}
          onTarget={teamId => activate({ teamId })} onFolder={folder => activate({ folder })} onReference={activate} onMenu={openMenu} />}
        </Hold>
        </ProjectWorktreesContext.Provider>
        {visible && snapshot && (!form || canShow(form.target)) && <NavigationForm key={activeKey} target={form?.target}>
          {(target, leaving) => target.type === "recovery"
            ? scope?.pendingPushes?.length ? <PushRecovery git={git} snapshot={snapshot} session={session}
                reminders={scope.pendingPushes} busy={actions.busy} leaving={leaving} close={closeForm} /> : null
            : target.type === "worktree"
            ? <WorktreeForm git={git} trees={trees} snapshot={snapshot} target={target.action} busy={actions.busy}
                leaving={leaving} revision={navigationRevision} close={closeForm} start={startPlan} open={openWorktree} />
            : target.type === "push"
            ? <PushForm git={git} snapshot={snapshot} session={session} target={target.action} revision={state.settingsRevision ?? 0}
                busy={actions.busy} leaving={leaving} close={closeForm} />
            : target.type === "submodule"
            ? <SubmoduleForm navigationRevision={navigationRevision} git={git} snapshot={snapshot} writable={canPlan} busy={actions.busy}
                leaving={leaving} close={closeForm} start={startPlan} />
            : target.type === "discard"
            ? <DiscardForm copies={copies} git={git} snapshot={snapshot} restore={target.restore} writable={canDiscard}
                busy={actions.busy} leaving={leaving} close={closeForm} start={startPlan} />
            : target.type === "reset"
            ? <ResetForm copies={copies} git={git} snapshot={snapshot} oid={target.oid} busy={actions.busy}
                leaving={leaving} close={closeForm} start={startPlan} />
            : target.type === "stash"
            ? <StashForm git={git} snapshot={snapshot} busy={actions.busy} leaving={leaving} close={closeForm} start={startPlan} />
            : target.type === "tag"
            ? <TagForm git={git} snapshot={snapshot} target={target.action}
                reviewKey={target.action.kind === "create" ? JSON.stringify([formKey, wide]) : formKey}
                busy={actions.busy} leaving={leaving} close={closeForm} start={startPlan} />
            : target.type === "tracking"
            ? <TrackingForm git={git} session={session} snapshot={snapshot} target={target.action}
                busy={actions.busy} leaving={leaving} close={closeForm} start={startPlan} revision={state.settingsRevision ?? 0} />
            : target.type === "remote"
            ? target.action.kind === "contact"
              ? <ConnectionForm git={git} snapshot={snapshot} name={target.action.remote.name} list={remotes}
                  busy={actions.busy} leaving={leaving} close={closeForm} />
              : <RemoteForm git={git} snapshot={snapshot} target={target.action} busy={actions.busy}
                  leaving={leaving} revision={state.settingsRevision ?? 0} close={closeForm} start={startPlan} />
            : target.type === "reflog"
            ? <ReflogForm git={git} scope={snapshot.scope} reference={target.reference} leaving={leaving}
                busy={actions.busy} close={closeForm} restore={oid => openForm({ type: "branch",
                  action: { kind: "restore", reference: target.reference, oid } })} />
            : <BranchForm git={git} worktrees={session.worktrees} snapshot={snapshot} target={target.action} busy={actions.busy}
                revision={navigationRevision} remotes={remotes?.ok ? remotes.value : undefined}
                openWorktree={tree => openForm({ type: "worktree", action: { kind: "open", tree } })}
                workspace={workspace} teamId={teamId} selectedPath={selectedPath} leaving={leaving} close={closeForm} visit={id => activate({ teamId: id })}
                start={startPlan} />}
        </NavigationForm>}
        <Hold paused={!!state.switching}>
        {snapshot ? reviewingBranch && reviewIdentity ? (
          <BranchReview key={reviewIdentity} identity={reviewIdentity} memory={reviewMemory} git={git} graph={graph}
            checkout={reviewInputCheckout(workspace.id, scope?.checkoutId, reviewIdentity)}
            snapshot={snapshot} branch={branch} panes={workspace.panes} teams={workspace.teams} changes={assignmentChanges}
            copy={copy} invalidate={session.invalidate}
            back={closeBranchReview} />
        ) : (
          <div key={directoryKey} className="kdg-body" onPointerDownCapture={enterBody}
            onFocusCapture={enterBody} onKeyDownCapture={event => {
              if (!source || !interactive || menu || event.defaultPrevented || event.nativeEvent.isComposing ||
                  event.ctrlKey || event.metaKey || event.shiftKey) return;
              // Moving the open diff keeps elements from the original window.
              const target = event.target;
              if (!isEventNode(target) || !event.currentTarget.contains(target) ||
                  !("closest" in target) || typeof target.closest !== "function") return;
              if (target.closest(".kdg-review") || (!event.altKey && target.closest(".kdg-merge-lines"))) return;
              if (target.closest("input, textarea, select, [contenteditable], [role=textbox], [role=combobox], [role=menu], [role=menuitem]")) return;
              if (!target.closest(".kdg-preview, .kdg-file-steps") &&
                  !target.closest(event.altKey ? ".kdg-working" : ".kdg-change")) return;
              if (event.altKey) {
                if (!stepChange.current || (event.key !== "ArrowUp" && event.key !== "ArrowDown")) return;
                stepChange.current(event.key === "ArrowUp" ? -1 : 1);
              } else if (event.key === "ArrowLeft") {
                if (target.closest('[role="radiogroup"]') || (source.kind === "local" && source.view.kind === "conflict")) return;
                preview.close();
              } else if (event.key === "ArrowUp" || event.key === "ArrowDown") {
                const action = event.key === "ArrowUp" ? steps.current?.previous : steps.current?.next;
                action?.();
              } else return;
              event.stopPropagation();
              event.preventDefault();
            }}>
            {(repo || file) && (
              <div className="kdg-main">
                {repo && (
                  <div className="kdg-history" inert={rebinding || !!file || !!browser && !browser.visiting}>
                    <Graph key={snapshot.scope} graph={graph} snapshot={snapshot} onMenu={openMenu} onTip={inspectTip} />
                  </div>
                )}
                {browser && <RevisionBrowser git={git} scope={browser.scope} version={browser.version}
                  commit={browser.row.oid} initial={browser.initial} visiting={!!browser.visiting}
                  invalidate={session.invalidate} close={() => setRevision(undefined)}
                  visit={row => {
                    setRevision({ ...browser, visiting: row.oid });
                    graph.history.select(row, graph.history.getSnapshot().rows.locate(row.oid));
                  }} />}
                {(file || rebinding) && (
                  <section className="kdg-preview" aria-label="Changes in file" inert={rebinding}
                    onClickCapture={rebinding ? block : undefined} onKeyDownCapture={rebinding ? block : undefined}>
                    <Hold paused={rebinding}>
                    {file && <>
                    {conflict && <FileResolution key={JSON.stringify([file.source.scope, file.source.version,
                      file.source.index, file.merge?.file.token])} change={conflict} index={file.source.index}
                      rebase={replaying} controls={actions}
                      dirty={!!file.merge && file.merge.draft.text !== file.merge.file.working}
                      markers={!!file.failure || !!file.merge && hasMarkers(file.merge.file.working)} />}
                    {file.merge && merge ? (
                      <ConflictEditor merge={file.merge} controls={merge} path={file.source.path}
                        rebase={replaying} closeRef={closeDiff} stepRef={stepChange}
                        canSave={!actions.busy} applying={!!state.applying} onClose={preview.close}
                        error={status && status !== "saving" && status !== "saved" && status !== "unknown" ? problems[status] : undefined} />
                    ) : <>
                    {file.unsupported && <p className="kdg-note" role="status">{problems[file.unsupported]}</p>}
                    <Comparison comparison={lines?.draft?.comparison ?? file.comparison} controls={lines ?? undefined} position={preview.scroll}
                      key={file.source.kind === "local" ? file.source.key : "commit"}
                      diffMode={state.diffMode ?? "hunks"} wrap={state.wrap ?? true}
                      setDiffMode={session.setDiffMode} setWrap={session.setWrap}
                      discussion={repo && !state.worktree && !reviewing && !file.unsupported && !lines?.status && file.comparison
                        ? { git, panes: workspace.panes, copy, inputs: preview.reviewInputs, changes: assignmentChanges } : undefined}
                      path={file.source.path} versionLabel={diffChoice ? direction(diffChoice) : fileLabel(file.source)}
                      closeRef={closeDiff} stepRef={stepChange} onClose={preview.close} />
                    {file.failure ? (
                      <div className="kdg-note" role="status">
                        {file.failure === "stale" ? "The comparison is out of date." : problems[file.failure]}{" "}
                        <Button size="sm" onClick={() => {
                          if (expiredRangeFile && range?.query.kind === "tagRange") graph.openTags(range.query.to, range.query.from);
                          else if (expiredRangeFile && range?.mode === "branchRange") graph.openBranch();
                          else preview.open(file.source);
                        }}>Retry</Button>
                      </div>
                    ) : !file.comparison && !lines?.draft && <p className="kdg-clean" role="status">Reading file…</p>}
                    </>}
                    </>}
                    </Hold>
                  </section>
                )}
              </div>
            )}
            <div className="kdg-inspector" inert={holdingDetails}
              onClickCapture={holdingDetails ? block : undefined} onKeyDownCapture={holdingDetails ? block : undefined}>
              <Hold key={range?.mode ?? "history"} paused={holdingDetails}>
              {repo && selected ? (
                <section className="kdg-detail" aria-label="Commit details">
                  {browser?.visiting && <div className="kdg-toolbar">
                    <Button size="sm" ref={backToFile} onClick={() => {
                      preview.close();
                      graph.history.select(browser.row);
                      setRevision({ ...browser, visiting: undefined });
                    }}><BackIcon />Back to file</Button>
                  </div>}
                  {choice ? !file && <RangeHeader choice={choice} snapshot={snapshot}
                    change={compare} /> :
                  <header className="kdg-meta kd-selectable">
                    <strong>{selected.subject || "(no subject)"}{selected.subjectTruncated && "…"}</strong>
                    <span>{selected.author}{selected.authorTruncated && "…"} · {commitDate(selected.timestamp)}</span>
                    <code>{selected.oid}</code>
                  </header>}
                  <CommitFiles key={JSON.stringify([solo ? "solo" : "history", solo ? search.revision : graph.generation,
                    selected.oid, choice && comparison?.attempt])} choice={choice} generation={solo ? graph.generation : undefined}
                    git={git} scope={snapshot.scope} version={repo.graphVersion} row={selected} invalidate={session.invalidate}
                    session={session} resume={preview.commitLocation()} dismissResume={preview.close}
                    browser={browser && !browser.visiting ? browser : undefined}
                    open={source => {
                      if (!browser?.visiting) setRevision(undefined);
                      preview.open(source);
                    }} navigation={navigation} browse={browser || choice ? undefined : (parent, initial) => {
                      preview.close();
                      setRevision({ scope: snapshot.scope, version: repo.graphVersion, row: selected, parent, initial });
                    }} />
                </section>
              ) : repo && range ? (
                <HistoryFiles git={git} branch={branch} session={session} scope={snapshot.scope} version={repo.graphVersion}
                  search={range} navigation={navigation} open={preview.open} expired={expiredRangeFile} />
              ) : (
                <>
                  {!reviewing && preview.detachedDrafts().map(draft =>
                    <Button key={draft.key} size="sm" onClick={draft.open} title={draft.path}>
                      Recover draft · {draft.path}
                    </Button>)}
                  {!reviewing && canBrowse && <div className="kdg-toolbar-actions" ref={discardTools}>
                    {first?.group === "unstaged" && <Button size="sm" variant="ghost"
                      disabled={!canDiscard || navigationBusy} {...discardControl(false)}>
                      Discard…
                    </Button>}
                    <Button size="sm" variant="ghost" disabled={navigationBusy}
                      {...discardControl(true)}>Restore discarded changes…</Button>
                  </div>}
                  <Changes key={snapshot.scope} snapshot={snapshot} open={openWorkingFile} tipJump={graph.jump()}
                    stagedOnly={reviewing}
                    changeIndex={session.changeIndex} indexDisabled={actions.busy}
                    navigation={navigation} />
                  {reviewing ? <div className="kdg-summary kd-selectable">{state.draft}</div> : repo?.operation.kind === "none" && (
                    <div className="kdg-draft">
                      {state.requirements && (
                        <div role="status" className="kdg-requirements">
                          {commitNotice(state.requirements)}
                          {state.requirements === "unavailable" && (
                            <Button size="sm" onClick={session.retryRequirements} disabled={loading || !interactive || !!state.index}>Retry</Button>
                          )}
                        </div>
                      )}
                      <CommitMessage state={state} session={session} disabled={draftDisabled} />
                      <CommitOptions key={JSON.stringify([snapshot.scope, facts.place, snapshot.version])}
                        state={state} snapshot={snapshot} session={session} editDisabled={draftDisabled} disabled={actions.busy} />
                      {!state.options && state.stagedChanged && hasStaged(snapshot.changes) && (
                        <div role="status" className="kdg-requirements">
                          Staged files changed. Open Preview to review them before committing.
                        </div>
                      )}
                      {!state.options && <div className="kdg-actions">
                        <Button size="sm" disabled={!canPreviewCommit(state)} onClick={() => {
                          const first = firstStaged(snapshot);
                          if (!first) return;
                          preview.close();
                          setReview({ scope: snapshot.scope, version: snapshot.version });
                          openWorkingFile(first);
                        }}>Preview</Button>
                        {commitButton}
                      </div>}
                    </div>
                  )}
                </>
              )}
              </Hold>
            </div>
          </div>
        ) : state.setup ? (
          <RepositorySetup key={directoryKey} workspace={workspace} folders={places} selectedPath={selectedPath} teamId={teamId}
            cwd={state.setup.cwd} status={state.setupStatus} session={session} />
        ) : null}
        </Hold>
      </div>
      {/* The result still matters if reading the new index fails. */}
      <GitActivity key={directoryKey} index={state.index} recent={state.recent} loading={loading}
        cancel={session.cancelIndex} refresh={session.refreshProject} showCommit={showCommit} previous={previousHeadAction} />
      {interactive && !switching && menu && <ContextMenu owner={menu.owner} at={menu.point} ariaLabel="Git actions"
        actions={actionsFor(menu.item, workspace, inspect, item => activate(item, true), copy,
          repo?.operation.kind === "none" && head?.kind === "branch" && !navigationBusy && !preview.hasDrafts()
            ? target => { enterBody(); integration.open(target); } : undefined,
          canPlan && !navigationBusy ? { current, tracking: graph.referenceGroups().tracking,
            open: action => openForm({ type: "branch", action }),
            reset: head && head.kind !== "unborn" ? oid => openForm({ type: "reset", oid }) : undefined,
            push: action => openForm({ type: "push", action }),
            tag: action => openForm({ type: "tag", action }),
            track: action => openForm({ type: "tracking", action }),
            reflog: reference => openForm({ type: "reflog", reference }) } : undefined,
          canBrowse && !navigationBusy ? { writable: canPlan, open: action => openForm({ type: "remote", action }) } : undefined,
          canBrowse && !navigationBusy ? { cwd: directory?.cwd, writable: canManageWorktrees,
            open: action => openForm({ type: "worktree", action }) } : undefined,
          snapshot && repo ? {
            left, version: snapshot.version,
            base: head && head.kind !== "unborn" && scope?.extent === "checkout" && !reviewing
              ? oid => showBranch({ kind: "commit", oid }) : undefined,
            solo: soloAction(menu.item),
            pin: oid => setPinned({ key: graphKey, oid }),
            show: choice => {
              enterBody();
              integration.close();
              preview.close();
              setRevision(undefined);
              compare(choice);
              if ("parents" in menu.item) graph.history.select(menu.item);
              else graph.openTip(choice.kind === "working" ? choice.left : choice.right);
            },
          } : undefined)} onClose={() => setMenu(undefined)} />}
    </section>
    <CheckoutOverlay waiting={waiting && hold !== "recheck"} />
    {/* The panel is inert while its last graph waits for a new snapshot. */}
    {state.unsettled && <div className="kdg-unsettled" role="status">
      <span>The repository keeps changing. Git will update once it settles.</span>
      <Button size="sm" disabled={!enabled} onClick={session.refresh}>Retry now</Button>
      <Button size="sm" variant="ghost" disabled={!enabled} onClick={session.stopWaiting}>Stop waiting</Button>
    </div>}
    </div>
  );
}

export function gitView(git: GitOperations, clipboard: Clipboard, storage?: PluginStorage): ViewContribution {
  const pages: FirstPages = new Map();
  return {
    id: "git",
    label: "Git",
    detachable: true,
    create(initial) {
      const session = createSession(git, initial, storage);
      const graph = createGraphModel(git, session, pages);
      const preview = createFilePreview(git, session, graph.history, graph);
      const reviewMemory = new BranchReviewMemory();
      const isVisible = () => session.getSnapshot().facts.place !== "hidden";
      // The view instance survives moving its renderer to another document.
      let shown: string | undefined;
      function firstDisplay(target: string) {
        if (shown === target) return false;
        shown = target;
        return true;
      }
      return {
        update(facts) {
          if (facts.place === "hidden") preview.suspend();
          session.update(facts);
        },
        dispose() { preview.dispose(); graph.dispose(); session.dispose(); },
        Component: function GitView() {
          // Unmount the hooks holding previous history pages while the dock
          // is hidden. Moving between panel and window keeps the view visible.
          const visible = useSyncExternalStore(session.subscribe, isVisible);
          return visible ? <Panel session={session} graph={graph} git={git} preview={preview}
            clipboard={clipboard} firstDisplay={firstDisplay} reviewMemory={reviewMemory} /> : null;
        },
      };
    },
  };
}
