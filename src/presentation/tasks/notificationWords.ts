/**
 * What the notification center says about the board, in words: a task put on
 * it or handed over by an agent, a task's move, a change withdrawn. The
 * producer (app/tasks/producers) only delivers them.
 */
import type { MoveKind } from "../../ipc/generated/tasks/MoveKind";
import type { Notice } from "../../ipc/generated/tasks/Notice";
import type { TaskHead } from "../../ipc/generated/tasks/TaskHead";
import type { TaskStatus } from "../../ipc/generated/tasks/TaskStatus";
import { PERSON, refusalWords } from "./refusalWords";

export interface TaskNotificationWords {
  title: string;
  body: string;
}

/** A task an agent put on the board — parked, if it went to the backlog,
 * so the center says it is not one to take. `by` is the role, or null for
 * an agent with none. */
export function createdWords(
  task: Pick<TaskHead, "id" | "title" | "status">,
  by: string | null,
  team: string,
  /** The task this one is a copy of, when it is one. */
  copiedFrom?: string,
): TaskNotificationWords {
  const who = by ?? "an agent";
  const what = copiedFrom === undefined ? "a task" : `a copy of ${copiedFrom}`;
  return {
    title: task.status === "backlog" ? `${who} parked ${what} in ${team}'s backlog` : `${who} put ${what} on ${team}'s board`,
    body: `${task.id} · ${task.title}`,
  };
}

/** A task an agent handed from one team to another — the board it is on
 * now is `to`'s, in its pool. */
export function transferredWords(
  task: Pick<TaskHead, "id" | "title">,
  by: string | null,
  from: string,
  to: string,
): TaskNotificationWords {
  return {
    title: `${by ?? "an agent"} moved ${task.id} from ${from} to ${to}`,
    body: `${task.title} · unassigned · ${to}`,
  };
}

/** A change withdrawn after its caller heard it taken: the board read
 * itself again, and the change no longer passed — what it was about, and
 * why. */
export function withdrawnWords(notice: Pick<Notice, "tasks" | "refusal">): TaskNotificationWords {
  const about = notice.tasks.length === 0 ? "the board" : notice.tasks.join(", ");
  return {
    title: `A change to ${about} was withdrawn`,
    body: refusalWords(notice.refusal, PERSON),
  };
}

/** A task's move, `step`, to where it stands now. */
export function movedWords(task: Pick<TaskHead, "id" | "title" | "status" | "assignee">, step: MoveKind, team: string): TaskNotificationWords {
  return {
    title: `${task.id} ${moved(step, task.status)}`,
    body: `${task.title} · ${task.assignee ?? "unassigned"} · ${team}`,
  };
}

/** What `step`, which left the task in `now`, did to it. */
function moved(step: MoveKind, now: TaskStatus): string {
  switch (step) {
    case "queue":
      return "is ready to start";
    case "park":
      return "moved to the backlog";
    case "start":
      return "started";
    case "handIn":
      return "is ready for review";
    case "sendBack":
      return "was sent back";
    case "takeBack":
    case "unblock":
      return "back in progress";
    case "accept":
      return "accepted";
    case "block":
      return "is blocked";
    case "reopen":
      return now === "backlog" ? "reopened into the backlog" : "reopened";
    case "cancel":
      return "cancelled";
    case "transfer":
      return "went to another team";
  }
}
