import type { TaskView } from "../../ipc/generated/tasks/TaskView";
import type { StatusRingProps } from "@keepdeck/ui-kit/StatusRing";
import { byQueue, viewsOfTeam, type HeldBoard } from "./boardView";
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
 * What `role` of team `teamId` is on: of the tasks it holds under way, the
 * first by the ladder — being done, then held up, then in review — and
 * within a status by the queue. Those with work under way below them come
 * last: the subtask in hand is named before its parent. One whose subtasks
 * are closed, or not begun, is the role's own work again and stands as any
 * other. Null while it holds none, or no board is held.
 */
export function paneTaskOf(board: HeldBoard | null, { teamId, role }: { teamId: string; role: string }): PaneTaskView | null {
  if (board === null) return null;
  const { underWay } = board.facts;
  const inQueue = byQueue(board);
  const over = ({ facts }: TaskView) => Number(facts.underWayBelow);
  const held = viewsOfTeam(board, teamId)
    .filter(({ head }) => head.assignee === role && underWay.includes(head.status))
    .sort((a, b) => over(a) - over(b) || underWay.indexOf(a.head.status) - underWay.indexOf(b.head.status) || inQueue(a.head.id, b.head.id))
    .map(({ head, facts }) => ({ ...head, progress: progressOf(facts) }));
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
