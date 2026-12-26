import type { StatusRingProps } from "@keepdeck/ui-kit/StatusRing";
import { heldByRole, type HeldBoard } from "./boardView";
import { progressOf, statusMark, statusRing, type SubtasksProgress, type TaskBoxView } from "./taskRowView";
import { STATUS_LABEL } from "./words";

/** The task an agent is on, as its pane's header names it. */
export interface PaneTaskView {
  id: string;
  ring: StatusRingProps;
  /** How far the tasks right under it have come; null with none. */
  progress: SubtasksProgress | null;
  /** `+2`: how many more it has under way, and that for a reader; null with
   * the one. */
  more: { text: string; label: string } | null;
  /** All of them, this one first, in the box `more` opens; null with the one. */
  box: TaskBoxView | null;
  /** Each of them on a line of its own, this one first; of one with subtasks
   * how many are done, too. */
  tip: readonly string[];
  /** What a press does, for a reader. */
  label: string;
}

/** What each of `panes` is on, by pane id: those on a task alone. */
export function paneTasksOf(board: HeldBoard | null, panes: readonly { id: string; team: { teamId: string; role: string } }[]): ReadonlyMap<string, PaneTaskView> {
  return new Map(
    panes.flatMap((pane) => {
      const task = paneTaskOf(board, pane.team);
      return task === null ? [] : [[pane.id, task] as const];
    }),
  );
}

/**
 * What a team's role is on: of the tasks it holds under way, the first
 * ([`heldByRole`]). One whose subtasks are closed, or not begun, is the
 * role's own work again and stands as any other. Null while it holds none,
 * or no board is held.
 */
export function paneTaskOf(board: HeldBoard | null, holder: { teamId: string; role: string }): PaneTaskView | null {
  if (board === null) return null;
  const held = heldByRole(board, holder, board.facts.underWay).map(({ head, facts }) => ({ ...head, progress: progressOf(facts) }));
  if (held.length === 0) return null;
  const [{ id, title, status, progress }] = held;
  const rest = held.length - 1;
  return {
    id,
    ring: statusMark(status),
    progress,
    more: rest === 0 ? null : { text: `+${rest}`, label: `${rest} more under way` },
    box:
      rest === 0
        ? null
        : { head: `${held.length} tasks under way`, rows: held.map((task) => ({ id: task.id, title: task.title, ring: statusRing(task.status), holder: null, progress: task.progress })) },
    tip: held.map((task) => [task.id, STATUS_LABEL[task.status], task.progress?.count, task.title].filter((part) => part !== undefined).join(" · ")),
    label: `Open ${id}: ${title}, ${STATUS_LABEL[status]}${progress === null ? "" : `, ${progress.summary}`}`,
  };
}
