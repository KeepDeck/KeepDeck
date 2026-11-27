/**
 * The Tasks dialog's stored posture (`Settings.tasksBoard`) as the screen
 * reads it and as the person's acts change it: the list's folded groups.
 * Every change answers the whole new posture, for the
 * settings owner to keep — the dialog holds none of it itself.
 */
import { TASK_STATUSES, type TaskStatus } from "../../domain/tasks";
import type { TasksBoardSettings } from "../../domain/settings";

/** The list's folded groups, as a set to ask. */
export function boardFolded(board: TasksBoardSettings): ReadonlySet<TaskStatus> {
  return new Set(board.list.folded);
}

/** The posture after a heading's toggle: the group folds, or unfolds. */
export function boardWithFold(board: TasksBoardSettings, status: TaskStatus): TasksBoardSettings {
  return boardWithFoldIn(board, status, TASK_STATUSES);
}

/** The posture after a heading's toggle, the folded groups kept in the
 * order of the board's `statuses`. */
export function boardWithFoldIn(board: TasksBoardSettings, status: TaskStatus, statuses: readonly TaskStatus[]): TasksBoardSettings {
  const folded = board.list.folded.includes(status)
    ? board.list.folded.filter((other) => other !== status)
    : statuses.filter((one) => one === status || board.list.folded.includes(one));
  return { ...board, list: { ...board.list, folded } };
}
