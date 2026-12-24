/**
 * The open task's card as rows of one windowed list (task-280) — the way
 * a RecyclerView lays a whole screen out as items of several kinds: what is
 * changed most, the tasks it is linked to, line by line, the brief, the
 * comments' heading, each comment, the sessions it is
 * named in, the activity's toggle, each change or run of changes. The head above the rows and the comment
 * field under them stay put; everything between scrolls as one list, and
 * only what is in view is drawn.
 */
import type { BriefEdit, FeedChange, FeedRun } from "./activity";
import type { CardField } from "./actRefusal";
import { linkRowKey, type CardShown, type LinkRowView, type LinksLineView, type LinksView } from "./linksView";
import type { CommentItem, TaskDetailView } from "./taskDetailView";
import type { TaskSessionsView } from "./taskSessionsView";

export type CardRow =
  /** The status, the assignee and the priority — on a roomy card the other
   * properties too. */
  | { kind: "keys" }
  /** The kinds of tasks it is linked to, and the way to link more. */
  | { kind: "links"; line: LinksLineView }
  /** A line of the kind that is open. */
  | { kind: "link"; link: LinkRowView }
  /** The brief — on a narrow card with the other properties under it. */
  | { kind: "story" }
  /** The comments' heading, and the word for none (null: some). */
  | { kind: "comments"; empty: string | null }
  | { kind: "comment"; comment: CommentItem }
  /** The sessions the task is named in, under their heading. */
  | { kind: "sessions"; view: TaskSessionsView }
  /** The activity's toggle. It is never empty: a task was made. */
  | { kind: "activity" }
  /** One change; `open` when it is an edit of the brief whose earlier
   * version stands under it. */
  | { kind: "change"; change: FeedChange; open: boolean; className: string }
  /** What the edit `key` did to the brief — or, `whole`, the brief as it was
   * before it. */
  | { kind: "brief"; key: string; brief: BriefEdit; whole: boolean; className: string }
  /** A run of edits: its line, which opens and folds them under it. */
  | { kind: "run"; run: FeedRun; open: boolean };

/** The card's rows, in reading order: down to the story alone until the task's
 * details are read — the board has told the rest already — the activity's changes only while it is open. What stands
 * under a line — a run's edits, a brief's earlier version — is there while the
 * line's own row is one of `openLines` (`cardRowKey`); a brief's own row there
 * shows the earlier version whole. `sessions`: null when the task is named in
 * none. */
export function cardRows(
  view: { links: Pick<LinksView, "line" | "rows"> } & Pick<TaskDetailView, "detailsRead" | "comments" | "commentsEmpty" | "changes" | "activity">,
  openLines: ReadonlySet<string>,
  sessions: TaskSessionsView | null,
): CardRow[] {
  const { line, rows } = view.links;
  const top: CardRow[] = [
    { kind: "keys" },
    { kind: "links", line },
    ...rows.map((link): CardRow => ({ kind: "link", link })),
    { kind: "story" },
  ];
  if (!view.detailsRead) return top;
  return [
    ...top,
    { kind: "comments", empty: view.commentsEmpty },
    ...view.comments.map((comment): CardRow => ({ kind: "comment", comment })),
    ...(sessions === null ? [] : [{ kind: "sessions" as const, view: sessions }]),
    { kind: "activity" },
    ...(view.activity.open
      ? view.changes.flatMap((line): CardRow[] => {
          if (line.kind === "change") return changeRows(line, openLines, "");
          const open = openLines.has(runRowKey(line));
          const held = open ? line.changes.flatMap((change) => changeRows(change, openLines, " tasks__log--held")) : [];
          return [{ kind: "run", run: line, open }, ...held];
        })
      : []),
  ];
}

function changeRows(change: FeedChange, openLines: ReadonlySet<string>, held: string): CardRow[] {
  const open = change.brief !== null && openLines.has(changeRowKey(change));
  const line: CardRow = { kind: "change", change, open, className: `tasks__log${held}` };
  return open && change.brief ? [line, { kind: "brief", key: change.key, brief: change.brief, whole: openLines.has(briefRowKey(change.key)), className: `tasks__log-brief${held}` }] : [line];
}

const changeRowKey = (change: FeedChange) => `change:${change.key}`;
const briefRowKey = (key: string) => `brief:${key}`;
const runRowKey = (run: FeedRun) => `run:${run.key}`;

/** The sessions' own row: open in `openLines`, all of them are shown. */
export const SESSIONS_ROW_KEY: CardRow["kind"] = "sessions";

/** The row of the line of links, as `cardRowKey` names it. */
export const LINKS_ROW_KEY = "links";

const STORY_ROW_KEY: CardRow["kind"] = "story";

/** The row of the comment `n`, as `cardRowKey` names it. */
export function commentRowKey(n: number): string {
  return `comment:${n}`;
}

/** The row that `shown` is of, as `cardRowKey` names it; null while it is to
 * be waited for: a task just linked is in the list once the board tells of it,
 * and under the links nothing stands where it will until the task's details
 * are read. */
export function shownRowKey(shown: CardShown, rows: readonly CardRow[], detailsRead: boolean): string | null {
  if (shown.kind === "links" || shown.kind === "hold") {
    const key = shown.kind === "hold" || shown.id === undefined ? LINKS_ROW_KEY : linkRowKey(shown.of, shown.id);
    return rows.some((row) => cardRowKey(row) === key) ? key : null;
  }
  if (!detailsRead) return null;
  return shown.kind === "brief" ? STORY_ROW_KEY : commentRowKey(shown.n);
}

/** A row's identity: its kind, and the comment's number or the
 * change's own key — never the index (a new comment must not hand its height to the toggle). */
export function cardRowKey(row: CardRow): string {
  switch (row.kind) {
    case "link":
      return row.link.key;
    case "comment":
      return commentRowKey(row.comment.n);
    case "change":
      return changeRowKey(row.change);
    case "brief":
      return briefRowKey(row.key);
    case "run":
      return runRowKey(row.run);
    default:
      return row.kind;
  }
}

/** The card's row a refusal of `field` is said in: the one the field stands
 * in; null for what is outside the rows. */
export function refusalRowKey(field: CardField, roomy: boolean): CardRow["kind"] | null {
  switch (field) {
    case "status":
    case "assignee":
    case "priority":
      return "keys";
    case "parent":
    case "subtask":
    case "blocked-by":
    case "blocks":
      return LINKS_ROW_KEY;
    case "label":
    case "artifact":
      return roomy ? "keys" : STORY_ROW_KEY;
    case "title":
    case "comment":
    case "transfer":
      return null;
  }
}

/** Characters a comment's line holds at the card's width — the estimate's
 * guess only; every row is measured the moment it is drawn. */
const COMMENT_CHARS_PER_LINE = 56;
const COMMENT_LINE_PX = 19;
/** A comment tile's who line, padding and the gap under it. */
const COMMENT_FRAME_PX = 46;

/** A brief drawn under its edit: its frame, over its lines. */
const BRIEF_FRAME_PX = 30;

/** A session's line and its piece, two lines of it. */
const SESSION_PX = 62;

const textLines = (text: string) => text.split("\n").reduce((n, line) => n + Math.max(1, Math.ceil(line.length / COMMENT_CHARS_PER_LINE)), 0);

/** A row's first-paint height, corrected by measurement. */
export function cardRowEstimate(row: CardRow): number {
  switch (row.kind) {
    case "keys":
      return 62;
    case "links":
      return 38;
    case "link":
      if (row.link.kind === "progress") return 44;
      return row.link.kind === "task" && row.link.where !== null ? 50 : 34;
    case "story":
      return 260;
    case "comments":
      return 34;
    case "comment":
      return COMMENT_FRAME_PX + textLines(row.comment.body) * COMMENT_LINE_PX;
    case "brief":
      return BRIEF_FRAME_PX + textLines(row.brief.was) * COMMENT_LINE_PX;
    case "sessions":
      return 34 + row.view.rows.length * SESSION_PX;
    case "activity":
      return 36;
    case "change":
    case "run":
      return 24;
  }
}
