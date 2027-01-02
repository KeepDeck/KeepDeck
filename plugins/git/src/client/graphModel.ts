import type { GitFailure, GitGraphRow, GitName, GitOperations, GitTagFrom, GitTagRef } from "@keepdeck/plugin-api";
import { referenceIndex, referenceKey } from "./navigationModel";
import { gitName } from "./names";
import { commitHeight, createGraphWalk, noCommits, type GraphPosition, type GraphRows } from "./graphWalk";
import { createHistory, type FirstPages } from "./history";
import { branchQuery, historyQuery, type HistoryQuery } from "./historyQuery";
import { createBranchHistory, type BranchChoice } from "./branchHistory";
import { targetOf, type Session } from "./session";
import { confirmTagRange, resolveTagRange, sameTagRange, type TagComparison } from "./tagComparison";

type RowRefs = Pick<ReturnType<typeof referenceIndex>, "labels" | "tips">;

const initialInput = { text: "", invalid: false, composing: false };

interface Results extends HistoryQuery {
  mode: HistoryQuery["query"]["kind"];
  rows: GraphRows;
  loading: boolean;
  /** The confirmed count is still a lower bound, even during recovery. */
  more?: boolean;
  failure?: GitFailure | "limit";
  revision?: number;
  revalidating?: boolean;
  tagComparison?: TagComparison;
}

function startMatches(query: HistoryQuery["query"], position: GraphPosition | undefined, archived: boolean) {
  const draw = query.kind === "branchSolo" ? "firstParent" : query.kind === "tagRange" || (query.kind === "branchRange" && !query.filter);
  return createGraphWalk(draw, position, archived);
}

function soloRowRefs(refs: ReturnType<typeof referenceIndex>, name: GitName): RowRefs {
  const labels: RowRefs["labels"] = new Map();
  const tips: RowRefs["tips"] = new Map();
  if (refs.headOid) {
    labels.set(refs.headOid, ["HEAD"]);
    tips.set(refs.headOid, [{ kind: "head", label: "HEAD" }]);
  }
  const branch = refs.solo.get(referenceKey(name));
  if (branch) {
    const tip = { ...branch.tip, current: branch.tip.current && branch.oid === refs.headOid };
    labels.set(branch.oid, [...(labels.get(branch.oid) ?? []), branch.badge]);
    tips.set(branch.oid, [...(tips.get(branch.oid) ?? []), tip]);
  }
  return { labels, tips };
}

export type GraphModel = ReturnType<typeof createGraphModel>;

// The view owns both walks. A move between documents unmounts the list,
// but must not consume another continuation or reset its reading position.
export function createGraphModel(git: GitOperations, session: Session, pages: FirstPages) {
  const listeners = new Set<() => void>();
  let input = initialInput;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let results: Results | null = null;
  // Only a completed page replaces the painted results. Never chain old
  // result objects or retain their cursors while typing the next query.
  let shown: { rows: GraphRows; revision?: number; version?: string; refs?: RowRefs; solo?: boolean } | undefined;
  let revision = 0;
  let matches = createGraphWalk(false);
  let request: symbol | undefined;
  let clearing: symbol | undefined;
  let scope: string | undefined;
  let version: string | undefined;
  let generation = 0;
  let matchPlace: GraphPosition | undefined;
  let refreshingSolo = false;
  let refs = referenceIndex();
  let painting: RowRefs | undefined;
  let upstream: string | undefined;
  let jump = 0;
  let checkout: string | undefined;
  let resume: { checkout: string; plan: HistoryQuery; version?: string; position?: GraphPosition } | undefined;
  let soloUnavailable: GitName | undefined;
  const branch = createBranchHistory(git, session);
  let choosing = false;

  const offSession = session.subscribe(sync);
  sync();
  const history = createHistory(git, session, pages,
    oid => !results && !!painting && !painting.labels.has(oid) && refs.labels.has(oid),
    () => !!results?.revalidating);
  const offHistory = history.subscribe(() => {
    if (!history.getSnapshot().replacing) painting = undefined;
  });

  function publish(value: Results | null) {
    if (value?.failure && value.revision === undefined && (value.mode === "branchRange" || value.mode === "tagRange" || value.mode === "branchSolo")) {
      shown = { rows: noCommits };
    }
    results = value;
    for (const listener of listeners) listener();
  }

  function cancelTimer() {
    clearTimeout(timer);
    timer = undefined;
  }

  function search({ query, text, fallback }: HistoryQuery, position?: GraphPosition, delay = false) {
    if (!scope || !version) return;
    cancelTimer();
    soloUnavailable = undefined;
    refreshingSolo = false;
    matchPlace = position;
    matches = startMatches(query, position, !!git.graphWindow);
    const start: Results = { query, text, fallback, mode: query.kind, rows: noCommits, loading: true };
    if (query.kind === "tagRange") {
      history.select(null);
      const from = query.from.kind === "tag" ? query.from.tag : null;
      if (!resolveTagRange(refs.groups.tags, { to: query.to, from })) {
        publish({ ...start, loading: false, failure: "stale" });
        return;
      }
    }
    if (!delay) return read(start);
    timer = setTimeout(() => {
      timer = undefined;
      if (results === start) read(start);
    }, 220);
    publish(start);
  }

  function read(previous: Results, comparison = previous.tagComparison) {
    if (!scope || !version) return;
    clearing = undefined;
    request = Symbol();
    const next = matches.next();
    const reply = git.graphWindow ? git.search(scope, version, previous.query, next, matches.record())
      : git.search(scope, version, previous.query, next);
    void receive(request, reply, comparison);
    if (previous !== results || !previous.loading) publish({ ...previous, loading: true });
  }

  function revalidateSolo(plan: HistoryQuery) {
    if (!scope || !version || plan.query.kind !== "branchSolo" || results?.query.kind !== "branchSolo" ||
        results.revision === undefined || results.query.oid !== plan.query.oid ||
        referenceKey(results.query.name) !== referenceKey(plan.query.name)) return false;
    const after = matches.soloCheckpoint();
    if (!after) return false;
    const token = request = Symbol();
    const query = { ...plan.query, after };
    const reply = git.graphWindow ? git.search(scope, version, query, undefined, matches.record())
      : git.search(scope, version, query);
    void confirmSolo(token, reply);
    publish({ ...results, query: plan.query, revalidating: true, loading: true, failure: undefined });
    return true;
  }

  async function confirmSolo(token: symbol, reply: ReturnType<GitOperations["search"]>) {
    const result = await reply.catch(() => ({ ok: false, error: "unavailable" } as const));
    if (request !== token || results?.query.kind !== "branchSolo" || !scope) return;
    request = undefined;
    if (!result.ok && result.error !== "stale") {
      if (result.error === "revoked" || result.error === "changed") session.invalidate(scope, result.error);
      else publish({ ...results, loading: false, failure: result.error });
      return;
    }
    if (!result.ok || result.value.scope !== scope || result.value.version !== version || result.value.rows.length) {
      // The boundary changed or no longer has a receipt. Reopen once from
      // the verified tip, with neither the old rows nor their continuation.
      history.select(null);
      shown = { rows: noCommits };
      search(results);
      return;
    }
    matches.confirmSolo(result.value.next);
    shown = { rows: results.rows, revision: results.revision, version, refs: soloRowRefs(refs, results.query.name), solo: true };
    publish({ ...results, revalidating: false, loading: false, more: matches.more() });
  }

  function refreshSolo(current: Results) {
    // The host can retire a cursor before the updated snapshot reaches the
    // view. Retain the painted window until that snapshot can confirm it.
    const waiting = { ...current, revalidating: true, loading: true };
    publish(waiting);
    session.refresh();
    if (results !== waiting) return;
    if (session.getSnapshot().loading) refreshingSolo = true;
    else if (!revalidateSolo(waiting)) failed(waiting, "stale");
  }

  function failed(current: Results, failure: GitFailure | "limit", cursor = false) {
    if ((current.mode === "tagRange" || current.mode === "branchRange" || current.mode === "branchSolo") && failure === "stale") {
      // An expired query pinned to a ref also invalidates confirmed pages.
      retire(cursor || !!git.graphWindow);
      history.select(null);
      publish({ mode: current.mode, query: current.query, text: current.text, rows: noCommits, loading: false, failure });
    } else publish({ ...current, loading: false, failure });
  }

  function readFailed(current: Results, failure: GitFailure, currentScope: string) {
    if (failure === "stale" && current.mode === "branchSolo" && current.revision !== undefined) {
      return refreshSolo(current);
    }
    failed(current, failure);
    if (failure === "revoked" || failure === "changed") session.invalidate(currentScope, failure);
    else if (failure === "stale" && current.mode !== "tagRange" && current.mode !== "branchRange") session.refresh();
  }

  function readWindow(current: Results, index: number) {
    if (!git.graphWindow || !scope || !version) return;
    const token = request = Symbol();
    const reply = git.graphWindow(scope, version, "search", index);
    if (!current.loading) publish({ ...current, loading: true });
    void receiveWindow(token, index, reply);
  }

  async function receiveWindow(token: symbol, index: number, reply: ReturnType<NonNullable<GitOperations["graphWindow"]>>) {
    const result = await reply.catch(() => ({ ok: false, error: "unavailable" } as const));
    if (request !== token || !results || !scope) return;
    request = undefined;
    if (!result.ok && result.error !== "unavailable") return readFailed(results, result.error, scope);
    const page = result.ok ? result.value : null;
    if (page && (page.scope !== scope || page.version !== version || index < page.start || index >= page.start + page.rows.length)) {
      return failed(results, "stale");
    }
    const rows = page ? matches.restore(page) : matches.missingWindow();
    if (!rows) return read(results);
    if (typeof rows === "string") return failed(results, rows);
    if ("index" in rows) return readWindow(results, rows.index);
    publishWindow(rows);
  }

  function publishWindow(rows: GraphRows) {
    if (!results || !shown) return;
    shown = { ...shown, rows };
    publish({ ...results, rows, loading: false, more: matches.more() });
  }

  // Never capture the old Results (and its pages) in a cancelled request.
  async function receive(token: symbol, reply: ReturnType<GitOperations["search"]>, comparison?: TagComparison) {
    const result = await reply.catch(() => ({ ok: false, error: "unavailable" } as const));
    if (request !== token || !results || !scope) return;
    request = undefined;
    if (!result.ok) return readFailed(results, result.error, scope);
    const page = result.value;
    if (page.scope !== scope || page.version !== version) {
      return failed(results, "stale", !!page.next);
    }
    if (results.query.kind === "tagRange") {
      // A rewind starts another native walk even when the displayed
      // revision already exists. Only its first page carries the bounds.
      if (page.tagRange && comparison && !sameTagRange(page.tagRange, comparison.range)) {
        return failed(results, "stale", !!page.next);
      }
      if (matches.next() === undefined) {
        comparison = page.tagRange && confirmTagRange(refs.groups.tags, results.query, page.tagRange);
      }
      if (!comparison) return failed(results, "stale", !!page.next);
    } else if (page.tagRange) {
      return failed(results, "stale");
    }
    const rows = matches.append(page);
    if (!rows) return read(results, comparison);
    if (typeof rows === "string") return failed(results, rows, !!page.next);
    if ("index" in rows) return readWindow(results, rows.index);
    if (results.fallback && !rows.length && !page.next) {
      const { text } = results;
      search({ text, query: { kind: "text", text } });
      return;
    }
    const first = results.revision === undefined;
    if ((results.mode === "tip" || results.mode === "sha") && first) history.select(rows.at(0) ?? null);
    else if (!comparison) history.restoreFromMatches(page.rows, !page.next);
    const id = results.revision ?? ++revision;
    // Search and the unfiltered walk can finish in either order. Retain
    // only the two display maps for this result, never the navigation groups.
    const { query } = results;
    const solo = query.kind === "branchSolo";
    const rowRefs = solo ? soloRowRefs(refs, query.name) : { labels: refs.labels, tips: refs.tips };
    shown = { rows, revision: id, version, refs: rowRefs, solo };
    publish({ ...results, rows, revision: id, loading: false, more: matches.more(),
      tagComparison: comparison });
  }

  function sync() {
    const { snapshot, facts, teamId, worktree, scope: access, failure, loading, rechecking } = session.getSnapshot();
    const current = snapshot?.repository?.graphVersion;
    const sameGraph = scope === snapshot?.scope && version === current;
    const sameScope = !!scope && scope === snapshot?.scope;
    const identity = current && access?.checkoutId
      ? JSON.stringify([targetOf(facts, teamId, worktree), access.checkoutId]) : undefined;
    const changedCheckout = !!checkout && !!identity && identity !== checkout;
    const tracking = snapshot?.repository?.upstream;
    const remote = tracking ? gitName(tracking) : undefined;
    if (!sameGraph || changedCheckout || upstream !== remote) {
      // Refs for actions are always current. Keep the two display maps
      // with the old rows until their replacement has arrived.
      if (!current && !rechecking) painting = undefined;
      else if (!sameGraph && (sameScope || rechecking) && !painting) painting = { labels: refs.labels, tips: refs.tips };
      refs = referenceIndex(snapshot);
      upstream = remote;
    }
    branch.sync(refs.groups);
    const target = branch.getSnapshot().target;
    if (failure || (facts.place !== "hidden" && !loading && !current)) resume = undefined;
    if (sameGraph && !changedCheckout) {
      if (refreshingSolo && !loading && results) {
        refreshingSolo = false;
        if (!revalidateSolo(results)) failed(results, "stale");
      }
      // Preferences can arrive after the initial snapshot.
      if (!choosing && results?.query.kind === "branchRange" && results.query.target !== target) openBranch();
      return;
    }
    // A → B → A can finish before B returns. Even though the version
    // matches the painted graph again, its file selections have expired.
    generation++;
    refreshingSolo = false;
    let repeat: HistoryQuery | undefined = results?.query.kind === "tagRange" || results?.query.kind === "branchRange" || results?.query.kind === "branchSolo"
      ? { query: results.query, text: results.text }
      : input.invalid || input.composing ? undefined : historyQuery(input.text);
    if (!current && checkout && repeat && (facts.place === "hidden" || (loading && !failure))) {
      resume = { checkout, plan: repeat, version, position: matchPlace };
    }
    checkout = identity;
    if (!sameScope || !current || changedCheckout) {
      if (results?.mode === "tagRange" || results?.mode === "branchRange" || results?.mode === "branchSolo") history.select(null);
      soloUnavailable = undefined;
      repeat = resume && checkout === resume.checkout ? resume.plan : undefined;
      input = repeat?.text ? { ...initialInput, text: repeat.text } : initialInput;
      // On resume there is no verified page to paint behind this query.
      // The unfiltered walk can finish first, even from its local preview.
      shown = repeat ? { rows: noCommits } : undefined;
    }
    const saved = current && resume && checkout === resume.checkout && current === resume.version ? resume : undefined;
    if (current) resume = undefined;
    if (current && repeat?.query.kind === "branchRange") {
      repeat = target && branchQuery(target, repeat.text);
      if (repeat) history.requireMatch();
      else {
        history.select(null);
        input = initialInput;
      }
    }
    const delay = timer !== undefined;
    cancelTimer();
    scope = snapshot?.scope;
    version = current;
    request = clearing = undefined;
    if (current && repeat?.query.kind === "branchSolo") {
      const { name } = repeat.query;
      repeat = soloQuery(name);
      if (repeat && sameScope && !changedCheckout && revalidateSolo(repeat)) return;
      if (repeat) history.requireMatch();
      else {
        soloUnavailable = name;
        history.select(null);
      }
    }
    const position = saved && JSON.stringify(saved.plan.query) === JSON.stringify(repeat?.query) ? saved.position : undefined;
    matchPlace = undefined;
    if (current && repeat) search(repeat, position, delay);
    else {
      matches = createGraphWalk(false);
      shown = undefined;
      publish(null);
    }
  }

  // Invalidate the token synchronously, including during composition and
  // debounce. A late clear may invalidate only the scope that initiated it.
  function retire(cancel = !!results && !!(request || matches.next() || git.graphWindow)) {
    request = undefined;
    if (cancel && scope && version) {
      const closing = scope;
      const token = Symbol();
      clearing = token;
      void git.search(closing, version, { kind: "clear" }).then(result => {
        if (clearing === token && !result.ok && (result.error === "changed" || result.error === "revoked")) {
          session.invalidate(closing, result.error);
        }
      }, () => {});
    }
    matchPlace = undefined;
    refreshingSolo = false;
    matches = createGraphWalk(false);
  }

  function clear() {
    cancelTimer();
    input = initialInput;
    resume = undefined;
    soloUnavailable = undefined;
    retire();
    shown = undefined;
    publish(null);
  }

  function find(text: string, when: "now" | "typing" | "composing" = "now") {
    if (!scope || !version || results?.mode === "branchSolo") return;
    const range = results?.query.kind === "branchRange" ? results.query : undefined;
    if (!range && !text && when !== "composing") return clear();
    const composing = when === "composing";
    if (!composing && !input.composing && !input.invalid && results && results.mode !== "tip" && results.text === text && !results.failure) {
      if (timer !== undefined && when === "now") {
        cancelTimer();
        read(results);
      }
      return;
    }
    cancelTimer();
    retire();
    const plan = composing ? undefined : range ? branchQuery(range.target, text) : historyQuery(text);
    input = { text, invalid: !composing && !plan, composing };
    if (plan) {
      if (range) history.select(null);
      search(plan, undefined, when === "typing" && !!text);
    } else if (range && results) publish({ ...results, more: false, loading: false });
    else publish(null);
  }

  function openBranch(choice?: BranchChoice) {
    if (!scope || !version) return;
    if (choice) {
      choosing = true;
      try { branch.choose(choice); } finally { choosing = false; }
    }
    const target = branch.getSnapshot().target;
    history.select(null);
    if (!target) return clear();
    cancelTimer();
    retire();
    input = initialInput;
    search({ text: "", query: { kind: "branchRange", target, filter: null } });
  }

  function soloQuery(name: GitName): HistoryQuery | undefined {
    const branch = git.supportsBranchSolo && checkout && refs.solo.get(referenceKey(name));
    if (branch) return { text: "", query: { kind: "branchSolo", name: branch.name, oid: branch.oid } };
  }

  function openSolo(name: GitName) {
    const plan = soloQuery(name);
    if (!plan) return;
    retire();
    input = initialInput;
    shown = { rows: noCommits };
    history.select(null);
    search(plan);
  }

  function locate(oid: string) {
    const walk = history.getSnapshot();
    const index = walk.replacing ? undefined : walk.rows.locate(oid);
    const row = index === undefined ? undefined : walk.rows.at(index);
    if (row?.oid === oid) {
      jump++;
      clear();
      history.select(row, index);
    } else if ((results?.mode === "tip" || results?.mode === "sha") && results.text === oid && !results.failure) {
      const previous = results.rows.at(0);
      if (previous) history.select(previous);
    } else {
      jump++;
      cancelTimer();
      retire();
      input = initialInput;
      // A merge base can be an ordinary ancestor without a ref. Tip lookup
      // accepts only published tips. SHA search stays within the pinned graph.
      search({ query: refs.labels.has(oid) ? { kind: "tip", oid } : { kind: "sha", text: oid }, text: oid });
    }
  }

  return {
    history,
    branch,
    openBranch,
    openSolo,
    canSolo: (name: GitName) => !!soloQuery(name),
    getSoloUnavailable: () => soloUnavailable,
    openMergeBase() {
      const base = branch.getSnapshot().summary?.mergeBase;
      if (base?.kind === "unique" && results?.mode === "branchRange") locate(base.oid);
    },
    subscribeWidths: session.subscribe,
    getWidths: () => session.getSnapshot().graphWidths,
    saveWidths: session.setGraphWidths,
    line: (row: GitGraphRow) => (shown?.rows ?? history.getSnapshot().rows).line(row),
    labels: (oid: string) => refs.labels.get(oid),
    rowRefs: () => shown?.refs ? shown.solo || shown.version !== version ? shown.refs : refs : painting ?? refs,
    referenceGroups: () => refs.groups,
    place: (matching: boolean) => matching ? matchPlace?.top : history.place(),
    remember(matching: boolean, place: number, height = 0) {
      if (!matching) return history.scrolled(place, height);
      const index = Math.floor(place / commitHeight);
      if (results?.revision === undefined || !(index >= 0 && index < results.rows.length)) return;
      matchPlace = { top: place, length: results.rows.length };
      if (results.failure) return;
      const move = matches.seek(index, results.loading, Math.ceil((place + height) / commitHeight));
      if (move === true) read(results);
      else if (move && "index" in move) readWindow(results, move.index);
      else if (move) publishWindow(move);
    },
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => { listeners.delete(listener); };
    },
    getSnapshot: () => results,
    get generation() { return generation; },
    getInput: () => input,
    displayed: () => shown,
    find,
    retry() {
      if (!results?.failure) return;
      if (revalidateSolo(results)) return;
      if (results.revision === undefined) return search(results, matchPlace);
      // The cursor is single-use, but this replay still belongs to the
      // confirmed query. Keep its revision and rows until the replay lands.
      matches = startMatches(results.query, matchPlace, !!git.graphWindow);
      read({ ...results, failure: undefined });
    },
    more() {
      if (results?.more && !results.loading && !results.failure && matches.advance()) read(results);
    },
    clear,
    jump: () => jump,
    openTags(to: GitTagRef, from: GitTagFrom = { kind: "auto" }) {
      if (!scope || !version) return;
      cancelTimer();
      retire();
      input = initialInput;
      search({ query: { kind: "tagRange", to, from }, text: "" });
    },
    openTip(oid: string) {
      if (refs.labels.has(oid)) locate(oid);
    },
    workingTree() {
      if (results && ["tip", "sha", "tagRange", "branchRange", "branchSolo"].includes(results.mode)) clear();
      history.select(null);
    },
    dispose() {
      cancelTimer();
      input = initialInput;
      offSession();
      offHistory();
      branch.dispose();
      history.dispose();
      listeners.clear();
      shown = resume = undefined;
      soloUnavailable = undefined;
      results = null;
      request = clearing = undefined;
      matches = createGraphWalk(false);
      refs = referenceIndex();
      painting = undefined;
      scope = version = checkout = undefined;
    },
  };
}
