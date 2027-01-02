import { sourceFile, type SourceFile } from "@keepdeck/code-kit";
import type {
  GitComparison, GitOperations, GitReviewAccessAction, GitReviewAction, GitReviewFailure, ReviewAnchor, ReviewAssignment, ReviewDecision,
  ReviewDraft, ReviewPage, ReviewPost, ReviewReceipt, ReviewRecipient, ReviewRound, ReviewSummary, ReviewThread, ReviewTransition,
} from "@keepdeck/plugin-api";

type Span = { side: ReviewAnchor["side"]; first: number; end: number; origin: number };
type Delivery = {
  publicationId: string;
  messageId?: string;
  origin?: { round: number; reply: boolean; excerpt: string };
};
// A checkout may retain unfinished text while its comparison and grant are
// discarded. Never retain a GitComparison, a target range or a review key here.
type Unsent = { id: string; path: ReviewAnchor["path"]; body: string };
export class ReviewInputs {
  readonly pending = new Map<string, Unsent>();
  readonly removals = new Set<() => void>();

  forget(id: string) {
    if (this.pending.delete(id)) for (const listener of this.removals) listener();
  }
}
type Pages = Partial<Record<ReviewPage["kind"], ReviewPage | null>>;
type State = {
  open: boolean;
  loading?: boolean;
  failure?: GitReviewFailure;
  snapshot?: string;
  seats: ReviewRecipient[];
  drafts: ReviewDraft[];
  draftCursors: number[];
  olderDrafts?: number | null;
  catalog: ReviewSummary[];
  before?: number | null;
  current?: ReviewRound;
  assignment?: ReviewAssignment | null;
  selected: string[];
  recipients: string[];
  delivery?: Delivery;
  receipts?: ReviewReceipt[];
  deliveryFailure?: GitReviewFailure;
  threads: ReviewThread[];
  thread?: ReviewThread;
  replies: ReviewPost[];
  decisions: ReviewDecision[];
  next: Pages;
  span?: Span;
  edit?: ReviewDraft;
  body: string;
  recovered: Unsent[];
  inputLimit?: "length" | "count";
  notice?: "saved" | "published" | "submitted";
};

const emptyThread = { thread: undefined, replies: [], decisions: [] };
const emptyReview = { ...emptyThread, assignment: undefined, threads: [], next: {}, selected: [], recipients: [], edit: undefined };
const initial: State = {
  ...emptyReview, open: false, seats: [], drafts: [], draftCursors: [], catalog: [], body: "", recovered: [],
};

export function mergeCatalog(existing: ReviewSummary[], incoming: ReviewSummary[]) {
  const seen = new Set(existing.map(item => item.current.reviewUid));
  return [...existing, ...incoming.filter(item => !seen.has(item.current.reviewUid))];
}

export type AssignmentChange = (current: ReviewRound, assignment?: ReviewAssignment | null) => void;
type AssignAction = Extract<GitReviewAction, { kind: "assign" }>;
type Assigned = { latest?: ReviewAssignment | null; epochs: Set<string | null>; pending: number };

/** The latest confirmed assignment of each review, shared by the panels of
 * one checkout. The host never reuses an epoch and only these panels change
 * it, so an epoch already replaced here can only come from a late answer.
 * Keep no roster or draft here, and let the host check every write. */
export class AssignmentChanges {
  readonly listeners = new Set<AssignmentChange>();
  private readonly reviews = new Map<string, Assigned>();

  private review(reviewUid: string) {
    let review = this.reviews.get(reviewUid);
    if (!review) this.reviews.set(reviewUid, review = { epochs: new Set(), pending: 0 });
    return review;
  }

  /** A replaced epoch can only return from an overlapping request. Each
   * open panel keeps its own displayed assignment between requests. */
  async track<T>(reviewUid: string, work: () => Promise<T>, observed?: ReviewAssignment | null) {
    const review = this.review(reviewUid);
    if (observed !== undefined) {
      review.epochs.add(observed?.epoch ?? null);
      if (review.latest === undefined) review.latest = observed;
    }
    review.pending++;
    try {
      return await work();
    } finally {
      if (!--review.pending) this.reviews.delete(reviewUid);
    }
  }

  assign(current: ReviewRound, assignment: ReviewAssignment | null, assignmentUuid: string | null, from: AssignmentChange,
    send: (action: AssignAction) => Promise<ReviewAssignment | undefined>) {
    return this.track(current.reviewUid, async () => {
      const expectedEpoch = assignment?.epoch ?? null;
      const updated = await send({ kind: "assign", current, assignmentUuid, expectedEpoch });
      // A lost response can mean a successful change. Reload before another grant.
      return this.settle(current, expectedEpoch, updated, from);
    }, assignment);
  }

  /** Take an assignment the host reported. Returns the one to show. */
  confirm(reviewUid: string, assignment: ReviewAssignment | null) {
    const review = this.review(reviewUid);
    const epoch = assignment?.epoch ?? null;
    if (!review.epochs.has(epoch)) {
      review.epochs.add(epoch);
      review.latest = assignment;
    }
    return review.latest;
  }

  /** Take the answer to a write. Without an assignment its result is unknown,
   * which casts doubt only on the epoch that write would have replaced. */
  settle(current: ReviewRound, expectedEpoch: string | null, assignment: ReviewAssignment | undefined, from: AssignmentChange) {
    const review = this.review(current.reviewUid);
    if (assignment) this.confirm(current.reviewUid, assignment);
    const epoch = review.latest?.epoch ?? null;
    if (epoch !== (assignment ? assignment.epoch : expectedEpoch)) return review.latest;
    const shown = assignment && review.latest;
    for (const listener of this.listeners) if (listener !== from) listener(current, shown);
    return shown;
  }
}

type Access = {
  catalog: ReviewSummary[];
  before?: number | null;
  selected?: string;
  seats: ReviewRecipient[];
  assignment?: ReviewAssignment | null;
  loading?: boolean;
  failure?: GitReviewFailure;
  revoked?: boolean;
};
const empty: Access = { catalog: [], seats: [] };

/** One explicit visit to the public review catalog. No comparison, draft
 * text or grant operation is retained by this controller. */
type AssignmentAccessAction = Extract<GitReviewAccessAction, { kind: "reviews" | "review" | "assign" }>;

export function createReviewAccess(
  git: Pick<GitOperations, "reviewAccess">, scope: string, changes = new AssignmentChanges(),
) {
  let state = empty;
  let active = false;
  let pending: AssignmentAccessAction | undefined;
  const listeners = new Set<() => void>();
  function set(value: Access) {
    state = value;
    for (const listener of listeners) listener();
  }

  let assignmentRevision = 0;
  const changed: AssignmentChange = (current, assignment) => {
    if (state.selected !== current.reviewUid) return;
    assignmentRevision++;
    const selected = state.catalog.find(item => item.current.reviewUid === state.selected);
    set({ ...state, revoked: false, assignment: selected?.current.number === current.number ? assignment : undefined });
  };

  function request(action: AssignmentAccessAction) {
    if (!active || pending) return;
    if (action.kind === "reviews") return perform(action);
    return changes.track(action.kind === "review" ? action.reviewUid : action.current.reviewUid,
      () => perform(action), action.kind === "assign" ? state.assignment : undefined);
  }

  async function perform(action: AssignmentAccessAction) {
    pending = action;
    const earlier = action.kind === "reviews" && action.before !== undefined;
    set({
      ...(action.kind === "reviews" && !earlier ? empty : state),
      ...(action.kind === "review" && { selected: action.reviewUid }),
      loading: true, assignment: earlier ? state.assignment : undefined, failure: undefined, revoked: false,
    });
    const revision = assignmentRevision;
    const answer = await git.reviewAccess(scope, action)
      .catch(() => ({ ok: false, error: "unavailable" } as const));
    // A revoke can settle after the access panel was closed. A lost
    // receipt also invalidates the old grant in any open comparison.
    const revoked = action.kind === "assign" && answer.ok && answer.result.kind === "assignment" &&
      answer.result.assignment.assignmentUuid === null ? answer.result.assignment : undefined;
    const settled = action.kind === "assign"
      ? changes.settle(action.current, action.expectedEpoch, revoked, changed) : undefined;
    if (pending !== action) return;
    pending = undefined;
    const done = { ...state, loading: false };
    // A refused or lost write is never replayed. Require a fresh read of
    // the round and assignment before exposing another Revoke button.
    if (!answer.ok) return set({
      ...(answer.error === "denied" ? empty : done), assignment: settled, failure: answer.error,
    });
    const { result, recipients: seats } = answer;
    if (action.kind === "reviews" && result.kind === "reviews") {
      return set({ ...done, catalog: mergeCatalog(state.catalog, result.items), before: result.before, seats });
    }
    if (action.kind === "review" && result.kind === "review" && result.review.current.reviewUid === action.reviewUid) {
      const catalog = state.catalog.map(item => item.current.reviewUid === action.reviewUid ? result.review : item);
      const latest = changes.confirm(action.reviewUid, result.assignment);
      return set({ ...done, catalog, seats,
        assignment: revision === assignmentRevision || state.assignment !== undefined ? latest : undefined });
    }
    if (revoked) {
      return set({ ...done, seats, assignment: settled, revoked: settled?.epoch === revoked.epoch });
    }
    set({ ...done, assignment: settled, failure: "conflict" });
  }

  return {
    subscribe(fn: () => void) { listeners.add(fn); return () => { listeners.delete(fn); }; },
    getSnapshot: () => state,
    start() {
      active = true;
      changes.listeners.add(changed);
      void request({ kind: "reviews" });
      return () => { active = false; pending = undefined; state = empty; changes.listeners.delete(changed); };
    },
    refresh() { return request({ kind: "reviews" }); },
    earlier() {
      if (state.before != null) return request({ kind: "reviews", before: state.before });
    },
    select(reviewUid: string) {
      if (state.catalog.some(item => item.current.reviewUid === reviewUid)) {
        return request({ kind: "review", reviewUid, page: { kind: "rounds", after: 0 } });
      }
    },
    revoke() {
      const { selected, assignment, catalog } = state;
      const current = catalog.find(item => item.current.reviewUid === selected)?.current;
      if (current && assignment?.assignmentUuid) {
        return request({ kind: "assign", current, expectedEpoch: assignment.epoch, assignmentUuid: null });
      }
    },
  };
}

export function currentSummary(state: State) {
  return state.catalog.find(item => item.current.reviewUid === state.current?.reviewUid);
}

export function reviewDrafts(state: State) {
  return state.drafts.filter(d => d.message.reviewUid === state.current?.reviewUid && d.round === state.current?.number);
}

function deliveryExcerpt(text: string) {
  const chars = Array.from(text.trim().slice(0, 193));
  return chars.length > 96 ? chars.slice(0, 96).join("") + "…" : chars.join("");
}

function toggle(items: string[], id: string) {
  return items.includes(id) ? items.filter(key => key !== id) : [...items, id];
}

/** One controller per comparison. Never load a snapshot in response to scrolling or focus. */
export function createReview(
  git: Pick<GitOperations, "review">, file: GitComparison, inputs = new ReviewInputs(), changes = new AssignmentChanges(),
) {
  const { pending, removals } = inputs;
  let state: State = { ...initial, recovered: [...pending.values()] };
  let inputId: string | undefined;
  const listeners = new Set<() => void>();
  let attempt = 0;
  const files: Partial<Record<Span["side"], SourceFile>> = {};
  // Open the original and current text separately. An approximate location
  // is never a new address for a draft.
  function currentExcerpt(anchor: ReviewAnchor) {
    const { position, side } = anchor;
    const content = file[side]?.content;
    if (position.kind === "unavailable" || position.kind === "exact" || content?.kind !== "text") return;
    const source = files[side] ??= sourceFile(content.text);
    const lines = position.kind === "moved" ? position.lines : anchor.lines;
    const start = source.starts[lines.start];
    if (start === undefined) return { lines, text: null };
    const stop = source.starts[lines.end] ?? source.text.length;
    return { lines, text: content.text.slice(start, Math.min(start + 8192, stop)), truncated: stop - start > 8192 };
  }
  let previous: { input: string; key: string } | undefined;

  function set(patch: Partial<State>, base = state) {
    state = { ...base, ...patch };
    for (const listener of listeners) listener();
  }

  // A save from an earlier comparison can finish after this one opened.
  // Never import a new editor's live input into the recovered list.
  function pruneRecovered() {
    const recovered = state.recovered.filter(item => pending.has(item.id));
    if (recovered.length !== state.recovered.length) {
      set({ recovered, inputLimit: state.inputLimit === "count" ? undefined : state.inputLimit });
    }
  }

  function forgetInput() {
    if (inputId) inputs.forget(inputId);
    inputId = undefined;
  }

  function body(text: string) {
    // Opening a saved draft doesn't need a slot. Only retain actual edits.
    if (!text || text === state.edit?.body) {
      forgetInput();
    } else {
      if (text.length > 64 * 1024) return set({ inputLimit: "length" });
      if (!inputId && pending.size >= 8) return set({ inputLimit: "count" });
      inputId ??= crypto.randomUUID();
      const path = file[state.span?.side ?? "after"]?.path ?? file.before?.path ?? "";
      pending.set(inputId, { id: inputId, path, body: text });
    }
    set({ body: text, inputLimit: undefined });
  }

  // A retry after a lost receipt must use the exact operation key.
  function key(input: unknown) {
    const value = JSON.stringify(input);
    if (previous?.input !== value) previous = { input: value, key: crypto.randomUUID() };
    return previous.key;
  }

  async function request(id: number, action: GitReviewAction) {
    if (id !== attempt) return;
    const answer = await git.review(file, state.snapshot ?? null, action)
      .catch(() => ({ ok: false, error: "unavailable" } as const));
    if (id !== attempt) return;
    if (!answer.ok || (state.snapshot && state.snapshot !== answer.snapshot)) {
      const reason = answer.ok ? "conflict" : answer.error;
      set(action.kind === "deliveries" ? { deliveryFailure: reason } : { failure: reason });
      return;
    }
    if ("key" in action) previous = undefined;
    const available = new Set(answer.recipients.map(seat => seat.assignmentUuid));
    set({
      snapshot: answer.snapshot, seats: answer.recipients,
      recipients: state.recipients.filter(uuid => available.has(uuid)),
    });
    return answer.result;
  }

  async function run(work: (id: number) => Promise<void>) {
    if (state.loading) return;
    const id = ++attempt;
    set({ loading: true, failure: undefined, notice: undefined });
    try {
      await work(id);
    } finally {
      if (id === attempt) set({ loading: false });
    }
  }

  let assignmentRevision = 0;
  const assignmentChanged: AssignmentChange = (current, assignment) => {
    if (state.current?.reviewUid !== current.reviewUid) return;
    assignmentRevision++;
    set({ assignment: state.current.number === current.number ? assignment : undefined });
  };

  function page(id: number, reviewUid: string, cursor: ReviewPage) {
    return changes.track(reviewUid, () => readPage(id, reviewUid, cursor));
  }

  async function readPage(id: number, reviewUid: string, cursor: ReviewPage) {
    const revision = assignmentRevision;
    const result = await request(id, { kind: "review", reviewUid, page: cursor });
    if (result?.kind !== "review") return;
    const { review, items, next } = result;
    if (state.current?.reviewUid !== reviewUid) return;
    const changed = state.current.number !== review.current.number;
    if (changed && (cursor.kind !== "threads" || cursor.after)) {
      set({ failure: "conflict" });
      return;
    }
    const latest = changes.confirm(reviewUid, result.assignment);
    const patch: Partial<State> = {
      current: review.current,
      assignment: revision === assignmentRevision || state.assignment !== undefined ? latest : undefined,
      catalog: [review, ...state.catalog.filter(item => item.current.reviewUid !== reviewUid)],
      next: { ...state.next, [items.kind]: next },
    };
    if (items.kind === "threads") {
      patch.threads = cursor.after ? [...state.threads, ...items.rows] : items.rows;
      if (changed) patch.selected = [];
    } else if (items.kind === "replies") patch.replies = cursor.after ? [...state.replies, ...items.rows] : items.rows;
    else if (items.kind === "decisions") patch.decisions = cursor.after ? [...state.decisions, ...items.rows] : items.rows;
    set(patch);
  }

  async function list(id: number, draftCursors: number[] = []) {
    const before = draftCursors.length === 0 ? undefined : draftCursors[draftCursors.length - 1];
    const result = await request(id, { kind: "list", before });
    if (result?.kind !== "drafts") {
      // A revoked selection cannot keep showing the previous private page.
      if (id === attempt && (state.failure === "denied" || state.failure === "conflict")) {
        set({ open: state.open, loading: true, failure: state.failure, recovered: [...pending.values()] }, initial);
      }
      return false;
    }
    set({ drafts: result.items, draftCursors, olderDrafts: result.before, selected: [] });
    return true;
  }

  function clearMissingSelection() {
    if (state.current && !currentSummary(state) && !reviewDrafts(state).length) {
      set({ ...emptyReview, current: undefined, delivery: undefined, deliveryFailure: undefined, receipts: undefined });
    }
  }

  function turnDraftPage(direction: "newer" | "older") {
    const { olderDrafts, draftCursors, body, thread, edit } = state;
    if (body.trim() || thread || edit) return;
    if (direction === "older" ? !olderDrafts : !draftCursors.length) return;
    const cursors = direction === "older" && olderDrafts
      ? [...draftCursors, olderDrafts] : draftCursors.slice(0, -1);
    return run(async id => {
      if (await list(id, cursors)) clearMissingSelection();
    });
  }

  async function catalog(id: number, before?: number) {
    const result = await request(id, { kind: "reviews", before });
    if (result?.kind !== "reviews") return;
    const items = before ? state.catalog : [];
    const rows = mergeCatalog(items, result.items);
    // Keep an older public selection visible while reloading its threads.
    // Otherwise the browser displays "New review" with an old UID still set.
    const pinned = currentSummary(state);
    if (pinned && !rows.some(item => item.current.reviewUid === pinned.current.reviewUid)) rows.push(pinned);
    set({ catalog: rows, before: result.before });
  }

  function refresh() {
    return run(async id => {
      set({ assignment: undefined });
      if (!await list(id)) return;
      await catalog(id);
      // A successful draft read can remove the last option for a private
      // review, even when the subsequent public catalog read fails.
      clearMissingSelection();
      if (state.failure) return;
      const current = state.current;
      if (current && currentSummary(state)) {
        set({ ...emptyThread, next: {} });
        await page(id, current.reviewUid, { kind: "threads", after: 0 });
      }
      if (state.delivery && !state.failure) {
        // Refresh closes a thread, so show the report in the review even if
        // the reply from which it was requested is now off the page.
        await receipts(id, { ...state.delivery, messageId: undefined });
      }
    });
  }

  function show() {
    set({ open: true });
    if (!state.snapshot) void refresh();
  }

  function select(current?: ReviewRound, published = true) {
    if (state.loading || state.body.trim()) return;
    set({ ...emptyReview, current, delivery: undefined, receipts: undefined, failure: undefined, notice: undefined });
    if (current && published) return run(id => page(id, current.reviewUid, { kind: "threads", after: 0 }));
  }

  function pick(side: Span["side"], line: number, extend: boolean) {
    if (state.edit || state.thread || (state.loading && state.snapshot)) {
      show();
      return;
    }
    const origin = extend && state.span?.side === side ? state.span.origin : line;
    set({ span: { side, first: Math.min(origin, line), end: Math.max(origin, line) + 1, origin } });
    show();
  }

  function openThread(thread?: ReviewThread) {
    if (state.loading || state.body.trim()) return;
    set({
      ...emptyThread, thread, span: undefined, edit: undefined, next: { threads: state.next.threads },
      ...(state.delivery?.messageId ? { delivery: undefined, receipts: undefined } : {}),
    });
    if (thread) return run(async id => {
      const { threadId, message } = thread.root.revision;
      await page(id, message.reviewUid, { kind: "replies", threadId, after: 0 });
      if (!state.failure) await page(id, message.reviewUid, { kind: "decisions", threadId, after: 0 });
    });
  }

  function save() {
    const { span, thread, current, edit, body } = state;
    if (!body.trim() || !state.snapshot) return;
    const change = edit ? { kind: "edit", body, message: edit.message, expectedVersion: edit.version } as const
      : thread && current ? { kind: "replyDraft", current, threadId: thread.root.revision.threadId, body } as const
      : span ? { kind: "create", side: span.side, first: span.first, end: span.end, review: current, body } as const
      : undefined;
    if (!change) return;
    return run(async id => {
      const result = await request(id, { ...change, key: key(change) });
      if (result?.kind !== "draft") return;
      const { draft } = result;
      const messageId = draft.message.messageId;
      const selected = new Set([...state.selected, messageId]);
      const drafts = [draft, ...state.drafts.filter(d => d.message.messageId !== messageId)];
      // Local saves may fill a page before the first navigation. Get a fresh
      // server cursor instead of dropping a draft from the middle of the list.
      const reload = !edit && (state.olderDrafts === undefined || state.draftCursors.length > 0 || drafts.length > 16);
      forgetInput();
      set({
        inputLimit: undefined, current: { reviewUid: draft.message.reviewUid, number: draft.round },
        body: "", span: undefined, edit: undefined, notice: "saved",
        // The saved draft belongs to the newest page. Its neighbors and
        // cursor are unknown until the list read succeeds.
        ...(reload ? { drafts: [draft], draftCursors: [], olderDrafts: undefined } : { drafts }),
        selected: reload ? [messageId] : [...selected],
      });
      if (reload && await list(id)) {
        // A replayed receipt or drafts saved elsewhere can leave this one off
        // the newest page. The next comment must not go to a hidden review.
        clearMissingSelection();
        set({ selected: reviewDrafts(state).map(d => d.message.messageId).filter(key => selected.has(key)) });
      }
    });
  }

  async function receipts(id: number, delivery: Delivery) {
    set({ delivery, receipts: undefined, deliveryFailure: undefined });
    const answer = await request(id, { kind: "deliveries", publicationId: delivery.publicationId });
    if (answer?.kind === "deliveries") set({ receipts: answer.items });
  }

  function publish() {
    const { current, recipients, snapshot } = state;
    const selected = reviewDrafts(state).filter(d => state.selected.includes(d.message.messageId))
      .map(d => ({ messageId: d.message.messageId, version: d.version }));
    if (!current || !snapshot || !selected.length || state.body.trim()) return;
    const command = {
      kind: "publish", reviewUid: current.reviewUid, round: current.number, selected,
      recipients: recipients.map(assignmentUuid => ({ kind: "agent" as const, assignmentUuid })),
    } as const;
    return run(async id => {
      const result = await request(id, { ...command, key: key(command) });
      if (result?.kind !== "publication") return;
      const delivery = recipients.length ? { publicationId: result.publication.id } : undefined;
      set({
        ...emptyThread, notice: "published", selected: [], recipients: [], edit: undefined,
        // The last private option goes away now, before threads can reload.
        catalog: currentSummary(state) ? state.catalog : [{ current, number: result.publication.number, snapshot }, ...state.catalog],
        delivery, receipts: undefined, deliveryFailure: undefined, next: {},
        drafts: state.drafts.filter(d => !selected.some(item => d.message.messageId === item.messageId)),
      });
      await page(id, current.reviewUid, { kind: "threads", after: 0 });
      if (delivery && !state.failure) await receipts(id, delivery);
    });
  }

  function assign(assignmentUuid: string | null) {
    const { current, assignment, seats } = state;
    if (!current || !currentSummary(state) || assignment === undefined) return;
    if (assignmentUuid && !seats.some(seat => seat.assignmentUuid === assignmentUuid)) return;
    return run(async id => {
      const updated = await changes.assign(current, assignment, assignmentUuid, assignmentChanged, async action => {
        const result = await request(id, action);
        return result?.kind === "assignment" ? result.assignment : undefined;
      });
      if (id === attempt) set({ assignment: updated });
    });
  }

  function submit(action: ReviewTransition) {
    const { current, thread } = state;
    if (!current || !thread || state.body.trim()) return;
    const command = {
      kind: "transition", current, threadId: thread.root.revision.threadId, expectedVersion: thread.version, action,
    } as const;
    return run(async id => {
      const result = await request(id, { ...command, key: key(command) });
      if (result?.kind !== "decision") return;
      set({
        ...emptyThread, next: {}, notice: "submitted", selected: [],
        ...(state.delivery?.messageId ? { delivery: undefined, receipts: undefined } : {}),
      });
      await page(id, current.reviewUid, { kind: "threads", after: 0 });
    });
  }

  async function roundRequest(snapshot: string, action: Extract<GitReviewAction, { kind: "previewRound" | "confirmRound" }>) {
    const { current, loading, body } = state;
    if (loading || body.trim() || snapshot !== state.snapshot ||
        current?.reviewUid !== action.current.reviewUid || current.number !== action.current.number) {
      return { ok: false, error: "conflict" } as const;
    }
    return git.review(file, snapshot, action);
  }

  return {
    subscribe(fn: () => void) {
      listeners.add(fn);
      if (listeners.size === 1) {
        changes.listeners.add(assignmentChanged);
        removals.add(pruneRecovered);
        pruneRecovered();
      }
      return () => {
        listeners.delete(fn);
        if (!listeners.size) {
          changes.listeners.delete(assignmentChanged);
          removals.delete(pruneRecovered);
        }
      };
    },
    getSnapshot: () => state,
    pick, show, save, openThread, select, publish, assign, submit, refresh, currentExcerpt, turnDraftPage, roundRequest,
    close() { set({ open: false }); },
    body,
    discardRecovered(id: string) {
      if (!state.recovered.some(item => item.id === id)) return;
      inputs.forget(id);
      if (!listeners.size) pruneRecovered();
    },
    edit(edit?: ReviewDraft) {
      forgetInput();
      set({ span: undefined, edit, body: edit?.body ?? "", inputLimit: undefined });
    },
    toggleDraft(id: string) { set({ selected: toggle(state.selected, id) }); },
    toggleRecipient(id: string) {
      if (!state.loading && state.seats.some(seat => seat.assignmentUuid === id)) {
        set({ recipients: toggle(state.recipients, id) });
      }
    },
    more(cursor: ReviewPage) {
      const current = state.current;
      if (current) return run(id => page(id, current.reviewUid, cursor));
    },
    earlier() { if (state.before) return run(id => catalog(id, state.before ?? undefined)); },
    check(post?: ReviewPost) {
      const target = post ? post.publicationId && {
        publicationId: post.publicationId, messageId: post.revision.message.messageId,
        origin: {
          round: post.revision.round,
          reply: state.replies.includes(post),
          excerpt: deliveryExcerpt(post.revision.body),
        },
      } : state.delivery;
      if (target) return run(id => receipts(id, target));
    },
  };
}

export type ReviewModel = ReturnType<typeof createReview>;
