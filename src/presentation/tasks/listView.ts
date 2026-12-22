/**
 * The tracker's list: a team's tasks in the tracker's one order
 * (`queryView`), as ONE windowed list — a heading per status, then that
 * status's rows, the groups in `BOARD_ORDER`.
 *
 * A folded group keeps its heading in the list (only its rows go): the
 * heading is the toggle that brings them back, and the windowed list may
 * be holding the reader's place on it — a key that vanished would hand
 * that place to a neighbour.
 *
 * An epic stands in the group of its own status, and every task under it
 * stands under it — closed ones too, in the order of the
 * groups and then the tracker's one order — not in the groups of their own
 * statuses (task-297, layout B1). Its own fold, like a group's, hides its
 * tasks and keeps its row.
 *
 * Every row leads with the same gutter, so every row's columns stand on
 * one line whatever it is (task-320): an epic's fold sits in it, a task
 * under an epic the guide down from that fold, any other row nothing.
 */
import type { StatusRingProps } from "@keepdeck/ui-kit/StatusRing";
import type { TaskHead } from "../../ipc/generated/tasks/TaskHead";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import type { TaskView } from "../../ipc/generated/tasks/TaskView";
import { taskByKey, type HeldBoard } from "./boardView";
import { dropStateOf, viewOnScreen, type DragState } from "./rowDrag";
import { compareViewsInStatus, matchesQuery, type TaskQuery } from "./queryView";
import { statusMark, taskRowViewOf, type TaskRowView } from "./taskRowView";
import { BOARD_ORDER, EPIC_FOLD_WORDS, STATUS_LABEL } from "./words";

/** Where an item stands in its group's drawn block — what edges of the
 * group's drop frame it draws: the heading opens it (`top`), or is all
 * of it when no rows show (`whole`); the last row closes it (`bottom`). */
export type GroupEdge = "whole" | "top" | "middle" | "bottom";

export interface ListHeading {
  kind: "head";
  key: string;
  status: TaskStatus;
  label: string;
  count: number;
  folded: boolean;
  ring: StatusRingProps;
  edge: GroupEdge;
}

export interface ListRow {
  kind: "row";
  key: string;
  /** The group it is in — where a drop on it lands. */
  status: TaskStatus;
  line: TaskRowView;
  /** The task open over the list right now. */
  open: boolean;
  className: string;
  edge: GroupEdge;
  /** An epic's own fold — the uid it is kept by — or null for a row that
   * is no epic. */
  fold: { folded: boolean; label: string; uid: string } | null;
  /** What the row's gutter holds: an epic its fold, a task under an epic
   * the guide down from it (`guide-end` the last, where the guide stops),
   * any other row nothing. */
  lead: RowLead;
  /** The gutter's classes, for a lead that is no fold. */
  leadClassName: string;
}

export type RowLead = "fold" | "guide" | "guide-end" | "none";

/** What a row's gutter draws — the list's rows and the row in flight alike. */
export type RowLeadView = Pick<ListRow, "fold" | "lead" | "leadClassName">;

/** The task in flight, drawn as its row: its line and its gutter. */
export interface RowInFlight extends RowLeadView {
  line: TaskRowView;
}

export type ListItem = ListHeading | ListRow;

/** The list's items over the board as its machine publishes it: `tasks`,
 * team `teamId`'s in any order. Every status's heading, always — an empty
 * group with its 0 — and the rows of each open group: its tasks in the
 * order of the team's queue as the board publishes it, each epic with its
 * tasks under it unless the epic is folded (`foldedEpics`, by uid). The
 * query keeps a task under its epic, the epic shown over it whether or not
 * it matches itself; a heading counts every row its group holds, an
 * epic's tasks included, folded or not. */
export function listViewOf(
  tasks: readonly TaskView[],
  board: HeldBoard,
  teamId: string,
  now: number,
  query: TaskQuery,
  folded: ReadonlySet<string>,
  openId: string | null,
  foldedEpics: ReadonlySet<string>,
): ListItem[] {
  const queue = board.teams[teamId]?.queue ?? [];
  const compare = (status: TaskStatus) => compareViewsInStatus(status, board.facts.open, queue);
  const here = new Set(tasks.map((task) => task.head.uid));
  const epicHere = (task: TaskView) => {
    const epic = task.facts.epic === null ? undefined : taskByKey(board, task.facts.epic);
    return epic !== undefined && here.has(epic.head.uid) ? epic : null;
  };
  // An epic's tasks, as the query shows them: by group, then queue order.
  const under = (epic: TaskView) =>
    tasks
      .filter((task) => task.facts.epic === epic.head.id && matchesQuery(task.head, query))
      .sort((a, b) => BOARD_ORDER.indexOf(a.head.status) - BOARD_ORDER.indexOf(b.head.status) || compare(a.head.status)(a, b));
  return BOARD_ORDER.flatMap((status): ListItem[] => {
    const tops = tasks
      .filter((task) => task.head.status === status && epicHere(task) === null)
      .map((task) => ({ task, kids: task.head.kind === "epic" ? under(task) : [] }))
      .filter(({ task, kids }) => matchesQuery(task.head, query) || kids.length > 0)
      .sort((a, b) => compare(status)(a.task, b.task));
    const count = tops.reduce((sum, top) => sum + 1 + top.kids.length, 0);
    const isFolded = folded.has(status);
    const heading: ListHeading = {
      kind: "head",
      key: `head:${status}`,
      status,
      label: STATUS_LABEL[status],
      count,
      folded: isFolded,
      ring: statusMark(status),
      edge: isFolded || count === 0 ? "whole" : "top",
    };
    if (isFolded) return [heading];
    const placed = tops.flatMap(({ task, kids }) => {
      const fold = epicFold(task.head, foldedEpics);
      return [
        { task, lead: fold === null ? ("none" as const) : ("fold" as const), fold },
        ...(fold?.folded ? [] : kids.map((kid, at) => ({ task: kid, lead: at === kids.length - 1 ? ("guide-end" as const) : ("guide" as const), fold: null }))),
      ];
    });
    return [
      heading,
      ...placed.map(({ task, lead, fold }, at) =>
        listRow(taskRowViewOf(task, board, now), status, task.head.id === openId, at === placed.length - 1 ? "bottom" : "middle", lead, fold),
      ),
    ];
  });
}

/** An epic's fold — kept by its uid — or null for a task that is no epic. */
function epicFold(task: Pick<TaskHead, "kind" | "uid">, foldedEpics: ReadonlySet<string>): ListRow["fold"] {
  if (task.kind !== "epic") return null;
  const folded = foldedEpics.has(task.uid);
  return { folded, label: folded ? EPIC_FOLD_WORDS.unfold : EPIC_FOLD_WORDS.fold, uid: task.uid };
}

/** A workspace's folded epics after an epic's chevron, over the board as
 * its machine publishes it: it folds (the latest fold last) or unfolds —
 * and a uid of no epic on the board any more (deleted, gone to another
 * workspace) leaves with the write, so the list never outgrows the board's
 * epics. */
export function epicFoldsAfterOn(folded: readonly string[], uid: string, board: HeldBoard): readonly string[] {
  const epics = new Set(Object.values(board.tasks).flatMap((task) => (task.head.kind === "epic" ? [task.head.uid] : [])));
  const kept = folded.filter((other) => other !== uid && epics.has(other));
  return folded.includes(uid) ? kept : [...kept, uid];
}

/** A gutter's classes: the gutter, and the guide — ending at the last. */
function leadClassName(lead: RowLead): string {
  return [
    "tasks__row-lead",
    (lead === "guide" || lead === "guide-end") && "tasks__row-lead--guide",
    lead === "guide-end" && "tasks__row-lead--end",
  ]
    .filter(Boolean)
    .join(" ");
}

/** The task in flight, drawn as its row, over the board as its machine
 * publishes it: read from the board — not from what the list shows, which
 * a move by someone else (into a folded group, out of the filter) may take
 * it out of mid-drag. Its gutter is a row's, so its columns stand where the
 * row's did: an epic's fold, any other row's empty — a guide in flight
 * would join nothing. Null while nothing flies. */
export function rowInFlightOf(
  drag: DragState,
  board: HeldBoard | null,
  teamId: string | null,
  now: number,
  foldedEpics: ReadonlySet<string>,
): RowInFlight | null {
  if (drag.kind !== "dragging") return null;
  // A task on screen is on a board: none, and there is no task.
  const task = viewOnScreen(board, drag.id, teamId);
  if (!task || board === null) return null;
  const fold = epicFold(task.head, foldedEpics);
  const lead: RowLead = fold === null ? "none" : "fold";
  return { line: taskRowViewOf(task, board, now), fold, lead, leadClassName: leadClassName(lead) };
}

/** An item's identity in the windowed list — a task's id, a heading's
 * status; never an index. */
export function listItemKey(item: ListItem): string {
  return item.key;
}

/** First-paint height guesses: a heading and a one-line row. */
export const LIST_HEAD_ESTIMATE_PX = 30;
export const LIST_ROW_ESTIMATE_PX = 34;

export function listItemEstimate(item: ListItem): number {
  return item.kind === "head" ? LIST_HEAD_ESTIMATE_PX : LIST_ROW_ESTIMATE_PX;
}

/** Whether a list item starts a group — what the pinned heading is
 * pushed out by, and what `headingAt` walks back to. */
export function isListHeading(item: ListItem): item is ListHeading {
  return item.kind === "head";
}

/** A heading's classes: its status's hue, and folded or open. */
export function listHeadingClassName(heading: Pick<ListHeading, "status" | "folded" | "count">): string {
  return [
    "tasks__group",
    `tasks__group--${heading.status}`,
    heading.folded && "tasks__group--folded",
    heading.count === 0 && "tasks__group--empty",
  ]
    .filter(Boolean)
    .join(" ");
}

function listRow(
  line: TaskRowView,
  status: TaskStatus,
  open: boolean,
  edge: GroupEdge,
  lead: RowLead,
  fold: ListRow["fold"],
): ListRow {
  const underEpic = lead === "guide" || lead === "guide-end";
  return {
    kind: "row",
    key: line.id,
    status,
    line,
    open,
    edge,
    fold,
    lead,
    leadClassName: leadClassName(lead),
    // Its status's tone, cancelled, and the open one.
    className: [
      "tasks__row",
      `tasks__row--${line.tone}`,
      line.cancelled && "tasks__row--cancelled",
      open && "tasks__row--open",
      underEpic && "tasks__row--under-epic",
    ]
      .filter(Boolean)
      .join(" "),
  };
}

/** The row the walk moves to from the open one, down (1) or up (-1), and
 * no further than the ends. With no open row in the list (none open, or it
 * is folded or filtered away), down starts at the first row and up at the
 * last.
 * Headings are passed over: a key moves between tasks. */
export function stepRow(items: readonly ListItem[], openId: string | null, step: 1 | -1): string | null {
  const rows = items.filter((item): item is ListRow => item.kind === "row");
  if (rows.length === 0) return null;
  const at = rows.findIndex((row) => row.key === openId);
  if (at < 0) return (step === 1 ? rows[0] : rows[rows.length - 1]).key;
  return rows[Math.min(Math.max(at + step, 0), rows.length - 1)].key;
}

/** A key press as the walk reads it. */
export interface WalkKey {
  /** The PHYSICAL key (`KeyboardEvent.code`): on a Cyrillic layout the J
   * key types "о", and the walk must not depend on the layout. */
  code: string;
  metaKey: boolean;
  ctrlKey: boolean;
  altKey: boolean;
  /** Pressed where text is typed. */
  inField: boolean;
  /** Something else has the arrows: it answered the press, or it is an
   * open picker. */
  taken: boolean;
  /** Pressed in the open task's card. */
  inCard: boolean;
}

/** The keys that walk the list, and which way: J and the down arrow, K and
 * the up arrow — never while a field has the keys (a comment, a label being
 * typed): a chord (with ⌘, Ctrl or Alt) is a shortcut's, a letter in a
 * field is text. The arrows have other owners too: a picker walks its own
 * options by them, and in the card they scroll it. */
export function rowStepOf(key: WalkKey): 1 | -1 | null {
  if (key.metaKey || key.ctrlKey || key.altKey || key.inField) return null;
  switch (key.code) {
    case "KeyJ":
      return 1;
    case "KeyK":
      return -1;
    case "ArrowDown":
      return key.taken || key.inCard ? null : 1;
    case "ArrowUp":
      return key.taken || key.inCard ? null : -1;
    default:
      return null;
  }
}

/** A group's part in a drag in flight — the drag's own rule, asked of the
 * group: the one under the pointer, framed whole (each item draws its own
 * edges of the frame, `GroupEdge`, as the windowed list draws each item
 * on its own), or dimmed where the task may not go. A group it may go to
 * but is not over wears nothing: only the landing place stands out. The
 * heading and the group's rows wear it alike, so a drop anywhere in a
 * group lands in it. */
export function groupDropClassName(item: Pick<ListItem, "status" | "edge">, drag: DragState, hover: TaskStatus | null): string | null {
  const drop = dropStateOf(item.status, drag, hover);
  if (drop === "over") return `tasks__drop--over tasks__drop-edge--${item.edge}`;
  return drop === "no" ? "tasks__drop--no" : null;
}

/** A row's classes as a drag sees it: its own, its group's part in the
 * drag, and dimmed while it is the one in flight. */
export function listRowClassName(row: ListRow, drag: DragState, hover: TaskStatus | null): string {
  return [
    row.className,
    groupDropClassName(row, drag, hover),
    drag.kind === "dragging" && drag.id === row.key && "tasks__row--dragging",
  ]
    .filter(Boolean)
    .join(" ");
}

/** A heading's classes as a drag sees it. */
export function listHeadingDropClassName(heading: ListHeading, drag: DragState, hover: TaskStatus | null): string {
  return [listHeadingClassName(heading), groupDropClassName(heading, drag, hover)].filter(Boolean).join(" ");
}
