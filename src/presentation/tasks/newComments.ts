/**
 * The comments that arrived while the reader was elsewhere on the open
 * card. What was seen is one number, the greatest comment seen; it is held
 * while the card is open (`useNewComments`) and kept nowhere.
 */
import { cardRowKey } from "./cardRows";
import { TASK_DETAIL_WORDS, type CommentItem } from "./taskDetailView";

export interface NewComments {
  /** `2 new comments`. */
  words: string;
  /** The first of them, as the card's list knows it (`cardRowKey`). */
  row: string;
}

/** The comments past `seen` that others wrote, or null for none — and
 * before the first answer, when `seen` is null, nothing is new. */
export function unseenBelow(comments: readonly CommentItem[], seen: number | null): NewComments | null {
  if (seen === null) return null;
  const unseen = comments.filter((comment) => comment.n > seen && !comment.mine);
  if (unseen.length === 0) return null;
  return { words: TASK_DETAIL_WORDS.newComments(unseen.length), row: cardRowKey({ kind: "comment", comment: unseen[0] }) };
}

/** What counts as seen now: all of the task's first answer, then every
 * comment that is there while the view stands at the foot. */
export function seenAfter(
  seen: number | null,
  comments: readonly CommentItem[],
  now: { detailsRead: boolean; atFoot: boolean },
): number | null {
  if (!now.detailsRead || (seen !== null && !now.atFoot)) return seen;
  return comments.reduce((most, comment) => Math.max(most, comment.n), seen ?? 0);
}
