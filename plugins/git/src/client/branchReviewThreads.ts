import type { GitName, GitReviewFailure, ReviewAssignment, ReviewPost, ReviewSummary, ReviewThread } from "@keepdeck/plugin-api";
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
  /** Read with the page of threads, once for all those of one review. The
   * assignment is undefined while it is not known. */
  review: ReviewSummary & { assignment?: ReviewAssignment | null };
};
/** An unbroken run of a thread's replies. */
export type ThreadReplies = {
  /** The number of its first reply in the thread, from 1. */
  first: number;
  /** The same array until the replies themselves change. */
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
  /** Read the end of a thread alone. Absent while the host cannot. */
  latestReplies?(key: ThreadKey): void;
  /** The thread was answered or decided from here: read it again. */
  changed(key: ThreadKey): void;
};

const nothing: DiscussionsView = { places: [], thread: () => undefined, replies: () => undefined };
export const noDiscussions: InlineDiscussions = {
  subscribe: () => () => {},
  getSnapshot: () => nothing,
  retainReplies() {},
  openReplies() {},
  moreReplies() {},
  changed() {},
};

/** What a person opened and had read, by thread. No text is kept here. */
export type ThreadReading = { open: ReadonlySet<ThreadKey>; seen: Map<ThreadKey, number> };
const seenLimit = 1024;

export function readThread(seen: ThreadReading["seen"], key: ThreadKey, replies: number) {
  seen.delete(key);
  seen.set(key, replies);
  if (seen.size <= seenLimit) return;
  const oldest = seen.keys().next();
  if (!oldest.done) seen.delete(oldest.value);
}

/** Take the replies a thread has when it first appears as read: nothing
 * recorded earlier says otherwise. */
export function noticeThreads(seen: ThreadReading["seen"], { places, thread }: DiscussionsView) {
  for (const { key } of places) {
    const replies = seen.has(key) ? undefined : thread(key)?.replies;
    if (replies !== undefined) readThread(seen, key, replies);
  }
}
