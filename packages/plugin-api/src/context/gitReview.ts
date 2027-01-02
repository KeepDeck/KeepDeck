import type { GitHistoryBase, GitName } from "./gitOperations.ts";

export type ReviewAuthor = { kind: "user" } | { kind: "agent"; assignmentUuid: string };
export type ReviewAssignment = { assignmentUuid: string | null; epoch: string };
export type ReviewRound = { reviewUid: string; number: number };
export type ReviewSummary = { number: number; current: ReviewRound; snapshot: string };
export type ReviewProvenance = {
  kind: "branch" | "direct" | "mergeBase" | "commit" | "staged" | "working" | "againstWorking" | "againstWorkingWithUntracked";
  before: string | null;
  after: string | null;
  base: { oid: string; reference: number[] | null } | null;
  branch: number[] | null;
};
export type ReviewRoundPreview = {
  previous: ReviewProvenance | null;
  proposed: ReviewProvenance | null;
  change: "unchanged" | "continue" | "baseChanged" | "historyChanged" | "baseAndHistoryChanged" | "separate";
};
export type ReviewSpan = { start: number; end: number };
export type ReviewAnchor = {
  path: GitName;
  side: "before" | "after";
  /** Original zero-based line interval, end exclusive. */
  lines: ReviewSpan;
  quote: string;
  position: { kind: "exact" | "moved"; lines: ReviewSpan } | { kind: "ambiguous" | "missing" | "unavailable" };
};
export type ReviewMessage = { reviewUid: string; messageId: string };
export type ReviewDraft = {
  message: ReviewMessage;
  threadId: string;
  isReply?: boolean;
  round: number;
  version: number;
  body: string;
  anchor: ReviewAnchor | null;
};
export type ReviewPost = {
  author: ReviewAuthor;
  /** Its author deleted it. The body is empty, and its place stays. */
  deleted?: boolean;
  revision: ReviewDraft;
  /** Only the author can look up delivery receipts for this publication. */
  publicationId?: string;
};
export type ReviewThread = {
  root: ReviewPost;
  status: "open" | "ready" | "closed";
  /** What closed the thread: its author without checking a fix, or an accepted
   * fix. Absent while it is open, and from a host that does not tell them apart. */
  closure?: "resolved" | "accepted";
  version: number;
  canMarkReady: boolean;
  canDecide: boolean;
  /** The author can close an open thread without judging a fix. */
  canResolve: boolean;
  canReopen: boolean;
};
/** Whose discussions to read: those of a branch against its base, whichever
 * commits their latest round shows, or one review's. */
export type ReviewDiscussionScope =
  | { kind: "branch"; head: string; branch: GitName | null; base: GitHistoryBase }
  /** Reviews that recorded no comparison, so they belong to no branch. */
  | { kind: "unrecorded" }
  | { kind: "review"; reviewUid: string };
/** Where a page of discussions ended. It answers `conflict` once anything has
 * changed: read from the start, since what is new may stand before it. */
export type ReviewDiscussionPlace = { revision: number; review: number; message: number };
/** The same for a page of reviews. */
export type DiscussedReviewPlace = { revision: number; review: number };
export type DiscussedReview = ReviewSummary & {
  /** Who published in it first. */
  author: ReviewAuthor;
  /** Null if nobody was ever assigned. */
  assignment: ReviewAssignment | null;
  /** Its threads that are not closed. */
  open: number;
  /** The comparison of its latest round. Null if it was not recorded. */
  provenance: ReviewProvenance | null;
};
/** The lines a thread was started on. */
export type ReviewDiscussionSpan = Pick<ReviewAnchor, "path" | "side" | "lines">;
/** What a list shows of a thread. */
export type ListedDiscussion = Pick<ReviewThread, "status" | "closure" | "version"> & {
  reviewUid: string;
  threadId: string;
  /** As in `ReviewDiscussion`. */
  at: number;
  author: ReviewAuthor;
  /** The round it was started in. */
  round: number;
  replies: number;
  /** The number of its last reply, deleted or not. */
  lastReply: number;
  /** The comparison the thread was started on. */
  snapshot: string;
  /** Null for a thread on the whole review. */
  span: ReviewDiscussionSpan | null;
  /** Where the comment begins. There is more of it while `cut`. */
  preview: string;
  cut: boolean;
  /** Its author deleted the comment, and the preview is empty. */
  deleted?: boolean;
};
/** Where threads of one review stand, all started on one comparison. */
export type PlacedDiscussions = {
  reviewUid: string;
  number: number;
  snapshot: string;
  threads: { threadId: string; at: number; open: boolean; span: ReviewDiscussionSpan }[];
};
/** A thread in full. */
export type ReviewDiscussion = {
  /** Read without a comparison: no action is offered and no position known. */
  thread: ReviewThread;
  /** Its place in its review. A page of threads after the number before it
   * begins with this one. */
  at: number;
  replies: number;
  /** As in `ListedDiscussion`. */
  lastReply: number;
  snapshot: string;
};
export type ReviewPage =
  | { kind: "threads" | "rounds"; after: number }
  | { kind: "replies" | "decisions"; threadId: string; after: number };
/** The replies right before a place, or the last ones, still in order. */
export type EarlierReplies = { kind: "earlierReplies"; threadId: string; before?: number };
/** Where a page of replies stands in its thread. Read on with `replies` after
 * `end`, or with `EarlierReplies` before `start` while `first` is not 1. */
export type ReplySpan = { first: number; start: number; end: number };
export type ReviewTransition =
  | { kind: "ready" | "accept" | "resolve" | "reopen" }
  | { kind: "return"; explanation: string };
export type ReviewDecision = {
  current: ReviewRound;
  threadId: string;
  version: number;
  author: ReviewAuthor;
  action: ReviewTransition;
};
export type ReviewItems =
  | { kind: "threads"; rows: ReviewThread[] }
  | { kind: "replies"; rows: ReviewPost[] }
  | { kind: "decisions"; rows: ReviewDecision[] }
  | { kind: "rounds"; rows: [number, string][] };
export type ReviewReceipt = {
  recipient: ReviewAuthor;
  status: "pending" | "stopped" | "refused" | "delivered";
};

export type GitReviewAction =
  | { kind: "list"; before?: number }
  | { kind: "pastDrafts"; reviewUid: string; before?: number }
  | { kind: "discardDraft"; message: ReviewMessage; expectedVersion: number }
  /** The user's own published comment. Its text goes for good, and its thread,
   * replies and decisions stay. Asked again it answers the same. */
  | { kind: "deleteComment"; message: ReviewMessage }
  | { kind: "reviews"; before?: number }
  | { kind: "discussions"; of: ReviewDiscussionScope; openOnly?: boolean;
    /** The items come in the same order either way. */
    from?: { after: ReviewDiscussionPlace } | { before: ReviewDiscussionPlace } }
  /** Up to 16 threads met before, each once. One that is gone is left out. */
  | { kind: "discussionsAt"; threads: { reviewUid: string; at: number }[] }
  /** Where the threads of a branch stand, in pages: all of them, or those that
   * moved, closed or opened after the state `since`. Read everything first,
   * and then the changes since the first of those pages. */
  | { kind: "discussionPlaces"; of: ReviewDiscussionScope; since?: number; after?: ReviewDiscussionPlace }
  | { kind: "openDiscussions"; of: ReviewDiscussionScope }
  | { kind: "discussedReviews"; of: ReviewDiscussionScope; after?: DiscussedReviewPlace }
  | { kind: "review"; reviewUid: string; page: ReviewPage }
  | { kind: "create"; key: string; review?: ReviewRound; side: ReviewAnchor["side"]; first: number; end: number; body: string }
  | { kind: "edit"; key: string; message: ReviewMessage; expectedVersion: number; body: string }
  | { kind: "replyDraft"; key: string; current: ReviewRound; threadId: string; body: string }
  | { kind: "assign"; current: ReviewRound; expectedEpoch: string | null; assignmentUuid: string | null }
  | { kind: "present"; key: string; current: ReviewRound }
  | { kind: "previewRound"; current: ReviewRound }
  | { kind: "confirmRound"; key: string; current: ReviewRound }
  | { kind: "transition"; key: string; current: ReviewRound; threadId: string; expectedVersion: number; action: ReviewTransition }
  | { kind: "publish"; key: string; reviewUid: string; round: number; selected: { messageId: string; version: number }[];
    recipients: ReviewAuthor[]; notificationMessage?: string }
  | { kind: "deliveries"; publicationId: string }
  /** With a thread, the recipients are asked about it alone. */
  | { kind: "notify"; current: ReviewRound; threadId?: string; key: string; recipients: ReviewAuthor[]; notificationMessage?: string }
  | { kind: "notificationDeliveries"; notificationId: string }
  | { kind: "retryNotification"; notificationId: string; recipient: ReviewAuthor };

export type GitReviewRoundAction =
  | { kind: "review"; reviewUid: string; page: { kind: "threads"; after: number }
    | Extract<ReviewPage, { threadId: string }> }
  | (Omit<Extract<GitReviewAction, { kind: "transition" }>, "action"> & {
    action: { kind: "accept" | "reopen" } | Extract<ReviewTransition, { kind: "return" }>;
  });

export type GitReviewResult =
  | { kind: "drafts"; items: ReviewDraft[]; before: number | null }
  | { kind: "draft"; draft: ReviewDraft }
  | { kind: "draftDiscarded" }
  | { kind: "commentDeleted" }
  | { kind: "reviews"; items: ReviewSummary[]; before: number | null }
  /** Newest review first, then in the order its threads were published.
   * `open` counts all threads asked for that are not closed, and `next` is
   * where to read on in the same direction. */
  | { kind: "discussions"; open: number; revision: number; reviews: DiscussedReview[]; items: ListedDiscussion[]; next: ReviewDiscussionPlace | null }
  | { kind: "discussionsAt"; reviews: DiscussedReview[]; items: ReviewDiscussion[] }
  /** `left` are the numbers of reviews that compare something else by now.
   * They go before the items are taken. A page may be empty and not the last. */
  | { kind: "discussionPlaces"; open: number; revision: number; left: number[]; items: PlacedDiscussions[]; next: ReviewDiscussionPlace | null }
  /** `revision` grows with every publication, decision, round and assignment. */
  | { kind: "openDiscussions"; open: number; revision: number }
  | { kind: "discussedReviews"; open: number; revision: number; items: DiscussedReview[]; next: DiscussedReviewPlace | null }
  | { kind: "assignment"; assignment: ReviewAssignment }
  | { kind: "review"; review: ReviewSummary; assignment: ReviewAssignment | null; items: ReviewItems; span?: ReplySpan; next: ReviewPage | null }
  | { kind: "publication"; publication: { id: string; reviewUid: string; number: number; round: number } }
  | { kind: "notification"; id: string; delivery?: ReviewReceipt }
  | { kind: "decision"; decision: ReviewDecision }
  | { kind: "round"; current: ReviewRound }
  | { kind: "roundPreview"; preview: ReviewRoundPreview }
  | { kind: "deliveries"; items: ReviewReceipt[] };

export type GitReviewFailure = "quotaExceeded" | "denied" | "invalid" | "missing" | "conflict" | "unavailable";
export type ReviewRecipient = { pane: string; assignmentUuid: string };
export type GitReviewAnswer =
  | { ok: true; snapshot: string; result: GitReviewResult; recipients: ReviewRecipient[] }
  | { ok: false; error: GitReviewFailure };

/** Checkout-scoped operations that need no file comparison. */
export type GitReviewAccessAction =
  | Extract<GitReviewAction, {
    kind: "reviews" | "discussions" | "discussionsAt" | "discussionPlaces" | "openDiscussions" | "discussedReviews" | "pastDrafts" | "discardDraft" | "deleteComment" | "notify" | "notificationDeliveries" | "retryNotification";
  }>
  | { kind: "review"; reviewUid: string; page: { kind: "rounds"; after: 0 }
    | { kind: "replies"; threadId: string; after: number } | EarlierReplies }
  | { kind: "assign"; current: ReviewRound; expectedEpoch: string; assignmentUuid: null };

export type GitReviewAccessAnswer =
  | { ok: true; result: Extract<GitReviewResult, {
    kind: "reviews" | "discussions" | "discussionsAt" | "discussionPlaces" | "openDiscussions" | "discussedReviews" | "review" | "assignment" | "drafts" | "draftDiscarded" | "commentDeleted" | "notification" | "deliveries";
  }>; recipients: ReviewRecipient[] }
  | Extract<GitReviewAnswer, { ok: false }>;
