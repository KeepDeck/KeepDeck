import type {
  GitCommitChange, GitComparison, GitFailure, GitName, GitOperations, GitRangeChoice, GitReviewAccessAction,
  GitReviewAction, GitReviewAnswer, GitReviewInputAction,
} from "@keepdeck/plugin-api";
import { gitName } from "./names";

export type BranchComparison = Extract<GitRangeChoice, { kind: "branch" }>;
export type ReviewFile = { key: string; path: string; change: GitCommitChange };
type Counts = { added: number; removed: number };
type FileData = { comparison?: GitComparison; failure?: GitFailure };
type State = {
  files: ReviewFile[];
  complete: boolean;
  failure?: GitFailure;
  data: ReadonlyMap<string, FileData>;
  counts: ReadonlyMap<string, Counts>;
};

const empty: State = { files: [], complete: false, data: new Map(), counts: new Map() };
const unavailable = { ok: false, error: "unavailable" } as const;

export function reviewFilePath(change: GitCommitChange) {
  const { before, after } = change;
  if ((change.kind === "copied" || change.kind === "renamed") && before && after) {
    return gitName(before.path) + " → " + gitName(after.path);
  }
  return gitName((after ?? before)?.path ?? "");
}

export function reviewPathKey(path: GitName | undefined) {
  return JSON.stringify(path ?? null);
}

/** The host has one comparison grant and one change-list selection. Keep the
 * visible text independently and serialize comparisons with review requests
 * so a prefetch cannot invalidate a write or its receipt. */
export function createBranchReviewFiles(
  git: Pick<GitOperations, "range" | "compareCommit" | "review" | "reviewInputs"> &
    Partial<Pick<GitOperations, "reviewAccess" | "reviewBranch">>,
  scope: string,
  version: string,
  choice: BranchComparison,
  invalidate: (scope: string, reason: "changed" | "revoked") => void,
) {
  let state = empty;
  const { reviewAccess, reviewInputs } = git;
  let active: object | undefined;
  let selection: string | undefined;
  let reading: AbortController | undefined;
  let bound: { key: string; comparison: GitComparison } | undefined;
  let scheduled = false;
  let wanted: readonly ReviewFile[] = [];
  let queue = Promise.resolve();
  const listeners = new Set<() => void>();

  function set(patch: Partial<State>) {
    state = { ...state, ...patch };
    for (const listener of listeners) listener();
  }

  function sequential<T>(work: () => Promise<T>) {
    const next = queue.then(work);
    queue = next.then(() => {}, () => {});
    return next;
  }

  function failed(reason: GitFailure) {
    if (reason === "changed" || reason === "revoked") invalidate(scope, reason);
  }

  async function page(epoch: object, cursor?: string) {
    const result = await git.range(scope, version, choice, cursor).catch(() => unavailable);
    if (active !== epoch) return;
    if (!result.ok) {
      set({ failure: result.error });
      failed(result.error);
      return;
    }
    const value = result.value;
    if (value.scope !== scope || value.version !== version || value.range.parent !== choice.left ||
        value.range.commit !== choice.right || (cursor !== undefined && value.selection !== selection) ||
        value.changes.some((change, i) => change.index !== state.files.length + i) || value.next === cursor) {
      set({ failure: "stale" });
      return;
    }
    selection = value.selection;
    const files = value.changes.map(change => ({
      key: JSON.stringify([change.before?.path, change.after?.path]),
      path: reviewFilePath(change), change,
    }));
    set({ files: [...state.files, ...files], complete: value.next === null });
    if (value.next !== null) void sequential(() => active === epoch ? page(epoch, value.next ?? undefined) : Promise.resolve());
  }

  async function compare(epoch: object, file: ReviewFile) {
    if (active !== epoch || !selection) return;
    if (bound?.key === file.key) {
      remember(file, bound.comparison);
      return bound.comparison;
    }
    const controller = new AbortController();
    reading = controller;
    bound = undefined;
    const result = await git.compareCommit(scope, version, selection, file.change.index, controller.signal).catch(() => unavailable);
    if (reading === controller) reading = undefined;
    if (active !== epoch) return;
    const failure = !result.ok ? result.error : result.value.scope !== scope || result.value.version !== version ||
      reviewPathKey(result.value.before?.path) !== reviewPathKey(file.change.before?.path) ||
      reviewPathKey(result.value.after?.path) !== reviewPathKey(file.change.after?.path) ? "stale" : undefined;
    const data = new Map(state.data);
    if (failure) {
      if (wanted.some(item => item.key === file.key)) {
        data.set(file.key, { failure });
        set({ data });
      }
      failed(failure);
      return;
    }
    if (!result.ok) return;
    const comparison = result.value;
    bound = { key: file.key, comparison };
    remember(file, comparison);
    return comparison;
  }

  function remember(file: ReviewFile, comparison: GitComparison) {
    if (!state.data.get(file.key)?.comparison && wanted.some(item => item.key === file.key)) {
      const data = new Map(state.data).set(file.key, { comparison });
      const counts = new Map(state.counts);
      if (comparison.edits) counts.set(file.key, comparison.edits.reduce((sum, edit) => ({
        added: sum.added + edit.added, removed: sum.removed + edit.removed,
      }), { added: 0, removed: 0 }));
      set({ data, counts });
    }
  }

  function prefetch() {
    const epoch = active;
    if (!epoch || !selection || scheduled || !wanted.some(file => !state.data.has(file.key))) return;
    scheduled = true;
    void sequential(async () => {
      if (active !== epoch) return;
      const next = wanted.find(file => !state.data.has(file.key));
      if (next) await compare(epoch, next);
    }).finally(() => {
      scheduled = false;
      prefetch();
    });
  }

  return {
    reviewInputs: reviewInputs ? (action: GitReviewInputAction) => reviewInputs(scope, action) : undefined,
    reviewAccess: reviewAccess ? (action: GitReviewAccessAction) => reviewAccess(scope, action) : undefined,
    hasComparison: () => !!selection && (!!git.reviewBranch || state.files.length > 0),
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => { listeners.delete(listener); };
    },
    getSnapshot: () => state,
    start() {
      const epoch = {};
      active = epoch;
      void sequential(() => active === epoch ? page(epoch) : Promise.resolve());
      return () => {
        if (active !== epoch) return;
        active = undefined;
        wanted = [];
        selection = undefined;
        bound = undefined;
        reading?.abort();
        set(empty);
      };
    },
    retain(files: readonly ReviewFile[]) {
      wanted = files;
      const keys = new Set(files.map(file => file.key));
      if (bound && !keys.has(bound.key)) bound = undefined;
      if ([...state.data.keys()].some(key => !keys.has(key))) {
        set({ data: new Map([...state.data].filter(([key]) => keys.has(key))) });
      }
      prefetch();
    },
    retry(file: ReviewFile) {
      const data = new Map(state.data);
      data.delete(file.key);
      set({ data });
      prefetch();
    },
    review(file: ReviewFile | undefined, snapshot: string | null, action: GitReviewAction): Promise<GitReviewAnswer> {
      const epoch = active;
      return sequential(async () => {
        if (!epoch || active !== epoch) return { ok: false, error: "denied" };
        if (!file && selection && git.reviewBranch) {
          const answer = await git.reviewBranch(scope, version, selection, snapshot, action).catch(() => unavailable);
          return active === epoch ? answer : { ok: false, error: "denied" };
        }
        const target = file ?? state.files.find(item => item.key === bound?.key) ?? state.files[0];
        if (!target) return unavailable;
        const comparison = await compare(epoch, target);
        if (!comparison || active !== epoch) return unavailable;
        const answer = await git.review(comparison, snapshot, action).catch(() => unavailable);
        if (!answer.ok && bound?.comparison === comparison) bound = undefined;
        return active === epoch ? answer : { ok: false, error: "denied" };
      });
    },
  };
}

export type BranchReviewFiles = ReturnType<typeof createBranchReviewFiles>;
