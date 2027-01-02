import type {
  GitCommitChange, GitComparison, GitFailure, GitName, GitOperations, GitRangeChoice, GitReviewAccessAction,
  GitReviewAction, GitReviewAnswer, GitReviewFailure, GitReviewInputAction, GitReviewRoundAction, ReviewRound,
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

type Read = {
  version: string;
  files: ReviewFile[];
  retaining: boolean;
  queue: Promise<void>;
  listed: Promise<void>;
  selection?: string;
  bound?: { file: ReviewFile; comparison: GitComparison };
  reading?: AbortController;
  scheduled?: boolean;
};

const empty: State = { files: [], complete: false, data: new Map(), counts: new Map() };
const unavailable = { ok: false, error: "unavailable" } as const;
const denied = { ok: false, error: "denied" } as const;
const visibleCountLimit = 128;

function sameFile(a: ReviewFile, b: ReviewFile) {
  const left = a.change;
  const right = b.change;
  return a.key === b.key && left.kind === right.kind && left.score === right.score &&
    left.before?.oid === right.before?.oid && left.before?.mode === right.before?.mode &&
    left.after?.oid === right.after?.oid && left.after?.mode === right.after?.mode;
}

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

type FilesGit = Pick<GitOperations, "range" | "compareCommit" | "review" | "reviewInputs"> &
  Partial<Pick<GitOperations, "reviewAccess" | "reviewBranch">>;
export type RoundGit = Partial<Pick<GitOperations, "openReviewRound" | "compareReviewRound" | "reviewRound" | "reviewAccess">>;
/** A published round opened from what the host recorded for it. */
export type RecordedRound = {
  current: ReviewRound;
  /** Known once its files are listed. */
  snapshot(): string | undefined;
  /** Why it did not open. */
  failure(): GitReviewFailure | undefined;
};
const roundFailures: Partial<Record<GitReviewFailure, GitFailure>> = { denied: "revoked", conflict: "stale" };

/** What may be asked about a recorded round: its threads, and a decision. */
function roundAction(action: GitReviewAction): GitReviewRoundAction | undefined {
  if (action.kind === "review") {
    const { kind, reviewUid, page } = action;
    if ("threadId" in page) return { kind, reviewUid, page };
    return page.kind === "threads" ? { kind, reviewUid, page: { kind: page.kind, after: page.after } } : undefined;
  }
  if (action.kind !== "transition") return;
  const { action: step, ...target } = action;
  if (step.kind === "return") return { ...target, action: step };
  if (step.kind === "accept" || step.kind === "reopen") return { ...target, action: { kind: step.kind } };
}

/** The same files and threads as an open branch comparison has, read from a
 * round's own record wherever HEAD is by now. Nothing private is read, and
 * nothing is written but a decision. */
export function recordedRound(git: RoundGit, current: ReviewRound): { git: FilesGit; round: RecordedRound } | undefined {
  const { openReviewRound, compareReviewRound, reviewRound, reviewAccess } = git;
  if (!openReviewRound || !compareReviewRound || !reviewRound) return;
  let snapshot: string | undefined;
  let failure: GitReviewFailure | undefined;
  const failed = (error: GitReviewFailure) => ({ ok: false, error: roundFailures[error] ?? "unavailable" }) as const;
  return {
    round: { current, snapshot: () => snapshot, failure: () => failure },
    git: {
      async range(scope, version, _choice, cursor) {
        const result = await openReviewRound(scope, version, current, cursor).catch(() => unavailable);
        failure = result.ok ? snapshot && result.value.snapshot !== snapshot ? "conflict" : undefined : result.error;
        if (!result.ok || failure) return failed(failure ?? "unavailable");
        snapshot = result.value.snapshot;
        return result;
      },
      async compareCommit(scope, version, selection, index, signal) {
        const result = await compareReviewRound(scope, version, selection, index, signal ?? new AbortController().signal);
        return result.ok ? result : failed(result.error);
      },
      async review() { return unavailable; },
      async reviewBranch(scope, version, selection, at, action) {
        const asked = roundAction(action);
        const opened = at ?? snapshot;
        return asked && opened ? reviewRound(scope, version, selection, opened, asked) : { ok: false, error: "invalid" };
      },
      reviewAccess,
    },
  };
}

/** The host has one comparison grant and one change-list selection. Keep the
 * visible text independently and serialize comparisons with review requests
 * so a prefetch cannot invalidate a write or its receipt. */
export function createBranchReviewFiles(
  git: FilesGit,
  scope: string,
  version: string,
  choice: BranchComparison,
  invalidate: (scope: string, reason: "changed" | "revoked") => void,
  recorded?: RecordedRound,
) {
  let state = empty;
  const { reviewAccess, reviewInputs } = git;
  let active: Read | undefined;
  let wanted: readonly ReviewFile[] = [];
  let visibleFiles = new Map<string, ReviewFile>();
  const listeners = new Set<() => void>();
  const inventoryListeners = new Set<() => void>();

  function set(patch: Partial<State>) {
    if (patch.files && patch.files !== state.files) visibleFiles = new Map(patch.files.map(file => [file.key, file]));
    state = { ...state, ...patch };
    for (const listener of listeners) listener();
  }

  function inventoryChanged() {
    for (const listener of inventoryListeners) listener();
  }

  function sequential<T>(read: Read, work: () => Promise<T>) {
    const next = read.queue.then(work);
    read.queue = next.then(() => {}, () => {});
    return next;
  }

  function failed(reason: GitFailure) {
    // To lose one round is not to lose the checkout.
    if (!recorded && (reason === "changed" || reason === "revoked")) invalidate(scope, reason);
  }

  function failList(read: Read, failure: GitFailure) {
    read.selection = undefined;
    read.bound = undefined;
    const lost = failure === "revoked" || failure === "changed" || failure === "notCheckout";
    if (lost) {
      read.files = [];
      wanted = [];
    }
    set(lost ? { ...empty, failure } : { failure });
    inventoryChanged();
    failed(failure);
  }

  async function page(read: Read, cursor?: string) {
    if (active !== read || (cursor !== undefined && !read.selection)) return;
    const result = await git.range(scope, read.version, choice, cursor).catch(() => unavailable);
    if (active !== read) return;
    if (!result.ok) {
      failList(read, result.error);
      return;
    }
    const value = result.value;
    if (value.scope !== scope || value.version !== read.version || value.range.parent !== choice.left ||
        value.range.commit !== choice.right || (cursor !== undefined && value.selection !== read.selection) ||
        value.changes.some((change, i) => change.index !== read.files.length + i) || value.next === cursor) {
      failList(read, "stale");
      return;
    }
    read.selection = value.selection;
    for (const change of value.changes) read.files.push({
      key: JSON.stringify([change.before?.path, change.after?.path]),
      path: reviewFilePath(change), change,
    });
    if (read.retaining) {
      if (value.next === null) {
        const kept = new Set(read.files.filter(file => {
          const old = visibleFiles.get(file.key);
          return old && sameFile(old, file);
        }).map(file => file.key));
        const sameList = read.files.length === state.files.length &&
          read.files.every((file, index) => file.key === state.files[index].key && kept.has(file.key));
        const data = new Map([...state.data].filter(([key, item]) => kept.has(key) && item.comparison));
        const counts = new Map([...state.counts].filter(([key]) => kept.has(key)));
        if (sameList) read.files = state.files;
        read.retaining = false;
        if (!sameList || !state.complete || state.failure || data.size !== state.data.size || counts.size !== state.counts.size) {
          set({ files: read.files, data, counts, complete: true, failure: undefined });
        }
      }
    } else if (value.next === null || cursor === undefined) {
      // Show the first page promptly, then publish the full list once. The
      // pages in between append to the private inventory in place.
      set({ files: value.next === null ? read.files : read.files.slice(), complete: value.next === null, failure: undefined });
    }
    if (value.next !== null) {
      const next = value.next;
      void sequential(read, () => page(read, next));
    }
    prefetch();
    inventoryChanged();
  }

  function confirms(read: Read, file: ReviewFile) {
    const selected = read.files[file.change.index];
    return active === read && !!read.selection && !!selected && sameFile(selected, file);
  }

  function confirmedFile(key: string) {
    const file = visibleFiles.get(key);
    if (active && file && confirms(active, file)) return file;
  }

  async function compare(read: Read, file: ReviewFile) {
    const selection = read.selection;
    if (!selection || !confirms(read, file)) return;
    if (read.bound?.file.key === file.key) {
      remember(file, read.bound.comparison);
      return read.bound.comparison;
    }
    const controller = new AbortController();
    read.reading = controller;
    read.bound = undefined;
    const result = await git.compareCommit(scope, read.version, selection, file.change.index, controller.signal).catch(() => unavailable);
    read.reading = undefined;
    if (active !== read) return;
    const failure = !result.ok ? result.error : result.value.scope !== scope || result.value.version !== read.version ||
      reviewPathKey(result.value.before?.path) !== reviewPathKey(file.change.before?.path) ||
      reviewPathKey(result.value.after?.path) !== reviewPathKey(file.change.after?.path) ? "stale" : undefined;
    if (failure) {
      if (failure === "revoked" || failure === "changed" || failure === "notCheckout") {
        failList(read, failure);
        return;
      }
      if (!state.data.get(file.key)?.comparison && wanted.some(item => item.key === file.key)) {
        set({ data: new Map(state.data).set(file.key, { failure }) });
      }
      return;
    }
    if (!result.ok) return;
    const comparison = result.value;
    read.bound = { file, comparison };
    remember(file, comparison);
    return comparison;
  }

  function remember(file: ReviewFile, comparison: GitComparison) {
    if (!state.data.get(file.key)?.comparison && wanted.some(item => item.key === file.key)) {
      const data = new Map(state.data).set(file.key, { comparison: { ...comparison } });
      const counts = new Map(state.counts);
      if (comparison.edits) {
        counts.delete(file.key);
        counts.set(file.key, comparison.edits.reduce((sum, edit) => ({
          added: sum.added + edit.added, removed: sum.removed + edit.removed,
        }), { added: 0, removed: 0 }));
        const oldest = counts.keys().next();
        if (counts.size > visibleCountLimit && !oldest.done) counts.delete(oldest.value);
      }
      set({ data, counts });
    }
  }

  async function review(read: Read, file: ReviewFile | undefined, snapshot: string | null, action: GitReviewAction,
    dispatch?: () => boolean): Promise<GitReviewAnswer> {
    if (active !== read) return denied;
    if (!file && read.selection && git.reviewBranch) {
      if (dispatch && !dispatch()) return denied;
      const answer = await git.reviewBranch(scope, read.version, read.selection, snapshot, action).catch(() => unavailable);
      // Its code came through the same right as its threads.
      if (recorded && active === read && !answer.ok && answer.error === "denied") failList(read, "revoked");
      return active === read ? answer : denied;
    }
    const target = file ?? read.bound?.file ?? read.files[0];
    if (!target) return unavailable;
    const comparison = await compare(read, target);
    if (!comparison || active !== read) return unavailable;
    if (dispatch && !dispatch()) return denied;
    const answer = await git.review(comparison, snapshot, action).catch(() => unavailable);
    if (!answer.ok && read.bound?.comparison === comparison) read.bound = undefined;
    return active === read ? answer : denied;
  }

  function prefetch() {
    const read = active;
    if (!read?.selection || read.retaining || read.scheduled) return;
    const nextFile = () => wanted.find(file => {
      const current = read.files[file.change.index];
      return current && sameFile(current, file) && !state.data.has(file.key);
    });
    if (!nextFile()) return;
    read.scheduled = true;
    void sequential(read, async () => {
      if (active !== read) return;
      const next = nextFile();
      if (next) await compare(read, next);
    }).finally(() => {
      read.scheduled = false;
      if (active === read) prefetch();
    });
  }

  function readVersion(version: string) {
    const previous = active;
    if (previous?.version === version) return previous.listed;
    release(previous);
    const read: Read = { version, files: [], retaining: state.files.length > 0,
      queue: Promise.resolve(), listed: Promise.resolve() };
    active = read;
    read.listed = sequential(read, () => page(read));
    inventoryChanged();
    return read.listed;
  }

  function release(read: Read | undefined) {
    if (!read) return;
    read.reading?.abort();
    read.files = [];
    read.bound = undefined;
  }

  return {
    recorded,
    reviewInputs: reviewInputs ? (action: GitReviewInputAction) => reviewInputs(scope, action) : undefined,
    reviewAccess: reviewAccess ? async (action: GitReviewAccessAction) => {
      const answer = await reviewAccess(scope, action);
      // The code of a recorded round is shown by the right to its discussions.
      if (recorded && active && !answer.ok && answer.error === "denied") failList(active, "revoked");
      return answer;
    } : undefined,
    hasComparison: () => !!active?.selection && (!!git.reviewBranch || active.files.length > 0),
    confirmedFile,
    subscribeFile(key: string, listener: () => void) {
      let confirmed = confirmedFile(key);
      const update = () => {
        const file = confirmedFile(key);
        if (confirmed === file) return;
        confirmed = file;
        listener();
      };
      inventoryListeners.add(update);
      return () => { inventoryListeners.delete(update); };
    },
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => { listeners.delete(listener); };
    },
    getSnapshot: () => state,
    start() {
      void readVersion(version);
      return () => {
        release(active);
        active = undefined;
        wanted = [];
        set(empty);
        inventoryChanged();
      };
    },
    readVersion,
    retain(files: readonly ReviewFile[]) {
      wanted = files;
      const keys = new Set(files.map(file => file.key));
      if (active?.bound && !keys.has(active.bound.file.key)) active.bound = undefined;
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
    review(file: ReviewFile | undefined, snapshot: string | null, action: GitReviewAction,
      dispatch?: () => boolean): Promise<GitReviewAnswer> {
      const read = active;
      if (!read) return Promise.resolve(denied);
      return sequential(read, () => review(read, file, snapshot, action, dispatch));
    },
    readPublished(snapshot: string, action: Extract<GitReviewAction, { kind: "review" | "deliveries" }>) {
      const read = active;
      if (!read) return Promise.resolve(denied);
      const work = () => review(read, undefined, snapshot, action);
      // The branch endpoint uses the change-list selection. The compatibility
      // endpoint needs the file grant to survive until its response.
      return read.selection && git.reviewBranch ? work() : sequential(read, work);
    },
  };
}

export type BranchReviewFiles = ReturnType<typeof createBranchReviewFiles>;
