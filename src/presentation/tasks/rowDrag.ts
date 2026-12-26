/**
 * Dragging a task between the list's status groups, as a machine with no
 * DOM in it: what a drag's start, its moves and its release DO. The app's
 * drag manager owns the press — its threshold, what ends it, the click
 * after it — and the hook feeds this its facts and applies what it
 * answers; the groups read `dropStateOf` for their look.
 */
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import type { TaskView } from "../../ipc/generated/tasks/TaskView";
import { taskByKey, type HeldBoard } from "./boardView";
import { isShown, type ShownTeam } from "./teamOnScreen";

/** How far a pressed row travels before it is a drag and not a click. */
export const DRAG_THRESHOLD_PX = 6;

/** Where the press landed on the row, and how wide the row was: the
 * ghost is drawn at exactly that size, under exactly that point. */
export interface RowGrip {
  width: number;
  offsetX: number;
  offsetY: number;
}

/** Where a row on screen stands and may go, as the board has it. */
export interface RowMoves {
  /** Its task's status, and the group its row stands in. */
  from: TaskStatus;
  targets: ReadonlySet<TaskStatus>;
}

export type DragState =
  | { kind: "idle" }
  // Its moves are judged once, when the drag began.
  | ({ kind: "dragging"; id: string; x: number; y: number; grip: RowGrip } & RowMoves);

export const IDLE: DragState = { kind: "idle" };

/** A task as the board held on screen has it: on the board, and on a team
 * shown — deleted, or moved to a team that is not, it is not there. The one
 * rule for the task open (its panel) and the task in flight (a drag
 * carries a task only while it is still there, and ends when it is not). */
export function viewOnScreen(board: HeldBoard | null, id: string | null, shown: readonly Pick<ShownTeam, "id">[]): TaskView | null {
  if (id === null) return null;
  const task = board ? taskByKey(board, id) : undefined;
  return task && isShown(task, shown) ? task : null;
}

/** A drag whose task left the board on screen mid-flight ends (IDLE);
 * null while it still has one, or nothing flies. */
export function dragOutlived(state: DragState, carried: unknown): DragState | null {
  return state.kind === "dragging" && carried === null ? IDLE : null;
}

/** Where a dragged row is held: the row whole, at the point pressed — the
 * ghost is the row itself, its width the list's. */
export function rowGrip(row: { left: number; top: number; width: number }, x: number, y: number): RowGrip {
  return { width: row.width, offsetX: x - row.left, offsetY: y - row.top };
}

/**
 * Row `id`, pressed, travelled far enough to be a drag: it flies from
 * (`x`, `y`), held by `grip`, to where its `moves` let it — or its task is
 * gone (null), and nothing flies.
 */
export function liftRow(id: string, x: number, y: number, grip: RowGrip, moves: RowMoves | null): DragState {
  return moves === null ? IDLE : { kind: "dragging", id, x, y, grip, ...moves };
}

/** The pointer moved: a drag follows it; nothing else moves. */
export function moveRow(state: DragState, x: number, y: number): DragState {
  return state.kind === "dragging" ? { ...state, x, y } : state;
}

/**
 * The drag was released over a status group, or over nothing: its task is
 * asked to move to any group but its own, a group that looked closed to it
 * too — what the board refuses it says itself, as it stands at the drop and
 * not as it stood at the lift. Either way the drag is over.
 */
export function releaseRow(state: DragState, over: TaskStatus | null): { id: string; to: TaskStatus } | null {
  if (state.kind !== "dragging" || over === null || over === state.from) return null;
  return { id: state.id, to: over };
}

/** What a status group is to the drag in flight: a target, the target
 * under the pointer, one that refuses the task — or nothing: the group of
 * the task's own status, where a drop changes nothing, and every group
 * while no task is in flight. */
export function dropStateOf(
  status: TaskStatus,
  state: DragState,
  hover: TaskStatus | null,
): "ok" | "over" | "no" | null {
  if (state.kind !== "dragging" || status === state.from) return null;
  if (!state.targets.has(status)) return "no";
  return hover === status ? "over" : "ok";
}

/** Where the ghost is drawn: the row's box, under the grip point. */
export function ghostBox(state: DragState): { left: number; top: number; width: number } | null {
  if (state.kind !== "dragging") return null;
  return { left: state.x - state.grip.offsetX, top: state.y - state.grip.offsetY, width: state.grip.width };
}
