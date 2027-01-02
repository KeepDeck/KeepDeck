import type { GitFailure, GitGraphRow, GitOperations } from "@keepdeck/plugin-api";
import { commitHeight, createGraphWalk, noCommits, type GraphPosition, type GraphRows } from "./graphWalk";
import { targetOf, type Session } from "./session";

export interface HistoryState {
  rows: GraphRows;
  rowsVersion?: string;
  /** Insertion at the top of the same checkout. */
  prepend?: { from: string; count: number };
  replacing?: boolean;
  /** Paint only. No commit from a previous graph may be used for reads. */
  selectedOid?: string;
  preview?: readonly GitGraphRow[];
  loading: boolean;
  more: boolean;
  failure?: GitFailure | "limit";
  selected: GitGraphRow | null;
  revealIndex?: number;
}

export type History = ReturnType<typeof createHistory>;

// A symbol identifies a panel without keeping it alive. Store the response
// rows alone: a Rows view closes over the whole growing walk.
export type FirstPages = Map<symbol, { target: string; version: string; rows: GitGraphRow[] }>;

function remember(pages: FirstPages, key: symbol, { target, version }: Walk, rows: GitGraphRow[]) {
  pages.delete(key);
  if (!rows.length || rows.length > 128) return;
  let units = target.length + version.length;
  for (const row of rows) {
    units += row.oid.length + row.author.length + row.subject.length;
    for (const parent of row.parents) units += parent.length;
    if (units > 65_536) return;
  }
  if (pages.size >= 4) {
    const oldest = pages.keys().next();
    if (!oldest.done) pages.delete(oldest.value);
  }
  pages.set(key, { target, version, rows });
}

interface Anchor {
  top: number;
  oid?: string;
}

interface Walk {
  target: string;
  scope: string;
  version: string;
  cursor: ReturnType<typeof createGraphWalk>;
  pending?: symbol;
  pages: number;
  restartAfter: number;
  replaying?: boolean;
  anchor?: Anchor;
  prependCandidate?: { from: string; oid: string };
}

// A changed graph has no reusable cursors or known extent. Look at most
// one resident window ahead, even when the previous walk was much deeper.
const replacementPages = 16;
const prependPages = 8;

const empty: HistoryState = { rows: noCommits, loading: false, more: false, selected: null };

export function createHistory(git: GitOperations, session: Session, pages: FirstPages,
  isNewTip?: (oid: string) => boolean, retainMatch?: () => boolean) {
  const key = Symbol();
  const listeners = new Set<() => void>();
  const selections = new Map<string, string>();
  const checkouts = new Map<string, string | undefined>();
  let state = empty;
  let explicitSelection = false;
  let pendingMatch: string | undefined;
  let active: Walk | undefined;
  // Rediscovery may change the scope. Carry only the displayed checkout
  // identity and reading anchor across the gap between live walks.
  let interrupted: { target: string; checkoutId: string; anchor: Anchor } | undefined;
  let position: (GraphPosition & Pick<Walk, "target" | "version">) | undefined;
  let refreshing: (Pick<Walk, "target" | "pages"> & { starting: boolean }) | undefined;
  let disposed = false;

  function publish(value: HistoryState) {
    state = value;
    for (const listener of listeners) listener();
  }

  function refresh(walk: Walk) {
    // refresh publishes settings before it starts reading the snapshot.
    // None of those synchronous notifications has the new graph version.
    const request = { target: walk.target, pages: walk.pages, starting: true };
    refreshing = request;
    session.refresh();
    request.starting = false;
    if (refreshing === request && !session.getSnapshot().loading) {
      // A write can defer refresh. Leave Retry available in the meantime.
      refreshing = undefined;
      if (active === walk) publish({ ...state, loading: false, failure: "stale" });
    }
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

  function readingAnchor() {
    const top = position?.top ?? 0;
    return active?.anchor ?? { top, oid: top ? state.rows.at(Math.floor(top / commitHeight))?.oid : undefined };
  }

  function holdRows(keepSelected = false) {
    if (!state.replacing || (!active && state.selected)) publish({
      ...empty, rows: state.rows, rowsVersion: state.rowsVersion,
      loading: true, replacing: true,
      selected: keepSelected ? state.selected : null, selectedOid: keepSelected ? undefined : state.selected?.oid,
    });
  }

  function read(walk: Walk, preview?: GitGraphRow[], background = false): void {
    const { scope, version } = walk;
    const next = walk.cursor.next();
    if (walk.anchor) {
      holdRows();
    } else if (preview) {
      const rows = createGraphWalk(true).append({ scope, version, rows: preview, next: null });
      if (!rows || typeof rows === "string" || "index" in rows) return read(walk);
      publish({
        rows, rowsVersion: version, selected: restored(preview, null),
        preview, loading: true, more: false,
      });
    } else if (!background && (!walk.pages || !state.loading)) {
      publish({ ...(!walk.pages ? withoutRows() : state), loading: true, more: false });
    }
    if (active !== walk) return;
    walk.pending = Symbol();
    const request = git.graphWindow ? git.graph(scope, version, next, walk.cursor.record())
      : next === undefined ? git.graph(scope, version) : git.graph(scope, version, next);
    void receive(walk.pending, request, background);
  }

  function readWindow(walk: Walk, index: number) {
    if (!git.graphWindow) return;
    const token = walk.pending = Symbol();
    const reply = git.graphWindow(walk.scope, walk.version, "history", index);
    if (!state.loading) publish({ ...state, loading: true });
    void receiveWindow(token, index, reply);
  }

  async function receiveWindow(token: symbol, index: number, reply: ReturnType<NonNullable<GitOperations["graphWindow"]>>) {
    const result = await reply.catch(() => ({ ok: false, error: "unavailable" } as const));
    if (active?.pending !== token) return;
    const walk = active;
    walk.pending = undefined;
    if (!result.ok) {
      if (result.error === "changed" || result.error === "revoked") return session.invalidate(walk.scope, result.error);
      if (result.error !== "unavailable") {
        publish({ ...state, loading: false, more: false, failure: result.error });
        return;
      }
    }
    const page = result.ok ? result.value : null;
    if (page && (page.scope !== walk.scope || page.version !== walk.version ||
        index < page.start || index >= page.start + page.rows.length)) {
      publish({ ...state, loading: false, more: false, failure: "stale" });
      return;
    }
    const rows = page ? walk.cursor.restore(page) : walk.cursor.missingWindow();
    if (!rows) return read(walk);
    if (typeof rows === "string") {
      publish({ ...state, loading: false, more: false, failure: rows });
    } else if ("index" in rows) {
      readWindow(walk, rows.index);
    } else {
      const selected = selections.get(walk.target);
      const at = selected ? rows.locate(selected) : undefined;
      const match = state.selected ?? (at === undefined ? null : rows.at(at) ?? null);
      publish({ ...state, rows, selected: match, loading: false, more: walk.cursor.more() });
    }
  }

  // A pending request must not pin the preview or an abandoned walk.
  async function receive(token: symbol, request: ReturnType<GitOperations["graph"]>, background: boolean) {
    const result = await request.catch(() => ({ ok: false, error: "unavailable" } as const));
    if (active?.pending !== token) return;
    const walk = active;
    walk.pending = undefined;
    const { scope } = walk;
    const preview = state.preview;
    if (!result.ok) {
      walk.prependCandidate = undefined;
      pages.delete(key);
      if (result.error === "changed" || result.error === "revoked") return session.invalidate(scope, result.error);
      if (result.error === "stale" && !background && !walk.anchor && !walk.replaying && walk.pages > walk.restartAfter) {
        if (preview) publish({ ...withoutRows(), loading: true });
        if (active === walk) refresh(walk);
        return;
      }
      publish({ ...(preview || walk.anchor ? withoutRows() : state), loading: false, more: false, failure: result.error });
      return;
    }
    const page = result.value;
    if (page.scope !== walk.scope || page.version !== walk.version) {
      walk.prependCandidate = undefined;
      pages.delete(key);
      publish({ ...(background ? state : withoutRows()), loading: false, more: false, failure: "stale" });
      return;
    }
    const rows = walk.cursor.append(page);
    if (typeof rows === "string") {
      walk.prependCandidate = undefined;
      publish({ ...(walk.anchor ? withoutRows() : state), loading: false, more: false, failure: rows });
      return;
    }
    if (!walk.pages) remember(pages, key, walk, page.rows);
    walk.pages++;
    if (!rows) return read(walk);
    if ("index" in rows) return readWindow(walk, rows.index);
    let prepend: HistoryState["prepend"];
    if (walk.prependCandidate) {
      const { from, oid } = walk.prependCandidate;
      const index = page.rows.findIndex(row => row.oid === oid);
      if (index >= 0) {
        prepend = { from, count: rows.end - page.rows.length + index };
        walk.prependCandidate = undefined;
      }
    }
    if (walk.anchor) {
      const { top, oid } = walk.anchor;
      const before = !top && state.rows.at(0);
      const after = rows.at(0);
      if (before && after && before.oid !== after.oid && state.rowsVersion) {
        const index = rows.locate(before.oid);
        if (index) {
          prepend = { from: state.rowsVersion, count: index };
        } else if (page.next && isNewTip?.(after.oid) && state.rows.locate(after.oid) === undefined) {
          // A disjoint first page can also be a reset. Paint it immediately,
          // then look for the old top in the same live walk.
          walk.prependCandidate = { from: state.rowsVersion, oid: before.oid };
        }
      }
      const index = Math.floor(top / commitHeight);
      const found = oid ? rows.locate(oid) : undefined;
      if (top > 0 && page.rows.length && walk.pages < replacementPages &&
          rows.end < (found ?? index) + 128 && walk.cursor.advance()) {
        return read(walk);
      }
      const at = Math.max(rows.first, Math.min(found ?? index, rows.end - 1));
      position = top && rows.length ? {
        target: walk.target, version: walk.version, length: rows.length, top: at * commitHeight + top % commitHeight,
      } : undefined;
      walk.anchor = undefined;
    }
    // A resumed window may contain the selected commit on an earlier page.
    const oid = (walk.replaying || state.replacing) && selections.get(walk.target);
    const index = oid ? rows.locate(oid) : undefined;
    if (walk.replaying && oid && index === undefined && position?.top === 0 &&
        rows.end < position.length && page.rows.length && walk.pages < replacementPages && walk.cursor.advance()) {
      return read(walk);
    }
    walk.replaying = false;
    // Rebind a preview selection by oid, but keep independent search hits.
    const selected = state.selected && preview?.includes(state.selected)
      ? restored(page.rows, null) ?? (explicitSelection ? state.selected : null)
      : restored(page.rows) ?? (index === undefined ? null : rows.at(index) ?? null);
    publish({ rows, rowsVersion: walk.version, prepend, selected, loading: false, more: walk.cursor.more() });
    if (active !== walk || walk.pending || !walk.prependCandidate) return;
    if (walk.pages < prependPages && walk.cursor.advanceAtTop()) read(walk, undefined, true);
    else walk.prependCandidate = undefined;
  }

  function resumeCursor() {
    // At zero we need no synthetic scroll extent. A shorter replay may
    // finish normally even when the previous selection is missing.
    return createGraphWalk(true, position?.top ? position : undefined, !!git.graphWindow);
  }

  function sync() {
    const { facts, teamId, worktree, snapshot, scope, loading, failure, switching, rechecking } = session.getSnapshot();
    const target = facts.place === "hidden" ? undefined : targetOf(facts, teamId, worktree);
    if (target && scope?.extent === "checkout" && checkouts.get(target) !== scope.checkoutId) {
      if (pages.get(key)?.target === target) pages.delete(key);
      if (position?.target === target) position = undefined;
      selections.delete(target);
      checkouts.set(target, scope.checkoutId);
    }
    const first = pages.get(key);
    if (target !== refreshing?.target || failure) refreshing = undefined;
    if (!target || scope?.extent !== "checkout" || snapshot?.scope !== scope.scope || !snapshot.repository) {
      const reopening = !active && loading && !failure && target === first?.target && !snapshot && scope?.extent !== "folder";
      if (facts.place !== "hidden") {
        if (!reopening) pages.delete(key);
        if (!loading || failure || target !== position?.target || scope?.extent === "folder") position = undefined;
      } else if (position?.top) {
        // Mounting a short preview would clamp the saved scroll offset.
        pages.delete(key);
      } else if (active && !(active.replaying && !state.selected && selections.has(active.target))) {
        // At the top, replay only as far as a selection in the resident
        // window. A second hide during replay keeps the original extent.
        const index = state.selected && !state.rows.first ? state.rows.locate(state.selected.oid) : undefined;
        position = index !== undefined && index >= (first?.rows.length ?? 0)
          ? { target: active.target, version: active.version, top: 0, length: index + 1 }
          : undefined;
      }
      if (!switching || !rechecking) interrupted = undefined;
      else if (active && state.rows.length) {
        interrupted = { target: active.target, checkoutId: rechecking, anchor: readingAnchor() };
      }
      active = undefined;
      explicitSelection = false;
      pendingMatch = undefined;
      // The visible handoff can still paint its rows. No cursor, selection
      // or pending read remains live, even if discovery reuses a scope key.
      if (interrupted) holdRows();
      else if (switching && state.rows.length) {
        if (state.selected || state.loading || state.more || state.failure || state.preview) publish({ ...empty, rows: state.rows });
      } else if (state !== empty) publish(empty);
      return;
    }
    const version = snapshot.repository.graphVersion;
    if (refreshing && (refreshing.starting || loading)) return;
    const sameGraph = active?.scope === scope.scope && active.version === version && active.target === target;
    if (!refreshing && sameGraph) return;
    const keepMatch = active?.scope === scope.scope && active.target === target && explicitSelection && retainMatch?.();
    if (!sameGraph) explicitSelection = !!keepMatch;
    let anchor: Anchor | undefined;
    if (interrupted?.target === target && interrupted.checkoutId === scope.checkoutId) {
      anchor = interrupted.anchor;
    } else if (active?.scope === scope.scope && active.target === target && active.version !== version && state.rows.length) {
      anchor = readingAnchor();
    }
    interrupted = undefined;
    if (position && (position.target !== target || position.version !== version)) position = undefined;
    const preview = !position && !active && first?.target === target && first.version === version ? first.rows : undefined;
    if (!preview) pages.delete(key);
    // Scrolling can immediately request the same pages after a restart.
    // Only recover automatically again once we get past the failed page.
    active = {
      target, scope: scope.scope, version, cursor: resumeCursor(), anchor,
      pages: 0, restartAfter: refreshing?.pages ?? -1, replaying: !!position,
    };
    refreshing = undefined;
    if (anchor && keepMatch) holdRows(true);
    read(active, preview);
  }

  function select(row: GitGraphRow | null, revealIndex?: number) {
    if (!active) return;
    if (row && state.replacing && state.rows.line(row)) return;
    const wasAwaitingMatch = pendingMatch !== undefined;
    pendingMatch = undefined;
    explicitSelection = !!row;
    if (row) selections.set(active.target, row.oid);
    else selections.delete(active.target);
    if (wasAwaitingMatch || state.selected !== row || state.revealIndex !== revealIndex || state.selectedOid) {
      publish({ ...state, selected: row, selectedOid: undefined, revealIndex });
    }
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
      if (active && !active.pending && state.more && active.cursor.advance()) read(active);
    },
    retry() {
      if (!active || !state.failure || refreshing) return;
      if (state.failure === "stale") {
        refresh(active);
      } else {
        active = { ...active, cursor: resumeCursor(), pages: 0, restartAfter: -1, replaying: !!position };
        read(active);
      }
    },
    select,
    place: () => active?.anchor?.top ?? interrupted?.anchor.top ?? (active && position?.top),
    scrolled(top: number, height = 0) {
      const index = Math.floor(top / commitHeight);
      if (!active || state.replacing || !(index >= 0 && index < state.rows.length)) return;
      position = { target: active.target, version: active.version, top, length: state.rows.length };
      if (top) active.prependCandidate = undefined;
      if (state.revealIndex !== undefined) publish({ ...state, revealIndex: undefined });
      if (state.failure || state.preview || refreshing) return;
      const move = active.cursor.seek(index, state.loading || !!active.pending, Math.ceil((top + height) / commitHeight));
      if (move === true) read(active);
      else if (move && "index" in move) readWindow(active, move.index);
      else if (move) publish({ ...state, rows: move, more: active.cursor.more() });
    },
    requireMatch() {
      if (!active) return;
      // The unfiltered walk cannot confirm membership in a refreshed range.
      pendingMatch ??= selections.get(active.target);
      selections.delete(active.target);
    },
    isAwaitingMatch(oid: string) {
      return pendingMatch === oid;
    },
    restoreFromMatches(rows: readonly GitGraphRow[], complete: boolean) {
      if (pendingMatch) {
        const match = rows.find(row => row.oid === pendingMatch);
        if (match || complete) select(match ?? null);
        return;
      }
      const selected = restored(rows);
      if (selected !== state.selected) publish({ ...state, selected });
    },
    dispose() {
      disposed = true;
      unsubscribe();
      active = undefined;
      interrupted = undefined;
      position = undefined;
      pages.delete(key);
      state = empty;
      selections.clear();
      checkouts.clear();
      listeners.clear();
    },
  };
}
