import type { GitFailure, GitGraphRow, GitOperations } from "@keepdeck/plugin-api";
import { createRows, emptyRows, type Rows } from "./rows";
import { targetOf, type Session } from "./session";

export interface HistoryState {
  rows: Rows<GitGraphRow>;
  preview?: boolean;
  loading: boolean;
  more: boolean;
  failure?: GitFailure;
  selected: GitGraphRow | null;
}

export type History = ReturnType<typeof createHistory>;

interface Walk {
  target: string;
  scope: string;
  version: string;
  rows: ReturnType<typeof createRows<GitGraphRow>>;
  next?: string;
  pages: number;
  restartAfter: number;
}

const empty: HistoryState = { rows: emptyRows(), loading: false, more: false, selected: null };

export function createHistory(git: GitOperations, session: Session) {
  const listeners = new Set<() => void>();
  const selections = new Map<string, string>();
  let state = empty;
  let explicitSelection = false;
  let active: Walk | undefined;
  // A published Rows view closes over the whole growing table. Keep only
  // the first response's rows, independent of the scope and continuation.
  let first: { target: string; version: string; rows: GitGraphRow[] } | undefined;
  let refreshing: Pick<Walk, "target" | "pages"> | undefined;
  let disposed = false;

  function publish(value: HistoryState) {
    state = value;
    for (const listener of listeners) listener();
  }

  function refresh(walk: Walk) {
    refreshing = { target: walk.target, pages: walk.pages };
    session.refresh();
  }

  function restored(rows: readonly GitGraphRow[], selected = state.selected) {
    const oid = active && selections.get(active.target);
    return selected ?? (oid ? rows.find(row => row.oid === oid) ?? null : null);
  }

  // An explicit choice (including a search hit) belongs to this graph,
  // even when its rows are unavailable or the walk has to restart.
  function withoutRows() {
    return { ...empty, selected: explicitSelection ? state.selected : null };
  }

  async function read(walk: Walk, preview?: GitGraphRow[]) {
    const { scope, version, next } = walk;
    walk.next = undefined;
    if (preview) {
      publish({
        rows: createRows<GitGraphRow>().append(preview), selected: restored(preview, null),
        preview: true, loading: true, more: false,
      });
    } else {
      publish({ ...(next === undefined ? withoutRows() : state), loading: true, more: false });
    }
    if (active !== walk) return;
    const request = next === undefined ? git.graph(scope, version) : git.graph(scope, version, next);
    const result = await request.catch(() => ({ ok: false, error: "unavailable" } as const));
    if (active !== walk) return;
    if (!result.ok) {
      first = undefined;
      if (result.error === "changed" || result.error === "revoked") return session.invalidate(scope, result.error);
      if (result.error === "stale" && walk.pages > walk.restartAfter) {
        if (preview) publish({ ...withoutRows(), loading: true });
        if (active === walk) refresh(walk);
        return;
      }
      publish({ ...(preview ? withoutRows() : state), loading: false, failure: result.error });
      return;
    }
    const page = result.value;
    if (!walk.pages) first = page.rows.length ? { target: walk.target, version, rows: page.rows } : undefined;
    walk.next = page.next ?? undefined;
    walk.pages++;
    // Rebind a preview selection by oid, but keep independent search hits.
    const selected = state.selected && preview?.includes(state.selected)
      ? restored(page.rows, null) ?? (explicitSelection ? state.selected : null)
      : restored(page.rows);
    publish({ rows: walk.rows.append(page.rows), selected, loading: false, more: page.next !== null });
  }

  function sync() {
    const { facts, teamId, snapshot, scope, loading, failure } = session.getSnapshot();
    const target = facts.place === "hidden" ? undefined : targetOf(facts, teamId);
    if (target !== refreshing?.target || failure) refreshing = undefined;
    if (!target || scope?.extent !== "checkout" || snapshot?.scope !== scope.scope || !snapshot.repository) {
      const reopening = !active && loading && !failure && target === first?.target && !snapshot && scope?.extent !== "folder";
      if (facts.place !== "hidden" && !reopening) first = undefined;
      active = undefined;
      explicitSelection = false;
      if (state !== empty) publish(empty);
      return;
    }
    const version = snapshot.repository.graphVersion;
    if (refreshing && loading) return;
    const sameGraph = active?.scope === scope.scope && active.version === version && active.target === target;
    if (!refreshing && sameGraph) return;
    if (!sameGraph) explicitSelection = false;
    if (active || first?.target !== target || first.version !== version) first = undefined;
    // Scrolling can immediately request the same pages after a restart.
    // Only recover automatically again once we get past the failed page.
    active = { target, scope: scope.scope, version, rows: createRows(), pages: 0, restartAfter: refreshing?.pages ?? -1 };
    refreshing = undefined;
    void read(active, first?.rows);
  }

  function select(row: GitGraphRow | null) {
    if (!active) return;
    explicitSelection = !!row;
    if (row) selections.set(active.target, row.oid);
    else selections.delete(active.target);
    if (state.selected !== row) publish({ ...state, selected: row });
  }

  const unsubscribe = session.subscribe(sync);
  sync();
  return {
    getSnapshot: () => state,
    subscribe(listener: () => void) {
      if (!disposed) listeners.add(listener);
      return () => { listeners.delete(listener); };
    },
    more() {
      if (active?.next !== undefined) void read(active);
    },
    retry() {
      if (!active || !state.failure || refreshing) return;
      if (state.failure === "stale") {
        refresh(active);
      } else {
        active = { ...active, rows: createRows(), pages: 0, restartAfter: -1 };
        void read(active);
      }
    },
    select,
    restoreFromMatches(rows: readonly GitGraphRow[]) {
      const selected = restored(rows);
      if (selected !== state.selected) publish({ ...state, selected });
    },
    dispose() {
      disposed = true;
      unsubscribe();
      active = undefined;
      first = undefined;
      state = empty;
      selections.clear();
      listeners.clear();
    },
  };
}
