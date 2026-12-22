import type { StatusRingProps } from "@keepdeck/ui-kit/StatusRing";
import { byQueue, viewsOfTeam, type HeldBoard } from "./boardView";
import { statusMark } from "./taskRowView";
import { STATUS_LABEL } from "./words";

/** The task an agent is on, as its pane's header names it. */
export interface PaneTaskView {
  id: string;
  ring: StatusRingProps;
  /** `+2`: how many more it has under way; null with the one. */
  more: string | null;
  /** Each of them on a line of its own, this one first. */
  tip: string;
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
 * What `role` of team `teamId` is on: of the tasks it holds under way, the
 * first by the ladder — being done, then held up, then in review — and
 * within a status by the queue. Its epics come after every task: work is
 * done on a task, and an epic is named only when it is all the role holds. Null while it holds none, or no board is
 * held.
 */
export function paneTaskOf(board: HeldBoard | null, { teamId, role }: { teamId: string; role: string }): PaneTaskView | null {
  if (board === null) return null;
  const { underWay } = board.facts;
  const inQueue = byQueue(board, teamId);
  const held = viewsOfTeam(board, teamId)
    .map((task) => task.head)
    .filter((task) => task.assignee === role && underWay.includes(task.status))
    .sort((a, b) => Number(a.kind === "epic") - Number(b.kind === "epic") || underWay.indexOf(a.status) - underWay.indexOf(b.status) || inQueue(a.id, b.id));
  if (held.length === 0) return null;
  const [{ id, title, status }] = held;
  const rest = held.length - 1;
  return {
    id,
    ring: statusMark(status),
    more: rest === 0 ? null : `+${rest}`,
    tip: held.map((task) => `${task.id} · ${STATUS_LABEL[task.status]} · ${task.title}`).join("\n"),
    label: `Open ${id}: ${title}, ${STATUS_LABEL[status]}${rest === 0 ? "" : `, and ${rest} more under way`}`,
  };
}
