import type { GitComparison, GitFailure, GitLocalView, GitOperations } from "@keepdeck/plugin-api";
import { workingRows } from "./workingRows";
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
      const row = workingRows(snapshot.changes).find(item => item.key === source.key);
      if (row?.kind === "file") {
        void load({ ...source, index: row.index, version: snapshot.version });
        return;
      }
    }
    publish(null);
  });

  async function load(source: FileSource) {
    if (!current(source)) return;
    const pending = { source };
    publish(pending);
    const { scope, version, index } = source;
    const request = source.kind === "commit"
      ? git.compareCommit(scope, version, source.selection, index)
      : git.compareLocal(scope, version, index, source.view);
    const result = await request.catch(() => ({ ok: false, error: "unavailable" } as const));
    if (state !== pending) return;
    if (result.ok) publish({ source, comparison: result.value });
    else if (result.error === "revoked" || result.error === "changed") session.invalidate(scope, result.error);
    else {
      publish({ source, failure: result.error });
      if (result.error === "stale") session.refresh();
    }
  }

  return {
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
