import type { GitName, GitReviewFailure, ReviewPost, ReviewRound, ReviewThread } from "@keepdeck/plugin-api";
import type { ReviewLocation } from "./branchReviewModel";

/** Names a thread across reviews: two of them can stand on one line. */
export type ThreadKey = string;
export const threadKey = (reviewUid: string, threadId: string): ThreadKey => JSON.stringify([reviewUid, threadId]);

export type ThreadPlace = {
  key: ThreadKey;
  path: GitName;
  side: ReviewLocation["side"];
  first: number;
  end: number;
  /** The comparison its lines were counted in. */
  snapshot: string;
};
export type DiscussedThread = {
  thread: ReviewThread;
  /** All published replies, read or not. */
  replies: number;
  review: { number: number; current: ReviewRound };
};
/** An unbroken run of a thread's replies. */
export type ThreadReplies = {
  /** The number of its first reply in the thread, from 1. */
  first: number;
  rows: readonly ReviewPost[];
  /** There are published replies after the run. */
  more: boolean;
  reading?: boolean;
  failure?: GitReviewFailure;
};

export type DiscussionsView = {
  /** The same array until a thread comes, goes or moves. */
  places: readonly ThreadPlace[];
  /** Undefined means not loaded, and says nothing about its status. */
  thread(key: ThreadKey): DiscussedThread | undefined;
  /** Undefined until they are first asked for, and once they were let go. */
  replies(key: ThreadKey): ThreadReplies | undefined;
};

/** The one owner of published threads for the open branch comparison. It
 * reads, limits and clears them; the stream only asks and shows. */
export type InlineDiscussions = {
  subscribe(listener: () => void): () => void;
  /** A new object after every change, the same one in between. */
  getSnapshot(): DiscussionsView;
  /** The threads whose replies must stay, the most needed first. It reads
   * nothing: a thread that lost its replies waits for `openReplies`. */
  retainReplies(keys: readonly ThreadKey[]): void;
  openReplies(key: ThreadKey): void;
  moreReplies(key: ThreadKey, where: "earlier" | "later"): void;
};

const nothing: DiscussionsView = { places: [], thread: () => undefined, replies: () => undefined };
export const noDiscussions: InlineDiscussions = {
  subscribe: () => () => {},
  getSnapshot: () => nothing,
  retainReplies() {},
  openReplies() {},
  moreReplies() {},
};

/** What a person opened and had read, by thread. No text is kept here. */
export type ThreadReading = { open: ReadonlySet<ThreadKey>; seen: Map<ThreadKey, number> };
const seenLimit = 1024;

/** Take the replies a thread has when it first appears as read: nothing
 * recorded earlier says otherwise. */
export function noticeThreads(seen: ThreadReading["seen"], { places, thread }: DiscussionsView) {
  for (const { key } of places) {
    const replies = seen.has(key) ? undefined : thread(key)?.replies;
    if (replies !== undefined) readThread(seen, key, replies);
  }
}

export function readThread(seen: ThreadReading["seen"], key: ThreadKey, replies: number) {
  seen.delete(key);
  seen.set(key, replies);
  if (seen.size <= seenLimit) return;
  const oldest = seen.keys().next();
  if (!oldest.done) seen.delete(oldest.value);
}

export type ThreadPart = { key: string } & (
  | { kind: "reply"; post: ReviewPost; number: number }
  | { kind: "new"; count: number }
  | { kind: "earlier" | "later"; count: number }
  | { kind: "waiting"; height: number }
  | { kind: "foot" }
);
export const replyRow = (row: string, post: ReviewPost) => row + "/reply/" + post.revision.message.messageId;
type PartsInput = { replies?: ThreadReplies; total: number; seen: number; height?: number };

export function estimateThreadPart(part: ThreadPart) {
  switch (part.kind) {
    case "reply": return 72;
    case "waiting": return part.height;
    case "foot": return 40;
    default: return 30;
  }
}

function threadParts(row: string, { replies, total, seen, height }: PartsInput): ThreadPart[] {
  const foot: ThreadPart = { kind: "foot", key: row + "/foot" };
  if (!replies?.rows.length) {
    return total ? [{ kind: "waiting", key: row + "/waiting", height: height ?? Math.min(total, 16) * 72 }, foot] : [foot];
  }
  const { first, rows, more } = replies;
  const parts: ThreadPart[] = [];
  if (first > 1) parts.push({ kind: "earlier", key: row + "/earlier", count: first - 1 });
  const last = first + rows.length - 1;
  rows.forEach((post, index) => {
    const number = first + index;
    if (number === seen + 1) parts.push({ kind: "new", key: row + "/new", count: Math.max(total, last) - seen });
    parts.push({ kind: "reply", key: replyRow(row, post), post, number });
  });
  if (more) parts.push({ kind: "later", key: row + "/later", count: Math.max(total - last, 1) });
  parts.push(foot);
  return parts;
}

/** Keep a thread's rows while nothing in them has changed, so that one
 * thread's news does not lay out the files of the others. */
export function rememberThreadParts() {
  let retained = new Map<string, { input: PartsInput; parts: ThreadPart[] }>();
  return (open: ReadonlyMap<string, PartsInput>) => {
    const next: typeof retained = new Map();
    for (const [row, input] of open) {
      const old = retained.get(row);
      const same = old && old.input.total === input.total && old.input.seen === input.seen && old.input.height === input.height &&
        old.input.replies?.rows === input.replies?.rows && old.input.replies?.first === input.replies?.first &&
        old.input.replies?.more === input.replies?.more;
      next.set(row, same ? old : { input, parts: threadParts(row, input) });
    }
    retained = next;
    return retained;
  };
}
