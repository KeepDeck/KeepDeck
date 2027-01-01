import { startMerge, type MergeDraft } from "./mergeDraft";
import type { GitConflictFile, GitComparison, GitFailure, GitLocalView, GitOperations } from "@keepdeck/plugin-api";
import { workingRows } from "./workingRows";
import { ReviewInputs } from "./reviewModel";
import { lineAction, lineRanges, pickLines, sameLines, type LineDraft, type PickLines } from "./lineSelection";
import type { History } from "./history";
import type { GraphModel } from "./graphModel";
import { targetOf, type Session } from "./session";

export interface CommitLocation {
  oid: string;
  parent: string | null;
  key: string;
}

type Location = CommitLocation | { key: string; path: string; view: GitLocalView };

export type FileSource = {
  scope: string;
  version: string;
  index: number;
  path: string;
} & (
  | { kind: "local"; key: string; view: GitLocalView }
  | { kind: "commit"; selection: string; oid: string; location?: CommitLocation; rangeRevision?: number }
);

export interface MergeEditor {
  file: GitConflictFile;
  draft: MergeDraft;
  status?: "saving" | "saved" | "unknown" | GitFailure;
  stale?: boolean;
  detached?: boolean;
}

interface Preview {
  rebinding?: boolean;
  merge?: MergeEditor;
  unsupported?: "resolutionTooLarge" | "resolutionUnsupported";
  source: FileSource;
  comparison?: GitComparison;
  failure?: GitFailure;
  draft?: LineDraft;
  reviewing?: boolean;
  loading?: boolean;
  missingAt?: string;
}

export type FilePreview = ReturnType<typeof createFilePreview>;
export type OpenFile = (file: FileSource) => void;

export function createFilePreview(git: GitOperations, session: Session, history: History,
  graph?: Pick<GraphModel, "getSnapshot" | "subscribe">) {
  const listeners = new Set<() => void>();
  let state: Preview | null = null;
  let reading: AbortController | undefined;
  // Bound unsaved files per checkout, never evict a user's work to make room.
  type Local = Extract<FileSource, { kind: "local" }>;
  const edits = new Map<string, MergeEditor & { source: Local }>();
  let reviewInputs = new ReviewInputs();
  let editTarget: string | undefined;
  let editCheckout: string | undefined;
  let bookmark: { target: string; checkout: string; version: string; location: Location } | undefined;
  let replacing: { location: CommitLocation; holdDiff: boolean; soloRevision?: number } | undefined;
  let scroll = { top: 0, left: 0 };

  // Called before session.update releases the checkout and clears history.
  // Never save a row number, selection handle, diff or staged-line intent.
  function suspend() {
    const { scope } = session.getSnapshot();
    const source = state?.source;
    if (!source || !editTarget || !scope?.checkoutId || !current(source)) return;
    const location = source.kind === "local"
      ? { key: source.key, path: source.path, view: source.view } : source.location;
    if (location) bookmark = { target: editTarget, checkout: scope.checkoutId, version: source.version, location };
  }

  function publish(value: Preview | null) {
    reading?.abort();
    reading = undefined;
    state = value;
    for (const listener of listeners) listener();
  }

  function current(source: FileSource) {
    const { snapshot } = session.getSnapshot();
    if (!snapshot || snapshot.scope !== source.scope) return false;
    if (source.kind === "local") return snapshot.version === source.version;
    if (snapshot.repository?.graphVersion !== source.version) return false;
    if (source.rangeRevision === undefined) return true;
    const search = graph?.getSnapshot();
    const tip = search?.query.kind === "branchRange" ? search.query.target.head : search?.tagComparison?.choice?.right;
    return search?.revision === source.rangeRevision && tip === source.oid
      && !history.getSnapshot().selected;
  }

  const offSearch = graph?.subscribe(() => {
    const search = graph.getSnapshot();
    if (replacing?.soloRevision !== undefined &&
        (search?.mode !== "branchSolo" || search.revision !== replacing.soloRevision || search.failure)) {
      replacing = undefined;
      publish(null);
    }
    const source = state?.source;
    if (source?.kind !== "commit" || current(source)) return;
    // A range owns its diff only until that search is replaced. Solo can
    // keep the file's location while its retained window is being checked.
    if (source.rangeRevision !== undefined) publish(null);
    else if (search?.mode === "branchSolo" && search.revalidating && !search.failure && search.revision !== undefined &&
        source.location && history.getSnapshot().selected?.oid === source.oid) {
      replacing = { location: source.location, holdDiff: true, soloRevision: search.revision };
      publish(null);
    }
  });

  // Only the same live walk can request a version handoff. Retire the
  // comparison and its selection immediately, keeping only the raw paths.
  const offHistory = history.subscribe(() => {
    const source = state?.source;
    const { selected, loading, replacing: pending, selectedOid } = history.getSnapshot();
    if (pending && selectedOid && source?.kind === "commit" && source.oid === selectedOid && source.location) {
      // The refreshed range can take further pages to confirm membership.
      // While waiting, the list stays usable and the old diff unmounts.
      replacing = { location: source.location, holdDiff: !history.isAwaitingMatch(source.oid) };
      publish(null);
      return;
    }
    if (replacing) {
      const { oid, parent } = replacing.location;
      if ((pending && selectedOid === oid) || history.isAwaitingMatch(oid)) return;
      if (selected?.oid !== oid || (parent === null ? selected.parents.length !== 0 : !selected.parents.includes(parent))) {
        replacing = undefined;
        publish(null);
      }
    }
    if (source?.kind === "commit" && (source.rangeRevision !== undefined ? !!selected : selected?.oid !== source.oid)) publish(null);
    if (bookmark && "oid" in bookmark.location && session.getSnapshot().snapshot &&
        !loading && selected?.oid !== bookmark.location.oid) bookmark = undefined;
  });

  // Never reuse a status index from an older observation. An unrelated
  // working tree edit leaves a historical comparison valid.
  const unsubscribe = session.subscribe(() => {
    // A dock hide releases the live grant, not the user's draft. A new
    // selection must read again before offering any write.
    const { facts, teamId, worktree, snapshot, scope, setup, failure } = session.getSnapshot();
    if (facts.place !== "hidden") {
      const target = targetOf(facts, teamId, worktree);
      const checkout = scope && (scope.checkoutId ? `checkout:${scope.checkoutId}` : `scope:${scope.scope}`);
      if (editTarget !== target || (scope && editCheckout !== checkout)) {
        edits.clear();
        editCheckout = checkout;
        // Detach late results for the previous checkout, even at the same path.
        reviewInputs = new ReviewInputs();
      }
      editTarget = target;
      if (bookmark && (target !== bookmark.target || setup || (failure === "revoked" && "oid" in bookmark.location) ||
          (scope && scope.checkoutId !== bookmark.checkout))) bookmark = undefined;
      if (bookmark && snapshot) {
        const { location, version } = bookmark;
        if ("oid" in location) {
          if (snapshot.repository?.graphVersion !== version) bookmark = undefined;
        } else {
          bookmark = undefined;
          if (snapshot.version === version) {
            const row = workingRows(snapshot.changes).find(item => item.key === location.key);
            if (row?.kind === "file") {
              void load({ ...location, kind: "local", scope: snapshot.scope, version, index: row.index });
              return;
            }
          }
        }
      }
    }
    if (!state || current(state.source)) return;
    const { source } = state;
    if (source.kind === "local" && snapshot?.scope === source.scope) {
      if (state.missingAt === snapshot.version || state.merge?.status === "saving") return;
      const row = workingRows(snapshot.changes).find(item => item.key === source.key);
      if (row?.kind === "file") {
        void load({ ...source, index: row.index, version: snapshot.version });
        return;
      }
      if (state.merge && edits.has(source.key)) {
        publish({ source, merge: { ...state.merge, stale: true, detached: true }, missingAt: snapshot.version });
        return;
      }
      if (state.draft) {
        // Keep the original pair available for inspection, never address
        // the missing file by its former position in the list.
        publish({ source, draft: state.draft, missingAt: snapshot.version });
        return;
      }
    }
    publish(null);
  });

  async function load(source: FileSource, intent: "open" | "review" | "clear" | "rebind" = "open") {
    if (!current(source)) return;
    const previous = state?.source;
    const draft = intent !== "clear" && previous?.kind === "local" && source.kind === "local" &&
      previous.key === source.key && previous.scope === source.scope ? state?.draft : undefined;
    if (draft && intent === "open" && previous?.version === source.version && !state?.failure) return;
    const pending = { source, draft, loading: true, rebinding: intent === "rebind" };
    publish(pending);
    if (state !== pending) return;
    const { scope, version, index } = source;
    let unsupported: Preview["unsupported"];
    if (source.kind === "local" && source.view.kind === "conflict" && session.getSnapshot().snapshot?.repository) {
      const result = await git.conflict(scope, version, index).catch(() => ({ ok: false, error: "unavailable" } as const));
      if (state !== pending) return;
      const saved = edits.get(source.key);
      if (result.ok) {
        const file = result.value;
        const stale = saved && (saved.file.working !== file.working ||
          JSON.stringify(saved.file.blocks) !== JSON.stringify(file.blocks));
        const merge: MergeEditor = stale ? { ...saved, stale: true }
          : { file, draft: saved?.draft ?? startMerge(file), status: saved?.status };
        publish({ source, merge });
        return;
      }
      if (result.error === "revoked" || result.error === "changed") {
        session.invalidate(scope, result.error);
        return;
      }
      if (saved) {
        publish({ source, merge: { ...saved, stale: true } });
        return;
      }
      if (result.error !== "resolutionUnsupported" && result.error !== "resolutionTooLarge") {
        publish({ source, failure: result.error });
        if (result.error === "stale") session.refresh();
        return;
      }
      unsupported = result.error;
    }
    reading = new AbortController();
    const { signal } = reading;
    const request = source.kind === "commit"
      ? git.compareCommit(scope, version, source.selection, index, signal)
      : git.compareLocal(scope, version, index, source.view, signal);
    const result = await request.catch(() => ({ ok: false, error: "unavailable" } as const));
    if (state !== pending) return;
    reading = undefined;
    if (result.ok) {
      const comparison = result.value;
      const snapshot = session.getSnapshot().snapshot;
      const reviewing = intent === "review";
      if (reviewing && draft && snapshot && lineAction(snapshot, source, comparison) && sameLines(draft.comparison, comparison)) {
        publish({ source, comparison, draft: { ...draft, comparison } });
      } else publish({ source, comparison, draft, reviewing, unsupported });
    } else if (result.error === "revoked" || result.error === "changed") session.invalidate(scope, result.error);
    else {
      publish({ source, draft, failure: result.error });
      if (result.error === "stale") session.refresh();
    }
  }

  // A file staged externally can disappear entirely from status. Expose
  // its draft for copying without ever using the old index to read or save.
  function detachedDrafts() {
    const { snapshot } = session.getSnapshot();
    if (!snapshot || !edits.size) return [];
    const absent = new Set(edits.keys());
    for (const row of workingRows(snapshot.changes)) {
      if (row.group !== "conflict" || !absent.size) break;
      absent.delete(row.key);
    }
    return [...edits.values()].filter(({ source }) => absent.has(source.key))
      .map(saved => ({
        path: saved.source.path, key: saved.source.key,
        open() {
          if (snapshot !== session.getSnapshot().snapshot || edits.get(saved.source.key) !== saved) return;
          publish({ source: saved.source, merge: { ...saved, stale: true, detached: true }, missingAt: snapshot.version });
        },
      }));
  }

  function mergeControls(file: Preview) {
    const { source, merge } = file;
    if (!merge || source.kind !== "local") return;
    const { scope, key } = source;
    const full = !edits.has(key) && edits.size >= 4;
    return {
      full,
      change(draft: MergeDraft) {
        if (file !== state || merge.status === "saving" || merge.stale || full) return;
        const updated = { ...merge, source, draft, status: merge.status === "unknown" ? merge.status : undefined };
        if (draft.text === merge.file.working) edits.delete(key);
        else edits.set(key, updated);
        publish({ source, merge: updated });
      },
      reset() {
        if (file !== state || merge.status === "saving") return;
        edits.delete(key);
        if (merge.detached || !current(source)) publish(null);
        else void load(source);
      },
      async save(click: MouseEvent) {
        const { facts, index, committing, loading } = session.getSnapshot();
        if (file !== state || merge.status === "saving" || merge.stale || !edits.has(key) ||
            !current(source) || facts.place === "hidden" || !facts.interactive || index || committing || loading) return;
        const pending = git.saveResolution(scope, source.version, source.index, merge.file.token, merge.draft.text, click);
        const saving = { ...merge, source, status: "saving" as const };
        edits.set(key, saving);
        publish({ source, merge: saving });
        const result = await pending.catch(() => ({ ok: true, value: "unknown" } as const));
        if (edits.get(key) !== saving) return;
        const status = result.ok ? result.value : result.error;
        if (status === "saved") edits.delete(key);
        else edits.set(key, { ...merge, source, status });
        if (status === "revoked" || status === "changed") {
          session.invalidate(scope, status);
          return;
        }
        if (state?.merge?.draft === merge.draft) {
          // A write consumes the grant even on failure. A new read is
          // required before this draft can ever be submitted again.
          const open = state.source;
          publish({ ...state, merge: { ...state.merge, status, stale: true } });
          if (current(open) && !state.missingAt) void load(open);
        }
        session.refresh();
      },
    };
  }

  function lineControls(file: Preview) {
    const { source, comparison, draft } = file;
    const { snapshot, scope, facts, index, loading } = session.getSnapshot();
    if (!snapshot || scope?.extent !== "checkout" || source.kind !== "local" || facts.place === "hidden") return;
    const available = current(source);
    const action = available && comparison ? lineAction(snapshot, source, comparison) : undefined;
    if (!action && !draft) return;
    const previous = draft && draft.comparison !== comparison;
    const showPrevious = previous && !file.reviewing;
    const disabled = !!session.getSnapshot().committing || !!index || loading || !!file.loading || !facts.interactive;
    return {
      action: showPrevious ? undefined : action,
      draft: previous && !showPrevious ? undefined : draft,
      status: !available ? "missing" as const : showPrevious ? "previous" as const
        : previous ? "changed" as const : undefined,
      disabled,
      clear() {
        if (file !== state || disabled) return;
        if (!available) publish(null);
        else if (!comparison) void load(source, "clear");
        else publish({ source, comparison });
      },
      review() {
        if (file !== state || disabled || !available) return;
        if (showPrevious) void load(source, "review");
        else publish({ ...file, reviewing: false });
      },
      pick(pick: PickLines) {
        if (file !== state || disabled || !action || !comparison || showPrevious) return;
        publish({ source, comparison, draft: pickLines(comparison, previous ? undefined : draft, pick) });
      },
      async apply(click: MouseEvent) {
        if (file !== state || disabled || !action || !draft || !comparison || previous) return;
        const outcome = await session.changeIndex(snapshot, action, {
          kind: "lines", comparison, index: source.index, ranges: lineRanges(draft),
        }, click);
        if (file !== state) return;
        if (outcome === "applied") publish({ source, comparison });
        if (outcome === "stale" || outcome === "unknown") publish({ source, draft });
      },
    };
  }

  function commitLocation() {
    if (replacing) return replacing.location;
    if (bookmark && "oid" in bookmark.location) return bookmark.location;
    return state?.source.kind === "commit" ? state.source.location : undefined;
  }

  return {
    lineControls, mergeControls, detachedDrafts, commitLocation,
    get reviewInputs() { return reviewInputs; },
    hasDrafts: () => edits.size > 0,
    async applyConflict(...args: Parameters<Session["applyConflict"]>) {
      const before = state;
      await session.applyConflict(...args);
      // A refused action may consume a text grant without advancing the
      // version. Keep another file opened during the operation intact.
      if (before?.merge && state === before && current(before.source)) void load(before.source);
    },
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => { listeners.delete(listener); };
    },
    getSnapshot: () => state,
    isRebinding: () => !!replacing?.holdDiff || !!state?.rebinding,
    suspend,
    get scroll() { return scroll; },
    open(source: FileSource) {
      if (!current(source)) return;
      const location = source.kind === "commit" && source.location;
      const previous = commitLocation();
      const same = location && previous && location.oid === previous.oid && location.parent === previous.parent &&
        location.key === previous.key;
      if (!same) scroll = { top: 0, left: 0 };
      const rebind = same && !!replacing?.holdDiff;
      replacing = undefined;
      bookmark = undefined;
      void load(source, rebind ? "rebind" : "open");
    },
    close() { replacing = undefined; bookmark = undefined; publish(null); },
    dispose() {
      reading?.abort();
      reading = undefined;
      state = null;
      replacing = undefined;
      bookmark = undefined;
      edits.clear();
      reviewInputs.pending.clear();
      editTarget = undefined;
      offSearch?.();
      offHistory();
      unsubscribe();
      listeners.clear();
    },
  };
}
