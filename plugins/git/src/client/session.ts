import type {
  GitFailure, GitHead, GitIndexAction, GitIndexResult, GitIndexSelection, GitOperations, GitResult, GitScope, GitSnapshot,
  ViewFacts, VisibleView,
} from "@keepdeck/plugin-api";
import { createActivity, type Entry } from "./activity";
import type { Group } from "./navigationModel";

export interface SessionState {
  sidebarCollapsed?: boolean;
  folded?: ReadonlySet<Group>;
  facts: ViewFacts;
  teamId?: string;
  scope?: GitScope;
  snapshot?: GitSnapshot;
  draft: string;
  loading: boolean;
  failure?: GitFailure;
  index?: { kind: "preparing" | "publishing" | "cancelling"; action: GitIndexAction };
  recent?: readonly Entry[];
  watchLost: boolean;
}

export type Session = ReturnType<typeof createSession>;

interface Selection {
  target: string;
  discovery?: AbortController;
  write?: AbortController;
  retryChange: boolean;
  reading: boolean;
  queued: boolean;
  waiting: boolean;
}

export function targetOf({ workspace }: VisibleView, teamId?: string) {
  const cwd = teamId === undefined ? workspace.cwd : workspace.teams.find((team) => team.id === teamId)?.cwd;
  return cwd ? JSON.stringify([workspace.id, workspace.instance, teamId, cwd]) : undefined;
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

export function createSession(git: GitOperations, initial: VisibleView) {
  const listeners = new Set<() => void>();
  const drafts = new Map<string, string>();
  const activity = createActivity();
  let state: SessionState = { facts: initial, loading: false, watchLost: false, draft: "" };
  let instance = initial.workspace.instance;
  let active: Selection | undefined;
  let disposed = false;

  function publish(patch: Partial<SessionState>) {
    state = { ...state, ...patch };
    for (const listener of listeners) listener();
  }

  function release() {
    const previous = active;
    active = undefined;
    previous?.discovery?.abort();
    if (state.index?.kind === "preparing") previous?.write?.abort();
    if (state.scope) git.close(state.scope.scope);
  }

  function start(facts: ViewFacts, teamId?: string, retryChange = true) {
    release();
    const target = facts.place === "hidden" ? undefined : targetOf(facts, teamId);
    const selection = target ? { target, retryChange, reading: false, queued: false, waiting: false } : undefined;
    active = selection;
    publish({
      facts, teamId, scope: undefined, snapshot: undefined, index: undefined, draft: "", loading: !!selection,
      recent: target ? activity.forTarget(target) : undefined,
      failure: !selection && facts.place !== "hidden" ? "revoked" : undefined, watchLost: false,
    });
    if (selection && active === selection && facts.place !== "hidden") {
      void discover(selection, facts, teamId);
    }
  }

  function fail(selection: Selection, failure: GitFailure) {
    // A revoked selection may already belong to another workspace. Only
    // checkout replacement permits one automatic rediscovery.
    if (failure === "changed" && selection.retryChange) {
      start(state.facts, state.teamId, false);
      return;
    }
    release();
    publish({
      scope: undefined, snapshot: undefined, index: undefined, draft: "", loading: false, failure,
      watchLost: false, recent: activity.forTarget(selection.target),
    });
  }

  async function discover(selection: Selection, { workspace }: VisibleView, teamId?: string) {
    const { id, instance } = workspace;
    selection.discovery = new AbortController();
    const result = await git.discover({ id, instance }, teamId, selection.discovery.signal).catch(unavailable);
    selection.discovery = undefined;
    if (active !== selection) {
      if (result.ok) git.close(result.value.scope);
      return;
    }
    if (!result.ok) return fail(selection, result.error);
    const scope = result.value;
    activity.restore(selection.target, scope.recovery);
    publish({ scope, recent: activity.forTarget(selection.target, scope.recovery), draft: drafts.get(draftKey(selection.target, scope.head)) ?? "" });
    void read(selection, scope);
  }

  async function read(selection: Selection, scope: GitScope) {
    if (active !== selection) return;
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
    if (active !== selection) return;
    if (!result.ok) return fail(selection, result.error);
    const snapshot = result.value;
    selection.reading = false;
    const again = selection.queued;
    selection.queued = false;
    publish({
      snapshot, loading: again,
      draft: drafts.get(draftKey(selection.target, snapshot.head)) ?? "",
    });
    if (again) void read(selection, scope);
    else if (active === selection && !selection.waiting && !state.watchLost) void wait(selection, scope);
  }

  async function wait(selection: Selection, scope: GitScope) {
    selection.waiting = true;
    const result = await git.waitForChange(scope.scope).catch(unavailable);
    if (active !== selection) return;
    selection.waiting = false;
    if (!result.ok) return fail(selection, result.error);
    if (result.value === "lost") publish({ watchLost: true });
    else void read(selection, scope);
  }

  function cancelIndex() {
    if (!active?.write || state.index?.kind !== "preparing") return;
    active.write.abort();
    publish({ index: { ...state.index, kind: "cancelling" } });
  }

  async function changeIndex(snapshot: GitSnapshot, action: GitIndexAction, change: GitIndexSelection, click: MouseEvent) {
    const selection = active;
    const { scope, facts } = state;
    if (!selection || selection.write || state.loading || facts.place === "hidden" || !facts.interactive ||
        scope?.extent !== "checkout" || !snapshot.repository || snapshot !== state.snapshot) return;
    const count = change.kind === "files" ? change.indices.length
      : change.ranges.reduce((total, range) => total + range.end - range.start, 0);
    if (!count) return;
    const controller = new AbortController();
    selection.write = controller;
    let receiptId: string | undefined;
    let result: GitResult<GitIndexResult>;
    try {
      // The host consumes the click during dispatch, before a render can
      // disable the button. Only preparation is cancellable.
      const pending = git.changeIndex(scope.scope, snapshot.version, action, change, click, controller.signal, id => {
        if (selection !== active || controller.signal.aborted) return;
        receiptId = id;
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
    activity.add(selection.target, action, count, outcome, change.kind, receiptId);
    // A failed watch can release the scope while its directory is still visible.
    if (state.facts.place === "hidden" || targetOf(state.facts, state.teamId) !== selection.target) return;
    const recent = activity.forTarget(selection.target, state.scope?.recovery);
    if (active !== selection) {
      // Reopening the same directory gets its receipt, never the old
      // operation's progress or scope. A newer write owns its own refresh.
      publish({ recent });
      if (receiptId && active?.target === selection.target && state.scope) void read(active, state.scope);
      return;
    }
    selection.write = undefined;
    publish({ index: undefined, recent, loading: true });
    void read(selection, scope);
    return outcome;
  }

  start(initial);
  return {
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
        if (state.facts.place !== "hidden") start(facts, state.teamId);
        return;
      }
      const teamId = instance === facts.workspace.instance ? state.teamId : undefined;
      instance = facts.workspace.instance;
      if (state.facts.place === "hidden" || state.teamId !== teamId
        || targetOf(state.facts, teamId) !== targetOf(facts, teamId)) {
        start(facts, teamId);
      } else {
        if (!facts.interactive) cancelIndex();
        publish({ facts });
      }
    },
    select(teamId?: string) {
      if (disposed || state.facts.place === "hidden") return;
      if (teamId !== state.teamId || (!active && state.failure && targetOf(state.facts, teamId))) {
        start(state.facts, teamId);
      }
    },
    invalidate(scope: string, cause: "changed" | "revoked") {
      if (active && state.scope?.scope === scope) fail(active, cause);
    },
    refresh() {
      if (disposed || state.facts.place === "hidden" || active?.write) return;
      if (!active || state.watchLost || state.scope?.recovery?.kind === "unavailable") start(state.facts, state.teamId);
      else if (state.scope) {
        active.retryChange = true;
        void read(active, state.scope);
      }
    },
    toggleSidebar() {
      if (!disposed) publish({ sidebarCollapsed: !state.sidebarCollapsed });
    },
    fold(folded: ReadonlySet<Group>) {
      if (!disposed) publish({ folded });
    },
    setDraft(text: string) {
      if (!active || !state.scope || text === state.draft) return;
      const key = draftKey(active.target, state.snapshot?.head ?? state.scope.head);
      if (text) drafts.set(key, text);
      else drafts.delete(key);
      publish({ draft: text });
    },
    dispose() {
      if (disposed) return;
      disposed = true;
      release();
      drafts.clear();
      activity.clear();
      listeners.clear();
      state = { facts: { place: "hidden" }, draft: "", loading: false, watchLost: false };
    },
  };
}
