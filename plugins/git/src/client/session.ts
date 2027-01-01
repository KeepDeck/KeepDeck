import type {
  GitSyncOptions, GitSyncPreferences, GitSyncResult,
  GitBranchPlan, GitIntegrationPlan, GitConflictAction, GitCommitRequirements, GitFailure, GitHead, GitIndexAction, GitIndexChange, GitIndexResult, GitIndexSelection, GitOperations, GitSetupAccess, GitResult, GitScope, GitSnapshot,
  GitCommitPlan, GitPushPlan, GitSubmodulePlan, GitDiscardPlan, GitResetPlan, GitStashPlan, GitTagPlan, GitFetchPlan, GitRemotePlan, GitWorktreePlan, GitOpenedWorktree, GitName, PluginStorage, ViewFacts, VisibleView,
} from "@keepdeck/plugin-api";
import { createActivity, remoteOperation, worktreeOperation, type Entry, type Operation } from "./activity";
import { afterIndexChange, sameStaged, stagedEntries } from "./staged";
import { hasStaged, workingRows } from "./workingRows";
import type { Group } from "./navigationModel";
import { readGraphWidths, type GraphWidths } from "./graphColumns";
import { readGroupHeights, type GroupHeights } from "./groupHeights";
import { readMessageHeight } from "./messageHeight";
import { bindPreferences, readPreferences, withBranchBase, type ViewPreferences } from "./viewPreferences";
import { chooseSync, defaultSync, withSync, type SyncChoice, type SyncKind } from "./syncModel";

export interface SessionState extends Partial<ViewPreferences> {
  sync?: GitResult<GitSyncOptions>;
  syncPreferences?: GitSyncPreferences;
  cancellingSync?: "available" | "requested" | "failed";
  settingsRevision?: number;
  worktreeRevision?: number;
  projectFolderRevision?: number;
  projectRefreshRevision?: number;
  facts: ViewFacts;
  teamId?: string;
  worktree?: GitOpenedWorktree["worktree"];
  worktreeFailure?: GitFailure;
  scope?: GitScope;
  setup?: GitSetupAccess;
  setupStatus?: "init" | "clone" | "cancelling" | "partial" | "unknown" | GitFailure;
  snapshot?: GitSnapshot;
  draft: string;
  stagedChanged?: boolean;
  committing?: boolean;
  options?: CommitOptions;
  commitReview?: { kind: "preparing" } | { kind: "failed"; error: GitFailure } | { kind: "ready"; plan: GitCommitPlan };
  cancellation?: "available" | "requested" | "failed";
  applying?: Operation;
  requirements?: GitCommitRequirements | "checking" | "unavailable";
  loading: boolean;
  switching?: boolean;
  /** Display identity only, while a changed scope is being replaced. */
  rechecking?: string;
  /** Reads keep racing with other writers. They continue on their own. */
  unsettled?: boolean;
  failure?: GitFailure;
  index?: { kind: "preparing" | "publishing" | "cancelling"; action: GitIndexAction };
  recent?: readonly Entry[];
  watchLost: boolean;
}

export type Session = ReturnType<typeof createSession>;

interface CommitOptions {
  amend: boolean;
  sign: boolean;
}

interface Selection {
  syncIntent?: string;
  syncRead?: symbol;
  transientSync?: GitSyncPreferences;
  target: string;
  checkout: string;
  draftKey?: string;
  discovery?: AbortController;
  openingWorktree?: AbortController;
  setup?: AbortController;
  write?: AbortController;
  /** Reads in a row that found the repository changing. */
  changes: number;
  stableSince?: number;
  retry?: { timer: ReturnType<typeof setTimeout>; run(): void };
  recheckPush?: boolean;
  reading: boolean;
  checking?: boolean;
  publication?: { scope: string; token: string; cancelling: boolean };
  readingRemotes?: Promise<unknown>;
  readingWorktrees?: Promise<unknown>;
  readingProjectWorktrees?: Promise<unknown>;
  queued: boolean;
  waiting: boolean;
}

const maxRetryDelay = 5_000;
const stableInterval = 1_000;

// Most races end with one more read. While other writers stay busy, give
// each attempt more room, so Git never runs back to back.
function retryDelay(changes: number) {
  return changes < 2 ? 0 : Math.min(250 * 2 ** (changes - 2), maxRetryDelay);
}

/** The directory on show, as a key. A picked working tree is its own
 * directory: the project may have no single folder to stand for it. */
export function targetOf(facts: ViewFacts, teamId?: string, picked?: Pick<NonNullable<GitOpenedWorktree["worktree"]>, "path">) {
  if (facts.place === "hidden") return undefined;
  const { workspace } = facts;
  const cwd = picked ? picked.path
    : teamId === undefined ? workspace.cwd : workspace.teams.find((team) => team.id === teamId)?.cwd;
  return cwd ? JSON.stringify([workspace.id, workspace.instance, teamId, cwd]) : undefined;
}

function stageTeam({ openTeamId, selectedPaneId, workspace }: VisibleView) {
  if (openTeamId !== undefined) return openTeamId;
  return workspace.panes.find(pane => pane.id === selectedPaneId)?.team ?? null;
}

function draftKey(target: string, head: GitHead) {
  // A branch keeps its draft across commits, including its first one.
  return head.kind === "detached"
    ? JSON.stringify([target, "detached", head.oid])
    : JSON.stringify([target, "branch", head.branch]);
}

function unavailable() {
  return { ok: false, error: "unavailable" } as const;
}

export function canPrepareCommit(state: SessionState) {
  const { facts, snapshot, scope, requirements } = state;
  const { amend, sign } = state.options ?? {};
  return !!snapshot && scope?.extent === "checkout" && scope.recovery?.kind !== "unavailable" && snapshot.repository?.operation.kind === "none"
    && facts.place !== "hidden" && facts.interactive && !state.loading && !state.index && !state.committing && !state.applying
    && !!state.draft.trim() && typeof requirements === "object" && !requirements.hooks && (!requirements.signing || !!sign)
    && (amend ? snapshot.head.kind !== "unborn" : hasStaged(snapshot.changes))
    && workingRows(snapshot.changes)[0]?.group !== "conflict";
}

export function canPreviewCommit(state: SessionState) {
  return !state.options && canPrepareCommit(state);
}

export function canCommit(state: SessionState) {
  return !state.stagedChanged && canPreviewCommit(state);
}

export function createSession(git: GitOperations, initial: VisibleView, storage?: PluginStorage) {
  const listeners = new Set<() => void>();
  const drafts = new Map<string, { message: string; staged?: ReturnType<typeof stagedEntries> }>();
  // Keep the user's intent with the draft, never a key or a grant. A move
  // must not silently turn a signed commit or amendment into a plain commit.
  const options = new Map<string, CommitOptions>();
  const pendingActions = new Map<string, Operation>();
  const pendingCommits = new Set<string>();
  // Null records a discovery that could not identify the checkout for this setup.
  const pendingSetups = new Map<string, { checkout?: string | null }>();
  const activity = createActivity();
  let state: SessionState = { ...readPreferences(), facts: initial, loading: false, watchLost: false, draft: "" };
  let workspaceId = initial.workspace.id;
  let instance = initial.workspace.instance;
  let preferences = bindPreferences(storage, initial.workspace, applyPreferences);
  let active: Selection | undefined;
  // Stage changes while Git is visible only affect the next opening.
  let openingTeam = stageTeam(initial);
  let chosenFolder: { target: string; checkoutId?: string } | undefined;
  let returningFolder: { target: string; checkoutId?: string } | undefined;
  let opening = 0;
  // A watch failure can release the scope before publication replies.
  // Never carry the previous binding into a new discovery.
  let displayedCheckout: string | undefined;
  let disposed = false;

  function publish(patch: Partial<SessionState>) {
    state = { ...state, ...patch };
    if (state.loading || !state.snapshot || state.applying) state.sync = undefined;
    if (!state.snapshot) state.syncPreferences = undefined;
    if (!active?.syncIntent) state.cancellingSync = undefined;
    if (state.commitReview && !canPrepareCommit(state)) state.commitReview = undefined;
    for (const listener of listeners) listener();
  }

  function applyPreferences(patch: Partial<ViewPreferences>) {
    publish(patch);
    if (patch.syncSettings) readSync();
  }

  function readSync() {
    const selection = active;
    const { scope, snapshot, syncSettings } = state;
    if (!selection || state.loading || selection.write || state.applying || !snapshot ||
        scope?.extent !== "checkout" || snapshot.repository?.operation.kind !== "none") return;
    const syncPreferences = { ...defaultSync, ...(scope.checkoutId ? syncSettings?.get(scope.checkoutId) : selection.transientSync) };
    const request = selection.syncRead = Symbol();
    const pending = git.syncOptions(scope.scope, snapshot.version, syncPreferences);
    publish({ sync: undefined, syncPreferences });
    void pending.catch(unavailable).then(sync => {
      if (active === selection && request === selection.syncRead && snapshot === state.snapshot && !state.loading) {
        publish({ sync });
      }
    });
  }

  function cancelSync() {
    const selection = active;
    if (!selection?.syncIntent || !state.scope || state.cancellingSync === "requested") return;
    const id = selection.syncIntent;
    const pending = git.cancelSync(state.scope.scope, id);
    publish({ cancellingSync: "requested" });
    void pending.catch(() => {
      if (selection === active && id === selection.syncIntent) publish({ cancellingSync: "failed" });
    });
  }

  function release() {
    cancelSync();
    cancelCommit();
    const previous = active;
    active = undefined;
    clearTimeout(previous?.retry?.timer);
    previous?.discovery?.abort();
    previous?.openingWorktree?.abort();
    previous?.setup?.abort();
    state.setup?.close();
    if (state.index?.kind === "preparing") previous?.write?.abort();
    if (state.scope) git.close(state.scope.scope);
  }

  function displayedIdentity() {
    if (!state.snapshot) return state.rechecking;
    return state.scope?.extent === "checkout" ? state.scope.checkoutId : undefined;
  }

  function defaultTeam(facts: ViewFacts, rejectedTeam?: string) {
    return openingTeam !== null && openingTeam !== rejectedTeam && targetOf(facts, openingTeam)
      ? openingTeam : undefined;
  }

  function start(facts: ViewFacts, teamId?: string, changes = 0,
    opening?: Partial<GitOpenedWorktree> & { failure?: GitFailure }) {
    const target = targetOf(facts, teamId, opening?.worktree);
    // Changed retires the native selection even for a racing snapshot.
    // Only the mounted view may survive, never its handles or plans. Keep it
    // through further races until discovery names another checkout.
    const rechecking = changes && target && active?.target === target ? displayedIdentity() : undefined;
    const unsettled = changes > 4;
    const switching = facts.place !== "hidden" && state.facts.place !== "hidden" &&
      facts.workspace.instance === state.facts.workspace.instance && facts.workspace.id === state.facts.workspace.id &&
      (!!rechecking || (!!state.switching && !state.rechecking && !unsettled) || (!!state.snapshot && teamId !== state.teamId));
    release();
    if (facts.place !== "hidden") {
      if (chosenFolder?.target !== target) chosenFolder = undefined;
      if (returningFolder?.target !== target) returningFolder = undefined;
    }
    displayedCheckout = undefined;
    const selection: Selection | undefined = target ? { target, checkout: "", changes, reading: false, queued: false, waiting: false } : undefined;
    active = selection;
    publish({
      facts, teamId, setup: undefined, setupStatus: target && pendingSetups.has(target) ? "cancelling" : undefined,
      scope: undefined, snapshot: undefined, index: undefined, draft: "", requirements: undefined, loading: !!selection,
      switching: switching && !!selection, rechecking, unsettled: unsettled && !!selection,
      options: undefined, cancellation: undefined, stagedChanged: false,
      applying: undefined, committing: false, recent: [],
      worktree: opening?.worktree, worktreeFailure: opening?.failure,
      failure: !selection && facts.place !== "hidden" ? "revoked" : undefined, watchLost: false,
    });
    if (selection && active === selection && facts.place !== "hidden") {
      const run = () => {
        clearTimeout(selection.retry?.timer);
        selection.retry = undefined;
        if (opening?.scope) acceptOpening(selection, opening.scope);
        else void discover(selection, facts, teamId, returningFolder?.checkoutId);
      };
      const delay = retryDelay(changes);
      if (delay) selection.retry = { timer: setTimeout(run, delay), run };
      else run();
    }
  }

  function fail(selection: Selection, failure: GitFailure) {
    if (active !== selection || selection.openingWorktree) return;
    // A revoked selection may already belong to another workspace. A race
    // or a replacement does not end the user's interest in this directory.
    // Discovery alone decides which of the two it was.
    if (failure === "changed") {
      if (state.worktree) return stop(failure);
      const { stableSince, changes } = selection;
      const settled = stableSince !== undefined && performance.now() - stableSince >= stableInterval;
      start(state.facts, state.teamId, settled ? 1 : changes + 1);
    } else stop(failure);
  }

  function stop(failure: GitFailure) {
    release();
    if (failure === "changed") displayedCheckout = undefined;
    publish({
      scope: undefined, snapshot: undefined, index: undefined, draft: "", stagedChanged: false, requirements: undefined, loading: false, switching: false, failure,
      setup: undefined, setupStatus: undefined,
      watchLost: false, rechecking: undefined, unsettled: false,
      applying: undefined, committing: false, cancellation: undefined, options: undefined,
      recent: failure === "changed" || failure === "revoked" ? [] : state.recent,
    });
  }

  async function discover(selection: Selection, { workspace }: VisibleView, teamId?: string, expectedCheckout?: string) {
    const { id, instance } = workspace;
    const { worktree } = state;
    const { signal } = selection.discovery = new AbortController();
    if (worktree) {
      const result = await worktree.reopen(signal).catch(unavailable);
      selection.discovery = undefined;
      if (active !== selection) {
        if (result.ok) git.close(result.value.scope);
        else if ("setup" in result) result.setup?.close();
      } else if (result.ok) acceptOpening(selection, result.value);
      else if ("setup" in result && result.setup) offerSetup(selection, result.setup, worktree.path);
      else stop(result.error);
      return;
    }
    const result = await git.discover({ id, instance }, teamId, signal).catch(unavailable);
    selection.discovery = undefined;
    // An error alone does not establish that the directory was replaced.
    // Keep the intended identity for Retry and for another hide during discovery.
    const replaced = expectedCheckout && (result.ok
      ? result.value.extent !== "checkout" || result.value.checkoutId !== expectedCheckout
      : result.error === "notCheckout" || ("setup" in result && result.setup));
    const nextTeam = replaced ? defaultTeam(state.facts, teamId) : teamId;
    if (active === selection && replaced) {
      chosenFolder = undefined;
      returningFolder = undefined;
    }
    if (active !== selection || nextTeam !== teamId) {
      if (result.ok) git.close(result.value.scope);
      else if ("setup" in result) result.setup?.close();
      if (active === selection) start(state.facts, nextTeam);
      return;
    }
    if (!result.ok) {
      if ("setup" in result && result.setup) {
        return offerSetup(selection, result.setup,
          teamId === undefined ? workspace.cwd : workspace.teams.find(team => team.id === teamId)?.cwd);
      }
      return fail(selection, result.error);
    }
    acceptOpening(selection, result.value);
  }

  function offerSetup(selection: Selection, setup: GitSetupAccess, path: string | undefined) {
    if (setup.cwd !== path) {
      setup.close();
      return fail(selection, "revoked");
    }
    if (chosenFolder?.target === selection.target) chosenFolder.checkoutId = undefined;
    publish({ setup, loading: false, switching: false, rechecking: undefined, unsettled: false, recent: activity.forTarget(selection.target) });
  }

  function acceptOpening(selection: Selection, scope: GitScope) {
    // A legacy host or subfolder can only own state for this opening.
    const identity = scope.extent === "checkout" && typeof scope.checkoutId === "string" && scope.checkoutId;
    const checkout = JSON.stringify([selection.target, identity || ++opening]);
    selection.checkout = checkout;
    displayedCheckout = checkout;
    if (!state.worktree) {
      if (chosenFolder?.target === selection.target) chosenFolder.checkoutId = identity || undefined;
      const setup = pendingSetups.get(selection.target);
      const setupCheckout = identity ? checkout : null;
      if (setup && setup.checkout === undefined) setup.checkout = setupCheckout;
      activity.bindSetup(selection.target, setupCheckout);
    }
    activity.restore(checkout, scope.earlierRecovery);
    activity.restore(checkout, scope.recovery);
    selection.draftKey = draftKey(checkout, scope.head);
    publish({
      ...(state.rechecking && identity !== state.rechecking ? { switching: false, rechecking: undefined } : {}),
      scope, recent: activity.forTarget(checkout, scope.recovery, scope.earlierRecovery),
      applying: pendingActions.get(checkout), committing: pendingCommits.has(checkout),
      draft: drafts.get(selection.draftKey)?.message ?? "",
    });
    void read(selection, scope);
  }

  // Amend also permits a message-only change. A refresh or branch change
  // can invalidate a pending check. Let it finish before asking again.
  async function checkDraft(selection: Selection, retry = false) {
    if (selection !== active || selection.checking || selection.openingWorktree || state.loading) return;
    if (retry ? state.requirements !== "unavailable" : !!state.requirements) return;
    const { snapshot, facts } = state;
    if (!snapshot?.repository || facts.place === "hidden" || !facts.interactive ||
        !state.draft.trim() || (!state.options?.amend && !hasStaged(snapshot.changes))) return;
    selection.checking = true;
    publish({ requirements: "checking" });
    if (selection !== active) return;
    const result = await git.commitRequirements(snapshot.scope).catch(unavailable);
    if (selection !== active) return;
    selection.checking = false;
    if (selection.openingWorktree) return;
    if (!result.ok && (result.error === "revoked" || result.error === "changed")) {
      fail(selection, result.error);
      return;
    }
    if (!state.requirements) {
      void checkDraft(selection);
      return;
    }
    publish({ requirements: result.ok ? result.value : "unavailable" });
  }

  async function read(selection: Selection, scope: GitScope) {
    if (active !== selection || selection.openingWorktree) return;
    // Completion always reads once, including any notifications from Git's
    // temporary index. Avoid racing that read against publication.
    if (selection.write) return;
    if (selection.reading) {
      selection.queued = true;
      return;
    }
    selection.reading = true;
    if (!state.loading) publish({ loading: true });
    if (active !== selection) return;
    const result = await git.snapshot(scope.scope).catch(unavailable);
    selection.reading = false;
    if (active !== selection || selection.openingWorktree) return;
    if (!result.ok) return fail(selection, result.error);
    const snapshot = result.value;
    // History and file reads can still report Changed after a good snapshot.
    // A rapid failure stays in the same retry series.
    if (selection.changes) selection.stableSince ??= performance.now();
    returningFolder = undefined;
    const again = selection.queued;
    selection.queued = false;
    const key = draftKey(selection.checkout, snapshot.head);
    selection.draftKey = key;
    const choice = options.get(key);
    // The branch and its first commit share a draft. If the branch
    // becomes unborn again, preserve signing but retire the hidden amend.
    if (snapshot.head.kind === "unborn" && choice?.amend) {
      if (choice.sign) options.set(key, { amend: false, sign: true });
      else options.delete(key);
    }
    const keepCheck = state.requirements && state.snapshot && key === draftKey(selection.checkout, state.snapshot.head)
      && (hasStaged(snapshot.changes) || options.get(key)?.amend);
    const draft = drafts.get(key);
    let stagedChanged = false;
    if (draft?.message.trim()) {
      const current = stagedEntries(snapshot.changes);
      draft.staged ??= current;
      stagedChanged = !sameStaged(draft.staged, current);
    }
    publish({
      snapshot, loading: again, switching: false, rechecking: undefined, unsettled: false,
      draft: draft?.message ?? "", stagedChanged, options: options.get(key), commitReview: undefined,
      requirements: keepCheck ? state.requirements : undefined,
    });
    if (again) void read(selection, scope);
    else if (active === selection) {
      if (!selection.waiting && (!state.watchLost || (git.projectWorktrees && scope.extent === "checkout"))) {
        void wait(selection, scope);
      }
      void checkDraft(selection);
      readSync();
    }
  }

  async function wait(selection: Selection, scope: GitScope) {
    if (active !== selection || selection.waiting) return;
    selection.waiting = true;
    const result = await git.waitForChange(scope.scope).catch(unavailable);
    selection.waiting = false;
    if (active !== selection || selection.openingWorktree) return;
    if (!result.ok) return fail(selection, result.error);
    if (result.value === "projectFolders") {
      publish({ projectFolderRevision: (state.projectFolderRevision ?? 0) + 1 });
      void wait(selection, scope);
    } else if (result.value === "lost") {
      publish({ watchLost: true });
      if (git.projectWorktrees && scope.extent === "checkout") void wait(selection, scope);
    } else {
      // Registration and lock changes need not move any graph or index tip.
      publish({ worktreeRevision: (state.worktreeRevision ?? 0) + 1 });
      void read(selection, scope);
    }
  }

  function setCommitOptions(next: CommitOptions) {
    const snapshot = state.snapshot;
    if (!active?.draftKey || !snapshot || state.committing || (next.amend && snapshot.head.kind === "unborn")) return;
    const key = active.draftKey;
    if (next.amend || next.sign) options.set(key, next);
    else options.delete(key);
    publish({ options: options.get(key), commitReview: undefined,
      requirements: next.amend || hasStaged(snapshot.changes) ? state.requirements : undefined });
    if (active) void checkDraft(active);
  }

  async function prepareCommit(snapshot: GitSnapshot, publicKey: string | null) {
    const choice = state.options;
    if (!active || active.write || !choice || state.snapshot !== snapshot || !canPrepareCommit(state) ||
        state.commitReview?.kind === "preparing" || choice.sign !== !!publicKey) return;
    const waiting = { kind: "preparing" } as const;
    const message = state.draft;
    publish({ commitReview: waiting });
    const current = () => state.commitReview === waiting;
    if (!current()) return;
    const result = await git.planCommit(snapshot.scope, snapshot.version, message, choice.amend, publicKey).catch(unavailable);
    if (!current()) return;
    if (!result.ok) {
      publish({ commitReview: { kind: "failed", error: result.error } });
      return;
    }
    const plan = result.value;
    const sameHead = choice.amend ? snapshot.head.kind !== "unborn" && plan.amend?.replaced === snapshot.head.oid
      : plan.amend === null;
    const valid = plan.token && plan.scope === snapshot.scope && plan.version === snapshot.version &&
      sameHead && (choice.sign ? !!plan.fingerprint : plan.fingerprint === null);
    publish({ commitReview: valid ? { kind: "ready", plan } : { kind: "failed", error: "stale" } });
  }

  function cancelCommit() {
    const request = active?.publication;
    if (!request || request.cancelling) return;
    request.cancelling = true;
    void git.cancelCommit(request.scope, request.token).catch(() => {
      if (disposed || active?.publication !== request) return;
      request.cancelling = false;
      publish({ cancellation: "failed" });
    });
    // The publication reply alone decides whether HEAD moved.
    if (!disposed) publish({ cancellation: "requested" });
  }

  async function commit(snapshot: GitSnapshot, click: MouseEvent, approval?: GitCommitPlan | "preview") {
    const selection = active;
    if (!selection || selection.write || state.snapshot !== snapshot) return;
    const plan = approval === "preview" ? undefined : approval;
    if (plan) {
      if (!canPrepareCommit(state) || state.commitReview?.kind !== "ready" || state.commitReview.plan !== plan) return;
    } else if (approval === "preview" ? !canPreviewCommit(state) : !canCommit(state)) return;
    const message = state.draft;
    const key = draftKey(selection.checkout, snapshot.head);
    pendingCommits.add(selection.checkout);
    let result: Awaited<ReturnType<GitOperations["commit"]>>;
    try {
      // Consume the user gesture before rendering the disabled button.
      const pending = plan ? git.publishCommit(snapshot.scope, plan.token, click)
        : git.commit(snapshot.scope, snapshot.version, message, click);
      if (plan) {
        selection.write = new AbortController();
        selection.publication = { scope: snapshot.scope, token: plan.token, cancelling: false };
      }
      publish({ committing: true, cancellation: plan ? "available" : undefined });
      result = await pending;
    } catch {
      result = { ok: true, value: { kind: "unknown" } };
    }
    if (disposed) return;
    if (plan) {
      selection.publication = undefined;
      selection.write = undefined;
    }
    pendingCommits.delete(selection.checkout);
    const oid = result.ok && result.value.kind === "committed" ? result.value.oid : undefined;
    activity.commit(selection.checkout, result.ok ? oid ? "applied" : "unknown" : result.error, oid, result.receiptId);
    if (oid && drafts.get(key)?.message === message) {
      drafts.delete(key);
      options.delete(key);
    }
    // A dock move may have replaced the selection during publication.
    const current = active;
    const scope = state.scope;
    if (displayedCheckout !== selection.checkout) return;
    const recent = activity.forTarget(selection.checkout, scope?.recovery, scope?.earlierRecovery);
    if (!current || !scope) {
      publish({ committing: false, cancellation: undefined, recent });
      return;
    }
    const currentKey = draftKey(current.checkout, state.snapshot?.head ?? scope.head);
    publish({
      committing: false, cancellation: undefined, draft: drafts.get(currentKey)?.message ?? "", loading: true, options: options.get(currentKey),
      requirements: undefined, recent,
    });
    void read(current, scope);
  }

  function renameDraft(target: string, head: GitHead, plan: GitBranchPlan) {
    if (plan.action.kind !== "rename" || head.kind !== "branch" || typeof head.branch !== "string"
      || plan.branch !== head.branch || plan.reference !== "refs/heads/" + head.branch
      || plan.head !== head.oid || plan.target !== head.oid) return;
    const from = draftKey(target, head);
    const to = draftKey(target, { ...head, branch: plan.action.name });
    // A reopened panel may already have edits on the destination branch.
    if (drafts.has(to) || options.has(to)) return;
    const draft = drafts.get(from);
    const choice = options.get(from);
    if (draft) drafts.set(to, draft);
    if (choice) options.set(to, choice);
    drafts.delete(from);
    options.delete(from);
    // The editor stays live until the replacement snapshot arrives.
    if (active?.draftKey === from) active.draftKey = to;
  }

  type Plan = (GitPushPlan & { kind: "push" }) | (GitFetchPlan & { kind: "fetch" }) | GitIntegrationPlan | GitBranchPlan | GitSubmodulePlan | GitDiscardPlan | GitResetPlan | GitStashPlan | GitTagPlan | GitRemotePlan | GitWorktreePlan;
  type Sync = { kind: "sync"; operation: SyncKind | "fetchAll"; intentId: string };
  async function runOperation(snapshot: GitSnapshot, action: GitConflictAction | Plan | Sync,
    token: string | null, click: MouseEvent) {
    const selection = active;
    const { scope, facts } = state;
    if (!selection || selection.write || state.committing || state.applying || state.loading ||
        facts.place === "hidden" || !facts.interactive || scope?.extent !== "checkout" ||
        scope.recovery?.kind === "unavailable" || !snapshot.repository || snapshot !== state.snapshot) return;
    const target = selection.checkout;
    const operation = action.kind === "rebase" && action.rewrite?.acknowledge ? "clearRewrite"
      : action.kind === "sync" ? action.operation === "push" ? "publishBranch" : action.operation === "pull" ? "pull" : "fetch"
      : action.kind === "branch" ? action.action.kind
      : action.kind === "push" ? action.history ? action.history.mode === "force" ? "forceBranch" : "publishBranch"
        : action.reference.startsWith("refs/heads/") ? "deleteRemoteBranch"
        : action.after === null ? "deleteRemoteTag" : "publishTag"
      : action.kind === "submodule" ? action.current ? "updateSubmodule" : "initSubmodule"
      : action.kind === "stash" || action.kind === "discard" || action.kind === "reset" ? action.operation
      : action.kind === "tag" ? action.deleting ? "deleteTag" : "createTag"
      : action.kind === "worktree" ? worktreeOperation(action.action.kind)
      : action.kind === "remote" ? remoteOperation(action.action.kind) : action.kind;
    pendingActions.set(target, operation);
    // A Git transition cannot be cancelled by hiding the panel. Suppress
    // watcher reads until its single result, then observe even on failure.
    selection.write = new AbortController();
    let result: Awaited<ReturnType<GitOperations["applyConflict"]>>;
    let sync: GitSyncResult | undefined;
    try {
      if (action.kind === "sync") selection.syncIntent = action.intentId;
      const pending = action.kind === "sync"
        ? git.startSync(scope.scope, snapshot.version, action.intentId, click).then(reply => {
          if (!reply.ok) return reply;
          sync = reply.value;
          return { ...reply, value: reply.value.outcome };
        })
        : "token" in action
        ? git.startPlan(scope.scope, action.token, click)
        : git.applyConflict(scope.scope, snapshot.version, action, token, click);
      publish({ applying: operation, cancellingSync: selection.syncIntent ? "available" : undefined });
      result = await pending;
    } catch {
      result = { ok: true, value: "unknown" };
    }
    pendingActions.delete(target);
    if (disposed) return;
    selection.write = undefined;
    selection.syncIntent = undefined;
    if (result.ok && result.value === "completed" && action.kind === "branch") {
      renameDraft(target, snapshot.head, action);
    }
    activity.operation(target, operation, result.ok ? result.value : result.error, result.receiptId, {
      previousHead: "head" in action && action.kind !== "worktree" && operation !== "clearRewrite" ? action.head ?? undefined : undefined,
      stashOid: action.kind === "stash" ? action.oid : undefined,
      fetchRemote: action.kind === "fetch" ? action.name : undefined,
      sync,
      submodule: action.kind === "submodule" ? { path: action.path, oid: action.index } : undefined,
    });
    if (displayedCheckout !== target) return;
    publish({ applying: undefined, recent: activity.forTarget(target, state.scope?.recovery, state.scope?.earlierRecovery),
      settingsRevision: (state.settingsRevision ?? 0) + 1 });
    // Discovery owns recovery reminders. A clear can retire the receipt
    // currently bound to this scope even if its acknowledgement was lost.
    if (result.ok && active && !active.write &&
        (operation === "clearRewrite" || ((action.kind === "push" || operation === "publishBranch") && result.value === "unknown"))) {
      start(state.facts, state.teamId, 0, { worktree: state.worktree });
    } else if (active && state.scope) await read(active, state.scope);
    return result;
  }

  function cancelIndex() {
    if (!active?.write || state.index?.kind !== "preparing") return;
    active.write.abort();
    publish({ index: { ...state.index, kind: "cancelling" } });
  }

  async function changeIndex(snapshot: GitSnapshot, action: GitIndexAction, change: GitIndexSelection, click: MouseEvent) {
    const selection = active;
    const { scope, facts } = state;
    if (!selection || selection.write || state.committing || state.applying || state.loading || facts.place === "hidden" || !facts.interactive ||
        scope?.extent !== "checkout" || !snapshot.repository || snapshot !== state.snapshot) return;
    const count = change.kind === "files" ? change.indices.length
      : change.ranges.reduce((total, range) => total + range.end - range.start, 0);
    if (!count) return;
    const controller = new AbortController();
    selection.write = controller;
    let receiptId: string | undefined;
    let proposed: readonly GitIndexChange[] | undefined;
    let result: GitResult<GitIndexResult>;
    try {
      // The host consumes the click during dispatch, before a render can
      // disable the button. Only preparation is cancellable.
      const pending = git.changeIndex(scope.scope, snapshot.version, action, change, click, controller.signal, (id, changes) => {
        if (selection !== active || controller.signal.aborted) return;
        receiptId = id;
        proposed = changes;
        publish({ index: { kind: "publishing", action } });
      });
      if (!receiptId && selection === active) publish({ index: { kind: "preparing", action } });
      result = await pending;
    } catch {
      result = receiptId ? { ok: true, value: "unknown" } : unavailable();
    }
    if (disposed) return;
    // Closing a scope can return revoked before preparation sees the abort.
    if (!receiptId && controller.signal.aborted) result = { ok: true, value: "cancelled" };
    const outcome = result.ok ? result.value : result.error;
    // Advance only a matching baseline, never adopt the next snapshot
    // wholesale. Another writer can replace even the very same path.
    if (outcome === "applied" && proposed) {
      const draft = drafts.get(draftKey(selection.checkout, snapshot.head));
      if (draft?.staged && sameStaged(draft.staged, stagedEntries(snapshot.changes))) {
        draft.staged = afterIndexChange(draft.staged, proposed);
      }
    }
    activity.add(selection.checkout, action, count, outcome, change.kind, receiptId);
    // A failed watch can release the scope while its directory is still visible.
    if (displayedCheckout !== selection.checkout) return;
    const recent = activity.forTarget(selection.checkout, state.scope?.recovery, state.scope?.earlierRecovery);
    if (active !== selection) {
      // Reopening the same directory gets its receipt, never the old
      // operation's progress or scope. A newer write owns its own refresh.
      publish({ recent });
      if (receiptId && active?.checkout === selection.checkout && state.scope) void read(active, state.scope);
      return;
    }
    selection.write = undefined;
    publish({ index: undefined, recent, loading: true });
    void read(selection, scope);
    return outcome;
  }

  // Each list has a separate read slot. When a refresh overtakes a read,
  // wait for its slot and serve only the latest still-visible request.
  function settings<T>(slot: "readingRemotes" | "readingWorktrees" | "readingProjectWorktrees", read: (scope: string) => Promise<GitResult<T>>) {
    return async (scope: string, wanted: () => boolean): Promise<GitResult<T>> => {
      const selection = active;
      while (selection?.[slot] && wanted()) await selection[slot];
      const currentScope = state.scope?.scope ?? (slot === "readingProjectWorktrees" ? state.setup?.projectScope : undefined);
      if (!selection || active !== selection || scope !== currentScope || !wanted()) {
        return { ok: false, error: "revoked" };
      }
      const request = read(scope).catch(unavailable);
      selection[slot] = request;
      const result = await request;
      selection[slot] = undefined;
      return active === selection && wanted() ? result : { ok: false, error: "revoked" };
    };
  }

  const readProjectWorktrees = git.projectWorktrees;
  function refresh(includeProject = false) {
    if (disposed || state.facts.place === "hidden" || active?.write || active?.openingWorktree) return;
    if (!active && state.worktreeFailure && !includeProject) return;
    const last = state.recent?.[0];
    if (active?.setup) return;
    if (active?.retry) return active.retry.run();
    if (includeProject && active && state.setup?.projectScope) {
      publish({ projectRefreshRevision: (state.projectRefreshRevision ?? 0) + 1 });
      return;
    }
    if (!active || active.recheckPush || state.setup || state.watchLost || state.scope?.indexLocked || state.scope?.recovery?.kind === "unavailable" ||
        ((last?.action === "commit" || last?.action === "operation") && last.outcome === "unknown" && !state.committing)) {
      start(state.facts, state.teamId, 0, { worktree: state.worktree });
    }
    else if (state.scope) {
      publish({
        requirements: undefined,
        settingsRevision: (state.settingsRevision ?? 0) + 1,
        ...(includeProject && { projectRefreshRevision: (state.projectRefreshRevision ?? 0) + 1 }),
      });
      if (active && state.scope) void read(active, state.scope);
    }
  }

  start(initial, defaultTeam(initial));
  return {
    commit,
    prepareCommit,
    setCommitOptions,
    cancelCommit,
    dismissCommit() { if (state.commitReview) publish({ commitReview: undefined }); },
    async dismissPush(snapshot: GitSnapshot, id: string, click: MouseEvent) {
      const selection = active;
      if (!selection || selection.write || snapshot !== state.snapshot ||
          !state.scope?.pendingPushes?.some(row => row.id === id)) return false;
      const result = await git.acknowledgePush(snapshot.scope, id, click).catch(unavailable);
      if (selection !== active) return false;
      if (!result.ok || selection.write) {
        // Only discovery reports pending pushes. A later receipt can hide
        // this push from the most recent activity after a lost reply.
        selection.recheckPush = true;
        return false;
      }
      start(state.facts, state.teamId, 0, { worktree: state.worktree });
      return true;
    },
    remotes: settings("readingRemotes", scope => git.remotes(scope)),
    chooseSync(snapshot: GitSnapshot, choice: SyncChoice) {
      if (!active || active.write || state.snapshot !== snapshot || state.loading || !state.scope) return;
      if ("option" in choice && (!state.sync?.ok || !state.sync.value[choice.kind].includes(choice.option))) return;
      if (state.scope.checkoutId) {
        const value = chooseSync(state.syncSettings?.get(state.scope.checkoutId) ?? {}, choice);
        preferences.change({ syncSettings: withSync(state.syncSettings, state.scope.checkoutId, value) });
      } else {
        active.transientSync = { ...defaultSync, ...chooseSync(active.transientSync ?? {}, choice) };
        readSync();
      }
    },
    startSync(snapshot: GitSnapshot, operation: Sync["operation"], intentId: string, click: MouseEvent) {
      const catalog = state.sync?.ok && state.sync.value;
      if (!catalog || (operation === "fetchAll" ? catalog.fetchAll !== intentId :
          !catalog[operation].some(item => item.intentId === intentId))) return;
      return runOperation(snapshot, { kind: "sync", operation, intentId }, null, click);
    },
    cancelSync,
    worktrees: settings("readingWorktrees", scope => git.worktrees(scope)),
    projectWorktrees: readProjectWorktrees && settings("readingProjectWorktrees", readProjectWorktrees),
    async openWorktree(scope: string, id: string, click: MouseEvent) {
      const selection = active;
      if (!selection || selection.write || selection.setup || selection.openingWorktree ||
          scope !== (state.scope?.scope ?? state.setup?.projectScope) ||
          state.facts.place === "hidden" || !state.facts.interactive) return;
      const attempt = selection.openingWorktree = new AbortController();
      const open = git.openWorktree(scope, id, click, attempt.signal);
      publish({ switching: true, worktreeFailure: undefined });
      const result = await open.catch(() => ({ ...unavailable(), selection: null }));
      selection.openingWorktree = undefined;
      const picked = result.selection;
      if (active !== selection) {
        if (picked) git.close(picked.scope.scope);
        return;
      }
      const failure = result.ok ? undefined : result.error;
      if (picked) {
        start(state.facts, result.ok ? undefined : state.teamId, 0, { ...picked, failure });
      } else if (picked === null || failure === "revoked" || failure === "changed") {
        stop(failure ?? "revoked");
        publish({ worktreeFailure: failure });
      } else {
        publish({ switching: false, worktreeFailure: failure });
        if (state.scope) void read(selection, state.scope);
      }
    },
    applyConflict(snapshot: GitSnapshot, action: GitConflictAction, token: string | null, click: MouseEvent) {
      return runOperation(snapshot, action, token, click);
    },
    startPlan(snapshot: GitSnapshot, plan: Plan, click: MouseEvent) {
      if (plan.scope === snapshot.scope && plan.version === snapshot.version) {
        return runOperation(snapshot, plan, null, click);
      }
    },
    changeIndex,
    cancelIndex,
    getSnapshot: () => state,
    subscribe(listener: () => void) {
      if (!disposed) listeners.add(listener);
      return () => { listeners.delete(listener); };
    },
    update(facts: ViewFacts) {
      if (disposed) return;
      if (facts.place === "hidden") {
        if (state.facts.place !== "hidden") {
          // A manual choice can outlive discovery. Only a known checkout
          // identity can be used to verify that the directory is the same copy.
          const target = targetOf(state.facts, state.teamId, state.worktree);
          const checkoutId = state.scope?.extent === "checkout" ? state.scope.checkoutId : state.rechecking;
          if (!state.worktree && target && ((checkoutId && state.teamId !== undefined) || chosenFolder?.target === target)) {
            returningFolder = { target, checkoutId: checkoutId ?? chosenFolder?.checkoutId ?? returningFolder?.checkoutId };
          }
          start(facts, state.teamId, 0, { worktree: state.worktree });
        }
        return;
      }
      const changed = workspaceId !== facts.workspace.id || instance !== facts.workspace.instance;
      if (changed) {
        preferences.dispose();
        workspaceId = facts.workspace.id;
        instance = facts.workspace.instance;
        state = { ...state, ...readPreferences() };
        preferences = bindPreferences(storage, facts.workspace, applyPreferences);
      }
      const { teamId } = state;
      if (changed || state.facts.place === "hidden") {
        const context = stageTeam(facts);
        const sameContext = !changed && openingTeam === context;
        const previous = sameContext ? returningFolder : undefined;
        openingTeam = context;
        if (sameContext && state.worktree) {
          start(facts, undefined, 0, { worktree: state.worktree });
        } else if (previous && previous.target === targetOf(facts, teamId)) {
          start(facts, teamId);
        } else {
          chosenFolder = undefined;
          returningFolder = undefined;
          start(facts, defaultTeam(facts, previous ? teamId : undefined));
        }
      } else if (targetOf(state.facts, teamId, state.worktree) !== targetOf(facts, teamId, state.worktree)) {
        start(facts, teamId, 0, { worktree: state.worktree });
      } else {
        if (!facts.interactive) {
          cancelIndex();
          cancelCommit();
        }
        publish({ facts, commitReview: facts.place === state.facts.place ? state.commitReview : undefined });
        if (active && facts.interactive) void checkDraft(active);
      }
    },
    async setup(request: Parameters<GitSetupAccess["run"]>[0], click: MouseEvent) {
      const selection = active;
      if (!selection || !state.setup || state.setupStatus || state.facts.place === "hidden" || !state.facts.interactive) return;
      const task = new AbortController();
      selection.setup = task;
      const installation: { checkout?: string | null } = {};
      pendingSetups.set(selection.target, installation);
      const run = state.setup.run(request, click, task.signal);
      publish({ setupStatus: request.kind });
      const reply = await run.catch(unavailable);
      selection.setup = undefined;
      pendingSetups.delete(selection.target);
      if (disposed) return;
      const status = reply.ok ? reply.value === "partial" ? "partial" : "unknown" : reply.error;
      if (active !== selection) {
        // Hiding the panel requests cancellation. A late install may
        // still finish, so retain its verdict only for the original root.
        if (installation.checkout !== null && (reply.ok || status === "unavailable")) {
          activity.operation(installation.checkout ?? selection.target, request.kind === "init" ? "initRepository" : "cloneRepository",
            reply.ok ? reply.value : "unknown");
        }
        if (targetOf(state.facts, state.teamId, state.worktree) === selection.target) {
          if (installation.checkout === null || (installation.checkout && installation.checkout !== displayedCheckout)) {
            publish({ setupStatus: undefined });
            return;
          }
          if (reply.ok && reply.value === "completed" && active && !state.scope) {
            start(state.facts, state.teamId, 0, { worktree: state.worktree });
            return;
          }
          publish({ setupStatus: reply.ok && reply.value === "completed" ? undefined : status,
            recent: displayedCheckout || state.setup
              ? activity.forTarget(displayedCheckout ?? selection.target, state.scope?.recovery, state.scope?.earlierRecovery)
              : state.recent });
        }
        return;
      }
      if (reply.ok && reply.value === "completed") {
        start(state.facts, state.teamId, 0, { worktree: state.worktree });
      } else {
        publish({ setupStatus: status });
      }
    },
    cancelSetup() {
      if (!active?.setup || active.setup.signal.aborted) return;
      active.setup.abort();
      publish({ setupStatus: "cancelling" });
    },
    select(teamId?: string) {
      if (disposed || state.facts.place === "hidden" || active?.setup) return;
      const target = targetOf(state.facts, teamId);
      if (chosenFolder?.target !== target) {
        const checkoutId = state.scope?.extent === "checkout" ? state.scope.checkoutId : state.rechecking;
        chosenFolder = target ? { target, checkoutId: !state.worktree && teamId === state.teamId ? checkoutId : undefined } : undefined;
      }
      if (state.setup || state.worktree || active?.openingWorktree || teamId !== state.teamId || (!active && state.failure && target)) {
        start(state.facts, teamId);
      }
    },
    /** Opens the project folder the person picked among its places. */
    openFolder(place: string) {
      const { facts } = state;
      if (disposed || facts.place === "hidden" || active?.setup) return;
      const { id, instance } = facts.workspace;
      const worktree = git.folder?.({ id, instance }, place);
      if (!worktree) return publish({ worktreeFailure: "revoked" });
      chosenFolder = undefined;
      start(facts, undefined, 0, { worktree });
    },
    invalidate(scope: string, cause: "changed" | "revoked") {
      if (active && !active.openingWorktree && state.scope?.scope === scope) fail(active, cause);
    },
    refresh() {
      refresh();
    },
    refreshProject() {
      refresh(true);
    },
    /** Leave a repository that never settles, so another can be opened. */
    stopWaiting() {
      if (active && state.unsettled) stop("changed");
    },
    toggleSidebar() {
      preferences.change({ sidebarCollapsed: !state.sidebarCollapsed });
    },
    fold(folded: ReadonlySet<Group>) {
      preferences.change({ folded });
    },
    setDiffMode(diffMode: ViewPreferences["diffMode"]) {
      preferences.change({ diffMode });
    },
    setWrap(wrap: boolean) {
      preferences.change({ wrap });
    },
    setGraphWidths(widths: GraphWidths) {
      preferences.change({ graphWidths: readGraphWidths(widths) });
    },
    setGroupHeights(heights: GroupHeights) {
      preferences.change({ groupHeights: readGroupHeights(heights) });
    },
    setTagOrder(tagOrder: ViewPreferences["tagOrder"]) {
      preferences.change({ tagOrder });
    },
    setBranchBase(key: string, name: GitName | null) {
      preferences.change({ branchBases: withBranchBase(state.branchBases, key, name) });
    },
    setMessageHeight(height: number | undefined) {
      preferences.change({ messageHeight: readMessageHeight(height) });
    },
    retryRequirements() {
      if (active && !active.write) void checkDraft(active, true);
    },
    setDraft(text: string) {
      if (!active?.draftKey || state.committing || !state.scope || text === state.draft) return;
      const key = active.draftKey;
      const writing = !!text.trim();
      const starting = writing && !state.draft.trim();
      const staged = starting && state.snapshot ? stagedEntries(state.snapshot.changes) : drafts.get(key)?.staged;
      if (text) drafts.set(key, { message: text, staged: writing ? staged : undefined });
      else drafts.delete(key);
      publish({ draft: text, stagedChanged: writing && state.stagedChanged,
        requirements: writing ? state.requirements : undefined, commitReview: undefined });
      if (active && starting) void checkDraft(active);
    },
    dispose() {
      if (disposed) return;
      disposed = true;
      preferences.dispose();
      release();
      pendingCommits.clear();
      options.clear();
      drafts.clear();
      activity.clear();
      chosenFolder = undefined;
      returningFolder = undefined;
      state = { facts: { place: "hidden" }, draft: "", loading: false, watchLost: false };
      for (const listener of listeners) listener();
      listeners.clear();
    },
  };
}
