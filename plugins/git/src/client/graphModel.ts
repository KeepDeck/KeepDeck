import type { GitFailure, GitGraphRow, GitOperations, GitSearch } from "@keepdeck/plugin-api";
import { referenceIndex } from "./navigationModel";
import { gitName } from "./names";
import { createRows, emptyRows, type Rows } from "./rows";
import { createHistory, type FirstPages } from "./history";
import { createLanes, type LaneRow } from "./lanes";
import type { Session } from "./session";

export type SearchMode = Exclude<GitSearch["kind"], "clear" | "tip">;
interface Results {
  mode: SearchMode | "tip";
  text: string;
  rows: Rows<GitGraphRow>;
  loading: boolean;
  next?: string;
  failure?: GitFailure;
}

export type GraphModel = ReturnType<typeof createGraphModel>;

// The view owns both walks. A move between documents unmounts the list,
// but must not consume another continuation or reset its reading position.
export function createGraphModel(git: GitOperations, session: Session, pages: FirstPages) {
  const listeners = new Set<() => void>();
  let results: Results | null = null;
  let matches = createRows<GitGraphRow>();
  let scope: string | undefined;
  let version: string | undefined;
  let graphPlace: number | undefined;
  let matchPlace: number | undefined;
  let lanes = createLanes();
  let lines = new WeakMap<GitGraphRow, LaneRow>();
  let refs = referenceIndex();
  const positions = new Map<string, number>();
  let upstream: string | undefined;
  let jump = 0;
  let processed = 0;
  let previewing = false;
  let width = 0;

  // Index tips before history can publish a cached first page synchronously.
  const offSession = session.subscribe(sync);
  sync();
  const history = createHistory(git, session, pages);
  const offHistory = history.subscribe(() => {
    const { rows, preview } = history.getSnapshot();
    if (processed > rows.length || (previewing && !preview)) {
      lanes = createLanes();
      positions.clear();
      lines = new WeakMap();
      processed = width = 0;
      if (!rows.length) graphPlace = undefined;
    }
    previewing = !!preview;
    for (; processed < rows.length; processed++) {
      const row = rows.at(processed);
      if (!row) break;
      const line = lanes.append(row);
      width = Math.max(width, line.width);
      lines.set(row, line);
      if (refs.labels.has(row.oid)) positions.set(row.oid, processed);
    }
  });

  function publish(value: Results | null) {
    results = value;
    for (const listener of listeners) listener();
  }

  async function search(mode: Results["mode"], text: string, previous?: Results) {
    if (!scope || !version) return;
    if (!previous) {
      matchPlace = undefined;
      matches = createRows<GitGraphRow>();
    }
    const pending = { mode, text, rows: previous?.rows ?? emptyRows<GitGraphRow>(), loading: true };
    const query: GitSearch = mode === "tip" ? { kind: mode, oid: text }
      : mode === "path" ? { kind: mode, path: text } : { kind: mode, text };
    const request = git.search(scope, version, query, previous?.next);
    publish(pending);
    const result = await request.catch(() => ({ ok: false, error: "unavailable" } as const));
    if (results !== pending) return;
    if (!result.ok) {
      publish({ ...pending, loading: false, failure: result.error });
      if (result.error === "revoked" || result.error === "changed") session.invalidate(scope, result.error);
      else if (result.error === "stale") session.refresh();
      return;
    }
    const { rows, next } = result.value;
    if (mode === "tip") history.select(rows[0] ?? null);
    else history.restoreFromMatches(rows);
    publish({ mode, text, rows: matches.append(rows), loading: false, next: next ?? undefined });
  }

  function sync() {
    const snapshot = session.getSnapshot().snapshot;
    const current = snapshot?.repository?.graphVersion;
    const sameGraph = scope === snapshot?.scope && version === current;
    // The upstream setting can change without moving any of the tips.
    const tracking = snapshot?.repository?.upstream;
    const remote = tracking ? gitName(tracking) : undefined;
    if (!sameGraph || upstream !== remote) {
      refs = referenceIndex(snapshot);
      upstream = remote;
    }
    if (sameGraph) return;
    const repeat = scope === snapshot?.scope && current && results;
    scope = snapshot?.scope;
    version = current;
    graphPlace = undefined;
    matchPlace = undefined;
    positions.clear();
    if (repeat && repeat.mode !== "tip") void search(repeat.mode, repeat.text);
    else if (results) {
      matches = createRows<GitGraphRow>();
      publish(null);
    }
  }

  function clear() {
    if (!results) return;
    if (scope && version && (results.loading || results.next)) {
      const closing = scope;
      void git.search(closing, version, { kind: "clear" }).then(result => {
        if (!result.ok && (result.error === "changed" || result.error === "revoked")) {
          session.invalidate(closing, result.error);
        }
      }, () => {});
    }
    matchPlace = undefined;
    matches = createRows<GitGraphRow>();
    publish(null);
  }

  return {
    history,
    line: (row: GitGraphRow) => lines.get(row),
    width: () => width,
    labels: (oid: string) => refs.labels.get(oid),
    referenceGroups: () => refs.groups,
    place: (matches: boolean) => matches ? matchPlace : graphPlace,
    remember(matches: boolean, place: number) {
      if (matches) matchPlace = place;
      else {
        graphPlace = place;
        history.scrolled();
      }
    },
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => { listeners.delete(listener); };
    },
    getSnapshot: () => results,
    find(mode: Results["mode"], text: string) {
      if (text) void search(mode, text);
    },
    more() {
      if (results?.next) void search(results.mode, results.text, results);
    },
    clear,
    jump: () => jump,
    openTip(oid: string) {
      if (!refs.labels.has(oid)) return;
      jump++;
      const index = positions.get(oid);
      const row = index === undefined ? undefined : history.getSnapshot().rows.at(index);
      if (row?.oid === oid) {
        clear();
        history.select(row, index);
      } else {
        history.select(null);
        void search("tip", oid);
      }
    },
    workingTree() {
      if (results?.mode === "tip") clear();
      history.select(null);
    },
    dispose() {
      offSession();
      offHistory();
      history.dispose();
      listeners.clear();
      results = null;
      scope = version = undefined;
    },
  };
}
