import type { GitName, GitReviewFailure, ReviewAssignment, ReviewPost, ReviewProvenance, ReviewSummary, ReviewThread } from "@keepdeck/plugin-api";
import type { ReviewLocation } from "./branchReviewModel";

/** Names a thread across reviews: two of them can stand on one line. */
export type ThreadKey = string;
export const threadKey = (reviewUid: string, threadId: string): ThreadKey => JSON.stringify([reviewUid, threadId]);
export function threadIdOf(key: ThreadKey): string {
  const [, threadId]: string[] = JSON.parse(key);
  return threadId;
}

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
  /** The comparison it was started on. On another one its lines are only a
   * quotation. */
  snapshot: string;
  /** Published replies, read or not, without those deleted. */
  replies: number;
  /** The number of the last one, deleted or not. Absent from a host that does
   * not tell. */
  lastReply?: number;
  /** Read with the page of threads, once for all those of one review. The
   * assignment is undefined while it is not known. */
  review: ReviewSummary & { assignment?: ReviewAssignment | null;
    /** What its latest round compared. Null if that was not recorded. */
    provenance?: ReviewProvenance | null };
  /** Where its root stands in the review, as pages of threads count. */
  at?: number;
};
/** Replies keep their numbers when others are deleted, so what is read, seen
 * or still to come is told by this one and not by how many there are. */
export const lastReplyOf = ({ replies, lastReply }: Pick<DiscussedThread, "replies" | "lastReply">) => lastReply ?? replies;

/** What is left of a comment that its author deleted. */
export const deletedPost = (post: ReviewPost): ReviewPost => ({ ...post, deleted: true, revision: { ...post.revision, body: "" } });
/** Answers why it was not deleted, or nothing once it is. */
export type DeleteComment = (post: ReviewPost) => Promise<GitReviewFailure | undefined>;

/** An unbroken run of a thread's replies. */
export type ThreadReplies = {
  /** The number of its first reply in the thread, from 1. */
  first: number;
  /** The same array until the replies themselves change. */
  rows: readonly ReviewPost[];
  /** There are published replies after the run. */
  more: boolean;
  /** The replies last asked for on this side found no room beside those in
   * view, and nothing was changed. `openReplies` shows them instead of these. */
  full?: "earlier" | "later";
  reading?: boolean;
  failure?: GitReviewFailure;
};
/** An open thread, and the numbers of its replies in view, when there are any. */
export type ShownThread = { key: ThreadKey; first?: number; last?: number };
/** Where a page of replies begins, by which it is read again at once. */
export type ReplyStart = { first: number; start: number; count: number };
export type DiscussionsView = {
  /** Where discussions stand, with their text or without. The same array until
   * one comes, goes or moves. */
  places: readonly ThreadPlace[];
  /** False while there may be discussions that `places` does not have. */
  complete: boolean;
  /** Of one in `places`, whether its text is here or not. */
  closed(key: ThreadKey): boolean;
  /** Its text. Undefined while it is not loaded. */
  thread(key: ThreadKey): DiscussedThread | undefined;
  /** The last reading of it came to nothing. */
  unread(key: ThreadKey): boolean;
  /** Undefined until they are first asked for, and once they were let go. */
  replies(key: ThreadKey): ThreadReplies | undefined;
};

/** The one owner of published threads for the open branch comparison. It
 * reads, limits and clears them; the stream only asks and shows. */
export type InlineDiscussions = {
  subscribe(listener: () => void): () => void;
  /** A new object after every change, the same one in between. */
  getSnapshot(): DiscussionsView;
  /** The open threads, the most needed first. Replies in view are never let
   * go for others. It reads nothing and tells no one: a thread that lost its
   * replies waits for `openReplies`. */
  retainReplies(shown: readonly ShownThread[]): void;
  /** The threads that have a row on the page, the most needed first. The text
   * of each is read, and stays while it has one. */
  drawThreads?(keys: readonly ThreadKey[]): void;
  /** Read again those that could not be read. */
  retryThreads?(): void;
  /** Read the run with reply number `near`, or the one just beside the run
   * held, in its place. The end of the thread when that is not asked for or
   * cannot be found. `page` is where it begins, if this was read elsewhere. */
  openReplies(key: ThreadKey, near?: number, page?: ReplyStart): void;
  /** The page a reply was read with, to open it there again later. */
  replyPage?(key: ThreadKey, number: number): ReplyStart | undefined;
  moreReplies(key: ThreadKey, where: "earlier" | "later"): void;
  /** Read the end of a thread alone. Absent while the host cannot. */
  latestReplies?(key: ThreadKey): void;
  /** The thread was answered or decided from here: read it again. `thread` is
   * how it stands since, when that is known already. */
  changed(key: ThreadKey, thread?: ReviewThread): void;
  /** Hold a thread that was being read in another comparison, whichever page
   * it is on here, and read it again. */
  bring?(key: ThreadKey, item: DiscussedThread): void;
  /** Delete a comment of the person's own. The others keep their places. */
  remove?: DeleteComment;
};

const nothing: DiscussionsView = { places: [], complete: false, closed: () => false, thread: () => undefined, unread: () => false, replies: () => undefined };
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
const openLimit = 128;

/** Open a thread, and fold the one opened longest ago past the limit. */
export function withOpen(open: ReadonlySet<ThreadKey>, key: ThreadKey) {
  const next = new Set(open).add(key);
  const oldest = next.size > openLimit ? next.keys().next() : undefined;
  if (oldest && !oldest.done) next.delete(oldest.value);
  return next;
}

/** Where the replies of a thread stood before they were let go. */
export type ThreadLayout = { height: number; first: number; tops: readonly number[] };
/** A reply and where it stood in the list, or the top of the thread itself. */
export type ReplyStop = { number?: number; top: number };

/** Keep a value, and let go of the one kept longest ago past the limit. That
 * a thread is not loaded does not mean it is gone, so nothing else ends it. */
export function keepRecent<T>(kept: Map<ThreadKey, T>, key: ThreadKey, value: T, limit = openLimit) {
  kept.delete(key);
  kept.set(key, value);
  if (kept.size <= limit) return;
  const oldest = kept.keys().next();
  if (!oldest.done) kept.delete(oldest.value);
}

export function readThread(seen: ThreadReading["seen"], key: ThreadKey, replies: number) {
  keepRecent(seen, key, replies, seenLimit);
}

/** The reply that stood `inside` the room kept for the replies. */
export function stopInside({ first, tops }: ThreadLayout, inside: number): ReplyStop {
  let index = tops.length - 1;
  while (index > 0 && tops[index] > inside) index--;
  return { number: first + index, top: tops[index] - inside };
}

/** Take the replies a thread has when it is first shown as read: nothing
 * recorded earlier says otherwise. */
export function noticeThread(seen: ThreadReading["seen"], key: ThreadKey, { thread }: DiscussionsView) {
  const item = seen.has(key) ? undefined : thread(key);
  if (item) readThread(seen, key, lastReplyOf(item));
}
