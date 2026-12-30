import type { GitFailure, GitGraphRow, GitOperations, GitSearch } from "@keepdeck/plugin-api";
import { referenceIndex } from "./navigationModel";
import { gitName } from "./names";
import { commitHeight, createGraphWalk, noCommits, type GraphPosition, type GraphRows } from "./graphWalk";
import { createHistory, type FirstPages } from "./history";
import type { Session } from "./session";

type SearchMode = Exclude<GitSearch["kind"], "clear" | "tip">;
const initialInput = { mode: "message" as SearchMode, text: "", invalid: false };

function invalidQuery(mode: SearchMode, text: string, width: number) {
  if (!text) return false;
  if (mode === "sha") return text.length > width || /[^\da-f]/i.test(text);
  if (text.includes("\0")) return true;
  const bytes = new TextEncoder().encode(text).length;
  if (mode === "path") return bytes > 16 * 1024 || text.split("/").some(part => !part || part === "." || part === "..");
  return bytes > 4096 || /[\r\n]/.test(text);
}

interface Results {
  mode: SearchMode | "tip";
  text: string;
  rows: GraphRows;
  loading: boolean;
  next?: string;
  failure?: GitFailure | "limit";
}

export type GraphModel = ReturnType<typeof createGraphModel>;

// The view owns both walks. A move between documents unmounts the list,
// but must not consume another continuation or reset its reading position.
export function createGraphModel(git: GitOperations, session: Session, pages: FirstPages) {
  const listeners = new Set<() => void>();
  let input = initialInput;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let results: Results | null = null;
  let matches = createGraphWalk(false);
  let request: symbol | undefined;
  let scope: string | undefined;
  let version: string | undefined;
  let matchPlace: GraphPosition | undefined;
  let refs = referenceIndex();
  let upstream: string | undefined;
  let jump = 0;

  const offSession = session.subscribe(sync);
  sync();
  const history = createHistory(git, session, pages);

  function publish(value: Results | null) {
    results = value;
    for (const listener of listeners) listener();
  }

  function search(mode: Results["mode"], text: string, position?: GraphPosition) {
    if (!scope || !version) return;
    matchPlace = position;
    matches = createGraphWalk(false, position);
    read({ mode, text, rows: noCommits, loading: true });
  }

  function read(previous: Results) {
    if (!scope || !version) return;
    const { mode, text } = previous;
    const query: GitSearch = mode === "tip" ? { kind: mode, oid: text }
      : mode === "path" ? { kind: mode, path: text } : { kind: mode, text };
    request = Symbol();
    void receive(request, git.search(scope, version, query, matches.next()));
    if (previous !== results || !previous.loading) publish({ ...previous, loading: true, next: undefined });
  }

  // Never capture the old Results (and its pages) in a cancelled request.
  async function receive(token: symbol, reply: ReturnType<GitOperations["search"]>) {
    const result = await reply.catch(() => ({ ok: false, error: "unavailable" } as const));
    if (request !== token || !results || !scope) return;
    request = undefined;
    if (!result.ok) {
      publish({ ...results, loading: false, failure: result.error });
      if (result.error === "revoked" || result.error === "changed") session.invalidate(scope, result.error);
      else if (result.error === "stale") session.refresh();
      return;
    }
    const rows = matches.append(result.value);
    if (!rows) return read(results);
    if (typeof rows === "string") {
      publish({ ...results, loading: false, failure: rows });
      return;
    }
    const { mode, text } = results;
    if (mode === "tip" && !results.rows.length) history.select(rows.at(0) ?? null);
    else history.restoreFromMatches(result.value.rows);
    publish({ mode, text, rows, loading: false, next: matches.more() ? matches.next() : undefined });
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
    if (scope !== snapshot?.scope || !current) {
      cancelTimer();
      input = initialInput;
    }
    const repeat = scope === snapshot?.scope && current && results;
    scope = snapshot?.scope;
    version = current;
    matchPlace = undefined;
    request = undefined;
    if (repeat && repeat.mode !== "tip") search(repeat.mode, repeat.text);
    else {
      matches = createGraphWalk(false);
      publish(null);
    }
  }

  function cancelTimer() {
    clearTimeout(timer);
    timer = undefined;
  }

  function retire() {
    if (results && scope && version && (request || matches.next())) {
      const closing = scope;
      const token = Symbol();
      request = token;
      void git.search(closing, version, { kind: "clear" }).then(result => {
        if (request === token && !result.ok && (result.error === "changed" || result.error === "revoked")) {
          session.invalidate(closing, result.error);
        }
      }, () => {});
    }
    if (results) {
      matchPlace = undefined;
      matches = createGraphWalk(false);
    }
    publish(null);
  }

  function clear() {
    cancelTimer();
    input = { ...initialInput, mode: input.mode };
    retire();
  }

  function find(mode: SearchMode, text: string, when: "now" | "typing" | "composing" = "now") {
    if (!scope || !version) return;
    cancelTimer();
    if (results?.mode === mode && results.text === text) return;
    const snapshot = session.getSnapshot().snapshot;
    const width = snapshot?.head.kind === "unborn" ? snapshot.repository?.refs[0]?.oid.length : snapshot?.head.oid.length;
    const invalid = when !== "composing" && invalidQuery(mode, text, width ?? 64);
    input = { mode, text, invalid };
    if (text && !invalid && when !== "composing") {
      if (when === "now") return search(mode, text);
      timer = setTimeout(() => {
        timer = undefined;
        search(mode, text);
      }, 220);
    }
    // Drop the previous walk immediately. Its answer must not win during the pause.
    retire();
  }

  return {
    history,
    subscribeWidths: session.subscribe,
    getWidths: () => session.getSnapshot().graphWidths,
    saveWidths: session.setGraphWidths,
    line: (row: GitGraphRow) => history.getSnapshot().rows.line(row),
    width: () => history.getSnapshot().rows.width,
    labels: (oid: string) => refs.labels.get(oid),
    tips: (oid: string) => refs.tips.get(oid),
    referenceGroups: () => refs.groups,
    place: (matches: boolean) => matches ? matchPlace?.top : history.place(),
    remember(matching: boolean, place: number) {
      if (!matching) return history.scrolled(place);
      const index = Math.floor(place / commitHeight);
      if (!results || !(index >= 0 && index < results.rows.length)) return;
      matchPlace = { top: place, length: results.rows.length };
      if (!results.failure && matches.seek(index, results.loading)) read(results);
    },
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => { listeners.delete(listener); };
    },
    getSnapshot: () => results,
    getInput: () => input,
    find,
    retry() {
      if (results?.failure) search(results.mode, results.text, matchPlace);
    },
    more() {
      if (results?.next && matches.advance()) read(results);
    },
    clear,
    jump: () => jump,
    openTip(oid: string) {
      if (!refs.labels.has(oid)) return;
      cancelTimer();
      input = initialInput;
      jump++;
      const index = history.getSnapshot().rows.locate(oid);
      const row = index === undefined ? undefined : history.getSnapshot().rows.at(index);
      if (row?.oid === oid) {
        clear();
        history.select(row, index);
      } else {
        history.select(null);
        search("tip", oid);
      }
    },
    workingTree() {
      if (results?.mode === "tip") clear();
      history.select(null);
    },
    dispose() {
      cancelTimer();
      input = initialInput;
      offSession();
      history.dispose();
      listeners.clear();
      results = null;
      request = undefined;
      matches = createGraphWalk(false);
      refs = referenceIndex();
      scope = version = undefined;
    },
  };
}
