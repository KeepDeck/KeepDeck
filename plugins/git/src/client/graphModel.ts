import type { GitFailure, GitGraphRow, GitOperations, GitSearch } from "@keepdeck/plugin-api";
import { createRows, emptyRows, type Rows } from "./rows";
import { createHistory } from "./history";
import { createLanes, type LaneRow } from "./lanes";
import type { Session } from "./session";

export type SearchMode = Exclude<GitSearch["kind"], "clear">;
interface Results {
  mode: SearchMode;
  text: string;
  rows: Rows<GitGraphRow>;
  loading: boolean;
  next?: string;
  failure?: GitFailure;
}

export type GraphModel = ReturnType<typeof createGraphModel>;

// The view owns both walks. A move between documents unmounts the list,
// but must not consume another continuation or reset its reading position.
export function createGraphModel(git: GitOperations, session: Session) {
  const history = createHistory(git, session);
  const listeners = new Set<() => void>();
  let results: Results | null = null;
  let matches = createRows<GitGraphRow>();
  let scope: string | undefined;
  let version: string | undefined;
  let graphPlace: number | undefined;
  let matchPlace: number | undefined;
  let lanes = createLanes();
  let lines = new WeakMap<GitGraphRow, LaneRow>();
  let processed = 0;
  let width = 0;

  const offHistory = history.subscribe(() => {
    const { rows } = history.getSnapshot();
    if (processed > rows.length) {
      lanes = createLanes();
      lines = new WeakMap();
      processed = width = 0;
      graphPlace = undefined;
    }
    for (; processed < rows.length; processed++) {
      const row = rows.at(processed);
      if (!row) break;
      const line = lanes.append(row);
      width = Math.max(width, line.width);
      lines.set(row, line);
    }
  });

  function publish(value: Results | null) {
    results = value;
    for (const listener of listeners) listener();
  }

  async function search(mode: SearchMode, text: string, previous?: Results) {
    if (!scope || !version) return;
    if (!previous) {
      matchPlace = undefined;
      matches = createRows<GitGraphRow>();
    }
    const pending = { mode, text, rows: previous?.rows ?? emptyRows<GitGraphRow>(), loading: true };
    const query: GitSearch = mode === "path" ? { kind: mode, path: text } : { kind: mode, text };
    const request = git.search(scope, version, query, previous?.next);
    publish(pending);
    const result = await request.catch(() => ({ ok: false, error: "unavailable" } as const));
    if (results !== pending) return;
    if (!result.ok) {
      publish({ ...pending, loading: false, failure: result.error });
      if (result.error === "revoked" || result.error === "changed") session.invalidate(scope, result.error);
      return;
    }
    const { rows, next } = result.value;
    publish({ mode, text, rows: matches.append(rows), loading: false, next: next ?? undefined });
  }

  function sync() {
    const snapshot = session.getSnapshot().snapshot;
    const current = snapshot?.repository?.graphVersion;
    if (scope === snapshot?.scope && version === current) return;
    const repeat = scope === snapshot?.scope && current && results;
    scope = snapshot?.scope;
    version = current;
    graphPlace = undefined;
    matchPlace = undefined;
    if (repeat) void search(repeat.mode, repeat.text);
    else if (results) {
      matches = createRows<GitGraphRow>();
      publish(null);
    }
  }
  const offSession = session.subscribe(sync);
  sync();

  return {
    history,
    line: (row: GitGraphRow) => lines.get(row),
    width: () => width,
    place: (matches: boolean) => matches ? matchPlace : graphPlace,
    remember(matches: boolean, place: number) {
      if (matches) matchPlace = place;
      else graphPlace = place;
    },
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => { listeners.delete(listener); };
    },
    getSnapshot: () => results,
    find(mode: SearchMode, text: string) {
      if (text) void search(mode, text);
    },
    more() {
      if (results?.next) void search(results.mode, results.text, results);
    },
    clear() {
      if (!results) return;
      if (scope && version && (results.loading || results.next)) {
        void git.search(scope, version, { kind: "clear" }).catch(() => {});
      }
      matchPlace = undefined;
      matches = createRows<GitGraphRow>();
      publish(null);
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
