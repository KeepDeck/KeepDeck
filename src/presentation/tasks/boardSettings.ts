/**
 * The status groups a team's list folds: what the person left folded there
 * (`WorkspaceView.foldedGroups`), and what stands in its place before that.
 */
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import type { TasksBoardSettings } from "../../domain/settings";

/** The groups a list folds until the person says otherwise: the parked
 * work and the closed — the ones that only grow and are not read first. */
export const FOLDED_BY_DEFAULT: readonly TaskStatus[] = ["backlog", "done", "cancelled"];

/** A team's folded groups: its `own`, else the one app-wide list of earlier
 * builds, else the default. */
export function foldedGroupsOf(own: readonly string[] | undefined, setting: TasksBoardSettings): readonly string[] {
  return own ?? setting.list.folded ?? FOLDED_BY_DEFAULT;
}

/** A team's folded groups after a heading's toggle: the group folds, or
 * unfolds. They are written as the board's `statuses` stand — in their
 * order, and only what is one of them, so a code no status is any more
 * goes. */
export function groupFoldsAfterOn(was: readonly string[], status: TaskStatus, statuses: readonly TaskStatus[]): readonly TaskStatus[] {
  return was.includes(status) ? statuses.filter((one) => one !== status && was.includes(one)) : statuses.filter((one) => one === status || was.includes(one));
}
