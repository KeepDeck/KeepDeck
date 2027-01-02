import type {
  GitReviewAccessAction, GitReviewAction, GitReviewFailure, GitReviewInput, GitReviewResult, ReviewAnchor, ReviewDraft, ReviewMessage, ReviewPage, ReviewPost, ReviewReceipt,
  ReviewAssignment, ReviewRecipient, ReviewRound, ReviewSummary, ReviewThread, ReviewTransition,
} from "@keepdeck/plugin-api";
import { createBranchReviewNotifications, noticeRecipients, ReviewNotificationMemory } from "./branchReviewNotifications";
import { BranchReviewInputStorage } from "./branchReviewInputStorage";
import { gitName } from "./names";
import { mergeCatalog, type AssignmentChange, type AssignmentChanges } from "./reviewModel";
import { notificationText, notificationTextFits } from "./reviewNotificationMessage";
import { reviewPathKey, type BranchReviewFiles, type ReviewFile } from "./branchReviewFiles";
import { deletedPost } from "./branchReviewThreads";

export type ReviewLocation = { file: string; side: ReviewAnchor["side"]; first: number; end: number };
export type TextSelection = { start: number; end: number; direction: HTMLTextAreaElement["selectionDirection"] };
type Input = {
  id: string;
  comparison: string;
  checkout: string;
  path: string;
  snapshot: string;
  round?: ReviewRound;
  edit?: NonNullable<GitReviewInput["edit"]>;
  body: string;
  quote?: string;
  restored?: boolean;
  repositioned?: true;
  discardRequested?: true;
  /** Post reply was asked for and its outcome is not known yet. The reply
   * stays here, with its keys, whatever the recovery on disk says. Once
   * `edit` is set the host holds it as that draft. */
  posting?: true;
  /** Its field had the focus when the list let it go. */
  focused?: boolean;
  storage?: GitReviewFailure | "writing" | "stored" | "discarding";
  caret?: TextSelection;
};
export type BranchLineInput = Input & { location: ReviewLocation; origin: number; threadId?: undefined };
export type BranchReplyInput = Input & { location?: undefined; threadId: string; round: ReviewRound };
export type BranchInput = BranchLineInput | BranchReplyInput;
export type TransferSource = { kind: "saved"; draft: ReviewDraft } | { kind: "input"; input: BranchInput };
export type TransferDestination = {
  location: ReviewLocation;
  path: string;
  quote: string;
  origin: number;
};

export function transferThread(source: TransferSource) {
  if (source.kind === "input") return source.input.threadId;
  if (source.draft.isReply) return source.draft.threadId;
}

export function sameRound(a?: ReviewRound, b?: ReviewRound) {
  return a?.reviewUid === b?.reviewUid && a?.number === b?.number;
}

export function sameLocation(a: ReviewLocation, b: ReviewLocation) {
  return a.file === b.file && a.side === b.side && a.first === b.first && a.end === b.end;
}

/** Use the same checkout identity for every team that opens this worktree. */
export function reviewInputCheckout(workspace: string, checkoutId: string | undefined, target: string) {
  return checkoutId ? JSON.stringify([workspace, checkoutId]) : target;
}

export class BranchReviewInputs {
  private entries: readonly BranchInput[] = [];
  private readonly listeners = new Set<() => void>();
  private readonly stores = new Map<string, BranchReviewInputStorage>();
  private readonly writes = new Map<string, symbol>();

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
    if (index < 0 && this.entries.filter(item => item.checkout === input.checkout).length >= 8) return false;
    this.set(index < 0 ? [...this.entries, input] : this.entries.map(item => item.id === input.id ? input : item));
    return true;
  }

  forget(id: string) {
    this.writes.delete(id);
    this.set(this.entries.filter(input => input.id !== id));
  }

  writer(checkout: string) {
    const saved = this.stores.get(checkout);
    if (saved) return saved;
    const writer = new BranchReviewInputStorage();
    this.stores.set(checkout, writer);
    return writer;
  }

  writing(input: BranchInput, status: "writing" | "discarding") {
    const attempt = Symbol();
    this.writes.set(input.id, attempt);
    input.storage = status;
    this.set([...this.entries]);
    return (outcome: BranchInput["storage"]) => {
      if (this.writes.get(input.id) !== attempt) return;
      this.writes.delete(input.id);
      input.storage = outcome;
      this.set([...this.entries]);
    };
  }

  restore(items: readonly GitReviewInput[], checkout: string, snapshot: string | undefined, comparison: string) {
    const disk = new Map(items.map(item => [item.id, item]));
    const retired: string[] = [];
    const retained = this.entries.filter(input => {
      if (input.checkout !== checkout || input.posting || (input.storage !== "stored" && !input.discardRequested) || disk.has(input.id)) return true;
      retired.push(input.id);
      return false;
    });
    const byId = new Map(retained.map(item => [item.id, item]));
    for (const item of items) {
      const { id, round, placement, edit, ...fields } = item;
      const key = item.snapshot === snapshot ? comparison : "";
      const local = byId.get(id);
      if (local?.checkout === checkout) {
        local.comparison = key;
        if (local.storage === "stored" && !local.round && round) local.round = round;
        continue;
      }
      const base = { ...fields, id, checkout, comparison: key, edit: edit ?? undefined,
        restored: true, storage: "stored" as const };
      if (placement.kind === "line") {
        const { file, side, first, end, origin } = placement;
        byId.set(id, { ...base, round: round ?? undefined, origin, location: { file, side, first, end } });
      } else if (round) {
        byId.set(id, { ...base, round, threadId: placement.threadId });
      }
    }
    this.set([...byId.values()]);
    return retired;
  }

  join(comparison: string, snapshot: string, round: ReviewRound) {
    for (const input of this.entries) {
      if (input.comparison === comparison && input.snapshot === snapshot && !input.round) input.round = round;
    }
    this.set([...this.entries]);
  }
}

type Publication = Extract<GitReviewAction, { kind: "publish" }>;
type DraftAction = Extract<GitReviewAction, { kind: "create" | "edit" | "replyDraft" }>;
type PendingPublication = { snapshot: string; action: Publication };
type PublicationChoice = {
  snapshot: string;
  current: ReviewRound;
  selected: ReadonlyMap<string, number>;
  recipients: ReadonlySet<string>;
  message?: string;
};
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
  inputsReadable: boolean;
  failure?: Failure;
  draftFailure?: { input: BranchInput; error: GitReviewFailure };
  savingInput?: string;
  inputFailure?: GitReviewFailure;
  notice?: "saved" | "published";
  catalog: ReviewSummary[];
  earlier?: number | null;
  current?: ReviewRound;
  assignment?: ReviewAssignment | null;
  drafts: ReviewDraft[];
  older?: number | null;
  past: ReviewDraft[];
  earlierDrafts?: number | null;
  seats: ReviewRecipient[];
  /** The first comments of the loaded threads, in order. A step taken in a
   * thread leaves this list as it is: the status is in `thread` of the model. */
  roots: ReviewPost[];
  next?: ReviewPage | null;
  openThread?: { thread: ReviewThread; replies: ReviewPost[]; next?: ReviewPage | null; tail?: { after: number; start: number } };
  publication?: PendingPublication;
  receiptId?: string;
  receiptRecipients?: Publication["recipients"];
  receipts?: ReviewReceipt[];
  deliveryUpdate?: "checking" | "unavailable";
  discussionUpdate?: "checking" | "unavailable";
};

const initial: ReviewState = {
  loading: false, ready: false, inputsReadable: false, catalog: [], drafts: [], past: [],
  seats: [], roots: [],
};

const withoutReceipt = {
  receiptId: undefined, receiptRecipients: undefined, receipts: undefined,
  deliveryUpdate: undefined, discussionUpdate: undefined,
};

type PathIndex = Record<ReviewAnchor["side"], Map<string, string | undefined>>;
// Discussions whose steps were asked for one by one.
const addressedThreads = 16;
const pathIndexes = new WeakMap<readonly ReviewFile[], PathIndex>();

/** The file with this path on this side. Undefined when several have it. */
export function fileOnPath(files: readonly ReviewFile[], side: ReviewAnchor["side"], path: ReviewAnchor["path"]) {
  let index = pathIndexes.get(files);
  if (!index) {
    index = { before: new Map(), after: new Map() };
    for (const { key, change } of files) for (const side of ["before", "after"] as const) {
      const path = change[side] && reviewPathKey(change[side].path);
      if (path) index[side].set(path, index[side].has(path) ? undefined : key);
    }
    pathIndexes.set(files, index);
  }
  return index[side].get(reviewPathKey(path));
}

export function draftLocation(anchor: ReviewAnchor | null, files: readonly ReviewFile[]): ReviewLocation | undefined {
  const file = anchor && fileOnPath(files, anchor.side, anchor.path);
  if (file) return { file, side: anchor.side, first: anchor.lines.start, end: anchor.lines.end };
}

export function publicationDrafts(state: Pick<ReviewState, "current" | "drafts" | "inputFailure">, inputs: readonly BranchInput[]) {
  const { current } = state;
  if (!current || state.inputFailure) return [];
  const editing = new Set(inputs.map(item => item.edit?.message.messageId));
  return state.drafts.filter(draft => !editing.has(draft.message.messageId) &&
    draft.message.reviewUid === current.reviewUid && draft.round === current.number);
}

export function createBranchReview(
  files: BranchReviewFiles, comparison: string, inputs: BranchReviewInputs, restore: ReviewRound | undefined,
  attempts: ReviewAttempts, checkout: string, changes?: AssignmentChanges, notifications = new ReviewNotificationMemory(),
) {
  const port = files.reviewInputs;
  const { recorded } = files;
  const starting = { ...initial, current: restore, inputsReadable: !port };
  const resume = (): ReviewState => ({ ...starting, publication: attempts.publication });
  let state = resume();
  let active: object | undefined;
  let lifetime: object | undefined;
  let lastPick: string | undefined;
  const threadPages = new Map<string, { after: number; row: ReviewThread }>();
  // Those read from their own place, which belong to no page of the list.
  let addressed: string[] = [];
  let transition: Extract<GitReviewAction, { kind: "transition" }> | undefined;
  let saving: Promise<ReviewDraft | undefined> | undefined;
  let discussionVersion = 0;
  let assignmentRevision = 0;
  let checkingDiscussions = false;
  let checkingDelivery = false;
  const listeners = new Set<() => void>();
  const store = inputs.writer(checkout);

  function replace(next: ReviewState) {
    state = next;
    for (const listener of listeners) listener();
  }

  function set(patch: Partial<ReviewState>) {
    replace({ ...state, ...patch });
  }

  const assignmentChanged: AssignmentChange = (current, assignment) => {
    if (!active || !state.snapshot || state.current?.reviewUid !== current.reviewUid) return;
    assignmentRevision++;
    set({ assignment: sameRound(current, state.current) ? assignment : undefined });
  };

  function run<T>(work: (epoch: object) => Promise<T>, revalidating = false) {
    const epoch = active;
    if (!epoch || (state.loading && !revalidating)) return;
    set(revalidating ? { loading: true, ready: false, failure: undefined, draftFailure: undefined, savingInput: undefined } :
      { loading: true, failure: undefined, draftFailure: undefined, notice: undefined });
    if (active !== epoch) return;
    return work(epoch).finally(() => {
      if (epoch === active) set({ loading: false });
    });
  }

  function loseReviewAccess(failure?: Failure) {
    if (active) active = {};
    threadPages.clear();
    set({ ready: false, loading: false, inputsReadable: false, snapshot: undefined, savingInput: undefined, failure,
      past: [], drafts: [], earlierDrafts: undefined, older: undefined, draftFailure: undefined,
      catalog: [], earlier: undefined, assignment: undefined, roots: [], next: undefined, openThread: undefined, notice: undefined,
      seats: [], ...withoutReceipt, inputFailure: "denied" });
  }

  function accessDenied() {
    return state.failure === "denied" || state.inputFailure === "denied";
  }

  async function request(epoch: object, action: GitReviewAction, file?: ReviewFile, input?: BranchInput,
    binding?: "rebind" | "continue") {
    if (active !== epoch) return;
    const snapshot = binding === "rebind" ? null : state.snapshot ?? null;
    const dispatch = input && (action.kind === "create" || action.kind === "edit" || action.kind === "replyDraft") ? () => {
      if (active !== epoch) return false;
      attempts.drafts.set(input.id, action);
      return true;
    } : undefined;
    const answer = await files.review(file, snapshot, action, dispatch);
    if (active !== epoch) return;
    if (!answer.ok || (snapshot && snapshot !== answer.snapshot)) {
      const error = answer.ok ? "conflict" : answer.error;
      if (error === "denied") loseReviewAccess(error);
      else set(input ? { draftFailure: { input, error } } : { failure: error });
      return;
    }
    if (binding === "continue") return answer.result;
    const changed = state.snapshot && state.snapshot !== answer.snapshot;
    if (changed) threadPages.clear();
    set({
      ...(changed && { drafts: [], older: undefined, assignment: undefined, roots: [], next: undefined,
        openThread: undefined, ...withoutReceipt }),
      snapshot: answer.snapshot, seats: answer.recipients,
    });
    return answer.result;
  }

  async function stored(epoch: object, action: GitReviewAccessAction) {
    const answer = await files.reviewAccess?.(action).catch(() => ({ ok: false, error: "unavailable" }) as const);
    if (active !== epoch || !answer) return;
    if (answer.ok) {
      if (action.kind === "reviews" && !state.snapshot) set({ seats: answer.recipients });
      return answer.result;
    }
    if (answer.error === "denied") loseReviewAccess(answer.error);
    else set({ failure: answer.error });
  }

  async function readDraftPages(epoch: object, previous: ReviewDraft[], before: number | undefined, loaded: number,
    read: (before?: number) => ReturnType<typeof request>, stillCurrent: () => boolean) {
    const items = new Map(previous.map(item => [item.message.messageId, item]));
    let readPage = false;
    let complete = true;
    do {
      const result = await read(before);
      if (active !== epoch) return;
      if (!result || result.kind !== "drafts" || (before !== undefined && result.before !== null &&
        (result.before >= before || !result.items.some(item => !items.has(item.message.messageId))))) {
        if (result) set({ failure: "unavailable" });
        complete = false;
        break;
      }
      for (const item of result.items) {
        items.delete(item.message.messageId);
        items.set(item.message.messageId, item);
      }
      before = result.before ?? undefined;
      readPage = true;
    } while (before !== undefined && items.size < loaded && stillCurrent());
    if (readPage) return { rows: [...items.values()], before: before ?? null, complete };
  }

  async function drafts(epoch: object, append = false, rebind = false) {
    const snapshot = state.snapshot;
    const result = await readDraftPages(epoch, append ? state.drafts : [], append ? state.older ?? undefined : undefined,
      append ? 0 : state.drafts.length, before => request(epoch, { kind: "list", before }, undefined, undefined,
        before === undefined ? (rebind ? "rebind" : undefined) : "continue"), () => state.snapshot === snapshot);
    if (active !== epoch || !result || (rebind && !result.complete)) return;
    set({ drafts: result.rows, older: result.before });
    return result.complete;
  }

  async function catalog(epoch: object, before?: number) {
    const action = { kind: "reviews", before } as const;
    const result = files.reviewAccess ? await stored(epoch, action) : state.snapshot ? await request(epoch, action) : undefined;
    if (active !== epoch || result?.kind !== "reviews") return;
    const previous = before ? state.catalog : state.catalog.filter(item => item.current.reviewUid === state.current?.reviewUid &&
      !result.items.some(row => row.current.reviewUid === item.current.reviewUid));
    set({ catalog: mergeCatalog(previous, result.items), earlier: result.before });
  }

  async function pastDrafts(epoch: object, append = false) {
    const current = recorded ? undefined : published()?.current;
    if (!current || current.number < 2) {
      set({ past: [], earlierDrafts: undefined });
      return;
    }
    const result = await readDraftPages(epoch, append ? state.past : [], append ? state.earlierDrafts ?? undefined : undefined,
      append ? 0 : state.past.length, before => stored(epoch, { kind: "pastDrafts", reviewUid: current.reviewUid, before }),
      () => sameRound(published()?.current, current));
    if (active !== epoch || !result?.complete) return;
    set({ past: result.rows, earlierDrafts: result.before });
  }

  type ReadDiscussion = {
    valid(): boolean;
    read(page: ReviewPage): Promise<GitReviewResult | undefined>;
  };

  async function threads(epoch: object, page: ReviewPage = { kind: "threads", after: 0 }, update = false, loaded = 0,
    background?: ReadDiscussion) {
    const current = state.current;
    if (!current) return;
    const readingAssignment = assignmentRevision;
    if (!background) discussionVersion++;
    const read = (part: ReviewPage, continuation = false) => background ? background.read(part) :
      request(epoch, { kind: "review", reviewUid: current.reviewUid, page: part }, undefined, undefined,
        continuation ? "continue" : undefined);
    const result = await read(page);
    const valid = () => active === epoch && sameRound(state.current, current) && (!background || background.valid());
    if (!valid() || result?.kind !== "review") return;
    if (result.review.current.reviewUid !== current.reviewUid) return;
    let { review, items, next, assignment } = result;
    let changed = !sameRound(current, review.current);
    const pages = new Map<string, { after: number; row: ReviewThread }>();
    let rows: ReviewThread[] = [];
    if (items.kind === "threads") {
      rows = [...items.rows];
      for (const row of rows) pages.set(row.root.revision.threadId, { after: page.after, row });
      let after = page.after;
      while (!changed && rows.length < loaded && next?.kind === "threads") {
        if (next.after <= after) {
          if (!background) set({ failure: "unavailable" });
          return;
        }
        after = next.after;
        const more = await read(next, true);
        if (!valid() || more?.kind !== "review" || more.review.current.reviewUid !== current.reviewUid) return;
        if (more.items.kind !== "threads") {
          set({ failure: "unavailable" });
          return;
        }
        ({ review, items, next, assignment } = more);
        changed = !sameRound(current, review.current);
        if (changed) {
          rows = [];
          pages.clear();
          next = { kind: "threads", after: 0 };
          break;
        }
        for (const row of more.items.rows) {
          const id = row.root.revision.threadId;
          if (pages.has(id)) continue;
          pages.set(id, { after, row });
          rows.push(row);
        }
      }
    }
    const patch: Partial<ReviewState> = {};
    if (readingAssignment === assignmentRevision) patch.assignment = assignment;
    else if (changed) patch.assignment = undefined;
    const first = state.catalog[0];
    if (!first || !sameRound(first.current, review.current) || first.snapshot !== review.snapshot || first.number !== review.number) {
      patch.catalog = [review, ...state.catalog.filter(row => row.current.reviewUid !== current.reviewUid)];
    }
    if (changed) {
      threadPages.clear();
      patch.current = review.current;
      patch.openThread = undefined;
      patch.roots = [];
      patch.next = undefined;
      patch.past = [];
      patch.earlierDrafts = undefined;
    }
    if (items.kind === "threads") {
      if (update && !changed) {
        // The published root is fixed at this comparison. Only its decision
        // and action flags can change without a new review snapshot.
        for (const [id, known] of pages) if (threadPages.has(id)) threadPages.set(id, known);
      } else {
        const more = !changed && page.after > 0;
        if (!more) threadPages.clear();
        for (const [id, known] of pages) threadPages.set(id, known);
        addressed = addressed.filter(id => threadPages.has(id) && !pages.has(id));
        const roots = rows.map(row => row.root);
        patch.roots = more ? [...state.roots, ...roots] : roots;
        patch.next = next;
      }
      if (!changed && state.openThread) {
        const opened = pages.get(state.openThread.thread.root.revision.threadId);
        if (opened) patch.openThread = { ...state.openThread, thread: opened.row };
      }
    } else if (items.kind === "replies" && !changed && page.kind === "replies" && state.openThread?.thread.root.revision.threadId === page.threadId) {
      const { replies, tail } = state.openThread;
      const start = update && tail?.after === page.after ? tail.start : page.after ? replies.length : 0;
      patch.openThread = {
        ...state.openThread, replies: [...replies.slice(0, start), ...items.rows], next, tail: { after: page.after, start },
      };
    }
    set(patch);
    if (items.kind === "threads" && !changed) return rows;
  }

  async function refreshReplies(epoch: object, background?: ReadDiscussion) {
    const opened = state.openThread;
    if (!opened || opened.next) return;
    // Published replies keep their recorded revisions. Check the last page
    // when it has no continuation so newly published replies become reachable.
    await threads(epoch, {
      kind: "replies", after: opened.tail?.after ?? 0, threadId: opened.thread.root.revision.threadId,
    }, true, 0, background);
  }

  function published(round = state.current) {
    return state.catalog.find(item => item.current.reviewUid === round?.reviewUid);
  }

  /** A recorded round is read and decided on, and nothing else. */
  function canWrite() {
    return !recorded && canDecide();
  }

  function canDecide() {
    const review = published();
    return state.ready && files.hasComparison() && !!state.snapshot && !state.loading && !state.publication && state.inputFailure !== "denied" &&
      (!review || (review.snapshot === state.snapshot && sameRound(review.current, state.current)));
  }

  /** A reply names its own review, so it does not need the chosen one. */
  function canReply() {
    return !recorded && state.ready && files.hasComparison() && !!state.snapshot && !state.loading && !state.publication && !accessDenied();
  }

  function replyHere(input: BranchInput): input is BranchReplyInput {
    return !input.location && input.checkout === checkout && input.comparison === comparison && input.snapshot === state.snapshot;
  }

  /** `round` is the review's latest. Once sent, a reply may be asked about
   * after that changed: the host answers for the same keys first, and never
   * takes a new reply for an old round. */
  function canPost(input: BranchInput, round: ReviewRound) {
    return canReply() && replyHere(input) && hasInput(input) && !input.discardRequested &&
      (!!input.posting || (!input.edit && sameRound(input.round, round)));
  }

  function canRetryPublication() {
    return !!state.publication && state.publication.snapshot === state.snapshot &&
      state.ready && files.hasComparison() && !state.loading && !accessDenied();
  }

  function inputHere(input: BranchInput) {
    return input.checkout === checkout && input.comparison === comparison && input.snapshot === state.snapshot &&
      sameRound(input.round, state.current);
  }

  function hasInput(input: BranchInput) {
    return input.checkout === checkout && inputs.getSnapshot().includes(input);
  }

  function remember(input: BranchInput, retry = false) {
    if (input.discardRequested) return;
    if (!port) {
      input.storage = "unavailable";
      return;
    }
    const finish = inputs.writing(input, "writing");
    if (new TextEncoder().encode(input.body).length > 64 * 1024) {
      finish("quotaExceeded");
      return;
    }
    // Capture this keystroke. A Save ahead in the queue can still join the
    // composer to the review it just created.
    const { id, snapshot, body, path, edit, quote } = input;
    const placement: GitReviewInput["placement"] = input.location
      ? { kind: "line", ...input.location, origin: input.origin }
      : { kind: "reply", threadId: input.threadId };
    const epoch = active;
    void store.remember(port, id, () => ({ id, snapshot, round: input.round ?? null, body, path,
      edit: edit ?? null, quote: quote ?? "", placement }), retry).then(error => {
      if (error === "denied" && epoch === active) loseReviewAccess();
      finish(error ?? "stored");
    });
  }

  function quoteAt(location: ReviewLocation, exact = false) {
    const limit = 16 * 1024;
    const content = files.getSnapshot().data.get(location.file)?.comparison?.[location.side]?.content;
    if (content?.kind !== "text") return "";
    let first = 0;
    for (let i = 0; i < location.first; i++) {
      const next = content.text.indexOf("\n", first);
      if (next < 0) return "";
      first = next + 1;
    }
    let end = first;
    let line = location.first;
    while (line < location.end && end < content.text.length && end < first + limit) {
      const next = content.text.indexOf("\n", end);
      end = next < 0 ? content.text.length : next + 1;
      line++;
      if (next < 0) break;
    }
    const quote = content.text.slice(first, Math.min(end, first + limit)).replace(/[\uD800-\uDBFF]$/, "");
    const bytes = new TextEncoder().encode(quote);
    if (exact) return line === location.end && end <= first + limit && bytes.length <= limit ? quote : "";
    return new TextDecoder().decode(bytes.subarray(0, limit), { stream: true });
  }

  function canTransfer(source: TransferSource) {
    const { current } = state;
    if (!current || !published() || !canWrite()) return false;
    if (source.kind === "saved") {
      return state.past.includes(source.draft) && source.draft.message.reviewUid === current.reviewUid;
    }
    const { input } = source;
    return state.inputsReadable && hasInput(input) && input.round?.reviewUid === current.reviewUid &&
      input.round.number < current.number && !input.discardRequested && !input.posting && !attempts.drafts.has(input.id);
  }

  function transferDestination(
    choice: ReviewLocation, previous?: TransferDestination, extend = false,
  ): TransferDestination | undefined {
    const file = files.getSnapshot().files.find(item => item.key === choice.file);
    const origin = extend && previous && previous.location.file === choice.file && previous.location.side === choice.side
      ? previous.origin : choice.first;
    const location = { ...choice, first: Math.min(origin, choice.first), end: Math.max(origin + 1, choice.end) };
    const quote = quoteAt(location, true);
    const path = file?.change[location.side]?.path;
    if (path === undefined || !quote) return;
    return { location, path: gitName(path), quote, origin };
  }

  function confirmTransfer(source: TransferSource, current: ReviewRound, key: string, destination?: TransferDestination) {
    const { snapshot } = state;
    if (!snapshot || !sameRound(state.current, current) || !canTransfer(source)) return;
    const threadId = transferThread(source);
    if (threadId ? !!destination || !findThread(threadId) : !destination || quoteAt(destination.location, true) !== destination.quote) return;
    if (source.kind === "input") {
      const { input } = source;
      const moved = { ...input, snapshot, comparison, round: current, edit: undefined, repositioned: true } as const;
      const next: BranchInput = moved.location && destination ? { ...moved, ...destination } : moved;
      inputs.put(next);
      remember(next);
      return Promise.resolve({ input: next });
    }
    const location = destination?.location;
    const file = location && files.getSnapshot().files.find(item => item.key === location.file);
    const { body } = source.draft;
    let action: DraftAction;
    if (threadId) action = { kind: "replyDraft", current, threadId, body, key };
    else if (location && file) {
      const { side, first, end } = location;
      action = { kind: "create", review: current, side, first, end, body, key };
    } else return;
    return run(async epoch => {
      const result = await request(epoch, action, file);
      if (active !== epoch || result?.kind !== "draft") return;
      const { draft } = result;
      if (location) attempts.locations.set(draft.message.messageId, location);
      addDraft(draft);
      return { draft };
    });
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
    if (existing && (!previous || existing.discardRequested || attempts.drafts.has(existing.id))) return existing;
    const file = files.getSnapshot().files.find(item => item.key === location.file);
    if (!file) return;
    const input: BranchLineInput = existing ? { ...existing, location: target, quote: quoteAt(target) } : {
      id: crypto.randomUUID(), comparison, checkout, path: file.path, snapshot: state.snapshot, round: state.current, location: target, origin,
      edit: edit && { message: edit.message, version: edit.version }, body: edit?.body ?? "",
      quote: edit?.anchor?.quote ?? quoteAt(target),
    };
    if (!inputs.put(input)) {
      set({ failure: "inputLimit" });
      return;
    }
    if (!edit) lastPick = input.id;
    if (input.edit || input.body || input.storage) remember(input);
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
      snapshot, round: current, threadId, edit: edit && { message: edit.message, version: edit.version },
      body: edit?.body ?? "", quote: anchor?.quote,
    };
    if (inputs.put(input)) {
      if (edit) remember(input);
      return input;
    }
    set({ failure: "inputLimit" });
  }

  function answer(thread: ReviewThread, round: ReviewRound) {
    const { snapshot } = state;
    if (!snapshot || !canReply()) return;
    const { threadId, anchor } = thread.root.revision;
    const existing = inputs.getSnapshot().find(input => replyHere(input) && input.threadId === threadId &&
      input.round.reviewUid === round.reviewUid && (!input.edit || input.posting));
    if (existing) return existing;
    const input: BranchReplyInput = {
      id: crypto.randomUUID(), comparison, checkout, path: anchor ? gitName(anchor.path) : "Discussion",
      snapshot, round, threadId, body: "", quote: anchor?.quote,
    };
    if (inputs.put(input)) return input;
    set({ failure: "inputLimit" });
  }

  /** Publish one reply in its own review and round. The host takes a saved
   * draft, so this is two steps with keys of their own: a retry after either
   * repeats it, and a reply is never published twice. */
  function post(input: BranchInput, latest: ReviewRound) {
    if (!canPost(input, latest) || !replyHere(input) || !input.body.trim() || new TextEncoder().encode(input.body).length > 64 * 1024) return;
    const { id, round, threadId, body } = input;
    return run(epoch => {
      set({ savingInput: id });
      return store.save(async () => {
        if (!input.edit) {
          input.posting = true;
          const action = attempts.drafts.get(id) ?? { kind: "replyDraft", current: round, threadId, body, key: "branch-input/" + id } as const;
          const result = await request(epoch, action, undefined, input);
          if (active !== epoch) return;
          if (result?.kind !== "draft") {
            const error = state.draftFailure?.error;
            if (error && error !== "unavailable" && error !== "denied") {
              attempts.drafts.delete(id);
              input.posting = undefined;
            }
            return;
          }
          const { message, version } = result.draft;
          attempts.drafts.delete(id);
          // The text is in the draft now and no longer in the recovery.
          input.edit = { message, version };
          input.storage = undefined;
        }
        const saved = input.edit;
        if (!saved) return;
        const result = await request(epoch, { kind: "publish", key: "branch-post/" + id, reviewUid: round.reviewUid, round: round.number,
          selected: [{ messageId: saved.message.messageId, version: saved.version }], recipients: [] }, undefined, input);
        if (active !== epoch || result?.kind !== "publication") return;
        inputs.forget(id);
        set({ drafts: state.drafts.filter(item => item.message.messageId !== saved.message.messageId) });
        return true;
      }).finally(() => { if (active === epoch) set({ savingInput: undefined }); });
    });
  }

  function location(draft: ReviewDraft, listed = files.getSnapshot()) {
    if (draft.isReply) return;
    const local = attempts.locations.get(draft.message.messageId);
    if (local) return local;
    // Before the last page there may still be a second occurrence of the
    // same old path (for example two copies). Resolve only a unique path.
    if (listed.complete) return draftLocation(draft.anchor, listed.files);
  }

  function addDraft(draft: ReviewDraft) {
    set({
      current: { reviewUid: draft.message.reviewUid, number: draft.round },
      notice: "saved",
      drafts: [draft, ...state.drafts.filter(item => item.message.messageId !== draft.message.messageId)],
    });
  }

  function saveTarget(input: BranchInput) {
    if (!inputHere(input) || !hasInput(input) || !canWrite() || input.discardRequested ||
        (input.repositioned && input.storage !== "stored")) return;
    const file = input.location && files.confirmedFile(input.location.file);
    if (input.location && !file) return;
    return { file };
  }

  function save(input: BranchInput) {
    const target = saveTarget(input);
    if (!target || !input.body.trim() || new TextEncoder().encode(input.body).length > 64 * 1024) return;
    const where = input.location;
    const edit = input.edit;
    const content = edit ? { kind: "edit", body: input.body, message: edit.message, expectedVersion: edit.version } as const
      : where ? { kind: "create", side: where.side, first: where.first, end: where.end,
        review: input.round, body: input.body } as const
      : { kind: "replyDraft", current: input.round, threadId: input.threadId, body: input.body } as const;
    const action = attempts.drafts.get(input.id) ?? { ...content, key: "branch-input/" + input.id };
    const pending = run(epoch => {
      set({ savingInput: input.id });
      return store.save(async () => {
        const result = await request(epoch, action, target.file, input);
        if (active !== epoch) return;
        if (result?.kind !== "draft") {
          const error = state.draftFailure?.error;
          if (error && error !== "unavailable" && error !== "denied") attempts.drafts.delete(input.id);
          return;
        }
        const draft = result.draft;
        const current = { reviewUid: draft.message.reviewUid, number: draft.round };
        if (where) attempts.locations.set(draft.message.messageId, where);
        attempts.drafts.delete(input.id);
        inputs.forget(input.id);
        if (!input.round) inputs.join(comparison, input.snapshot, current);
        addDraft(draft);
        return draft;
      }).finally(() => { if (active === epoch) set({ savingInput: undefined }); });
    });
    if (pending) {
      saving = pending;
      const settled = () => { if (saving === pending) saving = undefined; };
      void pending.then(settled, settled);
    }
    return pending;
  }

  function publish(choice?: PublicationChoice) {
    const { current, snapshot, publication } = state;
    if (!current || !snapshot) return;
    let action: Publication;
    if (publication) {
      if (choice || !canRetryPublication()) return;
      action = publication.action;
    } else {
      if (!choice || !canWrite() || !choice.selected.size) return;
      const selected: Publication["selected"] = [];
      for (const draft of publicationDrafts(state, inputs.getSnapshot())) {
        const { messageId } = draft.message;
        if (choice.selected.get(messageId) === draft.version) selected.push({ messageId, version: draft.version });
      }
      const recipients = noticeRecipients(state.seats, choice.recipients);
      if (snapshot !== choice.snapshot || !sameRound(current, choice.current) ||
        selected.length !== choice.selected.size || !recipients) {
        set({ failure: "conflict" });
        return;
      }
      const message = recipients.length ? notificationText(choice.message ?? "") : undefined;
      if (message !== undefined && !notificationTextFits(message)) return;
      action = { kind: "publish", key: crypto.randomUUID(), reviewUid: current.reviewUid, round: current.number, selected, recipients,
        ...(message !== undefined && { notificationMessage: message }) };
    }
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
      set({ current, assignment: sameRound(state.current, current) ? state.assignment : undefined,
        notice: "published", drafts: state.drafts.filter(item => !sent.has(item.message.messageId)),
        publication: undefined, catalog, ...withoutReceipt, receiptId: id, receiptRecipients: action.recipients });
      return { epoch, id };
    })?.then(confirmed => {
      if (!confirmed || !receiptHere(confirmed.epoch, confirmed.id)) return;
      void checkDiscussions();
      void checkDelivery();
    });
  }

  function receiptHere(epoch: object, id: string) {
    return active === epoch && id === state.receiptId;
  }

  async function readPublished(epoch: object, id: string, action: Extract<GitReviewAction, { kind: "review" | "deliveries" }>) {
    const snapshot = state.snapshot;
    if (!snapshot || !receiptHere(epoch, id)) return;
    const answer = await files.readPublished(snapshot, action);
    if (active !== epoch || snapshot !== state.snapshot) return;
    if (!answer.ok && answer.error === "denied") loseReviewAccess(answer.error);
    if (receiptHere(epoch, id) && answer.ok && answer.snapshot === snapshot) return answer.result;
  }

  async function checkDiscussions() {
    const epoch = active;
    const { receiptId: id, current, discussionUpdate } = state;
    if (!epoch || !id || !current) return;
    if (discussionUpdate !== "checking") set({ discussionUpdate: "checking" });
    if (checkingDiscussions) return;
    checkingDiscussions = true;
    const version = discussionVersion;
    let failed = false;
    const background: ReadDiscussion = {
      valid: () => version === discussionVersion && receiptHere(epoch, id),
      async read(page) {
        if (!background.valid()) return;
        const result = await readPublished(epoch, id, { kind: "review", reviewUid: current.reviewUid, page });
        if (result?.kind === "review" && sameRound(current, result.review.current) && result.items.kind === page.kind) return result;
        failed = true;
      },
    };
    try {
      const roots = await threads(epoch, { kind: "threads", after: 0 }, false, state.roots.length, background);
      if (roots && background.valid()) await refreshReplies(epoch, background);
      if (receiptHere(epoch, id)) {
        set({ discussionUpdate: roots && !failed && background.valid() ? undefined : "unavailable" });
      }
    } finally {
      checkingDiscussions = false;
      if (!receiptHere(epoch, id) && state.discussionUpdate === "checking") void checkDiscussions();
    }
  }

  async function checkDelivery() {
    const epoch = active;
    const { receiptId: id, receiptRecipients, deliveryUpdate } = state;
    if (!epoch || !id || !receiptRecipients?.length) return;
    if (deliveryUpdate !== "checking") set({ deliveryUpdate: "checking" });
    if (checkingDelivery) return;
    checkingDelivery = true;
    try {
      const result = await readPublished(epoch, id, { kind: "deliveries", publicationId: id });
      if (!receiptHere(epoch, id)) return;
      if (result?.kind === "deliveries") set({ receipts: result.items, deliveryUpdate: undefined });
      else set({ deliveryUpdate: "unavailable" });
    } finally {
      checkingDelivery = false;
      if (!receiptHere(epoch, id) && state.deliveryUpdate === "checking") void checkDelivery();
    }
  }

  async function recover(epoch: object) {
    if (!port) return;
    const answer = await store.read(port);
    if (active !== epoch) return;
    if (!answer.ok) {
      if (answer.error === "denied") loseReviewAccess();
      else set({
        inputFailure: answer.error,
        inputsReadable: state.inputsReadable || !!state.snapshot,
      });
      return;
    }
    for (const id of inputs.restore(answer.items, checkout, state.snapshot, comparison)) attempts.drafts.delete(id);
    set({ inputFailure: undefined, inputsReadable: true });
  }

  /** Its snapshot comes with its files. No draft of anyone's is read. */
  function openRecorded() {
    const snapshot = recorded?.snapshot();
    if (snapshot) set({ snapshot });
    return !!snapshot;
  }

  function refresh(listed?: Promise<void>) {
    if (listed && active) {
      active = {};
      set({
        ...(state.discussionUpdate === "checking" && { discussionUpdate: "unavailable" }),
        ...(state.deliveryUpdate === "checking" && { deliveryUpdate: "unavailable" }),
      });
    }
    return run(async epoch => {
      if (listed) await listed;
      if (active !== epoch) return;
      // A replacement file selection can read in parallel with a Save whose
      // old response will be ignored. Read the draft revisions after it settles.
      if (saving) await saving;
      if (active !== epoch) return;
      const snapshot = state.snapshot;
      const first = !snapshot;
      const compared = files.hasComparison() && (recorded ? openRecorded() : await drafts(epoch, false, !!listed));
      if (active !== epoch || state.failure === "denied") return;
      if (port) await recover(epoch);
      else if (compared && !state.inputsReadable) set({ inputFailure: undefined, inputsReadable: true });
      if (active !== epoch || accessDenied()) return;
      await catalog(epoch);
      if (active !== epoch || accessDenied()) return;
      if (first) {
        const rounds = privateRounds(state);
        const pending = attempts.publication?.action;
        const starting = inputs.getSnapshot().some(input => input.comparison === comparison && input.snapshot === state.snapshot &&
          !input.round && attempts.drafts.get(input.id)?.kind === "create");
        const recovered = inputs.getSnapshot().filter(input => input.checkout === checkout && input.restored &&
          input.snapshot === state.snapshot);
        const resumed = recovered[0]?.round;
        const recoverRound = resumed && recovered.every(input => sameRound(input.round, resumed)) &&
          state.catalog.some(item => sameRound(item.current, resumed) && item.snapshot === state.snapshot) ? resumed : undefined;
        const current = pending ? { reviewUid: pending.reviewUid, number: pending.round }
          : restore ?? (!starting && rounds.size === 1 ? [...rounds.values()][0] : recoverRound);
        if (current) set({ current: state.catalog.find(item => item.current.reviewUid === current.reviewUid)?.current ?? current });
      }
      if (published() && compared) {
        await threads(epoch, { kind: "threads", after: 0 }, false, state.roots.length);
        if (active === epoch && !state.failure) await refreshReplies(epoch);
      }
      if (active !== epoch || accessDenied()) return;
      await pastDrafts(epoch);
      if (active === epoch) set({ ready: !!compared && !state.failure });
    }, !!listed);
  }

  function chooseRound(current?: ReviewRound) {
    threadPages.clear();
    transition = undefined;
    set({ current, assignment: undefined, roots: [], next: undefined, openThread: undefined, past: [], earlierDrafts: undefined,
      ...withoutReceipt, failure: undefined, draftFailure: undefined });
  }

  function select(current?: ReviewRound) {
    if (state.loading || state.publication) return;
    chooseRound(current);
    if (published()) return run(async epoch => {
      if (state.ready && state.snapshot) await threads(epoch);
      if (active === epoch && !accessDenied()) await pastDrafts(epoch);
    });
  }

  /** Read what may be done in a thread now. Its review becomes the chosen
   * one: only there are the steps known. `at` is where the thread stands in
   * it, so that one page is enough however many come before. */
  function showSteps(current: ReviewRound, threadId: string, at?: number) {
    if (!state.ready || !state.snapshot || state.loading || state.publication) return;
    const chosen = sameRound(current, state.current);
    if (!chosen) chooseRound(current);
    return run(async epoch => {
      if (!chosen) await threads(epoch);
      const after = threadPages.get(threadId)?.after ?? (at === undefined ? undefined : at - 1);
      if (after !== undefined && active === epoch && !state.failure && (chosen || !findThread(threadId))) {
        const page = { kind: "threads", after } as const;
        const row = (await threads(epoch, page, true))?.find(({ root }) => root.revision.threadId === threadId);
        if (row && active === epoch) {
          if (!threadPages.has(threadId)) addressed.push(threadId);
          threadPages.set(threadId, { after, row });
          if (addressed.length > addressedThreads) threadPages.delete(addressed.splice(0, 1)[0]);
        }
      }
      if (!chosen && active === epoch && !accessDenied()) await pastDrafts(epoch);
    });
  }

  function canOpen(input: BranchInput) {
    if (!state.inputsReadable || !hasInput(input) || input.comparison !== comparison || input.snapshot !== state.snapshot) return false;
    const review = published(input.round);
    return !review || (review.snapshot === input.snapshot && sameRound(review.current, input.round));
  }

  function findThread(threadId: string) {
    return threadPages.get(threadId)?.row;
  }

  async function loadThread(epoch: object, threadId: string) {
    if (!state.roots.length) await threads(epoch);
    while (active === epoch && !state.failure && !findThread(threadId) && state.next?.kind === "threads") {
      const next = state.next;
      await threads(epoch, next);
      if (state.next?.after === next.after) break;
    }
    if (active === epoch) return findThread(threadId);
  }

  async function showThread(epoch: object, threadId: string) {
    const after = threadPages.get(threadId)?.after;
    const thread = after === undefined
      ? await loadThread(epoch, threadId)
      : (await threads(epoch, { kind: "threads", after }, true))?.find(row => row.root.revision.threadId === threadId);
    if (active !== epoch || !thread) return;
    set({ openThread: { thread, replies: [] } });
    await threads(epoch, { kind: "replies", after: 0, threadId });
  }

  function loadTransferThread(source: TransferSource) {
    const threadId = transferThread(source);
    if (threadId && !findThread(threadId) && canTransfer(source)) return run(epoch => loadThread(epoch, threadId));
  }

  function openInputThread(input: BranchReplyInput) {
    if (!canOpen(input) || state.loading || state.publication) return;
    if (!sameRound(state.current, input.round)) chooseRound(input.round);
    return run(epoch => showThread(epoch, input.threadId));
  }

  async function discard(input: BranchInput) {
    if (input.posting && input.edit) {
      // Its text stays in the saved draft, which the next reading lists.
      if (!hasInput(input) || state.loading) return false;
      inputs.forget(input.id);
      void run(epoch => drafts(epoch));
      return true;
    }
    if (!hasInput(input) || attempts.drafts.has(input.id) || input.storage === "discarding" || state.loading) return false;
    // The host can report a revoked grant after SQLite commits the removal.
    // Keep the user's intent until a successful read or discard settles it.
    input.discardRequested = true;
    if (port) {
      const epoch = active;
      const finish = inputs.writing(input, "discarding");
      const error = await store.discard(port, input.id);
      if (error === "denied" && epoch === active) loseReviewAccess();
      finish(error);
      if (error) return false;
    }
    inputs.forget(input.id);
    return true;
  }

  function discardDraft(draft: ReviewDraft) {
    if (!files.reviewAccess || state.publication || ![...state.drafts, ...state.past].includes(draft) ||
      inputs.getSnapshot().some(input => input.edit?.message.messageId === draft.message.messageId)) return;
    return run(async epoch => {
      const { message, version } = draft;
      const result = await stored(epoch, { kind: "discardDraft", message, expectedVersion: version });
      if (active !== epoch || result?.kind !== "draftDiscarded") return;
      attempts.locations.delete(message.messageId);
      set({ drafts: state.drafts.filter(item => item !== draft), past: state.past.filter(item => item !== draft) });
      return true;
    });
  }

  function submit(thread: ReviewThread, action: ReviewTransition) {
    const current = state.current;
    const threadId = thread.root.revision.threadId;
    const after = threadPages.get(threadId)?.after;
    if (!current || !canDecide() || after === undefined) return;
    const command = { kind: "transition", current, threadId, expectedVersion: thread.version, action } as const;
    const previous = transition;
    const key = previous && sameRound(previous.current, current) && previous.threadId === threadId &&
      previous.expectedVersion === thread.version && JSON.stringify(previous.action) === JSON.stringify(action)
      ? previous.key : crypto.randomUUID();
    transition = { ...command, key };
    return run(async epoch => {
      const result = await request(epoch, { ...command, key });
      if (active !== epoch) return;
      // After a conflict show what was decided elsewhere. The failure stays:
      // this step was not taken.
      if (!result && state.failure !== "conflict") return;
      transition = undefined;
      if (result && result.kind !== "decision") return;
      await threads(epoch, { kind: "threads", after }, true);
      // That page belongs to a later round now, and its list starts earlier.
      if (active === epoch && after && !sameRound(state.current, current)) await threads(epoch);
    });
  }

  return {
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => { listeners.delete(listener); };
    },
    getSnapshot: () => state,
    /** A loaded thread as it stands now. Every change to one comes with a new
     * snapshot, so a view of the snapshot reads the current row here. */
    thread: findThread,
    start() {
      const epoch = {};
      active = lifetime = epoch;
      changes?.listeners.add(assignmentChanged);
      return () => {
        if (lifetime !== epoch) return;
        active = lifetime = undefined;
        changes?.listeners.delete(assignmentChanged);
        lastPick = undefined;
        threadPages.clear();
        transition = undefined;
        replace(resume());
      };
    },
    comparisonLost: () => loseReviewAccess(),
    subscribeFile: files.subscribeFile,
    canSave: (input: BranchInput) => !!saveTarget(input),
    notifications: createBranchReviewNotifications(files.reviewAccess, checkout, notifications, () => !!lifetime,
      // A thread names its own review, so it does not need the chosen one.
      topic => !!files.reviewAccess && !!lifetime && !accessDenied() && (topic.threadId !== undefined || sameRound(state.current, topic))),
    recorded, canWrite, canDecide, canRetryPublication, inputHere, location, createInput, replyInput, canReply, canPost, answer, post, save, publish, refresh, select, showSteps, submit, canOpen, openInputThread,
    change(input: BranchInput, body: string) {
      if (!(input.location ? inputHere(input) : replyHere(input)) || input.posting || !hasInput(input) || input.discardRequested || state.savingInput === input.id || attempts.drafts.has(input.id)) return;
      input.body = body;
      remember(input);
    },
    retryInput(input: BranchInput) {
      if (!hasInput(input) || attempts.drafts.has(input.id)) return;
      if (input.discardRequested) return discard(input);
      remember(input, true);
    },
    pendingDraft: (id: string) => attempts.drafts.has(id),
    discard, discardDraft, canTransfer, confirmTransfer, transferDestination, loadTransferThread,
    canDiscardDraft: !!files.reviewAccess,
    morePastDrafts() {
      if (state.earlierDrafts) return run(epoch => pastDrafts(epoch, true));
    },
    older() {
      if (state.older) return run(epoch => drafts(epoch, true));
    },
    earlier() {
      if (state.earlier) return run(epoch => catalog(epoch, state.earlier ?? undefined));
    },
    checkDelivery, checkDiscussions,
    openThread(thread?: ReviewThread) {
      if (state.loading) return;
      if (thread) return run(epoch => showThread(epoch, thread.root.revision.threadId));
      set({ openThread: undefined });
    },
    moreThreads() {
      const page = state.next;
      if (page) return run(epoch => threads(epoch, page));
    },
    /** One deleted through the published discussions is deleted here too. */
    commentDeleted({ reviewUid, messageId }: ReviewMessage) {
      if (!active || state.current?.reviewUid !== reviewUid) return;
      const left = (post: ReviewPost) => post.revision.message.messageId === messageId ? deletedPost(post) : post;
      const leftIn = (thread: ReviewThread) => ({ ...thread, root: left(thread.root) });
      for (const [id, known] of threadPages) threadPages.set(id, { ...known, row: leftIn(known.row) });
      const { openThread } = state;
      set({ roots: state.roots.map(left),
        openThread: openThread && { ...openThread, thread: leftIn(openThread.thread), replies: openThread.replies.map(left) } });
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
