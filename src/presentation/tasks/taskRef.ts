import type { TaskHead } from "../../ipc/generated/tasks/TaskHead";
import type { StatusRingProps } from "@keepdeck/ui-kit/StatusRing";
import { taskByKey, type HeldBoard } from "./boardView";
import { statusMark } from "./taskRowView";
import { STATUS_LABEL, assigneeWords, shownName, teamNameIn } from "./words";

/** A task named in a text of the open card: a door to it. */
export interface TaskRefView {
  id: string;
  /** A picture only: the label says the status. */
  ring: StatusRingProps;
  /** Where it stands and with whom, its team when it is another's, and its
   * title: all in one line, for a reader. */
  label: string;
}

/**
 * The task `key` names in a text of the card of `open`. Null for a key that
 * stays plain text: one the board does not hold, which may be another
 * board's, and the open task's own — there is nowhere to go.
 */
export function taskRefOf(
  key: string,
  open: Pick<TaskHead, "id" | "teamId">,
  board: HeldBoard,
  teams: readonly { id: string; name: string }[],
): TaskRefView | null {
  const task = key === open.id ? undefined : taskByKey(board, key)?.head;
  if (task === undefined) return null;
  const facts = [STATUS_LABEL[task.status], shownName(assigneeWords(task.assignee), board.facts.person)];
  if (task.teamId !== open.teamId) facts.push(teamNameIn(teams, task.teamId));
  return { id: task.id, ring: statusMark(task.status), label: [task.id, ...facts, task.title].join(" · ") };
}
