/**
 * The tracker's list: the tasks of a team, or of all of them, in the
 * tracker's one order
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
 * tasks and keeps its row. A heading's number is still the tasks of its
 * status, wherever they stand; its note says where the others are.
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
import { byGroupThenQueue, compareViewsInStatus, matchesQuery, narrows, type Narrowing } from "./queryView";
import { lastMovesOf } from "./taskAgeWords";
import { statusMark, taskRowViewOf, type RowContext, type TaskRowView } from "./taskRowView";
import { countsOf, type ShownTeam } from "./teamOnScreen";
import { BOARD_ORDER, DROP_ECHO_WORDS, EPIC_FOLD_WORDS, GROUP_NOTE_WORDS, STATUS_LABEL } from "./words";

/** Where an item stands in its group's drawn block — what edges of the
 * group's drop frame it draws: the heading opens it (`top`), or is all
 * of it when no rows show (`whole`); the last row closes it (`bottom`). */
export type GroupEdge = "whole" | "top" | "middle" | "bottom";

export interface ListHeading {
  kind: "head";
  key: string;
  status: TaskStatus;
  label: string;
  /** The tasks of this status: `21`, or `3 / 21` under a filter — those
   * that match, of all. */
  count: string;
  /** What the number does not show: `· 2 wait on a blocker · 3 under 2
   * epics`; null with nothing to add. */
  note: string | null;
  /** Nothing in it: no task to count and no row to draw. */
  empty: boolean;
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
  className: string;
}

export type ListItem = ListHeading | ListRow;

/** The list's items over the board as its machine publishes it: `tasks`,
 * those of the teams `shown` in any order. Every status's heading, always — an empty
 * group with its 0 — and the rows of each open group: its tasks in the
 * order of the board's queue, each epic with its
 * tasks under it unless the epic is folded (`foldedEpics`, by uid). The
 * query keeps a task under its epic, the epic shown over it whether or not
 * it matches itself. A heading counts the tasks of its status, not the
 * rows under it: the number is the board's own, the team card's, or the
 * sum of theirs. */
export function listViewOf(
  tasks: readonly TaskView[],
  board: HeldBoard,
  shown: readonly ShownTeam[],
  now: number,
  query: Narrowing,
  folded: ReadonlySet<string>,
  openId: string | null,
  foldedEpics: ReadonlySet<string>,
): ListItem[] {
  const counts = countsOf(board, shown);
  const { queue } = board;
  const underEpic = byGroupThenQueue(BOARD_ORDER, board.facts.open, queue);
  const here = new Set(tasks.map((task) => task.head.uid));
  const epicHere = (task: TaskView) => {
    const epic = task.facts.epic === null ? undefined : taskByKey(board, task.facts.epic);
    return epic !== undefined && here.has(epic.head.uid) ? epic : null;
  };
  const context: RowContext = { query, lastMoves: lastMovesOf(board), shown };
  // An epic's tasks, as the query shows them.
  const under = (epic: TaskView) =>
    tasks
      .filter((task) => task.facts.epic === epic.head.id && matchesQuery(task, query))
      .sort(underEpic);
  return BOARD_ORDER.flatMap((status): ListItem[] => {
    const within = compareViewsInStatus(status, board.facts.open, queue);
    const tops = tasks
      .filter((task) => task.head.status === status && epicHere(task) === null)
      .map((task) => ({ task, kids: task.head.kind === "epic" ? under(task) : [] }))
      .filter(({ task, kids }) => matchesQuery(task, query) || kids.length > 0)
      .sort((a, b) => within(a.task, b.task));
    const isFolded = folded.has(status);
    const own = tasks.filter((task) => task.head.status === status);
    const all = counts?.[status] ?? 0;
    const counted = narrows(query) ? own.filter((task) => matchesQuery(task, query)).length : all;
    const heading: ListHeading = {
      kind: "head",
      key: `head:${status}`,
      status,
      label: STATUS_LABEL[status],
      count: narrows(query) ? `${counted} / ${all}` : `${counted}`,
      note: narrows(query) ? null : groupNote(own, epicHere, isFolded && board.facts.open.includes(status)),
      empty: counted === 0 && tops.length === 0,
      folded: isFolded,
      ring: statusMark(status),
      // By the rows drawn, never the number: a group's tasks may all stand
      // under epics of other groups.
      edge: isFolded || tops.length === 0 ? "whole" : "top",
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
        listRow(taskRowViewOf(task, board, now, context), status, task.head.id === openId, at === placed.length - 1 ? "bottom" : "middle", lead, fold),
      ),
    ];
  });
}

/** What a group says of its own tasks beside their number: how many a
 * blocker holds — of a folded group of open work, whose rows do not say it
 * (`tellsHeld`) — then how many stand under an epic in another group. */
function groupNote(own: readonly TaskView[], epicHere: (task: TaskView) => TaskView | null, tellsHeld: boolean): string | null {
  const held = tellsHeld ? own.filter((task) => task.facts.openBlockers.length > 0).length : 0;
  const elsewhere = own.flatMap((task) => {
    const epic = epicHere(task);
    return epic === null || epic.head.status === task.head.status ? [] : [epic.head.id];
  });
  const notes = [
    ...(held > 0 ? [GROUP_NOTE_WORDS.held(held)] : []),
    ...(elsewhere.length > 0 ? [GROUP_NOTE_WORDS.elsewhere(elsewhere.length, [...new Set(elsewhere)])] : []),
  ];
  return notes.length === 0 ? null : notes.map((note) => `· ${note}`).join(" ");
}

/** What of the person's the board took: row `id` dropped on `to`, or a task
 * made there, as of the board's revision `rev`. */
export interface Moved {
  id: string;
  to: TaskStatus;
  rev: number;
  /** Said though its row is seen there: made in an epic, whose card is what
   * the person looks at. */
  always?: boolean;
}

/** Where a task dropped on group `status`, or made in it, went, said in that
 * group's heading. */
export interface DropEcho {
  status: TaskStatus;
  words: string;
}

/** How long a heading says so. */
export const DROP_ECHO_MS = 6_000;

/** What the list says after a drop or a Create, asked of the `items` drawn from `board`
 * once that board has the move (`later` until then): the group is folded,
 * or the task stands under an epic in another. Null when its row is where
 * it was put — but for one said `always` — and for a task that has moved on
 * meanwhile. */
export function dropEchoOf(moved: Moved, board: HeldBoard, shown: readonly ShownTeam[], items: readonly ListItem[]): DropEcho | "later" | null {
  if (board.rev < moved.rev) return "later";
  const task = viewOnScreen(board, moved.id, shown);
  if (task?.head.status !== moved.to) return null;
  const epic = viewOnScreen(board, task.facts.epic, shown);
  if (epic && epic.head.status !== moved.to) return { status: moved.to, words: DROP_ECHO_WORDS.under(moved.id, epic.head.id) };
  const folded = items.some((item) => item.kind === "head" && item.status === moved.to && item.folded);
  return folded || moved.always ? { status: moved.to, words: DROP_ECHO_WORDS.here(moved.id) } : null;
}

/** What a heading says beside its number: where a task just dropped on it
 * went, before what it says of its group. */
export function headingNote(heading: Pick<ListHeading, "status" | "note">, echo: DropEcho | null): string | null {
  return echo?.status === heading.status ? `· ${echo.words}` : heading.note;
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
  shown: readonly ShownTeam[],
  now: number,
  query: Narrowing,
  foldedEpics: ReadonlySet<string>,
): RowInFlight | null {
  if (drag.kind !== "dragging") return null;
  // A task on screen is on a board: none, and there is no task.
  const task = viewOnScreen(board, drag.id, shown);
  if (!task || board === null) return null;
  const fold = epicFold(task.head, foldedEpics);
  const lead: RowLead = fold === null ? "none" : "fold";
  const line = taskRowViewOf(task, board, now, { query, lastMoves: lastMovesOf(board), shown });
  return { line, className: `${line.className} tasks__row--ghost`, fold, lead, leadClassName: leadClassName(lead) };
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
export function listHeadingClassName(heading: Pick<ListHeading, "status" | "folded" | "empty">): string {
  return [
    "tasks__group",
    `tasks__group--${heading.status}`,
    heading.folded && "tasks__group--folded",
    heading.empty && "tasks__group--empty",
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
    className: [
      line.className,
      open && "tasks__row--open",
      underEpic && "tasks__row--under-epic",
    ]
      .filter(Boolean)
      .join(" "),
  };
}

/** The row the walk moves to from the open one, down (1) or up (-1), and
 * no further than the ends. With no open row in the list (none open, or it
 * is folded or filtered away) it goes on from the `focused` one, where a
 * card just closed left the keyboard; with neither, down starts at the
 * first row and up at the last.
 * Headings are passed over: a key moves between tasks. */
export function stepRow(items: readonly ListItem[], openId: string | null, step: 1 | -1, focused: string | null = null): string | null {
  const rows = items.filter((item): item is ListRow => item.kind === "row");
  if (rows.length === 0) return null;
  const placeOf = (key: string | null) => rows.findIndex((row) => row.key === key);
  const open = placeOf(openId);
  const at = open < 0 ? placeOf(focused) : open;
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
