import type {
  GitReviewAction, GitReviewFailure, ReviewAnchor, ReviewDraft, ReviewPage, ReviewPost, ReviewReceipt,
  ReviewRecipient, ReviewRound, ReviewSummary, ReviewThread, ReviewTransition,
} from "@keepdeck/plugin-api";
import { gitName } from "./names";
import { mergeCatalog } from "./reviewModel";
import { reviewPathKey, type BranchReviewFiles, type ReviewFile } from "./branchReviewFiles";

export type ReviewLocation = { file: string; side: ReviewAnchor["side"]; first: number; end: number };
export type TextSelection = { start: number; end: number; direction: HTMLTextAreaElement["selectionDirection"] };
type Input = {
  id: string;
  comparison: string;
  checkout: string;
  path: string;
  snapshot: string;
  round?: ReviewRound;
  edit?: ReviewDraft;
  body: string;
  caret?: TextSelection;
};
export type BranchLineInput = Input & { location: ReviewLocation; origin: number; threadId?: undefined };
type BranchReplyInput = Input & { location?: undefined; threadId: string; round: ReviewRound };
export type BranchInput = BranchLineInput | BranchReplyInput;

export function sameRound(a?: ReviewRound, b?: ReviewRound) {
  return a?.reviewUid === b?.reviewUid && a?.number === b?.number;
}

export function sameLocation(a: ReviewLocation, b: ReviewLocation) {
  return a.file === b.file && a.side === b.side && a.first === b.first && a.end === b.end;
}

export class BranchReviewInputs {
  private entries: readonly BranchInput[] = [];
  private readonly listeners = new Set<() => void>();

  readonly getSnapshot = () => this.entries;

  readonly subscribe = (listener: () => void) => {
    this.listeners.add(listener);
    return () => { this.listeners.delete(listener); };
  };

  private set(entries: readonly BranchInput[]) {
    this.entries = entries;
    for (const listener of this.listeners) listener();
  }

  put(input: BranchInput) {
    const index = this.entries.findIndex(item => item.id === input.id);
    if (index < 0 && this.entries.length >= 8) return false;
    this.set(index < 0 ? [...this.entries, input] : this.entries.map(item => item.id === input.id ? input : item));
    return true;
  }

  forget(id: string) {
    this.set(this.entries.filter(input => input.id !== id));
  }

  join(comparison: string, snapshot: string, round: ReviewRound) {
    this.set(this.entries.map(edit => edit.comparison === comparison && edit.snapshot === snapshot && !edit.round
      ? { ...edit, round } : edit));
  }
}

type Publication = Extract<GitReviewAction, { kind: "publish" }>;
type DraftAction = Extract<GitReviewAction, { kind: "create" | "edit" | "replyDraft" }>;
type PendingPublication = { snapshot: string; action: Publication };
export type ReviewAttempts = {
  drafts: Map<string, DraftAction>;
  locations: Map<string, ReviewLocation>;
  publication?: PendingPublication;
};
type Failure = GitReviewFailure | "inputLimit";
type ReviewState = {
  snapshot?: string;
  loading: boolean;
  ready: boolean;
  failure?: Failure;
  draftFailure?: { input: BranchInput; error: GitReviewFailure };
  notice?: "saved" | "published";
  catalog: ReviewSummary[];
  earlier?: number | null;
  current?: ReviewRound;
  drafts: ReviewDraft[];
  older?: number | null;
  selected: ReadonlyMap<string, number>;
  seats: ReviewRecipient[];
  recipients: string[];
  threads: ReviewThread[];
  next?: ReviewPage | null;
  openThread?: { thread: ReviewThread; replies: ReviewPost[]; next?: ReviewPage | null };
  publication?: PendingPublication;
  receiptId?: string;
  receipts?: ReviewReceipt[];
};

const initial: ReviewState = {
  loading: false, ready: false, catalog: [], drafts: [], selected: new Map(), seats: [], recipients: [], threads: [],
};

export function draftLocation(anchor: ReviewAnchor | null, files: readonly ReviewFile[]): ReviewLocation | undefined {
  if (!anchor) return;
  const path = reviewPathKey(anchor.path);
  let file: ReviewFile | undefined;
  for (const item of files) {
    if (reviewPathKey(item.change[anchor.side]?.path) !== path) continue;
    if (file) return;
    file = item;
  }
  if (file) return { file: file.key, side: anchor.side, first: anchor.lines.start, end: anchor.lines.end };
}

export function selectedVersions(state: ReviewState, inputs: readonly BranchInput[], comparison: string) {
  const { current } = state;
  if (!current) return [];
  const editing = new Set(inputs.filter(item => item.comparison === comparison && item.snapshot === state.snapshot &&
    sameRound(item.round, state.current)).map(item => item.edit?.message.messageId));
  return state.drafts.filter(draft => !editing.has(draft.message.messageId) &&
    draft.message.reviewUid === current.reviewUid && draft.round === current.number &&
    state.selected.get(draft.message.messageId) === draft.version)
    .map(draft => ({ messageId: draft.message.messageId, version: draft.version }));
}

export function createBranchReview(
  files: BranchReviewFiles, comparison: string, inputs: BranchReviewInputs, restore: ReviewRound | undefined,
  attempts: ReviewAttempts, checkout: string,
) {
  let state: ReviewState = { ...initial, current: restore, publication: attempts.publication };
  let active: object | undefined;
  let lastPick: string | undefined;
  const threadPages = new Map<string, number>();
  let transition: Extract<GitReviewAction, { kind: "transition" }> | undefined;
  const listeners = new Set<() => void>();

  function replace(next: ReviewState) {
    state = next;
    for (const listener of listeners) listener();
  }

  function set(patch: Partial<ReviewState>) {
    replace({ ...state, ...patch });
  }

  function run<T>(work: (epoch: object) => Promise<T>) {
    const epoch = active;
    if (!epoch || state.loading) return;
    set({ loading: true, failure: undefined, draftFailure: undefined, notice: undefined });
    if (active !== epoch) return;
    return work(epoch).finally(() => {
      if (epoch === active) set({ loading: false });
    });
  }

  async function request(epoch: object, action: GitReviewAction, file?: ReviewFile, input?: BranchInput) {
    if (active !== epoch) return;
    const answer = await files.review(file, state.snapshot ?? null, action);
    if (active !== epoch) return;
    if (!answer.ok || (state.snapshot && state.snapshot !== answer.snapshot)) {
      const error = answer.ok ? "conflict" : answer.error;
      set(input ? { draftFailure: { input, error } } : { failure: error });
      return;
    }
    const available = new Set(answer.recipients.map(item => item.assignmentUuid));
    set({
      snapshot: answer.snapshot, seats: answer.recipients,
      recipients: state.recipients.filter(id => available.has(id)),
    });
    return answer.result;
  }

  async function drafts(epoch: object, append = false) {
    const before = append ? state.older ?? undefined : undefined;
    const result = await request(epoch, { kind: "list", before });
    if (active !== epoch || !result) return;
    if (result.kind !== "drafts") {
      set({ failure: "unavailable" });
      return;
    }
    const seen = new Set(result.items.map(item => item.message.messageId));
    const items = append ? [...state.drafts.filter(item => !seen.has(item.message.messageId)), ...result.items] : result.items;
    if (append && result.before !== null && (before === undefined || result.before >= before || items.length <= state.drafts.length)) {
      set({ failure: "unavailable" });
      return;
    }
    set({ drafts: items, older: result.before });
  }

  async function catalog(epoch: object, before?: number) {
    const result = await request(epoch, { kind: "reviews", before });
    if (active !== epoch || result?.kind !== "reviews") return;
    const previous = before ? state.catalog : state.catalog.filter(item => item.current.reviewUid === state.current?.reviewUid &&
      !result.items.some(row => row.current.reviewUid === item.current.reviewUid));
    set({ catalog: mergeCatalog(previous, result.items), earlier: result.before });
  }

  async function threads(epoch: object, page: ReviewPage = { kind: "threads", after: 0 }, update = false) {
    const current = state.current;
    if (!current) return;
    const result = await request(epoch, { kind: "review", reviewUid: current.reviewUid, page });
    if (active !== epoch || result?.kind !== "review" || !sameRound(state.current, current)) return;
    const { review, items } = result;
    const changed = !sameRound(current, review.current);
    const patch: Partial<ReviewState> = {
      current: review.current,
      catalog: [review, ...state.catalog.filter(row => row.current.reviewUid !== current.reviewUid)],
    };
    if (changed) {
      threadPages.clear();
      patch.selected = new Map();
      patch.openThread = undefined;
      patch.threads = [];
      patch.next = undefined;
    }
    if (items.kind === "threads") {
      const byThread = new Map(items.rows.map(row => [row.root.revision.threadId, row]));
      for (const id of byThread.keys()) threadPages.set(id, page.after);
      if (update && !changed) {
        patch.threads = state.threads.map(row => byThread.get(row.root.revision.threadId) ?? row);
      } else {
        patch.threads = !changed && page.after ? [...state.threads, ...items.rows] : items.rows;
        patch.next = result.next;
      }
      if (!changed && state.openThread) {
        const row = byThread.get(state.openThread.thread.root.revision.threadId);
        if (row) patch.openThread = { ...state.openThread, thread: row };
      }
    } else if (items.kind === "replies" && !changed && state.openThread) {
      patch.openThread = {
        ...state.openThread, replies: page.after ? [...state.openThread.replies, ...items.rows] : items.rows, next: result.next,
      };
    }
    set(patch);
  }

  function published(round = state.current) {
    return state.catalog.find(item => item.current.reviewUid === round?.reviewUid);
  }

  function canWrite() {
    const review = published();
    return state.ready && !!state.snapshot && !state.loading && !state.publication &&
      (!review || (review.snapshot === state.snapshot && sameRound(review.current, state.current)));
  }

  function inputHere(input: BranchInput) {
    return input.comparison === comparison && input.snapshot === state.snapshot && sameRound(input.round, state.current);
  }

  function createInput(location: ReviewLocation, edit?: ReviewDraft, extend = false) {
    if (!canWrite() || !state.snapshot) return;
    const all = inputs.getSnapshot().filter((input): input is BranchLineInput => !!input.location);
    const previous = extend ? all.find(input => input.id === lastPick && inputHere(input) && !input.edit &&
      input.location.file === location.file && input.location.side === location.side) : undefined;
    const origin = previous?.origin ?? location.first;
    const target = previous ? { ...location, first: Math.min(origin, location.first), end: Math.max(origin + 1, location.end) } : location;
    const existing = previous ?? all.find(input => inputHere(input) &&
      (edit ? input.edit?.message.messageId === edit.message.messageId
        : !input.edit && sameLocation(input.location, target)));
    if (existing && (!previous || attempts.drafts.has(existing.id))) return existing;
    const file = files.getSnapshot().files.find(item => item.key === location.file);
    if (!file) return;
    const input: BranchLineInput = existing ? { ...existing, location: target } : {
      id: crypto.randomUUID(), comparison, checkout, path: file.path, snapshot: state.snapshot, round: state.current, location: target, origin,
      edit, body: edit?.body ?? "",
    };
    if (!inputs.put(input)) {
      set({ failure: "inputLimit" });
      return;
    }
    if (!edit) lastPick = input.id;
    return input;
  }

  function replyInput(thread: ReviewThread, edit?: ReviewDraft) {
    const { current, snapshot } = state;
    if (!current || !snapshot || !canWrite()) return;
    const { threadId, anchor } = thread.root.revision;
    const existing = inputs.getSnapshot().find(input => inputHere(input) && input.threadId === threadId &&
      input.edit?.message.messageId === edit?.message.messageId);
    if (existing) return existing;
    const input: BranchReplyInput = {
      id: crypto.randomUUID(), comparison, checkout, path: anchor ? gitName(anchor.path) : "Discussion",
      snapshot, round: current, threadId, edit, body: edit?.body ?? "",
    };
    if (inputs.put(input)) return input;
    set({ failure: "inputLimit" });
  }

  function location(draft: ReviewDraft, listed = files.getSnapshot()) {
    if (draft.isReply) return;
    const local = attempts.locations.get(draft.message.messageId);
    if (local) return local;
    // Before the last page there may still be a second occurrence of the
    // same old path (for example two copies). Resolve only a unique path.
    if (listed.complete) return draftLocation(draft.anchor, listed.files);
  }

  function save(input: BranchInput) {
    if (!inputHere(input) || !canWrite() || !input.body.trim()) return;
    const where = input.location;
    const file = where && files.getSnapshot().files.find(item => item.key === where.file);
    if (where && !file) return;
    const edit = input.edit;
    const content = edit ? { kind: "edit", body: input.body, message: edit.message, expectedVersion: edit.version } as const
      : where ? { kind: "create", side: where.side, first: where.first, end: where.end,
        review: input.round, body: input.body } as const
      : { kind: "replyDraft", current: input.round, threadId: input.threadId, body: input.body } as const;
    const action = attempts.drafts.get(input.id) ?? { ...content, key: crypto.randomUUID() };
    attempts.drafts.set(input.id, action);
    return run(async epoch => {
      const result = await request(epoch, action, file, input);
      if (active !== epoch) return;
      if (result?.kind !== "draft") {
        const error = state.draftFailure?.error;
        if (error && error !== "unavailable" && error !== "denied") attempts.drafts.delete(input.id);
        return;
      }
      const draft = result.draft;
      const current = { reviewUid: draft.message.reviewUid, number: draft.round };
      const selected = new Map(state.selected).set(draft.message.messageId, draft.version);
      if (where) attempts.locations.set(draft.message.messageId, where);
      attempts.drafts.delete(input.id);
      inputs.forget(input.id);
      if (!input.round) inputs.join(comparison, input.snapshot, current);
      set({ current, selected, notice: "saved",
        drafts: [draft, ...state.drafts.filter(item => item.message.messageId !== draft.message.messageId)] });
      return draft;
    });
  }

  function publish() {
    const selected = selectedVersions(state, inputs.getSnapshot(), comparison);
    const { current, snapshot } = state;
    if (!current || !snapshot || (!state.publication && (!canWrite() || !selected.length))) return;
    if (state.publication && state.publication.snapshot !== snapshot) return;
    const action = state.publication?.action ?? {
      kind: "publish", key: crypto.randomUUID(), reviewUid: current.reviewUid, round: current.number, selected,
      recipients: state.recipients.map(assignmentUuid => ({ kind: "agent", assignmentUuid })),
    } satisfies Publication;
    return run(async epoch => {
      const publication = { action, snapshot };
      attempts.publication = publication;
      set({ publication });
      const result = await request(epoch, action);
      if (active !== epoch) return;
      if (result?.kind !== "publication") {
        if (state.failure && state.failure !== "unavailable" && state.failure !== "denied") {
          attempts.publication = undefined;
          set({ publication: undefined });
        }
        return;
      }
      const { id, number, reviewUid, round } = result.publication;
      const current = { reviewUid, number: round };
      const catalog = [{ current, number, snapshot },
        ...state.catalog.filter(item => item.current.reviewUid !== reviewUid)];
      const sent = new Set(action.selected.map(item => item.messageId));
      attempts.publication = undefined;
      set({ current, notice: "published", selected: new Map(), drafts: state.drafts.filter(item => !sent.has(item.message.messageId)),
        publication: undefined, catalog, recipients: [], receiptId: id, receipts: undefined });
      await threads(epoch);
      if (state.openThread) await threads(epoch, {
        kind: "replies", after: 0, threadId: state.openThread.thread.root.revision.threadId,
      });
      if (action.recipients.length) await receipts(epoch, id);
    });
  }

  async function receipts(epoch: object, publicationId: string) {
    const result = await request(epoch, { kind: "deliveries", publicationId });
    if (active === epoch && result?.kind === "deliveries") set({ receipts: result.items });
  }

  function refresh() {
    return run(async epoch => {
      const first = !state.ready;
      const loaded = state.drafts.length;
      await drafts(epoch);
      while (active === epoch && !state.failure && state.older && state.drafts.length < loaded) await drafts(epoch, true);
      if (active !== epoch || state.failure) return;
      await catalog(epoch);
      if (active !== epoch || state.failure) return;
      if (first) {
        const rounds = privateRounds(state);
        const pending = attempts.publication?.action;
        const starting = inputs.getSnapshot().some(input => input.comparison === comparison && input.snapshot === state.snapshot &&
          !input.round && attempts.drafts.get(input.id)?.kind === "create");
        const current = pending ? { reviewUid: pending.reviewUid, number: pending.round }
          : restore ?? (!starting && rounds.size === 1 ? [...rounds.values()][0] : undefined);
        if (current) set({ current });
      }
      if (published()) {
        const selected = state.openThread?.thread.root.revision.threadId;
        const after = selected ? threadPages.get(selected) : undefined;
        await threads(epoch);
        if (after && state.openThread) await threads(epoch, { kind: "threads", after }, true);
        if (state.openThread) await threads(epoch, {
          kind: "replies", after: 0, threadId: state.openThread.thread.root.revision.threadId,
        });
      }
      if (active === epoch && !state.failure) set({ ready: true });
    });
  }

  function select(current?: ReviewRound) {
    if (state.loading || state.publication) return;
    threadPages.clear();
    transition = undefined;
    set({ current, threads: [], next: undefined, openThread: undefined, selected: new Map(),
      receiptId: undefined, receipts: undefined, failure: undefined, draftFailure: undefined });
    if (published()) return run(epoch => threads(epoch));
  }

  function submit(thread: ReviewThread, action: ReviewTransition) {
    const current = state.current;
    const threadId = thread.root.revision.threadId;
    const after = threadPages.get(threadId);
    if (!current || !canWrite() || after === undefined) return;
    const command = { kind: "transition", current, threadId, expectedVersion: thread.version, action } as const;
    const previous = transition;
    const key = previous && sameRound(previous.current, current) && previous.threadId === threadId &&
      previous.expectedVersion === thread.version && JSON.stringify(previous.action) === JSON.stringify(action)
      ? previous.key : crypto.randomUUID();
    transition = { ...command, key };
    return run(async epoch => {
      const result = await request(epoch, { ...command, key });
      if (active !== epoch || !result) return;
      transition = undefined;
      if (result.kind === "decision") await threads(epoch, { kind: "threads", after }, true);
    });
  }

  return {
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => { listeners.delete(listener); };
    },
    getSnapshot: () => state,
    start() {
      const epoch = {};
      active = epoch;
      return () => {
        if (active !== epoch) return;
        active = undefined;
        lastPick = undefined;
        threadPages.clear();
        transition = undefined;
        replace({ ...initial, current: restore, publication: attempts.publication });
      };
    },
    canWrite, inputHere, location, createInput, replyInput, save, publish, refresh, select, submit,
    canOpen(input: BranchInput) {
      if (input.comparison !== comparison || input.snapshot !== state.snapshot) return false;
      const review = published(input.round);
      return !review || (review.snapshot === input.snapshot && sameRound(review.current, input.round));
    },
    pendingDraft: (id: string) => attempts.drafts.has(id),
    discard(input: BranchInput) {
      if (!attempts.drafts.has(input.id)) inputs.forget(input.id);
    },
    older() {
      if (state.older) return run(epoch => drafts(epoch, true));
    },
    earlier() {
      if (state.earlier) return run(epoch => catalog(epoch, state.earlier ?? undefined));
    },
    toggle(draft: ReviewDraft) {
      const selected = new Map(state.selected);
      const { messageId } = draft.message;
      if (selected.get(messageId) === draft.version) selected.delete(messageId);
      else selected.set(messageId, draft.version);
      set({ selected });
    },
    notify(id: string) {
      const recipients = state.recipients.includes(id) ? state.recipients.filter(item => item !== id) : [...state.recipients, id];
      set({ recipients });
    },
    checkDelivery() {
      const id = state.receiptId;
      if (id) return run(epoch => receipts(epoch, id));
    },
    openThread(thread?: ReviewThread) {
      if (state.loading) return;
      set({ openThread: thread ? { thread, replies: [] } : undefined });
      if (thread) return run(epoch => threads(epoch, { kind: "replies", after: 0, threadId: thread.root.revision.threadId }));
    },
    moreThreads() {
      const page = state.next;
      if (page) return run(epoch => threads(epoch, page));
    },
    moreReplies() {
      const page = state.openThread?.next;
      if (page) return run(epoch => threads(epoch, page));
    },
  };
}

export function privateRounds(state: ReviewState) {
  const rounds = new Map<string, ReviewRound>();
  for (const item of state.drafts) if (!state.catalog.some(row => row.current.reviewUid === item.message.reviewUid)) {
    rounds.set(item.message.reviewUid, { reviewUid: item.message.reviewUid, number: item.round });
  }
  return rounds;
}

export type BranchReviewModel = ReturnType<typeof createBranchReview>;
