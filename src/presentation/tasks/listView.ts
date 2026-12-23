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
 * Every task stands in the group of its OWN status, a parent as any other, so
 * a group's number is the rows under it. Inside a group the tasks of one whole
 * piece of work — under one topmost parent, however deep — stand together
 * under a heading that names it; a task under nothing is a piece of its own.
 */
import { headingAt } from "@keepdeck/ui-kit/listHeading";
import type { StatusRingProps } from "@keepdeck/ui-kit/StatusRing";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import type { TaskView } from "../../ipc/generated/tasks/TaskView";
import { parentsOf, type HeldBoard } from "./boardView";
import { holdOf, isHeld } from "./holdView";
import { dropStateOf, viewOnScreen, type DragState } from "./rowDrag";
import { compareViewsInStatus, matchesQuery, narrows, type Narrowing } from "./queryView";
import { lastMovesOf } from "./taskAgeWords";
import { subtasksCountOf, statusMark, taskRowViewOf, type RowContext, type TaskCount, type TaskRowView } from "./taskRowView";
import { countsOf, teamSaidIn, type ShownTeam } from "./teamOnScreen";
import { BOARD_ORDER, DROP_ECHO_WORDS, GROUP_NOTE_WORDS, NO_PARENT, STATUS_LABEL } from "./words";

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
  /** What the rows of a folded group would say: `· 2 wait on other tasks`; null
   * with nothing to add. */
  note: string | null;
  /** Nothing in it. */
  empty: boolean;
  folded: boolean;
  ring: StatusRingProps;
  edge: GroupEdge;
}

/** The heading of a whole piece of work inside a group, named by its topmost
 * parent — or, over tasks under nothing that follow such a piece, saying so. */
export interface ListWork {
  kind: "work";
  key: string;
  /** The group it is in — where a drop on it lands. Null in a tree, which has
   * no groups. */
  status: TaskStatus | null;
  title: string;
  /** How far the parent's tasks have come, or in a tree how many are under no
   * parent; null in a group over those. */
  count: TaskCount | null;
  /** Whose the work is, in a list of several teams: its rows do not say it. */
  team: string | null;
  /** The task a press opens, or null: nothing to open. */
  opens: string | null;
  edge: GroupEdge | null;
}

/** How deep a row stands in a tree (`treeView`): three levels are on screen at
 * most. */
export type Level = 0 | 1 | 2;
export const DEEPEST = 2;

/** The level of what stands right under level `level`. */
export function levelUnder(level: Level): Level {
  return level === 0 ? 1 : DEEPEST;
}

/** What leads a row of a tree that has tasks under it: a chevron that folds
 * them, or, where they can stand no deeper, an arrow that makes it the top of
 * the list. */
export type RowLead = { kind: "fold"; uid: string; open: boolean } | { kind: "down"; uid: string };

/** The closed tasks under one parent of a tree, or under none, in one line
 * that folds them. */
export interface ListClosed {
  kind: "closed";
  key: string;
  status: null;
  edge: null;
  level: Level;
  /** `12 closed`. */
  label: string;
  folded: boolean;
}

export interface ListRow {
  kind: "row";
  key: string;
  /** The group it is in — where a drop on it lands. Null for one that stands
   * in none (`openRow`): it takes no drop and is not dragged. */
  status: TaskStatus | null;
  line: TaskRowView;
  /** The task open over the list right now. */
  open: boolean;
  /** Its place in a tree; null in the list by status. */
  branch: { level: Level; lead: RowLead | null } | null;
  /** Why it stands here, when that is not its place. */
  mark: string | null;
  className: string;
  /** Null in no group. */
  edge: GroupEdge | null;
}

/** The task in flight, drawn as its row. */
export interface RowInFlight {
  line: TaskRowView;
  className: string;
}

export type ListItem = ListHeading | ListWork | ListRow | ListClosed;

/** The list's items over the board as its machine publishes it: `tasks`,
 * those of the teams `shown` in any order. Every status's heading, always — an
 * empty group with its 0 — and in each open group its tasks, by the pieces of
 * work they are of. The number is the board's own, the team card's, or the sum
 * of theirs. */
export function listViewOf(
  tasks: readonly TaskView[],
  board: HeldBoard,
  shown: readonly ShownTeam[],
  now: number,
  query: Narrowing,
  folded: ReadonlySet<string>,
  openId: string | null,
): ListItem[] {
  const counts = countsOf(board, shown);
  const { queue } = board;
  const context: RowContext = { query, lastMoves: lastMovesOf(board), shown };
  return BOARD_ORDER.flatMap((status): ListItem[] => {
    const own = tasks.filter((task) => task.head.status === status);
    const matching = own.filter((task) => matchesQuery(task, query)).sort(compareViewsInStatus(status, board.facts.open, queue));
    const isFolded = folded.has(status);
    const all = counts?.[status] ?? 0;
    const heading: ListHeading = {
      kind: "head",
      key: groupKey(status),
      status,
      label: STATUS_LABEL[status],
      count: narrows(query) ? `${matching.length} / ${all}` : `${all}`,
      note: isFolded && !narrows(query) ? heldNote(board, own) : null,
      empty: matching.length === 0,
      folded: isFolded,
      ring: statusMark(status),
      edge: isFolded || matching.length === 0 ? "whole" : "top",
    };
    if (isFolded) return [heading];
    const pieces = piecesOf(matching, board);
    return [
      heading,
      ...pieces.flatMap(({ top, tasks: of }, at): ListItem[] => {
        const above = at === 0 ? null : pieces[at - 1].top;
        const rows = of.map((task, place) =>
          listRow(taskRowViewOf(task, board, now, context), {
            open: task.head.id === openId,
            group: { status, edge: at === pieces.length - 1 && place === of.length - 1 ? "bottom" : "middle" },
            branch: null,
          }),
        );
        const named = top === null ? above && looseHeading(status, above) : workHeading(status, top, shown);
        return named === null ? rows : [named, ...rows];
      }),
    ];
  });
}

/** What the row of `task` goes under when its own place is not drawn: the
 * heading of its group, while that is folded. */
export function groupHostsOf({ head }: TaskView, folded: ReadonlySet<string>): string[] {
  return folded.has(head.status) ? [groupKey(head.status)] : [];
}

const groupKey = (status: TaskStatus) => `head:${status}`;

/** Tasks of one whole piece of work, and its topmost parent; one under nothing
 * is a piece of its own, with none. */
interface Piece {
  top: TaskView | null;
  tasks: TaskView[];
}

/** The `ordered` tasks by the pieces of work they are of, each piece where its
 * first task stands. A topmost parent is under nothing itself: its own row is
 * no part of the piece it names. */
function piecesOf(ordered: readonly TaskView[], board: HeldBoard): Piece[] {
  const pieces = new Map<string, Piece>();
  for (const task of ordered) {
    const top = parentsOf(board, task)[0] ?? null;
    const key = top === null ? `loose:${task.head.uid}` : `work:${top.head.uid}`;
    const piece = pieces.get(key);
    if (piece) piece.tasks.push(task);
    else pieces.set(key, { top, tasks: [task] });
  }
  return [...pieces.values()];
}

function workHeading(status: TaskStatus, { head, facts }: TaskView, shown: readonly ShownTeam[]): ListWork {
  return {
    kind: "work",
    key: `work:${status}:${head.uid}`,
    status,
    title: head.title,
    count: subtasksCountOf(facts),
    team: teamSaidIn(shown, head.teamId),
    opens: head.id,
    edge: "middle",
  };
}

/** Over tasks under nothing that come right after the work `above`: without
 * it they would read as more of that work. */
function looseHeading(status: TaskStatus, above: TaskView): ListWork {
  return { kind: "work", key: `loose:${status}:${above.head.uid}`, status, title: NO_PARENT, count: null, team: null, opens: null, edge: "middle" };
}

/** How many of a group's tasks something holds, for its heading while no row
 * says it. */
function heldNote(board: HeldBoard, own: readonly TaskView[]): string | null {
  const held = own.filter((task) => isHeld(holdOf(board, task))).length;
  return held === 0 ? null : `· ${GROUP_NOTE_WORDS.held(held)}`;
}

/** What of the person's the board took: row `id` dropped on `to`, or a task
 * made there, as of the board's revision `rev`. */
export interface Moved {
  id: string;
  to: TaskStatus;
  rev: number;
  /** Said though its row is seen there: made under a task, whose card is what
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

/** What the list says after a drop or a Create, asked of the `items` drawn from
 * `board` once that board has the move (`later` until then): the group is
 * folded. Null when its row is seen there — but for one said `always` — and
 * for a task that has moved on meanwhile. */
export function dropEchoOf(moved: Moved, board: HeldBoard, shown: readonly ShownTeam[], items: readonly ListItem[]): DropEcho | "later" | null {
  if (board.rev < moved.rev) return "later";
  const task = viewOnScreen(board, moved.id, shown);
  if (task?.head.status !== moved.to) return null;
  const folded = items.some((item) => item.kind === "head" && item.status === moved.to && item.folded);
  return folded || moved.always ? { status: moved.to, words: DROP_ECHO_WORDS.here(moved.id) } : null;
}

/** What a heading says beside its number: where a task just dropped on it
 * went, before what it says of its group. */
export function headingNote(heading: Pick<ListHeading, "status" | "note">, echo: DropEcho | null): string | null {
  return echo?.status === heading.status ? `· ${echo.words}` : heading.note;
}

/** The task in flight, drawn as its row, over the board as its machine
 * publishes it: read from the board — not from what the list shows, which
 * a move by someone else (into a folded group, out of the filter) may take
 * it out of mid-drag. Null while nothing flies. */
export function rowInFlightOf(
  drag: DragState,
  board: HeldBoard | null,
  shown: readonly ShownTeam[],
  now: number,
  query: Narrowing,
): RowInFlight | null {
  if (drag.kind !== "dragging") return null;
  // A task on screen is on a board: none, and there is no task.
  const task = viewOnScreen(board, drag.id, shown);
  if (!task || board === null) return null;
  const line = taskRowViewOf(task, board, now, { query, lastMoves: lastMovesOf(board), shown });
  return { line, className: `${line.className} tasks__row--ghost` };
}

/** An item's identity in the windowed list — a task's id, a heading's
 * status and work; never an index. */
export function listItemKey(item: ListItem): string {
  return item.key;
}

/** First-paint height guesses: a heading, a work's on one line, and a one-line
 * row, or the line of the closed. */
export const LIST_HEAD_ESTIMATE_PX = 30;
export const LIST_WORK_ESTIMATE_PX = 30;
export const LIST_ROW_ESTIMATE_PX = 34;

const ESTIMATE_PX: Record<ListItem["kind"], number> = { head: LIST_HEAD_ESTIMATE_PX, work: LIST_WORK_ESTIMATE_PX, row: LIST_ROW_ESTIMATE_PX, closed: LIST_ROW_ESTIMATE_PX };

export function listItemEstimate(item: ListItem): number {
  return ESTIMATE_PX[item.kind];
}

/** Whether a list item starts a group — what the pinned heading is
 * pushed out by, and what `headingAt` walks back to. */
export function isListHeading(item: ListItem): item is ListHeading {
  return item.kind === "head";
}

/** Whether a list item heads a piece of work inside its group. */
export function isListWork(item: ListItem): item is ListWork {
  return item.kind === "work";
}

/** The heading of the work the item at `index` is of; null under none — a task
 * under nothing at the top of its group, or the group's own heading. */
export function workAt(items: readonly ListItem[], index: number): ListWork | null {
  const heading = headingAt(items, index, (item) => item.kind !== "row");
  return heading !== null && isListWork(heading) ? heading : null;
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

/** The row that draws `line` where it stands: in a `group`, at a place of a
 * tree, or in neither. */
export function listRow(line: TaskRowView, at: { open: boolean; group: { status: TaskStatus; edge: GroupEdge } | null; branch: ListRow["branch"] }): ListRow {
  const { open, group, branch } = at;
  return {
    kind: "row",
    key: line.id,
    status: group?.status ?? null,
    line,
    open,
    branch,
    mark: null,
    edge: group?.edge ?? null,
    className: open ? `${line.className} tasks__row--open` : line.className,
  };
}

/** The row the walk moves to from the open one, down (1) or up (-1), and
 * no further than the ends. With no open row in the list (none open, or it
 * is folded or filtered away) it goes on from the `focused` item, where a
 * card just closed left the keyboard: a row, or a heading, whose neighbours
 * are the first row under it and the last above, null past the ends. With
 * neither, a list scrolled down goes on from what is read there: down starts
 * at the row `inView`, the first one seen, and up at the one above it. One at
 * its top has none to tell: down starts at the first row and up at the last.
 * Headings are passed over: a key moves between tasks. */
export function stepRow(items: readonly ListItem[], openId: string | null, step: 1 | -1, focused: string | null = null, inView: string | null = null): string | null {
  const rows = items.filter((item): item is ListRow => item.kind === "row");
  if (rows.length === 0) return null;
  const placeOf = (key: string | null) => rows.findIndex((row) => row.key === key);
  const open = placeOf(openId);
  const at = open < 0 ? placeOf(focused) : open;
  const heading = at < 0 ? items.findIndex((item) => item.key === focused) : -1;
  if (heading >= 0) {
    const beside = step === 1 ? items.slice(heading) : items.slice(0, heading).reverse();
    return beside.find((item) => item.kind === "row")?.key ?? null;
  }
  const seen = at < 0 ? placeOf(inView) : -1;
  if (seen >= 0) return rows[step === 1 ? seen : Math.max(seen - 1, 0)].key;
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
 * group lands in it. What stands in no group wears nothing. */
export function groupDropClassName(item: Pick<ListItem, "status" | "edge">, drag: DragState, hover: TaskStatus | null): string | null {
  if (item.status === null) return null;
  const drop = dropStateOf(item.status, drag, hover);
  if (drop === "over") return `tasks__drop--over tasks__drop-edge--${item.edge}`;
  return drop === "no" ? "tasks__drop--no" : null;
}

/** The indent of what stands at `level` of a tree. */
export function levelClassName(level: Level): string {
  return `tasks__branch tasks__branch--${level}`;
}

/** A row's classes as it stands and as a drag sees it: its own, its place in a
 * tree, its group's part in the drag, and dimmed while it is the one in
 * flight. */
export function listRowClassName(row: ListRow, drag: DragState, hover: TaskStatus | null): string {
  return [
    row.className,
    row.branch && levelClassName(row.branch.level),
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

/** The classes of a work's heading as a drag sees it. */
export function listWorkDropClassName(work: ListWork, drag: DragState, hover: TaskStatus | null): string {
  return ["tasks__work", groupDropClassName(work, drag, hover)].filter(Boolean).join(" ");
}
