import type { GitFailure, GitGraphRow, GitOperations } from "@keepdeck/plugin-api";
import { createRows, emptyRows, type Rows } from "./rows";
import { targetOf, type Session } from "./session";

export interface HistoryState {
  rows: Rows<GitGraphRow>;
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
  let active: Walk | undefined;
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

  function restored(rows: readonly GitGraphRow[]) {
    const oid = active && selections.get(active.target);
    return state.selected ?? (oid ? rows.find(row => row.oid === oid) ?? null : null);
  }

  async function read(walk: Walk) {
    const { scope, version, next } = walk;
    walk.next = undefined;
    publish({ ...(next === undefined ? empty : state), loading: true, more: false });
    if (active !== walk) return;
    const request = next === undefined ? git.graph(scope, version) : git.graph(scope, version, next);
    const result = await request.catch(() => ({ ok: false, error: "unavailable" } as const));
    if (active !== walk) return;
    if (!result.ok) {
      if (result.error === "changed" || result.error === "revoked") return session.invalidate(scope, result.error);
      if (result.error === "stale" && walk.pages > walk.restartAfter) return refresh(walk);
      publish({ ...state, loading: false, failure: result.error });
      return;
    }
    const page = result.value;
    walk.next = page.next ?? undefined;
    walk.pages++;
    const selected = restored(page.rows);
    publish({ rows: walk.rows.append(page.rows), selected, loading: false, more: page.next !== null });
  }

  function sync() {
    const { facts, teamId, snapshot, scope, loading, failure } = session.getSnapshot();
    const target = facts.place === "hidden" ? undefined : targetOf(facts, teamId);
    if (target !== refreshing?.target || failure) refreshing = undefined;
    if (!target || scope?.extent !== "checkout" || snapshot?.scope !== scope.scope || !snapshot.repository) {
      active = undefined;
      if (state !== empty) publish(empty);
      return;
    }
    const version = snapshot.repository.graphVersion;
    if (refreshing && loading) return;
    if (!refreshing && active?.scope === scope.scope && active.version === version) return;
    // Scrolling can immediately request the same pages after a restart.
    // Only recover automatically again once we get past the failed page.
    active = { target, scope: scope.scope, version, rows: createRows(), pages: 0, restartAfter: refreshing?.pages ?? -1 };
    refreshing = undefined;
    void read(active);
  }

  function select(row: GitGraphRow | null) {
    if (!active) return;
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
      state = empty;
      selections.clear();
      listeners.clear();
    },
  };
}
