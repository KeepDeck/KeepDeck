/**
 * The open task's card as rows of one windowed list (task-280) — the way
 * a RecyclerView lays a whole screen out as items of several kinds: the
 * story with its properties, the comments' heading, each comment, the
 * activity's toggle, each change or run of changes. The head above the rows and the comment
 * field under them stay put; everything between scrolls as one list, and
 * only what is in view is drawn.
 */
import type { FeedChange, FeedRun } from "./activity";
import type { CommentItem, TaskDetailView } from "./taskDetailView";

export type CardRow =
  /** The brief and the task's properties — one block, side by side when
   * the card is wide. */
  | { kind: "story" }
  /** The comments' heading, and the word for none (null: some). */
  | { kind: "comments"; empty: string | null }
  | { kind: "comment"; comment: CommentItem }
  /** The activity's toggle. It is never empty: a task was made. */
  | { kind: "activity" }
  | { kind: "change"; change: FeedChange; className: string }
  /** A run of edits: its line, which opens and folds them under it. */
  | { kind: "run"; run: FeedRun; open: boolean };

/** The card's rows, in reading order: the story alone until the task's
 * details are read, the activity's changes only while it is open, and those of
 * a run only while it is one of `openRuns`. */
export function cardRows(
  view: Pick<TaskDetailView, "detailsRead" | "comments" | "commentsEmpty" | "changes" | "activity">,
  openRuns: ReadonlySet<string>,
): CardRow[] {
  if (!view.detailsRead) return [{ kind: "story" }];
  return [
    { kind: "story" },
    { kind: "comments", empty: view.commentsEmpty },
    ...view.comments.map((comment): CardRow => ({ kind: "comment", comment })),
    { kind: "activity" },
    ...(view.activity.open
      ? view.changes.flatMap((line): CardRow[] => {
          if (line.kind === "change") return [{ kind: "change", change: line, className: "tasks__log" }];
          const open = openRuns.has(line.key);
          const held = open ? line.changes.map((change): CardRow => ({ kind: "change", change, className: "tasks__log tasks__log--held" })) : [];
          return [{ kind: "run", run: line, open }, ...held];
        })
      : []),
  ];
}

/** The row of the comment `n`, as `cardRowKey` names it. */
export function commentRowKey(n: number): string {
  return `comment:${n}`;
}

/** A row's identity: its kind, and the comment's number or the
 * change's own key — never the index (a new comment must not hand its height to the toggle). */
export function cardRowKey(row: CardRow): string {
  switch (row.kind) {
    case "comment":
      return commentRowKey(row.comment.n);
    case "change":
      return `change:${row.change.key}`;
    case "run":
      return `run:${row.run.key}`;
    default:
      return row.kind;
  }
}

/** Characters a comment's line holds at the card's width — the estimate's
 * guess only; every row is measured the moment it is drawn. */
const COMMENT_CHARS_PER_LINE = 56;
const COMMENT_LINE_PX = 19;
/** A comment tile's who line, padding and the gap under it. */
const COMMENT_FRAME_PX = 46;

/** A row's first-paint height, corrected by measurement. */
export function cardRowEstimate(row: CardRow): number {
  switch (row.kind) {
    case "story":
      return 320;
    case "comments":
      return 34;
    case "comment": {
      const lines = row.comment.body.split("\n").reduce((n, line) => n + Math.max(1, Math.ceil(line.length / COMMENT_CHARS_PER_LINE)), 0);
      return COMMENT_FRAME_PX + lines * COMMENT_LINE_PX;
    }
    case "activity":
      return 36;
    case "change":
    case "run":
      return 24;
  }
}
