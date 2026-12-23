/** The tasks a person opened last in a workspace, by uid, the latest first:
 * kept in the workspace's view, offered by the spotlight. */
import { toFront } from "../../domain/idList";
import { AROUND_ROWS } from "./aroundView";
import type { HeldBoard } from "./boardView";

/** How many the spotlight shows beside what is around the open task. */
export const RECENT_BESIDE = 5;

/** How many are kept: as many as are shown are left once the open task, and
 * all that is around it, are taken out. */
export const RECENT_TASKS = 1 + AROUND_ROWS + RECENT_BESIDE;

/** How long a task stays open to count as opened: J and K pass over many
 * that nobody reads. */
export const OPENED_AFTER_MS = 1000;

/** The list once the task `uid` was opened. One gone from the board leaves
 * with the write. The same list when nothing in it changes. */
export function recentAfter(recent: readonly string[], uid: string, board: Pick<HeldBoard, "tasks">): readonly string[] {
  const next = toFront(recent, uid, (other) => other in board.tasks);
  return next === recent ? recent : next.slice(0, RECENT_TASKS);
}
