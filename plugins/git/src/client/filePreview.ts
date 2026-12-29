import type { GitComparison, GitFailure, GitLocalView, GitOperations } from "@keepdeck/plugin-api";
import { workingRows } from "./workingRows";
import { lineAction, lineRanges, pickLines, sameLines, type LineDraft, type PickLines } from "./lineSelection";
import type { History } from "./history";
import type { Session } from "./session";

export type FileSource = {
  scope: string;
  version: string;
  index: number;
  path: string;
} & (
  | { kind: "local"; key: string; view: GitLocalView }
  | { kind: "commit"; selection: string; oid: string }
);

interface Preview {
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

export function createFilePreview(git: GitOperations, session: Session, history: History) {
  const listeners = new Set<() => void>();
  let state: Preview | null = null;

  function publish(value: Preview | null) {
    state = value;
    for (const listener of listeners) listener();
  }

  function current(source: FileSource) {
    const { snapshot } = session.getSnapshot();
    return snapshot?.scope === source.scope &&
      (source.kind === "commit" ? snapshot.repository?.graphVersion : snapshot.version) === source.version;
  }

  // A failed refresh can drop a restored commit without changing scope
  // or graph version. Its diff must leave with the commit inspector.
  const offHistory = history.subscribe(() => {
    const source = state?.source;
    if (source?.kind === "commit" && history.getSnapshot().selected?.oid !== source.oid) publish(null);
  });

  // Never reuse a status index from an older observation. An unrelated
  // working tree edit leaves a historical comparison valid.
  const unsubscribe = session.subscribe(() => {
    if (!state || current(state.source)) return;
    const { source } = state;
    const { snapshot } = session.getSnapshot();
    if (source.kind === "local" && snapshot?.scope === source.scope) {
      if (state.missingAt === snapshot.version) return;
      const row = workingRows(snapshot.changes).find(item => item.key === source.key);
      if (row?.kind === "file") {
        void load({ ...source, index: row.index, version: snapshot.version });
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

  async function load(source: FileSource, intent: "open" | "review" | "clear" = "open") {
    if (!current(source)) return;
    const previous = state?.source;
    const draft = intent !== "clear" && previous?.kind === "local" && source.kind === "local" &&
      previous.key === source.key && previous.scope === source.scope ? state?.draft : undefined;
    if (draft && intent === "open" && previous?.version === source.version && !state?.failure) return;
    const pending = { source, draft, loading: true };
    publish(pending);
    const { scope, version, index } = source;
    const request = source.kind === "commit"
      ? git.compareCommit(scope, version, source.selection, index)
      : git.compareLocal(scope, version, index, source.view);
    const result = await request.catch(() => ({ ok: false, error: "unavailable" } as const));
    if (state !== pending) return;
    if (result.ok) {
      const comparison = result.value;
      const snapshot = session.getSnapshot().snapshot;
      const reviewing = intent === "review";
      if (reviewing && draft && snapshot && lineAction(snapshot, source, comparison) && sameLines(draft.comparison, comparison)) {
        publish({ source, comparison, draft: { ...draft, comparison } });
      } else publish({ source, comparison, draft, reviewing });
    } else if (result.error === "revoked" || result.error === "changed") session.invalidate(scope, result.error);
    else {
      publish({ source, draft, failure: result.error });
      if (result.error === "stale") session.refresh();
    }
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

  return {
    lineControls,
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => { listeners.delete(listener); };
    },
    getSnapshot: () => state,
    open(source: FileSource) { void load(source); },
    close() { publish(null); },
    dispose() {
      state = null;
      offHistory();
      unsubscribe();
      listeners.clear();
    },
  };
}
