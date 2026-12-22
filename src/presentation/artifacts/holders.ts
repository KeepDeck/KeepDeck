import type { TaskHead } from "../../ipc/generated/tasks/TaskHead";
import type { StatusRingProps } from "@keepdeck/ui-kit/StatusRing";
import type { HeldBoard } from "../tasks/boardView";
import { newestFirst } from "../tasks/queryView";
import { statusMark } from "../tasks/taskRowView";
import { STATUS_LABEL } from "../tasks/words";

/** The tasks `board` holds that carry the artifact `artifactId`: open work
 * first, the newest first in each half. */
export function tasksHolding(board: HeldBoard, artifactId: string): TaskHead[] {
  const { open } = board.facts;
  return Object.values(board.tasks)
    .map(({ head }) => head)
    .filter((head) => head.artifacts.includes(artifactId))
    .sort((a, b) => Number(open.includes(b.status)) - Number(open.includes(a.status)) || newestFirst(a, b));
}

/** How many tasks an artifact's row names before it counts the rest. */
const NAMED = 3;

/** The line of the tasks an artifact is attached to. */
export interface HoldersView {
  label: string;
  tasks: { id: string; ring: StatusRingProps; title: string; label: string }[];
  /** The rest, by their count; null when the line names them all. */
  more: { text: string; label: string } | null;
}

/** The tasks of the artifact `artifactId`, as its row says them; `all` once
 * the person asked for the rest. Null while no board is held, and for an
 * artifact no task carries. */
export function holdersView(board: HeldBoard | null, artifactId: string, all: boolean): HoldersView | null {
  const tasks = board === null ? [] : tasksHolding(board, artifactId);
  if (tasks.length === 0) return null;
  const named = all ? tasks : tasks.slice(0, NAMED);
  const rest = tasks.length - named.length;
  return {
    label: "Tasks",
    tasks: named.map(({ id, status, title }) => ({ id, ring: statusMark(status), title, label: `Open ${id} · ${STATUS_LABEL[status]} · ${title}` })),
    more: rest === 0 ? null : { text: `+${rest}`, label: rest === 1 ? "Show 1 more task" : `Show ${rest} more tasks` },
  };
}
