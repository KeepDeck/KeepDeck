/**
 * The Tasks dialog's stored posture (`Settings.tasksBoard`) as the screen
 * reads it and as the person's acts change it: the list's folded groups.
 * Every change answers the whole new posture, for the
 * settings owner to keep — the dialog holds none of it itself.
 */
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import type { TasksBoardSettings } from "../../domain/settings";

/** The groups a list folds until the person says otherwise: the parked
 * work and the closed — the ones that only grow and are not read first. */
export const FOLDED_BY_DEFAULT: readonly TaskStatus[] = ["backlog", "done", "cancelled"];

/** The folded groups as the person left them, or the default before they
 * folded any. */
function foldedOf(board: TasksBoardSettings): readonly string[] {
  return board.list.folded ?? FOLDED_BY_DEFAULT;
}

/** The list's folded groups, as a set to ask. */
export function boardFolded(board: TasksBoardSettings): ReadonlySet<string> {
  return new Set(foldedOf(board));
}

/** The posture after a heading's toggle: the group folds, or unfolds. The
 * folds are written as the board's `statuses` stand — in their order, and
 * only what is one of them, so a code no status is any more goes. */
export function boardWithFoldIn(board: TasksBoardSettings, status: TaskStatus, statuses: readonly TaskStatus[]): TasksBoardSettings {
  const was = foldedOf(board);
  const folds = was.includes(status) ? (one: TaskStatus) => one !== status && was.includes(one) : (one: TaskStatus) => one === status || was.includes(one);
  return { ...board, list: { ...board.list, folded: statuses.filter(folds) } };
}
