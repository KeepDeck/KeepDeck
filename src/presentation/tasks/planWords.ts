/** What the duplication confirmation shows from the board's copy plan. */
import type { CopyPlan } from "../../ipc/generated/tasks/CopyPlan";
import { sentence } from "../sentence";
import { STATUS_LABEL } from "./words";

export const PLAN_KEYS_MAX = 3;

/** What a copy is made of, as its confirm needs it. */
export interface CopySourceView {
  /** Those it waits on that still hold: the copy waits on them too. */
  openBlockers: readonly string[];
  /** How many tasks are under it: its copy has none. */
  tasks: number;
}

/** What the confirm of a copy says. */
export function copyWords(plan: CopyPlan, source: CopySourceView): string {
  const waits = source.openBlockers.length === 0 ? null : `still blocked by ${keysNamed(source.openBlockers)}`;
  const where = `its brief, priority, labels and artifacts under the same title, in ${STATUS_LABEL[plan.lands]}, unassigned`;
  const ties = [
    ...(plan.epic === null ? [] : [`under ${plan.epic}`]),
    ...(plan.leavesEpic === null ? [] : [`not under ${plan.leavesEpic}, which is closed`]),
    ...(waits === null ? [] : [waits]),
  ];
  return [
    `A new task with ${where}.`,
    ...(ties.length === 0 ? [] : [`${sentence(ties.join("; "))}.`]),
    `Without its ${source.tasks === 0 ? "" : `${tasks(source.tasks, "sub")}, `}comments or history.`,
  ].join("\n");
}

/** `3 tasks`, `3 open tasks`. */
const tasks = (count: number, which = "") => `${count} ${which}${count === 1 ? "task" : "tasks"}`;

/** `keys`, the first few by name. */
function keysNamed(keys: readonly string[]): string {
  const more = keys.length - PLAN_KEYS_MAX;
  return `${keys.slice(0, PLAN_KEYS_MAX).join(", ")}${more > 0 ? ` +${more}` : ""}`;
}
